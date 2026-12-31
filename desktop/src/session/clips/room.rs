// SPDX-License-Identifier: GPL-3.0-or-later
//! Room for phrases on the tape of a track: where new ones go, how one grows,
//! which clips share one, and what happens to those that nobody plays.
//!
//! Between two phrases lies silence, so that what rings on behind one is not
//! heard in the next.
use super::{
    laid::{straightened, Path},
    *,
};
use crate::session::takes::Place;
use std::collections::{BTreeMap, BTreeSet};

/// Bars of hidden notes that a clip keeps on either side when it gets a phrase
/// of its own. A clip that was cut out of a long one does not copy all of it.
pub const OWN_BARS: u32 = 16;
/// Most bars of silence between two phrases.
const MOST_GUARD: u64 = 8;

impl Track {
    /// Bars of silence that keep a phrase from ringing into the next.
    fn guard(&self, seq: &Sequence) -> Result<u32> {
        let (ring, _) = seq.ring(self.lane.voice, &self.bank)?;
        let bar = Sequence::new(seq.bpm, 1).frames();
        Ok(ring.div_ceil(bar).clamp(1, MOST_GUARD) as u32)
    }
    /// The bar of the tape where so many of them are free.
    pub(super) fn home(&self, seq: &Sequence, bars: u32) -> Result<u32> {
        if seq.phrases.is_empty() {
            return Ok(if seq.notes.is_empty() { 0 } else { seq.bars });
        }
        let guard = self.guard(seq)?;
        let mut at = 0;
        for p in &seq.phrases {
            if at + bars + guard <= p.at {
                break;
            }
            at = p.at + p.bars + guard;
        }
        ensure!(
            at.checked_add(bars).is_some_and(|end| end <= MAX_TAPE),
            "This track has no room for more notes"
        );
        Ok(at)
    }
    /// The bar behind everything on the tape.
    pub(super) fn behind(&self, seq: &Sequence) -> Result<u32> {
        match seq.phrases.last() {
            Some(p) => Ok((p.at + p.bars + self.guard(seq)?).max(seq.bars)),
            None => Ok(seq.bars),
        }
    }
    /// Lay notes out as a new phrase. Their ticks count from its start.
    pub(in crate::session) fn add_phrase(
        &self,
        seq: &mut Sequence,
        bars: u32,
        base: i32,
        notes: impl IntoIterator<Item = Note>,
    ) -> Result<Phrase> {
        let bars = bars.max(1);
        let at = self.home(seq, bars)?;
        let id = seq.phrases.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let p = Phrase { id, at, bars, base };
        let k = seq.phrases.partition_point(|x| x.at < at);
        seq.phrases.insert(k, p);
        seq.bars = seq.bars.max(at + bars);
        fill(seq, &p, notes);
        Ok(p)
    }

