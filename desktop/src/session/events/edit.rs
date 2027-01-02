// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of the events of a clip. All of them go through `Session::edit_events`,
//! which gives a clip its events when it has none yet, keeps linked clips
//! alike, and leaves everything as it was if something goes wrong.
use super::*;
use crate::session::{
    edits::{Cut, NEAR},
    elastic::{Edit, GAP},
    level::Fade,
    stretch::Progress,
    takes::Place,
};

/// How two events that lie on each other take over from one another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cross {
    /// Frames, or zero for as long as they lie on each other.
    pub len: u64,
    /// `Fade::Power` keeps the power level, `Fade::Linear` the gain.
    pub shape: Fade,
}
impl Default for Cross {
    fn default() -> Self {
        Self {
            len: 480,
            shape: Fade::Power,
        }
    }
}

/// What to do with some events of a clip. Times are content frames.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Nothing but giving the clip its events.
    Open,
    Move(i64),
    /// Move one edge. What there is of the audio limits it.
    Trim {
        left: bool,
        by: i64,
    },
    /// Move the audio inside, the events stay.
    Slide(i64),
    /// Cut at these frames, with a crossfade at each if wanted.
    Split(Vec<u64>, Option<Cross>),
    /// The same at every onset, warp marker or line of the grid.
    Slice(Cut, Option<Cross>),
    /// One event out of several that go on from each other. Others are printed.
    Join,
    /// One event with audio of its own that sounds like all of them.
    Print,
    Duplicate,
    Delete {
        close: bool,
    },
    #[cfg(test)]
    Gain(f32),
    SetGain(f32),
    Pan(f32),
    /// A value of its own for each of them, in order of time.
    Each(Knob, Vec<f64>),
    /// None turns it around.
    Mute(Option<bool>),
    /// Bring peaks, or the loudness in LUFS, to a level in decibels.
    Normalize {
        loudness: bool,
        target: f64,
    },
    Swap,
    /// The number decides which order comes out.
    Shuffle(u64),
    /// Trade places with the event before or after.
    Shift(bool),
    /// Move starts to the lines of a grid in beats, by so many percent.
    Quantize {
        grid: f64,
        strength: u8,
    },
    /// Stretch or squeeze an event by moving an edge. The one it touches there
    /// takes up the difference, and all others stay.
    Stretch {
        left: bool,
        by: i64,
    },
    /// Stretch all of them to one length, over the time they take together.
    Even,
    Cross(Cross),
    /// Frames of a fade at one end, zero for none.
    Fade {
        out: bool,
        len: u64,
        shape: Fade,
    },
    /// Points at media frames.
    Curve(Param, Vec<Point>),
    /// Stretch, pitch, formants, direction and warp markers.
    Warp(Vec<Edit>),
    Name(String),
    Color(u8),
    Onsets(Mark),
    /// Events that were copied, from this frame on over what is there.
    Paste(Vec<Clip>, u64),
    /// When they play, and how often.
    Act(Operators),
    /// The same as `Slice`, and every slice gets these operators.
    Slices(Cut, Option<Cross>, Operators),
    /// Other random choices for the whole clip.
    Reseed,
    /// Curves that move settings of the track. See `session/carried.rs`.
    Carry(carried::Change),
}
/// Values that `Op::Each` can give: a linear gain, a place from -1 to 1,
/// hundredths of a semitone and frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Gain,
    Pan,
    Pitch,
    Formant,
    FadeIn,
    FadeOut,
}
/// Changes to the onsets of an event, at content frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Sense(u8),
    Add(u64),
    Remove(u64),
    Move(u64, u64),
    Reset,
}

