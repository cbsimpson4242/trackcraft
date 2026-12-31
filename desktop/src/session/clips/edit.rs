// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of clips: their notes, where these lie in them, and what repeats.
//!
//! Each works on several clips at once. Clips that are linked have one set of
//! notes, so an edit of notes happens to it once, however many of them are
//! selected, and moves the edges of all of them alike.
use super::{
    laid::{straightened, swung, Path},
    room::fill,
    *,
};
use crate::session::{mixed::Kind, takes::Place};

/// Clips of the arrangement by track and position.
pub type Picks<'a> = &'a [(usize, usize)];

impl Track {
    /// The notes of a clip as a sequence of its own, whose ticks count from the
    /// first bar of the clip's phrase. For a track of an older project that is
    /// everything it has.
    pub fn content(&self, p: Place) -> Result<Sequence> {
        let mut seq = self.sequence()?;
        let c = self.lane.at_place(p).context("Select a clip")?;
        if let Some(phrase) = c.notes.as_ref().and_then(|v| seq.phrase(v.phrase)).copied() {
            seq.notes = relative(&seq, &phrase);
            seq.bars = phrase.bars;
            seq.phrases.clear();
        }
        Ok(seq)
    }
    /// Where the content of a clip begins on the track's tape, in ticks.
    pub fn content_start(&self, p: Place) -> u32 {
        let seq = self.lane.sequence.as_ref();
        let v = self.lane.at_place(p).and_then(|c| c.notes.as_ref());
        let phrase = seq.zip(v).and_then(|(s, v)| s.phrase(v.phrase));
        phrase.map_or(0, Phrase::start)
    }
    /// The ticks of its content that a clip shows, without its repeats: where
    /// it starts and where it ends. They are as notes are written, without
    /// swing.
    pub fn shown(&self, p: Place) -> Option<(f64, f64)> {
        let c = self.lane.at_place(p)?;
        let seq = self.sequence().ok()?;
        let path = Path::of(&seq, self.lane.swing, c);
        let zero = self.content_start(p) as f64;
        let place = |t: f64| straightened(t, self.lane.swing) - zero;
        Some((place(path.first), place(path.last)))
    }
    /// The part of its content that a clip plays, each bit of it once.
    pub(in crate::session) fn played(&self, seq: &Sequence, c: &Clip) -> Option<(u32, u32)> {
        let v = c.notes.as_ref()?;
        let p = seq.phrase(v.phrase)?;
        let path = Path::of(seq, self.lane.swing, c);
        let zero = p.start() as f64;
        let place = |t: f64| straightened(t, self.lane.swing) - zero;
        let (mut a, mut b) = (place(path.first), place(path.last));
        if let Some(r) = v.repeat {
            let end = r.end() as f64;
            if b > end {
                // It goes through the whole of the repeat, or its first round
                // starts within it.
                let first = place(path.fold(path.first).0);
                (a, b) = (first.min(r.from as f64), end);
            }
        }
        let last = p.ticks() as f64;
        let (a, b) = (a.round().clamp(0., last - 1.), b.round().min(last));
        Some((a as u32, (b as u32).max(a as u32 + 1)))
    }
    /// Move the ends of a clip to other ticks of its source. Its content stays
    /// where it is on the timeline.
    fn recut(&self, c: &Clip, seq: &Sequence, first: f64, last: f64) -> Result<Clip> {
        let axis = Axis::of(seq.bpm, c.flow.as_ref());
        ensure!(last > first, "Nothing would be left of this clip");
        let offset = match first == axis.whole(c.offset, self.lane.swing) {
            true => c.offset,
            false => axis.frame(first),
        };
        let start = c.start as i64 + offset as i64 - c.offset as i64;
        ensure!(start >= 0, "Timeline limit reached");
        let end = axis.frame(last).max(offset + 1);
        ensure!(
            start as u64 + end - offset <= MAX_FRAMES,
            "Timeline limit reached"
        );
        let mut c = c.clone();
        (c.start, c.offset, c.len) = (start as u64, offset, end - offset);
        Ok(c)
    }
}
/// Notes of a phrase, with ticks from its start.
fn relative(seq: &Sequence, p: &Phrase) -> Vec<Note> {
    let notes = seq.notes_in(p).iter();
    notes
        .map(|n| Note {
            tick: n.tick - p.start(),
            ..*n
        })
        .collect()
}

/// The ticks between which two lists of notes differ.
fn touched(a: &[Note], b: &[Note]) -> Option<(u32, u32)> {
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[same..], &b[same..]);
    let tail = a.iter().rev().zip(b.iter().rev());
    let same = tail.take_while(|(a, b)| a == b).count();
    let all = || a[..a.len() - same].iter().chain(&b[..b.len() - same]);
    let from = all().map(|n| n.tick).min()?;
    Some((from, all().map(|n| n.tick + n.len).max()?))
}