    /// A clip of `len` frames with a new phrase, for any place on this track.
    pub(in crate::session) fn new_clip(&mut self, notes: Vec<Note>, len: u64) -> Result<Clip> {
        let mut seq = self.sequence()?;
        let ticks = seq.tick_at(len, self.lane.swing);
        let last = notes.iter().map(|n| n.tick + 1).max().unwrap_or(0) as f64;
        let bars = (ticks.max(last) / BAR as f64 - 1e-6).ceil().max(1.) as u32;
        let p = self.add_phrase(&mut seq, bars, 0, notes)?;
        let offset = seq.frame(p.start(), self.lane.swing);
        let room = seq.frame(p.end(), self.lane.swing) - offset;
        self.retape(seq)?;
        Ok(Clip {
            offset,
            len: len.min(room).max(1),
            notes: Some(Box::new(View {
                phrase: p.id,
                ..View::default()
            })),
            ..Clip::default()
        })
    }
    /// Clips that play the same phrase as one at a place, and are not linked to
    /// it.
    fn sharers(&self, p: Place) -> bool {
        let Some(c) = self.lane.at_place(p) else {
            return false;
        };
        let same =
            |x: &Clip| x.notes.as_ref().map(|v| v.phrase) == c.notes.as_ref().map(|v| v.phrase);
        self.lane.others(p).any(|x| same(x) && !x.linked_to(c))
    }
    /// The bars of its phrase that a clip plays, or that its takes need.
    pub(super) fn needed(&self, seq: &Sequence, c: &Clip) -> Option<(u32, u32)> {
        let v = c.notes.as_ref()?;
        let p = seq.phrase(v.phrase)?;
        let path = Path::of(seq, self.lane.swing, c);
        let (mut a, mut b) = (path.first, path.last);
        if let Some(r) = v.repeat {
            let (from, to) = (p.start() + r.from, p.start() + r.end());
            (a, b) = (path.fold(a).0.min(from as f64), to as f64);
        }
        if let Some(t) = &c.takes {
            a = a.min(path.axis.whole(t.at, self.lane.swing));
            b = b.max(path.axis.whole(t.at + t.len, self.lane.swing));
        }
        let bar = BAR as f64;
        let (a, b) = ((a / bar + 1e-9).floor(), (b / bar - 1e-9).ceil());
        let bars = (
            a.max(p.at as f64) as u32,
            b.min((p.at + p.bars) as f64) as u32,
        );
        Some((bars.0.min(p.at + p.bars - 1), bars.1.max(bars.0 + 1)))
    }
    /// Give a clip, and those linked to it, a phrase that nobody else plays.
    /// Nothing is rendered or stored twice before this.
    pub fn own_phrase(&mut self, p: Place) -> Result<()> {
        self.own_with(p, None).map(|_| ())
    }
    /// The same with some ticks of the content that have to come along. Returns
    /// how many bars of its start stayed behind, and how many came if it has a
    /// new phrase now.
    pub(super) fn own_with(
        &mut self,
        p: Place,
        keep: Option<(u32, u32)>,
    ) -> Result<(u32, Option<u32>)> {
        if !self.sharers(p) {
            return Ok((0, None));
        }
        let c = self.lane.at_place(p).context("Select a clip")?.clone();
        let mut seq = self.sequence()?;
        let v = c.notes.as_deref().context("Select a clip of notes")?;
        let old = *seq.phrase(v.phrase).context("Missing notes of a clip")?;
        let mine = |x: &Clip| *x == c || x.linked_to(&c);
        let all = self.lane.all_clips().filter(|x| mine(x));
        let spans: Vec<_> = all.filter_map(|x| self.needed(&seq, x)).collect();
        let from = spans.iter().map(|s| s.0).min().unwrap_or(old.at);
        let to = spans.iter().map(|s| s.1).max().unwrap_or(old.at + old.bars);
        let from = from.saturating_sub(OWN_BARS).max(old.at);
        let to = (to + OWN_BARS).min(old.at + old.bars);
        let (from, to) = match keep {
            Some((a, b)) => (
                from.min(old.at + a / BAR),
                to.max(old.at + b.div_ceil(BAR)).min(old.at + old.bars),
            ),
            None => (from, to),
        };
        let notes = seq.part(from * BAR, to * BAR);
        seq.holds(notes.len())?;
        let base = old.base + ((from - old.at) * BAR) as i32;
        let new = self.add_phrase(&mut seq, to - from, base, notes)?;
        let by = new.at as i64 - from as i64;
        // Equal copies of an unlinked clip are told apart by their place.
        let alone = v.link == 0;
        let swing = self.lane.swing;
        let change = |x: &mut Clip| {
            *x = x.shifted(by * BAR as i64, seq.bpm, swing);
            if let Some(v) = &mut x.notes {
                v.phrase = new.id;
                if let Some(r) = &mut v.repeat {
                    r.from -= (from - old.at) * BAR;
                }
            }
        };
        if alone {
            change(self.lane.at_place_mut(p).context("Select a clip")?);
        } else {
            self.lane
                .all_clips_mut()
                .filter(|x| x.linked_to(&c))
                .for_each(change);
        }
        self.retape(seq)?;
        Ok((from - old.at, Some(to - from)))
    }

    /// The same, but the others get the new one. Whoever plays this clip can go
    /// on where it is.
    pub(super) fn part_ways(&mut self, p: Place) -> Result<()> {
        if !self.sharers(p) {
            return Ok(());
        }
        let c = self.lane.at_place(p).context("Select a clip")?.clone();
        let mut seq = self.sequence()?;
        let id = c.notes.as_ref().map_or(0, |v| v.phrase);
        let old = *seq.phrase(id).context("Missing notes of a clip")?;
        let notes = seq.part(old.start(), old.end());
        seq.holds(notes.len())?;
        let new = self.add_phrase(&mut seq, old.bars, old.base, notes)?;
        let by = (new.at as i64 - old.at as i64) * BAR as i64;
        let swing = self.lane.swing;
        let mine = self.lane.at_place(p).map(|c| c as *const Clip);
        for x in self.lane.all_clips_mut() {
            let same = x.notes.as_ref().is_some_and(|v| v.phrase == id);
            if !same || x.linked_to(&c) || Some(&*x as *const Clip) == mine {
                continue;
            }
            *x = x.shifted(by, seq.bpm, swing);
            if let Some(v) = &mut x.notes {
                v.phrase = new.id;
            }
        }
        self.retape(seq)
    }