/// Events while they are edited, and which of them are chosen.
pub(in crate::session) struct Sheet {
    pub events: Vec<Clip>,
    pub picked: Vec<bool>,
    /// The tempo where the clip begins, by which events that are cut go on in
    /// their curves. Without one they begin them again.
    pub bpm: Option<Bpm>,
}
impl Sheet {
    fn new(events: Vec<Clip>, picks: &[usize], bpm: Bpm) -> Result<Self> {
        ensure!(
            picks.iter().all(|k| *k < events.len()),
            "Select an event first"
        );
        let picked = (0..events.len()).map(|k| picks.contains(&k)).collect();
        Ok(Self {
            events,
            picked,
            bpm: Some(bpm),
        })
    }
    /// Part of an event between two content frames, which goes on in the curves
    /// that the event carries.
    fn part(&self, e: &Clip, from: u64, to: u64) -> Option<Clip> {
        let mut part = e.slice(from, to)?.settled();
        if let Some(bpm) = self.bpm {
            part.set_carry(e.carry().past(part.start - e.start, bpm));
        }
        Some(part)
    }
    /// Those that are chosen, in order of time.
    pub fn picks(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.events.len()).filter(|&k| self.picked[k]).collect();
        all.sort_by_key(|&k| self.events[k].start);
        all
    }
    fn push(&mut self, e: Clip, picked: bool) {
        self.events.push(e);
        self.picked.push(picked);
    }
    fn retain(&mut self, keep: impl Fn(&Clip, bool) -> bool) {
        let mut out = Self {
            events: vec![],
            picked: vec![],
            bpm: self.bpm,
        };
        for (e, p) in self.events.drain(..).zip(self.picked.drain(..)) {
            if keep(&e, p) {
                out.push(e, p);
            }
        }
        *self = out;
    }
    fn sorted(self) -> (Vec<Clip>, Vec<usize>) {
        let mut all: Vec<_> = self.events.into_iter().zip(self.picked).collect();
        all.sort_by_key(|e| e.0.start);
        let picks = (0..all.len()).filter(|&k| all[k].1).collect();
        (all.into_iter().map(|e| e.0).collect(), picks)
    }
    /// First start and last end of the chosen ones.
    fn span(&self) -> (u64, u64) {
        let all = || self.picks().into_iter().map(|k| &self.events[k]);
        (
            all().map(|e| e.start).min().unwrap_or(0),
            all().map(Clip::end).max().unwrap_or(0),
        )
    }
    /// Take everything that is not chosen out of a stretch of the content.
    pub fn clear(&mut self, (a, b): (u64, u64)) {
        let mut out = Self {
            events: vec![],
            picked: vec![],
            bpm: self.bpm,
        };
        for (e, p) in self.events.drain(..).zip(self.picked.drain(..)) {
            if p || e.end() <= a || e.start >= b {
                out.push(e, p);
                continue;
            }
            for part in [out.part(&e, 0, a), out.part(&e, b, u64::MAX)].into_iter().flatten() {
                out.push(part, false);
            }
        }
        *self = out;
    }
}