/// Which content some clips are about, and what of it they play.
struct Aim {
    track: usize,
    place: Place,
    range: (u32, u32),
}

impl Session {
    pub fn content(&self, track: usize, p: Place) -> Result<Sequence> {
        self.tracks.get(track).context("Choose a track")?.content(p)
    }
    /// Slots stand for clips of the arrangement until the first of them is
    /// changed. From then on they are clips of their own.
    fn settle_slots(&mut self, track: usize, p: Place) -> Result<()> {
        match p {
            Place::Slot(_) => self.bank(track).map(drop),
            Place::Clip(_) => Ok(()),
        }
    }
    /// Give a clip other notes, or its track other settings of its sound. The
    /// clip gets longer content if there are more bars. Bars that it does not
    /// show may stay with the clips it was copied from. Returns how many of
    /// those there were at the start.
    pub fn set_content(
        &mut self,
        track: usize,
        p: Place,
        next: Sequence,
        voice: Voice,
        swing: u8,
    ) -> Result<u32> {
        ensure!(
            next.phrases.is_empty() && next.valid(),
            "These notes do not fit into a clip"
        );
        self.settle_slots(track, p)?;
        self.settle_carried(track, next.notes.iter().map(|n| n.expression.carry));
        let mut t = self.tracks.get(track).context("Choose a track")?.clone();
        t.adopt()?;
        let c = t.lane.at_place(p).context("Select a clip")?;
        let old = t.content(p)?;
        ensure!(c.notes.is_some(), "Select a clip of notes");
        let mut next = next;
        let (mut bars, mut behind) = (old.bars, 0);
        if next.notes != old.notes || next.bars != old.bars {
            // Hidden bars far away may stay behind, unless they were edited.
            let end = old.ticks().max(next.ticks());
            let span = match next.bars == old.bars {
                true => touched(&old.notes, &next.notes),
                false => Some((0, end)),
            };
            let (front, kept) = t.own_with(p, span)?;
            bars = kept.unwrap_or(bars);
            behind = front;
            if front > 0 || bars < old.bars {
                let (from, to) = (front * BAR, (front + bars) * BAR);
                next.notes.retain(|n| (from..to).contains(&n.tick));
                next.notes.iter_mut().for_each(|n| n.tick -= from);
                next.bars = bars;
            }
        }
        let c = t.lane.at_place(p).context("Select a clip")?;
        let id = c.notes.as_ref().map_or(0, |v| v.phrase);
        t.grow(id, 0, next.bars.saturating_sub(bars))?;
        let mut seq = t.sequence()?;
        let phrase = *seq.phrase(id).context("Missing notes of a clip")?;
        // Whatever is not about notes belongs to the whole track.
        let mut whole = Sequence {
            bars: seq.bars,
            phrases: std::mem::take(&mut seq.phrases),
            notes: std::mem::take(&mut seq.notes),
            ..next.clone()
        };
        if t.content(p)?.notes != next.notes || next.bars < bars {
            let end = next.ticks();
            fill(
                &mut whole,
                &phrase,
                next.notes.iter().copied().filter(|n| n.tick < end),
            );
        }
        self.tracks[track] = t;
        self.resequence(track, whole, voice, swing)?;
        if next.bars < bars {
            self.shorten(track, id, next.bars)?;
        }
        self.check_carried(track)?;
        Ok(behind)
    }
    /// Move the ends of a clip so that it shows these ticks of its content, too,
    /// as far as the clips beside it leave room. One that loops stays as it is.
    pub fn reach(&mut self, track: usize, p: Place, (from, to): (u32, u32)) -> Result<()> {
        let t = self.tracks.get(track).context("Choose a track")?;
        let c = t.lane.at_place(p).context("Select a clip")?;
        let (seq, swing) = (t.sequence()?, t.lane.swing);
        let v = c.notes.as_ref().context("Select a clip of notes")?;
        let phrase = *seq.phrase(v.phrase).context("Missing notes of a clip")?;
        if v.repeat.is_some() {
            return Ok(());
        }
        let place = |tick: u32| swung((phrase.start() + tick.min(phrase.ticks())) as f64, swing);
        let axis = Axis::of(seq.bpm, c.flow.as_ref());
        let first = axis.whole(c.offset, swing);
        let last = axis.whole(c.offset + c.len, swing);
        let mut new = c.clone();
        let slot = matches!(p, Place::Slot(_));
        if place(to) > last {
            let others = t
                .lane
                .clips
                .iter()
                .filter(|x| !x.is_blank() && x.start >= c.end());
            let next = others.map(|x| x.start).min().filter(|_| !slot);
            let end = axis.frame(place(to)).max(c.offset + 1) - c.offset;
            let room = next.unwrap_or(MAX_FRAMES) - c.start;
            new.len = end.min(room).max(c.len);
        }
        if place(from) < first && !slot {
            let others = t
                .lane
                .clips
                .iter()
                .filter(|x| !x.is_blank() && x.start < c.start);
            let before = others.map(Clip::end).max().unwrap_or(0);
            let room = c.start.saturating_sub(before);
            let by = (c.offset - axis.frame(place(from)).min(c.offset)).min(room);
            new.start -= by;
            new.offset -= by;
            new.len += by;
        }
        let c = self.tracks[track].lane.at_place_mut(p);
        *c.context("Select a clip")? = new;
        Ok(())
    }
    /// Change the notes of a clip.
    pub fn edit_content(
        &mut self,
        track: usize,
        p: Place,
        change: impl FnOnce(&mut Sequence) -> Result<()>,
    ) -> Result<()> {
        self.use_phrases(track)?;
        let mut seq = self.content(track, p)?;
        change(&mut seq)?;
        let l = &self.tracks[track].lane;
        let (voice, swing) = (l.voice, l.swing);
        self.set_content(track, p, seq, voice, swing).map(|_| ())
    }
    /// Add notes to a clip that plays on meanwhile, with their ticks on the
    /// track's tape. It keeps its place there.
    pub fn overdub(&mut self, track: usize, p: Place, notes: &[Note]) -> Result<()> {
        let mut t = self.tracks.get(track).context("Choose a track")?.clone();
        t.adopt()?;
        let p = match p {
            // Without slots of its own, a track lends its clips to them.
            Place::Slot(j) if t.lane.slots.is_none() => Place::Clip(j),
            p => p,
        };
        t.part_ways(p)?;
        let c = t.lane.at_place(p).context("Select a clip")?;
        let mut seq = t.sequence()?;
        let v = c.notes.as_ref().context("Select a clip of notes")?;
        let phrase = *seq.phrase(v.phrase).context("Missing notes of a clip")?;
        let inside = |n: &&Note| phrase.holds(n.tick, n.tick + 1);
        seq.notes.extend(notes.iter().filter(inside).map(|n| Note {
            len: n.len.min(phrase.end() - n.tick),
            ..*n
        }));
        seq.holds(0)?;
        seq.tidy();
        t.retape(seq)?;
        self.tracks[track] = t;
        Ok(())
    }
    /// Take the last bars off a phrase, and off the clips that show them.
    fn shorten(&mut self, track: usize, id: u32, bars: u32) -> Result<()> {
        let t = &mut self.tracks[track];
        let mut seq = t.sequence()?;
        let k = seq.phrases.iter().position(|p| p.id == id);
        let k = k.context("Missing notes of a clip")?;
        seq.phrases[k].bars = bars;
        let p = seq.phrases[k];
        let swing = t.lane.swing;
        for c in t.lane.all_clips_mut() {
            let Some(v) = c.notes.as_mut().filter(|v| v.phrase == id) else {
                continue;
            };
            if let Some(r) = &mut v.repeat {
                r.from = r.from.min(p.ticks() - LEAST);
                r.len = r.len.min(p.ticks() - r.from);
                continue;
            }
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            let first = axis.whole(c.offset, swing);
            let end = p.end() as f64;
            if first >= end {
                // It showed nothing but those. It stays, with the last bar.
                *c = c.shifted((end - BAR as f64 - first) as i64, seq.bpm, swing);
            }
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            c.len = c.len.min(axis.frame(end).saturating_sub(c.offset)).max(1);
        }
        t.retape(seq)
    }