    /// Make a phrase longer, by bars at its start or its end. Its notes stay
    /// with its clips, wherever it goes for that.
    pub(in crate::session) fn grow(&mut self, id: u32, front: u32, back: u32) -> Result<()> {
        if front + back == 0 {
            return Ok(());
        }
        let mut seq = self.sequence()?;
        let k = seq.phrases.iter().position(|p| p.id == id);
        let k = k.context("Missing notes of a clip")?;
        let old = seq.phrases[k];
        let guard = self.guard(&seq)?;
        let bars = old.bars + front + back;
        ensure!(bars <= MAX_BARS, "A clip holds {MAX_BARS} bars");
        let before = k.checked_sub(1).map_or(0, |k| {
            let p = &seq.phrases[k];
            p.at + p.bars + guard
        });
        let after = seq
            .phrases
            .get(k + 1)
            .map_or(MAX_TAPE, |p| p.at - guard.min(p.at));
        let base = old.base - (front * BAR) as i32;
        let mut by = 0;
        if before + front <= old.at && old.at + old.bars + back <= after {
            let p = &mut seq.phrases[k];
            (p.at, p.bars, p.base) = (old.at - front, bars, base);
            seq.bars = seq.bars.max(old.at + old.bars + back);
        } else {
            let notes: Vec<Note> = seq.notes_in(&old).to_vec();
            let range = seq.between(old.start(), old.end());
            seq.notes.drain(range);
            seq.phrases.remove(k);
            let at = match seq.phrases.is_empty() {
                true => 0,
                false => self.home(&seq, bars)?,
            };
            let k = seq.phrases.partition_point(|x| x.at < at);
            let new = Phrase { id, at, bars, base };
            seq.phrases.insert(k, new);
            seq.bars = seq.bars.max(at + bars);
            let own = notes.into_iter().map(|n| Note {
                tick: n.tick - old.start() + front * BAR,
                ..n
            });
            fill(&mut seq, &new, own);
            by = (at + front) as i64 - old.at as i64;
        }
        let swing = self.lane.swing;
        for c in self.lane.all_clips_mut() {
            if c.notes.as_ref().is_some_and(|v| v.phrase == id) {
                *c = c.shifted(by * BAR as i64, seq.bpm, swing);
                if let Some(r) = c.notes.as_mut().and_then(|v| v.repeat.as_mut()) {
                    r.from += front * BAR;
                }
            }
        }
        self.retape(seq)
    }
    /// Give a clip that repeats a phrase in which all of its rounds are written
    /// out. It sounds the same and is linked to nothing any more.
    pub fn write_out(&mut self, p: Place) -> Result<()> {
        let c = self.lane.at_place(p).context("Select a clip")?.clone();
        if c.repeat().is_none() {
            return Ok(());
        }
        let mut seq = self.sequence()?;
        let swing = self.lane.swing;
        let path = Path::of(&seq, swing, &c);
        let (first, last) = (path.first, path.last);
        // It begins at the same place in a bar, for the swing.
        let zero = straightened(first, swing);
        let lead = zero.rem_euclid(BAR as f64);
        let mut notes = vec![];
        self.each_note(&c, c.end(), |x| {
            let tick = (lead + x.at).round() as u32;
            let len = ((lead + x.to).round() as u32).saturating_sub(tick).max(1);
            notes.push(Note {
                tick,
                len,
                ..x.heard(seq.bpm)
            });
        });
        let bars = ((last - first + lead) / BAR as f64 - 1e-6).ceil() as u32;
        ensure!(bars <= MAX_BARS, "A clip holds {MAX_BARS} bars");
        let new = self.add_phrase(&mut seq, bars, 0, notes)?;
        seq.holds(0)?;
        let by = new.start() as f64 + lead - zero;
        let c = self.lane.written_out(&c);
        let mut c = c.shifted(by.round() as i64, seq.bpm, swing);
        if let Some(v) = &mut c.notes {
            (v.phrase, v.link, v.repeat) = (new.id, 0, None);
        }
        *self.lane.at_place_mut(p).context("Select a clip")? = c;
        self.retape(seq)
    }
    /// Make the phrase of a clip as long as what the clip plays of it.
    pub(super) fn cover(&mut self, p: Place) -> Result<()> {
        let seq = self.sequence()?;
        let c = self.lane.at_place(p).context("Select a clip")?;
        let Some(v) = &c.notes else { return Ok(()) };
        let old = seq.phrase(v.phrase).context("Missing notes of a clip")?;
        let path = Path::of(&seq, self.lane.swing, c);
        let last = match v.repeat {
            Some(_) => return Ok(()),
            None => path.last,
        };
        let need = (last / BAR as f64 - 1e-6).ceil() as u32;
        let more = need.saturating_sub(old.at + old.bars);
        let id = old.id;
        self.grow(id, 0, more)
    }

