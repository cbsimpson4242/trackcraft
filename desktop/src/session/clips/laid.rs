// SPDX-License-Identifier: GPL-3.0-or-later
//! How clips go through their phrases: which stretch of the tape sounds when.
//!
//! Where clips lie on each other, the one that starts later wins: the others
//! end where it starts, and do not come back behind it. Of two that start
//! together, the one that was put there last wins. Muted clips win nothing, and
//! neither do the ends of printed hand-overs, which fade away over the next.
use super::*;
use crate::audio::automation::dice::Pass;
use crate::session::notefx::{stretch, unstretch};
use std::borrow::Cow;

/// One stretch of a clip without a jump. All of it in ticks as swing leaves
/// them, without the groove.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    /// Where it is in the source of the clip, in which repeats are written out.
    pub at: f64,
    pub to: f64,
    /// Where it is on the tape.
    pub from: f64,
    pub round: u64,
}

/// What a clip needs to know about its track to find its way.
pub(crate) struct Path<'a> {
    pub(super) axis: Axis<'a>,
    swing: u8,
    pub(super) first: f64,
    pub(super) last: f64,
    /// Start and length of what repeats, on the tape.
    pub(super) turn: Option<(f64, f64)>,
}
pub(super) fn swung(tick: f64, swing: u8) -> f64 {
    stretch(tick, STEP as f64, swing as f64 / 100.)
}
pub(super) fn straightened(tick: f64, swing: u8) -> f64 {
    let t = unstretch(tick, STEP as f64, swing as f64 / 100.);
    // Whole ticks stay whole through both.
    let near = t.round();
    if (t - near).abs() < 1e-6 {
        near
    } else {
        t
    }
}
impl<'a> Path<'a> {
    pub fn of(seq: &Sequence, swing: u8, c: &'a Clip) -> Self {
        let axis = Axis::of(seq.bpm, c.flow.as_ref());
        let place = |tick: u32| swung(tick as f64, swing);
        let turn = c.repeat().and_then(|r| {
            let start = seq.phrase(c.notes.as_ref()?.phrase)?.start() + r.from;
            let from = place(start);
            Some((from, place(start + r.len) - from))
        });
        Self {
            first: axis.whole(c.offset, swing),
            last: axis.whole(c.offset + c.len, swing),
            axis,
            swing,
            turn: turn.filter(|t| t.1 > 0.),
        }
    }
    /// The place on the tape that a tick of the source stands for, and how many
    /// times the repeat has started over before.
    pub fn fold(&self, at: f64) -> (f64, u64) {
        match self.turn {
            Some((from, len)) if at >= from + len => {
                let round = ((at - from) / len).floor();
                (at - round * len, round as u64)
            }
            _ => (at, 0),
        }
    }
    /// How often it goes through what it repeats, begun rounds with it.
    pub(super) fn rounds(&self) -> f64 {
        match self.turn {
            Some((from, len)) => {
                let begun = ((self.first - from) / len).floor().max(0.);
                ((self.last - from) / len).ceil() - begun
            }
            None => 1.,
        }
    }
    pub fn runs(&self) -> impl Iterator<Item = Run> + '_ {
        self.runs_from(self.first)
    }
    /// The same from the round on that plays at a tick of the source.
    fn runs_from(&self, tick: f64) -> impl Iterator<Item = Run> + '_ {
        let mut at = match self.turn {
            Some((from, len)) if tick >= from + len => {
                (from + ((tick - from) / len).floor() * len).max(self.first)
            }
            _ => self.first,
        };
        std::iter::from_fn(move || {
            if at >= self.last {
                return None;
            }
            let (from, round) = self.fold(at);
            let to = match self.turn {
                Some((start, len)) => (start + len + round as f64 * len).min(self.last),
                None => self.last,
            };
            let run = Run {
                at,
                to,
                from,
                round,
            };
            at = to;
            Some(run)
        })
        .take(MAX_ROUNDS as usize)
    }
    /// Lay a clip out as plain ones, one for each run.
    fn lay(&self, c: &Clip, out: &mut Vec<Clip>) {
        self.lay_runs(c, self.runs(), out)
    }
    /// The curves of a clip for the plain one that plays its round `back` ticks
    /// further on, which may have another tempo there.
    fn curves(&self, c: &Clip, back: f64, flow: Option<&Flow>) -> Vec<auto::Curve> {
        let mut out = c.curves.clone();
        if let Some(f) = flow.filter(|_| back > 0.) {
            Cycle::moved(&mut out, |x| f.frame(self.axis.whole(x, self.swing)));
        }
        out
    }
    fn lay_runs(&self, c: &Clip, runs: impl Iterator<Item = Run>, out: &mut Vec<Clip>) {
        if self.turn.is_none() {
            return out.push(c.clone());
        }
        let source = |tick: f64| match tick == self.last {
            true => c.offset + c.len,
            false if tick == self.first => c.offset,
            false => self.axis.frame(tick),
        };
        let ring = c.rings();
        for run in runs {
            // Its place in the clip's source, and on the tape.
            let (at, to) = (source(run.at), source(run.to));
            if at >= to {
                continue;
            }
            let back = run.at - run.from;
            let flow = match &c.flow {
                Some(f) if back > 0. => Some(f.later(back)),
                other => other.clone(),
            };
            let axis = Axis {
                scale: self.axis.scale,
                flow: flow.as_ref(),
            };
            let start = c.start + at - c.offset;
            let from = match (&flow, run.round) {
                (_, 0) => at,
                (Some(f), _) => (start as i64 - f.origin()).max(0) as u64,
                (None, _) => axis.frame(run.from),
            };
            // Rounds that keep a tempo last a frame longer now and then. Notes
            // that begin where the repeat ends are not part of it.
            let whole = axis.frame(run.from + run.to - run.at);
            let room = whole.saturating_sub(from).max(1);
            let part = Clip {
                start,
                offset: from,
                len: (to - at).min(room),
                flow: flow.clone(),
                along: at - from,
                notes: c.notes.clone().map(|mut v| {
                    v.repeat = None;
                    v.ring = ring && run.to == self.last;
                    v
                }),
                launch: None,
                brace: None,
                takes: None,
                curves: vec![],
                ..c.clone()
            };
            let held = (to - at).saturating_sub(room);
            let end = part.end();
            out.push(part);
            if held > 0 {
                // The last frame once more, without any notes.
                let last = from + room - 1;
                let mut rest = out[out.len() - 1].clone();
                (rest.start, rest.offset, rest.len) = (end, last, 1);
                rest.along = to - 1 - last;
                rest.blend.push(launcher::Edge {
                    at: last as i64 + 1,
                    out: true,
                });
                out.push(rest);
            }
        }
    }
}