    /// Clips of notes among some, each content once.
    fn aims(&mut self, clips: Picks) -> Result<Vec<Aim>> {
        let mut out: Vec<Aim> = vec![];
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let c = t.lane.clips.get(j).context("Select a clip first")?;
            if c.notes.is_none() {
                continue;
            }
            let seq = t.sequence()?;
            let range = t.played(&seq, c).context("Missing notes of a clip")?;
            let same = |a: &&mut Aim| {
                let other = t.lane.at_place(a.place);
                a.track == i && other.is_some_and(|x| x.linked_to(c))
            };
            match out.iter_mut().find(same) {
                Some(a) => a.range = (a.range.0.min(range.0), a.range.1.max(range.1)),
                None => out.push(Aim {
                    track: i,
                    place: Place::Clip(j),
                    range,
                }),
            }
        }
        ensure!(!out.is_empty(), "Select a clip of notes first");
        Ok(out)
    }
    /// Change the notes of several clips. `change` gets the content of each,
    /// and the ticks of it that the clips play.
    pub fn edit_notes_of(
        &mut self,
        clips: Picks,
        mut change: impl FnMut(&mut Sequence, (u32, u32)) -> Result<()>,
    ) -> Result<()> {
        for aim in self.aims(clips)? {
            self.edit_content(aim.track, aim.place, |s| change(s, aim.range))?;
        }
        Ok(())
    }
    /// Move the notes of clips up or down. All of them have to stay on the
    /// keyboard, or nothing moves.
    pub fn transpose_clips(&mut self, clips: Picks, by: i32) -> Result<()> {
        self.edit_notes_of(clips, |s, (from, to)| {
            for n in s.notes.iter_mut().filter(|n| (from..to).contains(&n.tick)) {
                let key = n.key as i32 + by;
                ensure!((0..128).contains(&key), "There are no such keys");
                n.key = key as u8;
            }
            s.tidy();
            Ok(())
        })
    }
    /// Move the notes of clips to a grid. Lines count from the clip's content.
    pub fn quantize_clips(&mut self, clips: Picks, grid: u32) -> Result<()> {
        let grid = grid.clamp(1, BAR);
        self.edit_notes_of(clips, |s, (from, to)| {
            let end = s.ticks();
            for n in s.notes.iter_mut().filter(|n| (from..to).contains(&n.tick)) {
                let line = (n.tick + grid / 2) / grid * grid;
                n.tick = if line < end {
                    line
                } else {
                    end - grid.min(end)
                };
                cut_short(n, end);
            }
            s.tidy();
            Ok(())
        })
    }
    /// Play the notes of clips backwards: what each clip shows from its end to
    /// its start.
    pub fn reverse_clips(&mut self, clips: Picks) -> Result<()> {
        for aim in self.aims(clips)? {
            let (from, to) = aim.range;
            self.edit_content(aim.track, aim.place, |s| {
                for n in s.notes.iter_mut().filter(|n| (from..to).contains(&n.tick)) {
                    cut_short(n, to);
                    n.tick = from + to - n.tick - n.len;
                }
                s.tidy();
                Ok(())
            })?;
            self.tracks[aim.track].turn_own(aim.place, aim.range)?;
        }
        Ok(())
    }
    /// Make clips `num / den` times as long, with everything in them: 1/2 plays
    /// twice as fast.
    pub fn scale_clips(&mut self, clips: Picks, num: u32, den: u32) -> Result<()> {
        ensure!(num > 0 && den > 0, "Choose a speed");
        let to = |x: u32| ((x as u64 * num as u64 + den as u64 / 2) / den as u64) as u32;
        for aim in self.aims(clips)? {
            let (i, p) = (aim.track, aim.place);
            self.tracks[i].own_phrase(p)?;
            let t = &self.tracks[i];
            let old = t.content(p)?;
            let mut next = old.clone();
            next.bars = to(old.ticks()).div_ceil(BAR).max(1);
            ensure!(next.bars <= MAX_BARS, "A clip holds {MAX_BARS} bars");
            for n in &mut next.notes {
                (n.tick, n.len) = (to(n.tick), to(n.len).max(1));
            }
            next.tidy();
            let c = t.lane.at_place(p).context("Select a clip")?.clone();
            let id = c.notes.as_ref().map_or(0, |v| v.phrase);
            let k = num as f64 / den as f64;
            let l = &t.lane;
            let (voice, swing) = (l.voice, l.swing);
            // Room first. The clips move with their notes, and only then does
            // the phrase end where these do.
            let more = next.bars.max(old.bars);
            self.set_content(
                i,
                p,
                Sequence {
                    bars: more,
                    ..next.clone()
                },
                voice,
                swing,
            )?;
            let t = &mut self.tracks[i];
            let seq = t.sequence()?;
            let phrase = *seq.phrase(id).context("Missing notes of a clip")?;
            let zero = phrase.start() as f64;
            let place = |x: f64| {
                let x = straightened(x, swing) - zero;
                swung(zero + (x * k).max(0.), swing)
            };
            for x in t.lane.all_clips_mut() {
                let Some(v) = x.notes.as_mut().filter(|v| v.phrase == id) else {
                    continue;
                };
                if let Some(r) = &mut v.repeat {
                    let end = to(r.end());
                    r.from = to(r.from);
                    r.len = end.saturating_sub(r.from);
                    ensure!(r.len >= LEAST, "This loop would be too short");
                }
                let axis = Axis::of(seq.bpm, x.flow.as_ref());
                let first = axis.whole(x.offset, swing);
                let last = axis.whole(x.offset + x.len, swing);
                let (a, b) = (place(first), place(last));
                let flow = x.flow.as_ref().map(|f| f.later(first - a));
                let new = Axis::of(seq.bpm, flow.as_ref());
                // Fades and lines go with the notes.
                let mut y = x.recast(|f| new.frame(place(axis.whole(f, swing))));
                let len = new.frame(b).saturating_sub(y.offset).max(1);
                (y.start, y.len, y.flow) = (x.start, len, flow);
                ensure!(y.end() <= MAX_FRAMES, "Timeline limit reached");
                *x = y;
            }
            if next.bars < more {
                self.shorten(i, id, next.bars)?;
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------- shapes

    /// A new clip without notes between two frames of the timeline. Returns
    /// where it is. A track that had only audio gets room for notes.
    pub fn draw_clip(&mut self, track: usize, from: u64, to: u64) -> Result<usize> {
        ensure!(from < to && to <= MAX_FRAMES, "Choose where the clip goes");
        self.lay_notes(track, from, to, vec![])
    }
    /// The same with notes, whose ticks count from its start.
    pub fn lay_notes(
        &mut self,
        track: usize,
        from: u64,
        to: u64,
        notes: Vec<Note>,
    ) -> Result<usize> {
        self.use_phrases(track)?;
        let pace = self.pace();
        let map = self.sections();
        let plain = self.tempo.is_default();
        let t = &mut self.tracks[track];
        t.make_room(Kind::Notes, pace)?;
        let mut seq = t.sequence()?;
        let axis = Axis::of(seq.bpm, None);
        let ticks = match plain {
            true => axis.whole(to - from, 0),
            false => {
                let span = tempo::snapped(&map, to as i64) - tempo::snapped(&map, from as i64);
                span * PPQ as f64
            }
        };
        let last = notes.iter().map(|n| n.tick + n.len).max().unwrap_or(0) as f64;
        let bars = (ticks.max(last) / BAR as f64 - 1e-6).ceil().max(1.) as u32;
        let p = t.add_phrase(&mut seq, bars, 0, notes)?;
        let offset = axis.frame(p.start() as f64);
        let end = match plain {
            true => offset + to - from,
            false => axis.frame(swung(p.start() as f64 + ticks, t.lane.swing)),
        };
        t.retape(seq)?;
        let c = Clip {
            start: from,
            offset,
            len: end.saturating_sub(offset).max(1),
            notes: Some(Box::new(View {
                phrase: p.id,
                ..View::default()
            })),
            ..Clip::default()
        };
        t.lane.clips.retain(|c| !c.is_blank());
        t.lane.clips.push(c);
        Ok(t.lane.clips.len() - 1)
    }
    /// Move one edge of clips by so many frames of the timeline. Content stays
    /// where it is. Notes get empty bars where there are none yet, and a loop
    /// goes on as long as the clip does.
    pub fn resize_clips(&mut self, clips: Picks, left: bool, by: i64) -> Result<()> {
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let c = t.lane.clips.get(j).context("Select a clip first")?.clone();
            let edge = if left { c.start } else { c.end() } as i64 + by;
            let last = if left {
                c.end() as i64 - 1
            } else {
                MAX_FRAMES as i64
            };
            let first = if left { 0 } else { c.start as i64 + 1 };
            let edge = edge.clamp(first, last);
            let Some(v) = &c.notes else {
                self.resize_audio(i, j, left, edge as u64)?;
                continue;
            };
            let seq = t.sequence()?;
            let (p, repeat) = (*seq.phrase(v.phrase).context("Missing notes")?, v.repeat);
            if !left {
                t.lane.clips[j].len = edge as u64 - c.start;
                t.cover(Place::Clip(j))?;
                continue;
            }
            let back = edge - c.start as i64;
            // Ahead of the first bar there is no source. Make some. A clip that
            // starts in its loop has another round there.
            let mut c = c;
            let swing = t.lane.swing;
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            let place = |tick: u32| axis.frame(swung(tick as f64, swing)) as i64;
            let (at, first) = (c.offset as i64 + back, axis.whole(c.offset, swing));
            let round =
                repeat.filter(|r| first >= swung((p.start() + r.from) as f64, swing) - 1e-6);
            let zero = place(p.start() + round.map_or(0, |r| r.from));
            if at < zero {
                let bar = Axis::of(seq.bpm, None).frame(BAR as f64).max(1);
                let missing = ((zero - at) as u64).div_ceil(bar) as u32 + 1;
                match round {
                    Some(r) => {
                        let rounds = (missing * BAR).div_ceil(r.len);
                        let by = i64::from(rounds * r.len);
                        c = c.shifted_back(by, by, seq.bpm, swing);
                    }
                    None => {
                        t.grow(p.id, missing, 0)?;
                        c = t.lane.clips[j].clone();
                    }
                }
            }
            c.offset = (c.offset as i64 + back).max(0) as u64;
            c.start = edge as u64;
            c.len = (c.len as i64 - back).max(1) as u64;
            t.lane.clips[j] = c;
            t.settle_front(j)?;
        }
        self.rounds_fit(clips)
    }
    /// A clip repeats up to `MAX_ROUNDS` times, and what is beyond would be
    /// silent. Refuse a change that would leave some of it out.
    fn rounds_fit(&self, clips: Picks) -> Result<()> {
        for &(i, j) in clips {
            let Some(t) = self.tracks.get(i) else {
                continue;
            };
            let looped = |c: &&Clip| c.repeat().is_some();
            let Some(c) = t.lane.clips.get(j).filter(looped) else {
                continue;
            };
            let rounds = Path::of(&t.sequence()?, t.lane.swing, c).rounds();
            ensure!(
                rounds <= MAX_ROUNDS as f64,
                "A clip can repeat up to {MAX_ROUNDS} times. Choose a longer loop or a shorter clip"
            );
        }
        Ok(())
    }
    fn resize_audio(&mut self, i: usize, j: usize, left: bool, edge: u64) -> Result<()> {
        let t = &mut self.tracks[i];
        if left && t.lane.clips[j].reel.is_some() {
            // More silence ahead of the events, if need be.
            let c = &t.lane.clips[j];
            t.lead_in(Place::Clip(j), c.start.saturating_sub(edge))?;
        }
        let t = &mut self.tracks[i];
        let room = t.room(&t.lane.clips[j]);
        let c = &mut t.lane.clips[j];
        let (lo, hi) = c.elastic_bounds().unwrap_or((0, room));
        let end = c.offset + c.len;
        if left {
            let at =
                (c.offset as i64 + edge as i64 - c.start as i64).clamp(lo as i64, end as i64 - 1);
            c.start = (c.start as i64 + at - c.offset as i64).max(0) as u64;
            (c.offset, c.len) = (at as u64, end - at as u64);
        } else {
            c.len = (edge - c.start).min(hi - c.offset).max(1);
        }
        Ok(())
    }
    /// Set what clips repeat: what they show now, or nothing any more. With a
    /// range, those ticks of their content.
    pub fn loop_clips(&mut self, clips: Picks, range: Looping) -> Result<()> {
        let mut any = false;
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let c = t.lane.clips.get(j).context("Select a clip first")?;
            if c.notes.is_none() {
                any |= self.loop_events(i, j, range)?;
                continue;
            }
            any = true;
            let seq = t.sequence()?;
            let shown = t.shown(Place::Clip(j)).context("Select a clip first")?;
            let v = c.notes.as_deref().copied().unwrap_or_default();
            let whole = seq.phrase(v.phrase).context("Missing notes")?.ticks();
            let next = match range {
                Looping::Off => None,
                Looping::Shown if v.repeat.is_some() => v.repeat,
                Looping::Shown => {
                    let from = (shown.0.round().max(0.) as u32).min(whole - LEAST);
                    let to = (shown.1.round() as u32).clamp(from + LEAST, whole);
                    Some(Repeat {
                        from,
                        len: to - from,
                    })
                }
                #[cfg(test)]
                Looping::Ticks(from, to) => {
                    ensure!(
                        from + LEAST <= to && from < whole,
                        "This loop would be too short"
                    );
                    Some(Repeat {
                        from,
                        len: to - from,
                    })
                }
            };
            if let Some(r) = next.filter(|r| r.end() > whole) {
                let more = (r.end() - whole).div_ceil(BAR);
                t.grow(v.phrase, 0, more)?;
            }
            let c = &mut t.lane.clips[j];
            if next.is_none() && v.repeat.is_some() {
                // Its first round stays, and only what there is after it.
                let swing = t.lane.swing;
                let folded = Path::of(&seq, swing, c);
                let back = folded.fold(folded.first).0 - folded.first;
                let back = back.round() as i64;
                let moved = c.shifted_back(back, back, seq.bpm, swing);
                *c = moved;
            }
            if let Some(v) = &mut c.notes {
                v.repeat = next;
            }
            if next.is_none() {
                t.cover(Place::Clip(j))?;
            }
        }
        ensure!(any, "Audio repeats as copies. Use Repeat clip");
        self.rounds_fit(clips)
    }
    /// Repeat what clips show now until another end, as if their right edge was
    /// dragged there.
    pub fn loop_out(&mut self, clips: Picks, by: i64) -> Result<()> {
        self.loop_clips(clips, Looping::Shown)?;
        self.resize_clips(clips, false, by)
    }
    /// Slide what clips show along under them, by ticks: positive shows what
    /// comes later. A clip that repeats goes round in its loop.
    pub fn slip_clips(&mut self, clips: Picks, by: i64) -> Result<()> {
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let c = t.lane.clips.get(j).context("Select a clip first")?.clone();
            let Some(v) = c.notes.as_deref().copied() else {
                let bpm = self.bpm_at(c.start);
                let frames = by as f64 * bpm.beat() / PPQ as f64;
                let t = &mut self.tracks[i];
                if let Some(r) = &c.reel {
                    // Rounds are all the same: stay in the first ones.
                    let to = c.offset as i64 + frames.round() as i64;
                    t.lane.clips[j].offset = match r.repeat {
                        Some(t) if to < t.from as i64 => {
                            t.from + (to - t.from as i64).rem_euclid(t.len as i64) as u64
                        }
                        Some(t) => t.fold_round(to as u64),
                        None => to.max(0) as u64,
                    };
                    continue;
                }
                let room = t.room(&c);
                let (lo, hi) = c.elastic_bounds().unwrap_or((0, room));
                let most = hi.saturating_sub(c.len).max(lo);
                let at = (c.offset as i64 + frames.round() as i64).clamp(lo as i64, most as i64);
                t.lane.clips[j].offset = at as u64;
                continue;
            };
            let seq = t.sequence()?;
            let swing = t.lane.swing;
            let p = *seq.phrase(v.phrase).context("Missing notes")?;
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            let first = axis.whole(c.offset, swing) + by as f64 - p.start() as f64;
            let mut by = by;
            match v.repeat {
                Some(r) => {
                    // Rounds are all the same: stay in the first ones.
                    let (from, len) = (r.from as f64, r.len as f64);
                    let to = from + (first - from).rem_euclid(len);
                    by += (to - first) as i64;
                }
                None if first < 0. => {
                    let front = (-first / BAR as f64 - 1e-9).ceil() as u32;
                    t.grow(v.phrase, front, 0)?;
                }
                None => {}
            }
            let seq = t.sequence()?;
            // Its fades stay where they are. Its curves go with the notes.
            let c = t.lane.clips[j].shifted_back(by, by, seq.bpm, swing);
            t.lane.clips[j] = c;
            t.cover(Place::Clip(j))?;
        }
        Ok(())
    }
    /// End clips where their last note does, on a whole beat, or a loop after
    /// one round. Clips without notes keep their length.
    pub fn fit_clips(&mut self, clips: Picks) -> Result<()> {
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let c = t.lane.clips.get(j).context("Select a clip first")?.clone();
            let Some(v) = c.notes.as_deref() else {
                if let Some(r) = &c.reel {
                    // A round of its loop, or all of its events.
                    let end = match r.repeat {
                        Some(t) => t.begins(t.round(c.offset) + 1),
                        None => r.end(),
                    };
                    if end > c.offset {
                        t.lane.clips[j].len = (end - c.offset).min(MAX_FRAMES - c.start);
                    }
                    continue;
                }
                // Audio shows all there is behind its start.
                let room = t.room(&c);
                let hi = c.elastic_bounds().map_or(room, |b| b.1);
                t.lane.clips[j].len = (hi - c.offset).clamp(1, MAX_FRAMES - c.start);
                continue;
            };
            let seq = t.sequence()?;
            let p = *seq.phrase(v.phrase).context("Missing notes")?;
            let swing = t.lane.swing;
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            let first = straightened(axis.whole(c.offset, swing), swing);
            let last = match v.repeat {
                Some(r) => {
                    let path = Path::of(&seq, swing, &c);
                    let (_, round) = path.fold(path.first);
                    (p.start() + r.end()) as f64 + (round * r.len as u64) as f64
                }
                None => {
                    let notes = seq.notes_in(&p).iter();
                    let end = notes.map(|n| n.tick + n.len).max().unwrap_or(0);
                    let beats = (end as f64 - first) / PPQ as f64;
                    if beats <= 0. {
                        continue;
                    }
                    (first + (beats - 1e-6).ceil() * PPQ as f64).min(p.end() as f64)
                }
            };
            let c = t.recut(&c, &seq, swung(first, swing), swung(last, swing))?;
            t.lane.clips[j] = c;
        }
        Ok(())
    }
    /// Cut clips to a stretch of the timeline, and forget the notes that they
    /// do not show. Without a stretch only the latter.
    pub fn crop_clips(&mut self, clips: Picks, to: Option<(u64, u64)>) -> Result<()> {
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            if let Some((a, b)) = to {
                let c = t.lane.clips.get(j).context("Select a clip first")?;
                let c = c.slice(a, b);
                t.lane.clips[j] = c.context("The selection lies beside this clip")?;
            }
        }
        if self.aims(clips).is_err() {
            return Ok(());
        }
        self.edit_notes_of(clips, |s, (from, to)| {
            // Notes that are heard from the start are there from the start.
            s.notes.retain(|n| n.tick < to && n.tick + n.len > from);
            for n in &mut s.notes {
                cut_short(n, to);
                if n.tick < from {
                    let gone = (from - n.tick) as f64 / n.len as f64;
                    n.expression = n.expression.part(gone, 1.).since(from - n.tick, s.bpm);
                    (n.tick, n.len) = (from, n.tick + n.len - from);
                }
            }
            s.tidy();
            Ok(())
        })
    }
    /// Give clips notes of their own, apart from those they are linked to.
    /// Returns how many were linked.
    pub fn unlink_clips(&mut self, clips: Picks) -> Result<usize> {
        let mut count = 0;
        for &(i, j) in clips {
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            count += t.unlink(Place::Clip(j))? as usize;
        }
        Ok(count)
    }
    /// Change something that every clip has for itself, like its name.
    pub fn each_clip(&mut self, clips: Picks, mut change: impl FnMut(&mut Clip)) -> Result<()> {
        for &(i, j) in clips {
            let lane = &mut self.tracks.get_mut(i).context("Select a clip first")?.lane;
            let c = lane.clips.get_mut(j).filter(|c| !c.is_blank());
            change(c.context("Select a clip first")?);
        }
        Ok(())
    }
    /// Copy clips behind themselves as often as they fit before `until`, and cut
    /// the last ones there. Returns the copies.
    pub fn repeat_clips(
        &mut self,
        clips: Picks,
        until: u64,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        let (from, to) = self.clip_span(clips).context("Select a clip first")?;
        let mut out = vec![];
        for start in self.repeats((from, to), until)? {
            let by = (start - from) as i64;
            out.extend(self.copy_clips(clips, by, Some, linked)?);
        }
        self.trim_ends(&out, until);
        Ok(out)
    }
    /// Where copies of a stretch begin that is repeated up to `until`.
    pub(in crate::session) fn repeats(
        &self,
        (from, to): (u64, u64),
        until: u64,
    ) -> Result<Vec<u64>> {
        ensure!(until > to, "Choose a place behind these clips");
        let map = self.sections();
        let beats = |x: u64| tempo::snapped(&map, x as i64);
        // Under a tempo curve each copy takes as many beats as the first.
        let size = beats(to) - beats(from);
        let mut out = vec![];
        for k in 1..=MAX_COPIES {
            let start = match self.tempo.is_default() {
                true => from + k * (to - from),
                false => tempo::frame(&map, beats(from) + size * k as f64),
            };
            if start >= until {
                return Ok(out);
            }
            out.push(start);
        }
        bail!("Up to {MAX_COPIES} copies at once")
    }
    fn trim_ends(&mut self, clips: Picks, until: u64) {
        for &(i, j) in clips {
            let c = &mut self.tracks[i].lane.clips[j];
            if c.start < until {
                c.len = c.len.min(until - c.start);
            }
        }
        // What would begin at the end or behind it is not wanted.
        for &(i, j) in clips.iter().rev() {
            let clips = &mut self.tracks[i].lane.clips;
            if clips.get(j).is_some_and(|c| c.start >= until) {
                clips.remove(j);
            }
        }
    }
}
/// Copies made by one repeat.
const MAX_COPIES: u64 = 4096;