    /// Whether there is nothing to look after. Most edits leave it like that.
    fn is_tidy(&self) -> bool {
        let Some(seq) = &self.lane.sequence else {
            return true;
        };
        let mut ends: BTreeMap<u32, BTreeMap<u32, usize>> = BTreeMap::new();
        for c in self.lane.all_clips().filter(|c| !c.is_blank() && !c.audio) {
            let Some((p, v)) = placed(seq, c, self.lane.swing) else {
                return false;
            };
            *ends.entry(p.id).or_default().entry(v.link).or_default() += 1;
        }
        ends.len() == seq.phrases.len()
            && ends
                .values()
                .flatten()
                .all(|(link, n)| *link == 0 || *n > 1)
    }
    /// Look after phrases when an edit is over: every clip of notes has one
    /// that holds what it plays, those that nobody plays are gone, and a link
    /// has more than one end.
    pub fn tidy_phrases(&mut self) -> Result<()> {
        self.settle_kinds();
        if self.lane.phrased() && !self.takes_notes() {
            // It has become audio, whose clips have no notes.
            self.lane.all_clips_mut().for_each(|c| c.notes = None);
            let seq = self.lane.sequence.as_mut();
            seq.into_iter().for_each(|s| s.phrases.clear());
        }
        if !self.lane.phrased() || !self.takes_notes() || self.is_tidy() {
            return Ok(());
        }
        let mut seq = self.sequence()?;
        let before = seq.clone();
        let swing = self.lane.swing;
        let mut lane = std::mem::take(&mut self.lane.clips);
        let mut slots = self.lane.slots.take();
        let mut done = Ok(());
        for c in lane.iter_mut().chain(slots.iter_mut().flatten().flatten()) {
            if !c.is_blank() && !c.audio && done.is_ok() {
                done = settle(&mut seq, c, swing);
            }
        }
        (self.lane.clips, self.lane.slots) = (lane, slots);
        done?;
        let used: BTreeSet<u32> = {
            let views = self.lane.all_clips().filter_map(|c| c.notes.as_ref());
            views.map(|v| v.phrase).collect()
        };
        let gone: Vec<Phrase> = {
            let all = seq.phrases.iter().filter(|p| !used.contains(&p.id));
            all.copied().collect()
        };
        for p in &gone {
            let range = seq.between(p.start(), p.end());
            seq.notes.drain(range);
        }
        seq.phrases.retain(|p| used.contains(&p.id));
        if !gone.is_empty() {
            // The tape ends with the last phrase.
            seq.bars = seq.phrases.last().map_or(1, |p| p.at + p.bars);
            seq.notes.retain(|n| n.tick < seq.bars * BAR);
        }
        let mut ends: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for v in self.lane.all_clips().filter_map(|c| c.notes.as_ref()) {
            *ends.entry((v.phrase, v.link)).or_default() += 1;
        }
        for v in self.lane.all_clips_mut().filter_map(|c| c.notes.as_mut()) {
            if ends.get(&(v.phrase, v.link)).is_some_and(|n| *n < 2) {
                v.link = 0;
            }
        }
        if seq != before {
            self.retape(seq)?;
        }
        Ok(())
    }
}

/// Put notes into a phrase. What was there is gone.
pub(super) fn fill(seq: &mut Sequence, p: &Phrase, notes: impl IntoIterator<Item = Note>) {
    let range = seq.between(p.start(), p.end());
    let mut own: Vec<Note> = notes
        .into_iter()
        .filter(|n| n.tick < p.ticks())
        .map(|n| {
            let len = n.len.min(p.ticks() - n.tick).max(1);
            Note {
                tick: n.tick + p.start(),
                len,
                expression: n.expression.part(0., len as f64 / n.len.max(1) as f64),
                ..n
            }
        })
        .collect();
    own.sort_unstable();
    seq.notes.splice(range, own);
    seq.tidy();
}