/// A note that a clip plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck {
    /// Its place among the notes of the track.
    pub index: usize,
    pub note: Note,
    /// Where it starts and ends in ticks from the start of the clip, as they
    /// are written: without swing.
    pub at: f64,
    pub to: f64,
    /// Where it is heard on the timeline. The groove comes on top.
    pub start: u64,
    pub end: u64,
    pub round: u64,
    /// How much of the note that is, from 0 to 1 of its length.
    pub share: (f64, f64),
}
impl Struck {
    /// The note as it is heard there, with that part of its curves.
    pub fn heard(&self, bpm: Bpm) -> Note {
        let mut n = self.note;
        if self.share != (0., 1.) {
            n.expression = n.expression.part(self.share.0, self.share.1);
            let gone = (self.share.0 * n.len as f64).round() as u32;
            n.expression = n.expression.since(gone, bpm);
        }
        n
    }
}

impl Track {
    /// The clips of the arrangement as they are played: plain stretches of the
    /// track's audio or notes. Only clips with phrases differ from what is
    /// kept.
    pub fn laid(&self) -> Cow<'_, [Clip]> {
        self.laid_out(false)
    }
    /// The same. `named` keeps on every stretch what its clip is called.
    pub(in crate::session) fn laid_out(&self, named: bool) -> Cow<'_, [Clip]> {
        let clips = &self.lane.clips;
        let plain = |c: &Clip| c.repeat().is_none() && c.reel.is_none();
        let Some(seq) = self
            .lane
            .sequence
            .as_ref()
            .filter(|s| !s.phrases.is_empty())
        else {
            if let Some(all) = self.laid_events(named) {
                return Cow::Owned(all);
            }
            return Cow::Borrowed(clips);
        };
        let ends = ends(clips);
        let whole = |(c, end): (&Clip, &u64)| plain(c) && c.end() == *end;
        if clips.iter().zip(&ends).all(whole) {
            return Cow::Borrowed(clips);
        }
        let mut out = Vec::with_capacity(clips.len());
        for (c, end) in clips.iter().zip(&ends) {
            if c.audio && !plain(c) {
                let first = out.len();
                out.extend(c.stretches((c.start, c.end()), usize::MAX).into_iter().flatten());
                if named {
                    out[first..].iter_mut().for_each(|x| x.called_like(c));
                }
                continue;
            }
            let cut;
            let c = match c.end() == *end {
                true => c,
                false => match c.slice(0, *end) {
                    Some(c) => {
                        cut = c;
                        &cut
                    }
                    None => continue,
                },
            };
            match plain(c) {
                true => out.push(c.clone()),
                false => {
                    let first = out.len();
                    let path = Path::of(seq, self.lane.swing, c);
                    path.lay(c, &mut out);
                    if named {
                        for x in &mut out[first..] {
                            x.called_like(c);
                            // Its curves as this round has them.
                            let at = path.axis.whole(c.offset + x.start - c.start, path.swing);
                            let (first, round) = path.fold(at);
                            let back = at - first;
                            x.curves = path.curves(c, back, x.flow.as_ref());
                            auto::dice::curves_on(&mut x.curves, Pass::round(round));
                        }
                    }
                }
            }
        }
        if out.is_empty() {
            out.push(Clip::blank());
        }
        Cow::Owned(out)
    }
    /// A clip of notes as plain stretches of the stored audio of its track, for
    /// a track that has no notes from now on. Each is as silent as the clip is.
    pub(in crate::session) fn written_out(&self, c: &Clip) -> Vec<Clip> {
        let mut own = self.clone();
        own.lane.slots = None;
        own.lane.clips = vec![Clip {
            silent: false,
            off: false,
            ..c.clone()
        }];
        let mut all = own.laid_out(true).into_owned();
        for (k, x) in all.iter_mut().enumerate() {
            (x.silent, x.off, x.notes) = (c.silent, c.off, None);
            if k > 0 {
                x.comment.clear();
            }
        }
        all
    }
    /// Cut away what other clips cover, where an edit between two frames of the
    /// timeline takes those away or cuts them. What was not heard before is not
    /// heard after it. Clips that are covered from their start on are muted.
    pub(in crate::session) fn cut_covered(&mut self, (a, b): (u64, u64)) {
        if !self.lane.phrased() {
            return;
        }
        let ends = ends(&self.lane.clips);
        for (c, end) in self.lane.clips.iter_mut().zip(ends) {
            if end < c.end() && end <= b && c.end() > a {
                match end > c.start {
                    true => c.len = end - c.start,
                    false => c.silent = true,
                }
            }
        }
    }
    /// A clip alone, as `apart` has it.
    pub fn on_content(&self, c: &Clip) -> Option<Clip> {
        let seq = self.lane.sequence.as_ref()?;
        let (by, rounds) = away(seq, self.lane.swing, c)?;
        Some(c.shifted_back(-by, -rounds, seq.bpm, self.lane.swing))
    }
    /// A clip and the bars that it needs, away from its track: the notes as one
    /// phrase at one tempo, and the clip on it, linked to nothing.
    pub(in crate::session) fn single(&self, c: &Clip) -> Result<(Sequence, Clip)> {
        if !self.lane.phrased() {
            // A state of before the first edit has the same clip.
            let here = self.lane.all_clips().position(|x| x == c);
            let mut own = self.clone();
            own.adopt()?;
            let c = here.and_then(|k| own.lane.all_clips().nth(k).cloned());
            let c = c.filter(|c| c.notes.is_some());
            return own.single(&c.context("Select a clip of notes")?);
        }
        let (seq, swing) = (self.sequence()?, self.lane.swing);
        let mut c = c.loose(seq.bpm, swing).unprinted();
        c.takes = None;
        let id = c.notes.as_ref().map(|v| v.phrase);
        let p = *id
            .and_then(|id| seq.phrase(id))
            .context("Select a clip of notes")?;
        let (a, b) = self
            .needed(&seq, &c)
            .context("Missing notes of a clip")?;
        // A note goes on to its own end, and a repeat cuts it where it does here.
        let all = seq.notes_in(&p).iter();
        let inside = all.filter(|n| (a * BAR..b * BAR).contains(&n.tick));
        let last = inside.map(|n| n.tick + n.len).max().unwrap_or(0);
        let from = b * BAR;
        let b = b.max(last.div_ceil(BAR).min(p.at + p.bars));
        let mut own = Sequence::new(seq.bpm, b - a);
        own.notes = seq.part(a * BAR, b * BAR);
        own.notes.retain(|n| n.tick < from - a * BAR);
        own.tidy();
        own.phrases = vec![Phrase {
            id: 1,
            at: 0,
            bars: b - a,
            base: p.base + ((a - p.at) * BAR) as i32,
        }];
        let mut c = c.shifted(-(i64::from(a * BAR)), seq.bpm, swing);
        let front = (a - p.at) * BAR;
        if let Some(v) = &mut c.notes {
            (v.phrase, v.link, v.over) = (1, 0, false);
            if let Some(r) = &mut v.repeat {
                r.from = r.from.saturating_sub(front);
            }
        }
        c.start = 0;
        Ok((own, c))
    }
    /// See `apart`.
    pub(in crate::session) fn apart(&self, c: &Clip) -> Option<(Sequence, Clip, i64)> {
        apart(self.lane.sequence.as_ref()?, self.lane.swing, c)
    }
    /// One clip of it, as if nothing lay on it.
    pub(super) fn laid_clip(&self, c: &Clip) -> Vec<Clip> {
        let mut out = vec![];
        match self.lane.sequence.as_ref().filter(|_| !c.audio) {
            Some(seq) => Path::of(seq, self.lane.swing, c).lay(c, &mut out),
            None => out.extend(c.stretches((c.start, c.end()), usize::MAX).into_iter().flatten()),
        }
        out
    }
    /// The plain stretches of a clip between two frames of the timeline, for
    /// drawing it. None if there would be more than `most`.
    pub fn laid_between(&self, c: &Clip, (a, b): (u64, u64), most: usize) -> Option<Vec<Clip>> {
        if c.reel.is_some() {
            return c.stretches((a, b), most);
        }
        let Some(seq) = self.lane.sequence.as_ref().filter(|_| c.repeat().is_some()) else {
            return Some(vec![c.clone()]);
        };
        let path = Path::of(seq, self.lane.swing, c);
        let tick = |f: u64| {
            let at = c.offset + f.clamp(c.start, c.end()) - c.start;
            path.axis.whole(at, self.lane.swing)
        };
        let (first, last) = (tick(a), tick(b));
        if path
            .turn
            .is_some_and(|(_, len)| (last - first) / len > most as f64)
        {
            return None;
        }
        let mut out = vec![];
        let runs = path.runs_from(first).take_while(|r| r.at < last);
        path.lay_runs(c, runs, &mut out);
        Some(out)
    }
    /// Frames of the timeline between two at which a clip starts over, unless
    /// there are more than `most`.
    pub fn turns_between(&self, c: &Clip, (a, b): (u64, u64), most: usize) -> Option<Vec<u64>> {
        if let Some(r) = &c.reel {
            return r.turns(c, (a, b), most);
        }
        let all = self.laid_between(c, (a, b), most)?;
        let starts = all.iter().map(|x| x.start).filter(|&x| x > c.start);
        let whole = c.repeat().is_some();
        // The frame that is held at the end of a round is not a new one.
        let new = |x: &u64| {
            !all.iter()
                .any(|y| y.start == *x && y.along != 0 && y.len == 1)
        };
        Some(starts.filter(|_| whole).filter(new).collect())
    }
    /// The notes that a clip plays, in order of its repeats, up to timeline
    /// frame `end`. It plays them in slots, too, once through.
    pub fn notes_of(&self, c: &Clip, end: u64) -> Vec<Struck> {
        let mut out = vec![];
        self.each_note(c, end, |x| out.push(x));
        out
    }
    pub fn each_note(&self, c: &Clip, end: u64, mut f: impl FnMut(Struck)) {
        if c.audio {
            return;
        }
        let own;
        let seq = match (&self.lane.sequence, self.sequence()) {
            (Some(s), Ok(_)) => s,
            (None, Ok(s)) => {
                own = s;
                &own
            }
            _ => return,
        };
        let swing = self.lane.swing;
        let path = Path::of(seq, swing, c);
        let zero = straightened(path.first, swing);
        let ring = c.notes.as_ref().is_some_and(|v| v.ring);
        let frame = |tick: f64| c.start as i64 + path.axis.frame(tick) as i64 - c.offset as i64;
        let limit = path
            .axis
            .whole(c.offset + end.min(c.end()).saturating_sub(c.start), swing);
        let first = first_note(seq, c);
        for run in path.runs().take_while(|r| r.at < limit) {
            let from = straightened(run.from, swing);
            let last = straightened(run.from + run.to - run.at, swing);
            let back = run.at - run.from;
            // Before a repeat, notes may have begun before the clip did.
            let near = seq.notes.partition_point(|n| (n.tick as f64) < from);
            for (index, n) in seq.notes.iter().enumerate().skip(first.min(near)) {
                let (a, b) = (n.tick as f64, (n.tick + n.len) as f64);
                if a >= last {
                    break;
                }
                if b <= from {
                    continue;
                }
                // Where another clip takes over, it is over as well.
                let rings = ring && (run.to == path.last || run.to >= limit);
                let share = |t: f64| (t - n.tick as f64) / n.len as f64;
                let (a, b) = (a.max(from), if rings { b } else { b.min(last) });
                let place = |t: f64| swung(t, swing) + back;
                let (start, stop) = (place(a), place(b));
                if start >= limit {
                    break;
                }
                let start_frame = frame(start).max(0) as u64;
                f(Struck {
                    index,
                    note: *n,
                    at: straightened(start, swing) - zero,
                    to: straightened(stop, swing) - zero,
                    start: start_frame,
                    end: (frame(stop).max(0) as u64).max(start_frame + 1),
                    round: run.round,
                    share: (share(a), share(b)),
                });
            }
        }
    }
    /// The notes that sound on this track in the arrangement between two
    /// frames of the timeline, with the clip each belongs to.
    pub fn notes_between(&self, (from, to): (u64, u64)) -> Vec<(usize, Struck)> {
        let mut out = vec![];
        let clips = &self.lane.clips;
        for (i, (c, end)) in clips.iter().zip(self.clip_ends()).enumerate() {
            if c.heard() && c.start < to && (end > from || c.rings()) {
                self.each_note(c, end.min(to), |x| {
                    let stop = if c.rings() { x.end } else { x.end.min(end) };
                    if x.start < to && stop > from {
                        out.push((i, Struck { end: stop, ..x }));
                    }
                });
            }
        }
        out
    }
    /// Where each clip is over, because another one takes its place or by
    /// itself.
    pub fn clip_ends(&self) -> Vec<u64> {
        match self.lane.phrased() {
            true => ends(&self.lane.clips),
            false => self.lane.clips.iter().map(Clip::end).collect(),
        }
    }
    /// Frames that held notes go on behind the last clip of the arrangement.
    pub fn overhang(&self) -> u64 {
        let end = self.lane.clips.iter().map(Clip::end).max().unwrap_or(0);
        let rings = self.lane.clips.iter().filter(|c| c.rings() && c.heard());
        let last = rings.flat_map(|c| {
            let mut last = 0;
            self.each_note(c, c.end(), |x| last = x.end.max(last));
            [last]
        });
        last.max().unwrap_or(0).saturating_sub(end)
    }
}
/// The first note that can sound in a clip.
fn first_note(seq: &Sequence, c: &Clip) -> usize {
    match c.notes.as_ref().and_then(|v| seq.phrase(v.phrase)) {
        Some(p) => seq.notes.partition_point(|n| n.tick < p.start()),
        None => 0,
    }
}
impl Session {
    /// Edits that take the stored audio of one clip need it as it lies in the
    /// file. Notes that repeat in their clips, or lie under other clips, have
    /// to be bounced first, like notes that are only played live.
    /// Its clips of audio always are.
    pub fn flat(&self, track: usize) -> Result<()> {
        self.written(track)?;
        let t = &self.tracks[track];
        let heard = match t.tape {
            Some(_) if t.takes_notes() => Cow::Owned(t.half(mixed::Kind::Notes, self.pace())?),
            _ => Cow::Borrowed(t),
        };
        if t.takes_notes() && matches!(heard.laid(), Cow::Owned(_)) {
            bail!(notefx::Unplayed(
                "this track".into(),
                "Its clips repeat or cover each other"
            ));
        }
        Ok(())
    }
}
impl Clip {
    pub fn rings(&self) -> bool {
        self.notes.as_ref().is_some_and(|v| v.ring)
    }
}