/// What a clip repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looping {
    Off,
    /// What it shows now.
    Shown,
    /// These ticks of its content.
    #[cfg(test)]
    Ticks(u32, u32),
}

/// End a note early.
fn cut_short(n: &mut Note, end: u32) {
    let len = n.len.min(end.saturating_sub(n.tick)).max(1);
    if len < n.len {
        n.expression = n.expression.part(0., len as f64 / n.len as f64);
        n.len = len;
    }
}

impl Track {
    /// Turn the curves around that a clip and those linked to it have of their
    /// own, between two ticks of the content.
    fn turn_own(&mut self, p: Place, (from, to): (u32, u32)) -> Result<()> {
        let seq = self.sequence()?;
        let swing = self.lane.swing;
        let link = self.lane.at_place(p).cloned().context("Select a clip")?;
        let turn = |c: &mut Clip| {
            let phrase = c.notes.as_ref().and_then(|v| seq.phrase(v.phrase));
            let Some(p) = phrase.filter(|_| !c.curves.is_empty()) else {
                return;
            };
            let axis = Axis::of(seq.bpm, c.flow.as_ref());
            let place = |tick: u32| axis.frame(swung((p.start() + tick) as f64, swing));
            let (a, b) = (place(from), place(to).max(place(from) + 1) - 1);
            for x in c.curves.iter_mut().filter(|x| !x.points.is_empty()) {
                let inner = auto::turned(&auto::within(&x.points, (a, b)), |at| a + b - at);
                x.points = lanes::draw::lay(&x.points, (a, b), inner);
            }
        };
        if !link.linked() {
            turn(self.lane.at_place_mut(p).context("Select a clip")?);
            return Ok(());
        }
        let all = self.lane.all_clips_mut();
        all.filter(|c| c.linked_to(&link)).for_each(turn);
        Ok(())
    }
    /// Take a clip out of its link. It keeps the notes it has.
    pub fn unlink(&mut self, p: Place) -> Result<bool> {
        self.adopt()?;
        let c = self.lane.at_place_mut(p).context("Select a clip first")?;
        let linked = c.linked();
        c.set_link(0);
        Ok(linked)
    }
    /// After the left edge of a clip has moved: a fade that is gone is gone.
    fn settle_front(&mut self, j: usize) -> Result<()> {
        let c = &mut self.lane.clips[j];
        let (a, b) = (c.offset, c.offset + c.len);
        c.fade_in = c.fade_in.filter(|f| f.1 > a && f.0 < b);
        c.fade_out = c.fade_out.filter(|f| f.1 > a && f.0 < b);
        self.cover(Place::Clip(j))
    }
}