/// The phrase of a clip, if that holds what it plays.
fn placed<'a>(seq: &'a Sequence, c: &'a Clip, swing: u8) -> Option<(&'a Phrase, &'a View)> {
    let v = c.notes.as_deref()?;
    let p = seq.phrase(v.phrase)?;
    let axis = Axis::of(seq.bpm, c.flow.as_ref());
    let first = axis.whole(c.offset, swing);
    // A clip may show a little more than there is, by rounding.
    let starts = first >= p.start() as f64 - 1.;
    let ends = || {
        let last = axis.whole(c.offset + c.len, swing);
        first < p.end() as f64 + 1. && last <= p.end() as f64 + 1.
    };
    (starts && (v.repeat.is_some() || ends())).then_some((p, v))
}
/// Find the phrase of a clip that edits of the track's audio or of takes have
/// put somewhere else on the tape.
fn settle(seq: &mut Sequence, c: &mut Clip, swing: u8) -> Result<()> {
    if placed(seq, c, swing).is_some() {
        return Ok(());
    }
    let axis = Axis::of(seq.bpm, c.flow.as_ref());
    let first = axis.whole(c.offset, swing);
    let last = axis.whole(c.offset + c.len, swing);
    let bar = BAR as f64;
    let from = (first / bar + 1e-6).floor() as u32;
    let to = ((last / bar - 1e-6).ceil() as u32).max(from + 1);
    let holds = |p: &&Phrase| p.at <= from && to <= p.at + p.bars;
    let id = match seq.phrases.iter().find(holds) {
        Some(p) => p.id,
        None => {
            // Those it reaches into become one with it.
            let near = |p: &Phrase| p.at < to && p.at + p.bars > from;
            let met: Vec<Phrase> = seq.phrases.iter().copied().filter(near).collect();
            let at = met.iter().map(|p| p.at).chain([from]).min().unwrap_or(from);
            let end = met.iter().map(|p| p.at + p.bars).chain([to]).max();
            let end = end.unwrap_or(to).max(at + 1);
            match met.first() {
                Some(first) if met.len() == 1 => {
                    let p = seq.phrases.iter_mut().find(|p| p.id == first.id);
                    let p = p.context("Missing notes of a clip")?;
                    p.base -= ((p.at - at) * BAR) as i32;
                    (p.at, p.bars) = (at, end - at);
                    seq.bars = seq.bars.max(end);
                    first.id
                }
                Some(_) => bail!("The notes of a clip lie apart"),
                None => {
                    let id = seq.phrases.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                    let k = seq.phrases.partition_point(|p| p.at < at);
                    let p = Phrase {
                        id,
                        at,
                        bars: end - at,
                        base: 0,
                    };
                    seq.phrases.insert(k, p);
                    seq.bars = seq.bars.max(end);
                    id
                }
            }
        }
    };
    let mut v = c.notes.take().unwrap_or_default();
    (v.phrase, v.link, v.repeat) = (id, 0, None);
    c.notes = Some(v);
    Ok(())
}

impl Clip {
    /// The same clip after its notes have moved along the tape by so many
    /// ticks. It stays where it is and sounds the same.
    pub(in crate::session) fn shifted(&self, by: i64, seq: Bpm, swing: u8) -> Self {
        if by == 0 {
            return self.clone();
        }
        match &self.flow {
            Some(f) => {
                let new = f.later(-(by as f64));
                let delta = f.origin() - new.origin();
                let mut c = self.recast(|x| (x as i64 + delta).max(0) as u64);
                c.flow = Some(new);
                c
            }
            None => {
                let axis = Axis::of(seq, None);
                let to = |x: u64| axis.frame((axis.whole(x, swing) + by as f64).max(0.));
                let mut c = self.recast(to);
                // Where bars are no whole frames, lengths may differ by one.
                c.len = self.len;
                c
            }
        }
    }
    /// The same where so many of these ticks are rounds of its loop, or content
    /// that slides under it: the curves of its automation belong to their place
    /// in the content, and have their points in the first round.
    pub(in crate::session) fn shifted_back(&self, by: i64, still: i64, seq: Bpm, swing: u8) -> Self {
        let mut c = self.shifted(by, seq, swing);
        if still != 0 && !self.curves.is_empty() {
            let (old, new) = (
                Axis::of(seq, self.flow.as_ref()),
                Axis::of(seq, c.flow.as_ref()),
            );
            let by = (by - still) as f64;
            let mut curves = self.curves.clone();
            Cycle::moved(&mut curves, |x| new.frame((old.whole(x, swing) + by).max(0.)));
            c.curves = curves;
        }
        c
    }
}