impl Clip {
    /// The part of an event that is left after a cut, without what it does not
    /// show any more.
    pub(in crate::session) fn settled(mut self) -> Self {
        let (from, to) = (self.offset, self.offset + self.len);
        self.fade_in = self.fade_in.filter(|f| f.1 > from && f.0 < to);
        self.fade_out = self.fade_out.filter(|f| f.0 < to && f.1 > from);
        for c in &mut self.curves {
            let kept = automation::around(&c.points, (from, to)).to_vec();
            c.points = kept;
        }
        self.curves.retain(|c| !c.points.is_empty());
        self.pruned()
    }
    /// The first and last media frame that an event could play.
    pub fn material(&self, t: &Track) -> (u64, u64) {
        self.elastic_bounds().unwrap_or((0, t.source_frames()))
    }
    /// Move an edge by as much as there is audio for. Fades at that edge go
    /// along with it.
    fn trim(&mut self, t: &Track, left: bool, by: i64) {
        let (lo, hi) = self.material(t);
        let (a, b) = (self.offset, self.offset + self.len);
        if left {
            let first = lo.max(a.saturating_sub(self.start)) as i64;
            let at = (a as i64 + by).clamp(first, b as i64 - 1) as u64;
            self.start = self.start + at - a;
            (self.offset, self.len) = (at, b - at);
            if let Some(f) = &mut self.fade_in {
                if f.0 == a {
                    let end = (at + f.1 - f.0).min(b);
                    *f = (at, end.max(at + 1));
                }
            }
        } else {
            let at = (b as i64 + by).clamp(a as i64 + 1, hi as i64) as u64;
            self.len = at - a;
            if let Some(f) = &mut self.fade_out {
                if f.1 == b {
                    let start = at.saturating_sub(f.1 - f.0).max(a);
                    *f = (start.min(at - 1), at);
                }
            }
        }
    }
    fn set_fade(&mut self, out: bool, len: u64, shape: Fade) {
        let (a, b) = (self.offset, self.offset + self.len);
        let len = len.min(self.len);
        if out {
            self.fade_out = (len > 0).then_some((b - len, b));
            self.level.shape.1 = shape;
        } else {
            self.fade_in = (len > 0).then_some((a, a + len));
            self.level.shape.0 = shape;
        }
    }
    /// Whether `next` goes on with the same audio and settings where this one
    /// ends, or lies over it with the same audio.
    fn goes_on(&self, next: &Clip) -> bool {
        let place = |c: &Clip| c.offset as i64 - c.start as i64;
        let level = |c: &Clip| (c.level.gain, c.level.pan, c.level.envelope.clone());
        let names = |c: &Clip| c.curves.iter().map(|c| c.param.clone()).collect::<Vec<_>>();
        // Curves that were cut here go back together, others need not fit.
        let whole = |c: &Clip, i: usize, all: &[Point]| {
            let part = (c.offset, c.offset + c.len);
            let own = automation::around(&c.curves[i].points, part);
            own == automation::around(all, part)
        };
        let curves = |i: usize| {
            let all = joined(self, next, i);
            whole(self, i, &all) && whole(next, i, &all)
        };
        place(self) == place(next)
            && next.start <= self.end()
            && self.elastic.is_none()
            && next.elastic.is_none()
            && self.silent == next.silent
            && level(self) == level(next)
            && names(self) == names(next)
            && (0..self.curves.len()).all(curves)
    }
}
/// The points of two events that go on from each other, for one of their curves.
fn joined(a: &Clip, b: &Clip, i: usize) -> Vec<Point> {
    let before = a.curves[i].points.iter().filter(|p| p.at < b.offset);
    let after = b.curves[i].points.iter().filter(|p| p.at >= b.offset);
    before.chain(after).copied().collect()
}

impl Track {
    /// A clip with its events, which it gets now if it has none.
    pub(super) fn open_clip(&self, p: Place) -> Result<Clip> {
        let c = self.lane.at_place(p).filter(|c| !c.is_blank());
        ensure!(
            c.is_none_or(|c| !self.keys(c)),
            "This clip has notes. Bounce it to audio first"
        );
        Ok(c.context("Select a clip first")?.opened())
    }
    /// Put a clip back with other events, and give them to those linked to it.
    pub(super) fn put_events(&mut self, p: Place, mut c: Clip, events: Vec<Clip>) -> Result<()> {
        ensure!(
            events.len() <= MAX_EVENTS,
            "A clip holds {MAX_EVENTS} events",
            MAX_EVENTS);
        let frames = self.media.frames;
        ensure!(
            events.iter().all(|e| e.valid_event(frames)),
            "This would leave an event without audio"
        );
        let list = List::new(events);
        let (link, takes) = (c.link(), c.takes.clone());
        let mut seed = 0;
        if let Some(r) = &mut c.reel {
            r.set(list.clone());
            // Nothing has to be said where nothing is up to chance.
            r.seed = if list.acting() { r.seed } else { 0 };
            seed = r.seed;
        }
        *self.lane.at_place_mut(p).context("Select a clip")? = c;
        if link != 0 {
            for c in self.lane.all_clips_mut().filter(|c| c.link() == link) {
                if let Some(r) = &mut c.reel {
                    r.set(list.clone());
                    r.seed = seed;
                    c.takes.clone_from(&takes);
                }
            }
        }
        Ok(())
    }
}

/// Let two events that follow each other cross over `cross`. `a` is the one that
/// starts first.
fn cross_over(t: &Track, a: &mut Clip, b: &mut Clip, cross: Cross) -> Result<()> {
    let now = a.end() as i64 - b.start as i64;
    ensure!(now >= 0, "These events do not touch");
    let want = match cross.len {
        0 => now,
        n => n as i64,
    };
    if want != now {
        // As far to one side as to the other, if both have the audio.
        let more = want - now;
        let first = more / 2;
        let end = a.end();
        a.trim(t, false, first);
        let done = a.end() as i64 - end as i64;
        let start = b.start;
        b.trim(t, true, -(more - done));
        let gone = start as i64 - b.start as i64;
        a.trim(t, false, more - done - gone);
    }
    let len = a.end().saturating_sub(b.start).min(a.len).min(b.len);
    ensure!(len >= 2, "There is no audio to fade over. Trim an event first");
    a.set_fade(true, len, cross.shape);
    b.set_fade(false, len, cross.shape);
    Ok(())
}