/// Ticks from the start of a clip's phrase, in the round that the clip starts
/// with, to where that is on the tape. Also how many of them are whole rounds.
fn away(seq: &Sequence, swing: u8, c: &Clip) -> Option<(i64, i64)> {
    let p = seq.phrase(c.notes.as_ref()?.phrase)?;
    let path = Path::of(seq, swing, c);
    let rounds = (path.first - path.fold(path.first).0).round() as i64;
    Some((i64::from(p.start()) + rounds, rounds))
}
/// A clip and its phrase by themselves: the notes count from the start of the
/// phrase, and the clip begins in the first round of its repeat. Also how many
/// ticks further on both are on the tape.
pub(in crate::session) fn apart(
    seq: &Sequence,
    swing: u8,
    c: &Clip,
) -> Option<(Sequence, Clip, i64)> {
    let p = *seq.phrase(c.notes.as_ref()?.phrase)?;
    let (by, rounds) = away(seq, swing, c)?;
    let moved = |n: &Note| Note {
        tick: n.tick - p.start(),
        ..*n
    };
    let own = Sequence {
        notes: seq.notes_in(&p).iter().map(moved).collect(),
        phrases: vec![Phrase { at: 0, ..p }],
        bars: p.bars,
        ..seq.clone()
    };
    let own_clip = c.shifted_back(-by, -rounds, seq.bpm, swing);
    Some((own, own_clip, by))
}

/// Where clips of notes are over, given what lies on them.
fn ends(clips: &[Clip]) -> Vec<u64> {
    let mut order: Vec<usize> = (0..clips.len()).collect();
    order.sort_by_key(|&i| (clips[i].start, i));
    let mut out = vec![0; clips.len()];
    // The start of the next one that wins, from the back.
    let mut next = u64::MAX;
    for i in order.into_iter().rev() {
        let c = &clips[i];
        out[i] = c.end().min(next.max(c.start));
        // Audio sounds beside the notes, whatever lies on it.
        if c.trails() || c.audio {
            out[i] = c.end();
            continue;
        }
        let wins = c.heard() && c.notes.as_ref().is_some_and(|v| !v.over);
        if wins && !c.is_blank() {
            next = c.start;
        }
    }
    out
}