impl Session {
    /// Change some events of a clip, by their position in time. Returns where
    /// the ones that are chosen then are.
    pub fn edit_events(
        &mut self,
        track: usize,
        p: Place,
        picks: &[usize],
        op: &Op,
        progress: &Progress,
    ) -> Result<Vec<usize>> {
        if let Some(at) = self.halved(track, p) {
            let work = |s: &mut Self, p| s.edit_events(track, p, picks, op, progress);
            return self.at_half(track, at, work);
        }
        let mut next = self.clone();
        if let Place::Slot(_) = p {
            next.bank(track)?;
        }
        match op {
            Op::Carry(change) => next.settle_carried(track, [change.brings()]),
            Op::Paste(all, _) => next.settle_carried(track, all.iter().map(Clip::carry)),
            _ => {}
        }
        let mut t = next.tracks.get(track).context("Select a clip")?.clone();
        let c = t.open_clip(p)?;
        let old = c.events().unwrap_or_default().to_vec();
        let bpm = tempo::at(&next.sections(), c.start).bpm;
        let mut sheet = Sheet::new(old.clone(), picks, bpm)?;
        ensure!(
            !picks.is_empty() || matches!(op, Op::Open | Op::Paste(..) | Op::Reseed),
            "Select an event first"
        );
        let mut c = c;
        next.work_events(&mut t, &mut c, &mut sheet, op, progress)?;
        let (events, picks) = sheet.sorted();
        if let Some(t) = c.takes.as_mut().filter(|t| !t.flat && !t.stretched) {
            t.follow_events(&old, &events)?;
        }
        if let Some(r) = c.reel.as_mut().filter(|r| r.seed == 0 || *op == Op::Reseed) {
            r.seed = next.new_seed();
        }
        t.put_events(p, c, events)?;
        t.forget(super::carry::renders(&old))?;
        next.tracks[track] = t;
        if matches!(op, Op::Carry(_) | Op::Paste(..)) {
            next.check_carried(track)?;
        }
        *self = next;
        Ok(picks)
    }
    fn work_events(
        &self,
        t: &mut Track,
        c: &mut Clip,
        s: &mut Sheet,
        op: &Op,
        progress: &Progress,
    ) -> Result<()> {
        let picks = s.picks();
        let zero = c.start as i64 - c.offset as i64;
        let warp = |t: &mut Track, s: &mut Sheet, picks: &[usize], edits: &[Edit]| {
            let same = |_: &_| Ok(edits.to_vec());
            self.warp_on(t, &mut s.events, picks, zero, progress, same)
        };
        match op {
            Op::Open => {}
            Op::Move(by) => {
                let first = s.span().0 as i64;
                let by = (*by).max(-first);
                for &k in &picks {
                    s.events[k].start = (s.events[k].start as i64 + by) as u64;
                }
            }
            Op::Trim { left, by } => {
                for &k in &picks {
                    s.events[k].trim(t, *left, *by);
                    s.events[k] = s.events[k].clone().settled();
                }
            }
            Op::Slide(by) => {
                for &k in &picks {
                    let e = &mut s.events[k];
                    let (lo, hi) = e.material(t);
                    let most = hi.saturating_sub(e.len).max(lo);
                    let to = (e.offset as i64 + by).clamp(lo as i64, most as i64);
                    let by = to - e.offset as i64;
                    // Its fades and curves stay where they are.
                    e.moved(by);
                }
            }
            Op::Split(at, cross) => split(t, s, |_| Ok(at.clone()), *cross)?,
            Op::Slice(cut, cross) | Op::Slices(cut, cross, _) => {
                let grid = match cut {
                    Cut::Grid(beats) => Some(self.grid_in(s.span(), zero, *beats)?),
                    _ => None,
                };
                let tape = t.clone();
                let find = |e: &Clip| -> Result<Vec<u64>> {
                    Ok(match (cut, &grid) {
                        (_, Some(lines)) => lines.clone(),
                        (Cut::Markers, _) => {
                            let w = crate::session::elastic::Warp::of(e)?;
                            w.markers().iter().map(|m| e.start + m.1).collect()
                        }
                        _ => {
                            // An attack right at an edge is the one of the
                            // event itself. Markers set by hand count anywhere.
                            let found = onsets_of(&tape, e, progress)?;
                            let apart = |o: &&Onset| o.at >= NEAR && o.at + NEAR <= e.len;
                            let found = found.iter().filter(|o| o.own || apart(o));
                            found.map(|o| e.start + o.at).collect()
                        }
                    })
                };
                split(t, s, find, *cross)?;
                if let Op::Slices(_, _, ops) = op {
                    act(s, *ops)?;
                }
            }
            Op::Act(ops) => act(s, *ops)?,
            Op::Carry(change) => {
                for &k in &picks {
                    let new = change.on(s.events[k].carry())?;
                    s.events[k].set_carry(new);
                }
            }
            Op::Reseed => ensure!(
                s.events.iter().any(|e| !e.acts().is_default()),
                "No event of this clip has operators"
            ),
            Op::Join | Op::Print => {
                ensure!(
                    picks.len() > 1 || *op == Op::Print,
                    "Select two or more events"
                );
                ensure!(
                    picks.len() < 2 || picks.iter().all(|&k| s.events[k].acts().is_default()),
                    "Write out what the operators do first"
                );
                // One event can only go on in one set of curves.
                let first = &s.events[picks[0]];
                let along = |k: usize| {
                    let (e, bpm) = (&s.events[k], s.bpm.unwrap_or_default());
                    let on = first.carry().past(e.start.saturating_sub(first.start), bpm);
                    on.near(&e.carry())
                };
                ensure!(picks.iter().all(|&k| along(k)), "{what}", what = carried::STUCK);
                let alike = picks
                    .windows(2)
                    .all(|w| s.events[w[0]].goes_on(&s.events[w[1]]));
                let first = s.events[picks[0]].clone();
                let last = &s.events[picks[picks.len() - 1]];
                let one = if alike && *op == Op::Join {
                    let mut one = first.clone();
                    one.len = last.end() - first.start;
                    one.fade_out = last.fade_out;
                    one.level.shape.1 = last.level.shape.1;
                    for &k in &picks[1..] {
                        for i in 0..one.curves.len() {
                            one.curves[i].points = joined(&one, &s.events[k], i);
                        }
                    }
                    one
                } else {
                    let all: Vec<Clip> = picks.iter().map(|&k| s.events[k].clone()).collect();
                    let mut one = t.print_events(&all, s.span(), progress)?;
                    one.tag = first.tag.clone();
                    if let Some(tag) = &mut one.tag {
                        (tag.take, tag.onsets) = (None, None);
                    }
                    one
                };
                s.retain(|_, picked| !picked);
                s.push(one, true);
            }
            Op::Duplicate => {
                let (a, b) = s.span();
                let copies: Vec<Clip> = picks
                    .iter()
                    .map(|&k| {
                        let mut e = s.events[k].clone();
                        e.start += b - a;
                        e
                    })
                    .collect();
                s.picked.fill(false);
                s.clear((b, 2 * b - a));
                for e in copies {
                    s.push(e, true);
                }
                // Show them, where the clip has room behind it.
                let shown = c.offset + c.len;
                if c.reel.as_ref().is_some_and(|r| r.repeat.is_none()) && b <= shown {
                    let next = t.lane.clips.iter().map(|x| x.start).filter(|x| *x >= c.end());
                    let room = next.min().unwrap_or(MAX_FRAMES) - c.start;
                    c.len = c.len.max((2 * b - a - c.offset).min(room));
                }
            }
            Op::Delete { close } => {
                let gone: Vec<(u64, u64)> = picks
                    .iter()
                    .map(|&k| (s.events[k].start, s.events[k].end()))
                    .collect();
                s.retain(|_, picked| !picked);
                if *close {
                    for (a, b) in super::carry::merged(gone).into_iter().rev() {
                        // Only time that nobody else fills is closed.
                        let left = s.events.iter().filter(|e| e.start < b && e.end() > a);
                        let from = left.map(Clip::end).max().unwrap_or(a).clamp(a, b);
                        for e in s.events.iter_mut().filter(|e| e.start >= b) {
                            e.start -= b - from;
                        }
                    }
                }
            }
            #[cfg(test)]
            Op::Gain(by) => each(s, |e| {
                e.level.gain = (e.level.gain * by).clamp(0., level::MAX_GAIN);
            }),
            Op::SetGain(to) => each(s, |e| e.level.gain = to.clamp(0., level::MAX_GAIN)),
            Op::Pan(to) => each(s, |e| e.level.pan = to.clamp(-1., 1.)),
            Op::Each(knob, to) => self.give_each(t, &mut s.events, &picks, zero, progress, (*knob, to))?,
            Op::Mute(to) => {
                let to = to.unwrap_or(!picks.iter().all(|&k| s.events[k].silent));
                each(s, |e| e.silent = to);
            }
            Op::Normalize { loudness, target } => {
                let mut found = false;
                for &k in &picks {
                    let mut e = s.events[k].clone();
                    e.silent = false;
                    let lufs = loudness.then_some(*target);
                    match t.level_for(&e, lufs, *target, progress) {
                        Ok(gain) => {
                            s.events[k].level.gain = gain;
                            found = true;
                        }
                        // Silence between others has no level.
                        Err(e) if picks.len() == 1 || progress.cancelled() => return Err(e),
                        Err(_) => {}
                    }
                }
                ensure!(found, "These events are silent, or too short to measure");
            }
            Op::Swap => {
                let &[a, b] = &picks[..] else {
                    bail!("Select two events to swap")
                };
                swap(s, a, b);
            }
            Op::Shift(later) => {
                let mut order: Vec<usize> = (0..s.events.len()).collect();
                order.sort_by_key(|&k| s.events[k].start);
                let mut own = picks.clone();
                if *later {
                    own.reverse();
                }
                for k in own {
                    let at = order.iter().position(|&x| x == k).unwrap_or(0);
                    let other = match later {
                        true => order.get(at + 1),
                        false => at.checked_sub(1).and_then(|i| order.get(i)),
                    };
                    let Some(&other) = other.filter(|&&x| !s.picked[x]) else {
                        bail!("There is no event to trade places with");
                    };
                    let (a, b) = if *later { (k, other) } else { (other, k) };
                    swap(s, a, b);
                    order.sort_by_key(|&k| s.events[k].start);
                }
            }
            Op::Shuffle(seed) => {
                ensure!(picks.len() > 1, "Select two or more events");
                let gaps: Vec<i64> = picks
                    .windows(2)
                    .map(|w| s.events[w[1]].start as i64 - s.events[w[0]].end() as i64)
                    .collect();
                let mut order = picks.clone();
                let mut x = seed | 1;
                for i in (1..order.len()).rev() {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    order.swap(i, (x % (i as u64 + 1)) as usize);
                }
                if order == picks {
                    order.rotate_left(1);
                }
                let mut at = s.events[picks[0]].start as i64;
                for (i, &k) in order.iter().enumerate() {
                    s.events[k].start = at.max(0) as u64;
                    at += s.events[k].len as i64 + gaps.get(i).copied().unwrap_or(0);
                }
            }
            Op::Quantize { grid, strength } => {
                ensure!(
                    (0.01..=64.).contains(grid) && *strength <= 100,
                    "Choose a grid and a strength up to 100%"
                );
                for &k in &picks {
                    let at = zero + s.events[k].start as i64;
                    if at < 0 {
                        continue;
                    }
                    let line = self.grid_line(at as f64, *grid) as i64;
                    let by = (line - at) as f64 * *strength as f64 / 100.;
                    let to = s.events[k].start as i64 + by.round() as i64;
                    s.events[k].start = to.max(0) as u64;
                }
            }
            Op::Stretch { left, by } => {
                let &[k] = &picks[..] else {
                    bail!("Select one event to stretch")
                };
                stretch(t, s, k, *left, *by, warp)?;
            }
            Op::Even => {
                ensure!(picks.len() > 1, "Select two or more events");
                let (a, b) = s.span();
                let n = picks.len() as u64;
                let line = |i: u64| a + (b - a) * i / n;
                for (i, &k) in picks.iter().enumerate() {
                    let i = i as u64;
                    let len = line(i + 1) - line(i);
                    if s.events[k].len != len {
                        warp(t, s, &[k], &[Edit::Length(len)])?;
                    }
                    s.events[k].start = line(i);
                }
            }
            Op::Cross(cross) => {
                let mut pairs: Vec<(usize, usize)> = picks.windows(2).map(|w| (w[0], w[1])).collect();
                if let &[k] = &picks[..] {
                    // Alone, it is about what comes next.
                    let start = s.events[k].start;
                    let next = (0..s.events.len())
                        .filter(|&x| x != k && s.events[x].start >= start)
                        .min_by_key(|&x| s.events[x].start);
                    pairs.extend(next.map(|x| (k, x)));
                }
                let mut done = 0;
                let mut wrong = None;
                for (a, b) in pairs {
                    let (mut x, mut y) = (s.events[a].clone(), s.events[b].clone());
                    match cross_over(t, &mut x, &mut y, *cross) {
                        Ok(()) => {
                            (s.events[a], s.events[b]) = (x, y);
                            done += 1;
                        }
                        Err(e) => wrong = Some(e),
                    }
                }
                if done == 0 {
                    return Err(wrong.unwrap_or_else(|| {
                        anyhow!("Select two events that touch or overlap")
                    }));
                }
            }
            Op::Fade { out, len, shape } => each(s, |e| e.set_fade(*out, *len, *shape)),
            Op::Curve(param, points) => {
                ensure!(
                    matches!(param, Param::Gain | Param::Pan),
                    "Events have curves of gain, pan, pitch and formants"
                );
                each(s, |e| {
                    e.curves.retain(|c| c.param != *param);
                    if !points.is_empty() {
                        e.curves.push(automation::Curve {
                            param: param.clone(),
                            label: String::new(),
                            points: points.iter().map(|p| p.plain()).collect(),
                        });
                    }
                });
            }
            Op::Warp(edits) => {
                // One that is reversed or pitched keeps its place.
                warp(t, s, &picks, edits)?;
            }
            Op::Name(name) => {
                let name: String = name.trim().chars().take(80).collect();
                each(s, |e| e.tag_mut().name.clone_from(&name));
            }
            Op::Color(color) => each(s, |e| e.tag_mut().color = *color),
            Op::Onsets(mark) => {
                for &k in &picks {
                    s.events[k].mark(t, *mark, progress)?;
                }
            }
            Op::Paste(events, at) => {
                let first = events.iter().map(|e| e.start).min().unwrap_or(0);
                let last = events.iter().map(Clip::end).max().unwrap_or(0);
                ensure!(first < last, "Copy some events first");
                s.picked.fill(false);
                s.clear((*at, at + last - first));
                for e in events {
                    let mut e = e.clone();
                    e.start = e.start - first + at;
                    s.push(e, true);
                }
            }
        }
        Ok(())
    }
    /// Lines of a grid inside a stretch of content.
    fn grid_in(&self, (a, b): (u64, u64), zero: i64, beats: f64) -> Result<Vec<u64>> {
        ensure!((0.01..=64.).contains(&beats), "Choose a grid");
        let map = self.sections();
        let mut at = (zero + a as i64).max(0) as u64;
        let end = zero + b as i64;
        let mut out = vec![];
        if at == 0 && zero + (a as i64) < 0 {
            out.push(-zero as u64);
        }
        loop {
            at = tempo::next_line(&map, at, |_| beats);
            if at as i64 >= end {
                break;
            }
            out.push((at as i64 - zero) as u64);
            ensure!(
                out.len() < MAX_EVENTS,
                "Too many slices. Choose a wider grid"
            );
        }
        Ok(out)
    }
}
fn act(s: &mut Sheet, ops: Operators) -> Result<()> {
    ensure!(ops.valid() && !ops.mute, "Invalid operators");
    each(s, |e| e.tag_mut().ops = ops);
    Ok(())
}
fn each(s: &mut Sheet, mut f: impl FnMut(&mut Clip)) {
    for (e, picked) in s.events.iter_mut().zip(&s.picked) {
        if *picked {
            f(e);
        }
    }
}
/// Two events trade places. What lies between them moves over, so that the
/// whole takes as long as before.
fn swap(s: &mut Sheet, a: usize, b: usize) {
    let (x, y) = (s.events[a].clone(), s.events[b].clone());
    let by = y.len as i64 - x.len as i64;
    for (k, e) in s.events.iter_mut().enumerate() {
        if k != a && k != b && e.start >= x.start && e.start < y.start {
            e.start = (e.start as i64 + by).max(0) as u64;
        }
    }
    s.events[b].start = x.start;
    s.events[a].start = (y.start as i64 + by).max(0) as u64;
}
fn split(
    t: &Track,
    s: &mut Sheet,
    cuts: impl Fn(&Clip) -> Result<Vec<u64>>,
    cross: Option<Cross>,
) -> Result<()> {
    let mut out = Sheet {
        events: vec![],
        picked: vec![],
        bpm: s.bpm,
    };
    let mut any = false;
    for (e, picked) in s.events.drain(..).zip(s.picked.drain(..)) {
        if !picked {
            out.push(e, false);
            continue;
        }
        let mut at = cuts(&e)?;
        at.retain(|x| *x > e.start && *x < e.end());
        at.sort_unstable();
        at.dedup();
        any |= !at.is_empty();
        let edges: Vec<u64> = std::iter::once(e.start)
            .chain(at)
            .chain(std::iter::once(e.end()))
            .collect();
        let parts = edges.windows(2).filter_map(|w| out.part(&e, w[0], w[1]));
        let mut parts: Vec<Clip> = parts.collect();
        if let Some(cross) = cross {
            for k in 1..parts.len() {
                let (a, b) = parts.split_at_mut(k);
                // Not longer than the shorter of both allows.
                let most = a[k - 1].len.min(b[0].len) / 2;
                let len = cross.len.min(most.max(2));
                let _ = cross_over(t, &mut a[k - 1], &mut b[0], Cross { len, ..cross });
            }
        }
        for e in parts {
            out.push(e, true);
        }
    }
    *s = out;
    ensure!(any, "There is nothing to cut here");
    ensure!(
        s.events.len() <= MAX_EVENTS,
        "A clip holds {MAX_EVENTS} events",
        MAX_EVENTS);
    Ok(())
}
fn stretch(
    t: &mut Track,
    s: &mut Sheet,
    k: usize,
    left: bool,
    by: i64,
    warp: impl Fn(&mut Track, &mut Sheet, &[usize], &[Edit]) -> Result<()>,
) -> Result<()> {
    let e = s.events[k].clone();
    // The one it touches on that side.
    let others = (0..s.events.len()).filter(|&x| x != k);
    let near = match left {
        true => others
            .filter(|&x| s.events[x].start < e.start)
            .max_by_key(|&x| s.events[x].end()),
        false => others
            .filter(|&x| s.events[x].start > e.start)
            .min_by_key(|&x| s.events[x].start),
    };
    let grows = if left { -by } else { by };
    let mut grows = grows.max(GAP as i64 - e.len as i64);
    let touches = |x: &Clip| match left {
        true => x.end() >= e.start,
        false => x.start <= e.end(),
    };
    let other = near.filter(|&x| touches(&s.events[x]));
    match (other, near) {
        (Some(x), _) => grows = grows.min(s.events[x].len as i64 - GAP as i64),
        // Not over the one behind the gap.
        (None, Some(x)) => {
            let x = &s.events[x];
            let gap = if left {
                e.start - x.end().min(e.start)
            } else {
                x.start - e.end()
            };
            grows = grows.min(gap as i64);
        }
        (None, None) if left => grows = grows.min(e.start as i64),
        _ => {}
    }
    ensure!(grows != 0, "There is no room to stretch this event");
    let len = (e.len as i64 + grows) as u64;
    warp(t, s, &[k], &[Edit::Length(len)])?;
    if left {
        s.events[k].start = (e.start as i64 - grows) as u64;
    }
    if let Some(x) = other {
        let old = s.events[x].clone();
        let len = (old.len as i64 - grows) as u64;
        warp(t, s, &[x], &[Edit::Length(len)])?;
        s.events[x].start = match left {
            true => old.start,
            false => (old.start as i64 + grows) as u64,
        };
    }
    Ok(())
}
