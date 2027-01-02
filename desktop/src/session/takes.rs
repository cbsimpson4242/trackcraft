// SPDX-License-Identifier: GPL-3.0-or-later
//! Several takes of one clip, and the comp that is made of them.
//!
//! A clip keeps its takes beside itself. What it plays is the comp: a list of
//! regions, each naming the take that sounds there. Regions of audio are events
//! of the clip, which play the takes themselves (see `comp`). A comp of notes is
//! written into the notes of the track whenever the list changes. So everything
//! that plays or reads a clip knows its comp, and the list can be edited for as
//! long as the takes are there. Takes of audio lie in the media of the track.
//! Takes of notes are kept here, since a few notes take no room.
//!
//! Projects from before comps were events have them written into the media. They
//! play as they are, and become events with the next edit of the comp.
//!
//! Positions count frames from the start of the comp unless they say otherwise.
pub use super::media::Tape;
mod comp;
pub mod rounds;
use crate::lang::say;
use super::{edits::Cut, media::Build, mixed::Kind, sequence::Expression, stretch::Progress, *};
use crate::audio::{
    automation::{self, Curve, Point},
    routing::{self, Key},
};

pub const MAX_TAKES: usize = 512;
pub const MAX_REGIONS: usize = 8192;
/// Length of a join in frames, and the longest one.
pub const FADE: u32 = 480;
pub const MAX_FADE: u32 = RATE / 2;
/// Shortest region an edit may leave.
pub const LEAST: u64 = 48;
/// Swing and groove move pairs of sixteenths, so notes keep their place in one.
const PAIR: u32 = STEP * 2;

fn usual() -> u32 {
    FADE
}
fn is_usual(x: &u32) -> bool {
    *x == FADE
}
fn plain<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

/// One pass of a recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Take {
    pub name: String,
    pub start: u64,
    pub len: u64,
    /// The media frame it begins with. Takes of notes have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// With ticks from the start of the comp.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Controllers that were moved, as curves of what they move.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Curve>,
    /// The file it was recorded to, at the rate of the device.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(skip_serializing_if = "plain")]
    pub rate: u32,
    /// How good it is, from one to `rounds::MARKS`. Zero says nothing.
    #[serde(skip_serializing_if = "plain")]
    pub mark: u8,
}
impl Take {
    pub fn end(&self) -> u64 {
        self.start + self.len
    }
}
/// A stretch of the comp, up to the next region or the end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub from: u64,
    /// Position in the list of takes. None rests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<u16>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Takes {
    /// First frame of the comp in the track's media.
    pub at: u64,
    pub len: u64,
    pub takes: Vec<Take>,
    pub comp: Vec<Region>,
    /// Length of the joins between regions, in frames.
    #[serde(default = "usual", skip_serializing_if = "is_usual")]
    pub fade: u32,
    /// The comp was written out. The clip is an ordinary one, and the takes are
    /// only kept.
    #[serde(default, skip_serializing_if = "plain")]
    pub flat: bool,
    /// Takes recorded so far, for their names.
    #[serde(default, skip_serializing_if = "plain")]
    pub count: u32,
    /// The comp has grown since it was written: how long it is in its old
    /// place, and the ticks that were put before it. Never outlives an edit.
    #[serde(skip)]
    grown: Option<(u64, u32)>,
    /// The regions before an edit, for the events that stand for them. Never
    /// outlives it either.
    #[serde(skip)]
    was: Option<comp::Was>,
    /// The whole clip was stretched, so its events are no longer those of the
    /// comp.
    #[serde(default, skip_serializing_if = "plain")]
    pub(super) stretched: bool,
}

/// Which kinds of clips a recording makes on a track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wanted {
    /// Notes where something plays them, else audio.
    #[default]
    Usual,
    Notes,
    Audio,
    /// Both at once, each into a clip of its own.
    Both,
}
impl Wanted {
    pub const ALL: [Self; 4] = [Self::Usual, Self::Notes, Self::Audio, Self::Both];
}
/// What a track records, and whether it is heard on the way in. Notes come
/// from the port and channel of the track's MIDI settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Setup {
    #[serde(skip_serializing_if = "plain")]
    pub input: Input,
    #[serde(skip_serializing_if = "plain")]
    pub monitor: Monitor,
    #[serde(skip_serializing_if = "plain")]
    pub takes: Wanted,
}
impl Setup {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        match self.input {
            Input::Mono(n) => n < MAX_INPUTS,
            Input::Pair(n) => n < MAX_INPUTS - 1,
            Input::Track(id) | Input::Bus(id) => id > 0,
            Input::Master | Input::None => true,
        }
    }
}
/// Inputs of a device that can be chosen.
pub const MAX_INPUTS: u8 = 64;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Input {
    /// Channels of the input device, counted from zero.
    Mono(u8),
    Pair(u8),
    /// The output of a track or bus by the identity it keeps, or the master.
    Track(u16),
    Bus(u16),
    Master,
    /// Nothing, also while the track is armed.
    None,
}
impl Default for Input {
    fn default() -> Self {
        Self::Pair(0)
    }
}
impl Input {
    /// Channels the device must have.
    pub fn channels(self) -> usize {
        match self {
            Self::Mono(n) => n as usize + 1,
            Self::Pair(n) => n as usize + 2,
            _ => 0,
        }
    }
    /// Comes from the mix rather than from a device. So does nothing at all.
    pub fn inside(self) -> bool {
        self.channels() == 0
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Monitor {
    /// While the transport stands and while it records, but not over what the
    /// track plays itself.
    #[default]
    Auto,
    On,
    Off,
}
impl Monitor {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::On => "On",
            Self::Off => "Off",
        }
    }
}

impl Takes {
    /// A stack with one take that plays throughout.
    pub(super) fn of(at: u64, len: u64, take: Take) -> Self {
        Self {
            at,
            len,
            takes: vec![take],
            comp: vec![Region {
                from: 0,
                take: Some(0),
            }],
            fade: FADE,
            flat: false,
            count: 1,
            grown: None,
            was: None,
            stretched: false,
        }
    }
    pub fn valid(&self, media: u64) -> bool {
        let count = self.takes.len();
        self.len > 0
            && self.at.checked_add(self.len).is_some_and(|e| e <= media)
            && (1..=MAX_TAKES).contains(&count)
            && self.fade <= MAX_FADE
            && self.takes.iter().all(|t| {
                t.len > 0
                    && t.start.checked_add(t.len).is_some_and(|e| e <= self.len)
                    && t.from
                        .is_none_or(|f| f.checked_add(t.len).is_some_and(|e| e <= media))
                    && t.name.chars().count() <= 80
                    && t.file.len() <= 400
                    && t.mark <= rounds::MARKS
                    && t.notes.len() <= MAX_NOTES
                    && t.notes.iter().all(|n| {
                        n.expression.valid()
                            && n.ops.valid()
                            && n.key < 128
                            && (1..128).contains(&n.velocity)
                            && n.len > 0
                            && n.tick.checked_add(n.len).is_some()
                    })
                    && automation::valid(&t.lines)
            })
            && (1..=MAX_REGIONS).contains(&self.comp.len())
            && self.comp[0].from == 0
            && self.comp.windows(2).all(|w| w[0].from < w[1].from)
            && self
                .comp
                .iter()
                .all(|r| r.from < self.len && r.take.is_none_or(|t| (t as usize) < count))
    }
    /// Last media frame that the comp and its takes rely on.
    pub(super) fn reach(&self) -> u64 {
        let ends = self.takes.iter().filter_map(Take::range).map(|r| r.1);
        ends.fold(self.at + self.len, u64::max)
    }
    /// The regions with their ends.
    pub fn regions(&self) -> impl DoubleEndedIterator<Item = (u64, u64, Option<usize>)> + '_ {
        (0..self.comp.len()).map(|i| {
            let r = self.comp[i];
            let end = self.comp.get(i + 1).map_or(self.len, |n| n.from);
            (r.from, end, r.take.map(usize::from))
        })
    }
    /// Position of the region that sounds at a frame.
    pub fn region_at(&self, at: u64) -> usize {
        self.comp.partition_point(|r| r.from <= at).max(1) - 1
    }
    /// The one take that is all of the comp, if there is such a one.
    pub fn whole(&self) -> Option<usize> {
        let k = self.comp[0].take?;
        let t = &self.takes[k as usize];
        let all = self.comp.iter().all(|r| r.take == Some(k));
        (all && t.start == 0 && t.len == self.len).then_some(k as usize)
    }
    /// Let one take sound between two frames, or nothing.
    pub fn choose(&mut self, a: u64, b: u64, take: Option<usize>) -> Result<()> {
        let b = b.min(self.len);
        ensure!(a < b, "Choose a stretch inside the clip");
        ensure!(
            take.is_none_or(|k| k < self.takes.len()),
            "Choose one of the takes"
        );
        let take = take.map(|k| k as u16);
        let after = self.comp[self.region_at(b.min(self.len - 1))].take;
        let edge = |at: u64| self.comp.iter().any(|r| r.from == at);
        // Cuts that were there stay, so split regions can be chosen one by one.
        let (kept_a, kept_b) = (edge(a), b == self.len || edge(b));
        let before = (a > 0).then(|| self.comp[self.region_at(a - 1)].take);
        self.comp.retain(|r| r.from < a || r.from >= b);
        if kept_a || before != Some(take) {
            self.comp.push(Region { from: a, take });
        }
        if !kept_b && after != take {
            self.comp.push(Region {
                from: b,
                take: after,
            });
        }
        self.comp.sort_unstable_by_key(|r| r.from);
        ensure!(
            self.comp.len() <= MAX_REGIONS,
            "The comp has too many regions"
        );
        Ok(())
    }
    /// Cut the regions at some frames without changing what sounds. Whoever asks
    /// for it sees to it that there are not too many of them.
    pub fn cut(&mut self, at: impl IntoIterator<Item = u64>) -> usize {
        let before = self.comp.len();
        for at in at {
            let k = self.region_at(at);
            let (from, take) = (self.comp[k].from, self.comp[k].take);
            let end = self.comp.get(k + 1).map_or(self.len, |r| r.from);
            if at >= from + LEAST && at + LEAST <= end {
                self.comp.insert(k + 1, Region { from: at, take });
            }
        }
        self.comp.len() - before
    }
    /// Move the boundary where region `k` begins. It stays between its
    /// neighbours. Returns the frames whose sound may have changed.
    pub fn shift(&mut self, k: usize, to: u64) -> Result<(u64, u64)> {
        ensure!(
            k > 0 && k < self.comp.len(),
            "Choose a boundary between two regions"
        );
        let low = self.comp[k - 1].from + LEAST;
        let high = self.comp.get(k + 1).map_or(self.len, |r| r.from);
        let high = high.saturating_sub(LEAST);
        ensure!(low <= high, "There is no room to move this boundary");
        let old = self.comp[k].from;
        let to = to.clamp(low, high);
        self.comp[k].from = to;
        Ok((old.min(to), old.max(to)))
    }
    /// Take a boundary away. The region before it goes on.
    pub fn join(&mut self, k: usize) -> Result<()> {
        ensure!(
            k > 0 && k < self.comp.len(),
            "Choose a boundary between two regions"
        );
        self.comp.remove(k);
        Ok(())
    }
    /// Take one take away. Its regions go to the one below, or else rest.
    pub fn remove(&mut self, k: usize) -> Result<()> {
        ensure!(k < self.takes.len(), "Choose one of the takes");
        ensure!(self.takes.len() > 1, "The last take cannot be removed");
        self.takes.remove(k);
        self.renumbered(k);
        let next = if k > 0 { k - 1 } else { 0 } as u16;
        for r in &mut self.comp {
            r.take = r.take.map(|t| match (t as usize).cmp(&k) {
                std::cmp::Ordering::Less => t,
                std::cmp::Ordering::Equal => next,
                std::cmp::Ordering::Greater => t - 1,
            });
        }
        Ok(())
    }
    /// Make room before and after everything.
    fn grow(&mut self, before: u64, after: u64, ticks: u32) {
        if before + after == 0 {
            return;
        }
        let (len, shift) = self.grown.unwrap_or((self.len, 0));
        self.grown = Some((len, shift + ticks));
        for t in &mut self.takes {
            t.start += before;
            t.notes.iter_mut().for_each(|n| n.tick += ticks);
            for p in t.lines.iter_mut().flat_map(|c| &mut c.points) {
                p.at += before;
            }
        }
        for r in &mut self.comp {
            r.from += before;
        }
        self.slid(before);
        if before > 0 {
            self.comp.insert(
                0,
                Region {
                    from: 0,
                    take: None,
                },
            );
        }
        if after > 0 && self.comp.len() < MAX_REGIONS {
            let end = self.len + before;
            self.comp.push(Region {
                from: end,
                take: None,
            });
        }
        self.len += before + after;
    }
    fn add(&mut self, mut take: Take) -> Result<usize> {
        ensure!(
            self.takes.len() < MAX_TAKES,
            "A clip keeps up to {MAX_TAKES} takes. Remove some first",
            MAX_TAKES);
        self.count = self.count.max(self.takes.len() as u32) + 1;
        if take.name.is_empty() {
            take.name = told!("Take {count}", count = self.count);
        }
        let (a, b) = (take.start, take.end());
        self.takes.push(take);
        let k = self.takes.len() - 1;
        self.choose(a, b, Some(k))?;
        self.flat = false;
        Ok(k)
    }
    /// Curves of the comp: in every region, those of its take.
    fn lines(&self) -> Vec<Curve> {
        let mut out: Vec<Curve> = vec![];
        for c in self.takes.iter().flat_map(|t| &t.lines) {
            if !out.iter().any(|x| x.param == c.param) {
                out.push(Curve {
                    points: vec![],
                    ..c.clone()
                });
            }
        }
        for line in &mut out {
            for (a, b, take) in self.regions() {
                let own = take.and_then(|k| {
                    let lines = &self.takes[k].lines;
                    lines.iter().find(|c| c.param == line.param)
                });
                let Some(own) = own else { continue };
                let begun = own.points.first().is_some_and(|p| p.at <= a);
                if let Some(p) = automation::dice::here(&own.points, a).filter(|_| begun) {
                    let shape = automation::Shape::Hold;
                    line.points.push(Point { shape, ..p });
                }
                let inside = own.points.iter().filter(|p| a < p.at && p.at < b);
                line.points.extend(inside);
            }
            line.points.dedup_by_key(|p| p.at);
        }
        out.retain(|c| !c.points.is_empty());
        out
    }
}

/// Frames to ticks of a sequence and back, without swing.
fn ticks(frames: u64, bpm: Bpm) -> u32 {
    (frames as f64 * bpm.f64() * PPQ as f64 / (60. * RATE as f64)).round() as u32
}
fn frames(ticks: u32, bpm: Bpm) -> u64 {
    (ticks as f64 * 60. * RATE as f64 / (bpm.f64() * PPQ as f64)).round() as u64
}

/// One pass over the timeline, ready to become a take.
#[derive(Clone, Debug)]
pub struct Pass {
    pub start: u64,
    pub len: u64,
    pub take: Take,
    /// Notes are added to what the clip plays there already.
    pub over: bool,
}
impl Pass {
    pub fn kind(&self) -> Kind {
        match self.take.from {
            Some(_) => Kind::Audio,
            None => Kind::Notes,
        }
    }
}

/// Whether two ranges share a frame.
fn meet(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.1 && b.0 < a.1
}
impl Clip {
    /// Takes that can be edited now. A stretched clip plays another render, and
    /// keeps its takes until the stretch is reset.
    pub fn comp(&self) -> Result<&Takes> {
        let t = self.takes.as_deref().context("This clip has no takes")?;
        ensure!(
            self.elastic_bounds().is_none(),
            "This clip is stretched. Reset the stretch to edit its takes"
        );
        ensure!(
            !t.stretched,
            "This clip is stretched. Reset the stretch to edit its takes"
        );
        if self.reel.is_some() {
            return Ok(t);
        }
        // The repeats of a clip go on behind it.
        let ends = self.repeat().is_some() || self.offset + self.len <= t.at + t.len;
        ensure!(
            t.flat || self.offset >= t.at && ends,
            "This clip was slipped off its comp"
        );
        Ok(t)
    }
    /// Move everything that names source frames, as the source has moved.
    pub(super) fn moved(&mut self, by: i64) {
        if by == 0 {
            return;
        }
        let to = |x: u64| (x as i64 + by).max(0) as u64;
        let pair = |f: Option<(u64, u64)>| f.map(|(a, b)| (to(a), to(b))).filter(|f| f.0 < f.1);
        self.offset = to(self.offset);
        (self.fade_in, self.fade_out) = (pair(self.fade_in), pair(self.fade_out));
        self.brace = pair(self.brace);
        self.tail = self.tail.map(to);
        self.level.envelope.iter_mut().for_each(|p| p.0 = to(p.0));
        self.level.envelope.dedup_by_key(|p| p.0);
        for c in &mut self.curves {
            c.points.iter_mut().for_each(|p| p.at = to(p.at));
            // Of those that would be ahead of the start only the last one counts.
            let ahead = c.points.partition_point(|p| p.at == 0);
            c.points.drain(..ahead.saturating_sub(1));
        }
        self.blend.iter_mut().for_each(|e| e.at += by);
        if let Some(t) = self.turn.as_mut().filter(|_| self.reel.is_some()) {
            // The passes of its events are told by content frames too.
            (t.from, t.to) = (to(t.from), to(t.to));
        }
    }
    /// Whether this clip or its takes need some media frames.
    fn needs(&self, range: (u64, u64)) -> bool {
        let near = |a: u64, len: u64| meet((a, a + len), range);
        let warp = |w: &elastic::Warp| {
            let (a, b) = w.region();
            meet((a, b), range) || w.cached().is_some_and(|c| meet(c, range))
        };
        // Content of a clip with events is no part of the tape, but they are.
        self.pieces().iter().any(|c| {
            near(c.offset, c.len) || c.elastic.as_ref().is_some_and(warp)
        })
            || self.takes.as_ref().is_some_and(|t| {
                self.reel.is_none() && near(t.at, t.len)
                    || t.takes
                        .iter()
                        .filter_map(Take::range)
                        .any(|t| meet(t, range))
            })
    }
}
impl Takes {
    /// The audio of its takes.
    pub(super) fn ranges(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.takes.iter().filter_map(Take::range)
    }
    /// The audio of its takes has found another place.
    pub(super) fn relocate(&mut self, to: &dyn Fn(u64) -> u64) {
        self.takes.iter_mut().for_each(|k| k.from = k.from.map(to));
    }
    /// The last media frame that its takes have.
    pub(super) fn taken(&self) -> u64 {
        self.ranges().map(|r| r.1).max().unwrap_or(0)
    }
}
impl Take {
    /// Its audio in the media.
    fn range(&self) -> Option<(u64, u64)> {
        self.from.map(|f| (f, f + self.len))
    }
}

/// Where a clip lies on its track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Clip(usize),
    Slot(usize),
}
impl Lane {
    pub fn at_place(&self, p: Place) -> Option<&Clip> {
        match p {
            Place::Clip(j) => self.clips.get(j),
            Place::Slot(j) => self.slot(j),
        }
    }
    pub(super) fn at_place_mut(&mut self, p: Place) -> Option<&mut Clip> {
        match p {
            Place::Clip(j) => self.clips.get_mut(j),
            Place::Slot(j) => self.slots.as_mut()?.get_mut(j)?.as_mut(),
        }
    }
    pub(super) fn others(&self, p: Place) -> impl Iterator<Item = &Clip> {
        let clips = self.clips.iter().enumerate();
        let clips = clips.filter(move |(j, _)| p != Place::Clip(*j));
        let slots = self.slots.iter().flatten().enumerate();
        let slots = slots.filter(move |(j, _)| p != Place::Slot(*j));
        clips.map(|c| c.1).chain(slots.filter_map(|s| s.1.as_ref()))
    }
}

/// Audio of its own cannot be up to chance.
const UNWRITTEN: &str = "Write out what the operators of its events do first";
impl Track {
    /// Give a clip a stack of takes, with what it plays now as the first one.
    fn stack(&mut self, c: &mut Clip) -> Result<()> {
        if c.comp().is_ok_and(|t| !t.flat) {
            ensure!(!c.acting() || !c.loops(), UNWRITTEN);
            c.unroll();
            return Ok(());
        }
        if c.reel.is_some() {
            return self.stack_events(c);
        }
        let stretched = c.elastic_bounds().is_some();
        // What was written out goes on as one more take above the others.
        let old = c.takes.take().filter(|t| {
            let inside = c.offset >= t.at && c.offset + c.len <= t.at + t.len;
            t.flat && inside && !stretched && t.takes.len() < MAX_TAKES
        });
        let (at, len) = old.as_ref().map_or((c.offset, c.len), |t| (t.at, t.len));
        let mut take = Take {
            name: say("Take 1").into(),
            len,
            ..Take::default()
        };
        if self.takes_notes() {
            let seq = self.sequence()?;
            let base = seq.tick_at(at, self.lane.swing).round() as u32;
            take.notes = seq.part(base, base + ticks(len, seq.bpm).max(1));
        } else {
            take.from = Some(at);
        }
        // What was stretched becomes a take as it sounds.
        c.elastic = None;
        let mut new = Takes::of(at, len, take);
        if let Some(old) = old {
            (new.fade, new.count) = (old.fade, old.count);
            new.takes[0].name = say("Written comp").into();
            new.takes.splice(0..0, old.takes);
            new.comp[0].take = Some(new.takes.len() as u16 - 1);
        }
        c.takes = Some(Box::new(new));
        Ok(())
    }
    /// Go on with takes that were written out, from what the clip plays now.
    fn resume(&mut self, p: Place) -> Result<()> {
        let c = self.lane.at_place(p).context("Select a clip")?;
        if c.takes.as_ref().is_some_and(|t| t.flat) {
            let mut c = c.clone();
            self.stack(&mut c)?;
            if let Some(x) = self.lane.at_place_mut(p) {
                *x = c;
            }
        }
        Ok(())
    }
    /// Write a clip's comp again after its takes or regions have changed.
    /// `changed` are the frames of the comp that may sound different. Notes
    /// outside of them stay as they were edited since.
    /// Returns frames of the media that are gone now.
    fn compose(&mut self, p: Place, changed: &[(u64, u64)]) -> Result<Option<(u64, u64)>> {
        self.rewrite(p, changed, true)
    }
    fn rewrite(
        &mut self,
        p: Place,
        changed: &[(u64, u64)],
        tidy: bool,
    ) -> Result<Option<(u64, u64)>> {
        if self.lane.at_place(p).is_some_and(|c| c.notes.is_some()) {
            // Takes belong to this clip, and to those that are linked to it.
            self.own_phrase(p)?;
        }
        let mut c = self.lane.at_place(p).context("Select a clip")?.clone();
        let mut t = *c.takes.take().context("This clip has no takes")?;
        ensure!(t.valid(u64::MAX / 4), "Invalid takes");
        let old = t.at;
        let mut gone = None;
        let mut written = None;
        if self.lane.phrased() {
            c.notes = Some(self.compose_phrase(&mut t, p, changed)?);
        } else if self.takes_notes() {
            self.compose_notes(&mut t, p, changed)?;
        } else if c.reel.is_none() && t.whole().is_some() {
            gone = self.play_take(&mut t, p, tidy)?;
        } else {
            written = self.compose_events(&mut c, &mut t)?;
        }
        (t.grown, t.was) = (None, None);
        c.moved(t.at as i64 - old as i64);
        // Around events a clip may show more than its comp.
        if c.reel.is_none() {
            c.offset = c.offset.clamp(t.at, t.at + t.len - 1);
        }
        if c.repeat().is_none() && c.reel.is_none() {
            c.len = c.len.min(t.at + t.len - c.offset).max(1);
        }
        for line in t.lines() {
            let points = line.points.iter().map(|q| Point {
                at: q.at + t.at,
                ..*q
            });
            let points = points.collect();
            c.curves.retain(|x| x.param != line.param);
            c.curves.push(Curve { points, ..line });
        }
        c.takes = Some(Box::new(t));
        // Controllers can only be sent by an instrument that has them.
        let out = self.lane.midi.output.as_ref();
        let known = |n: u8| out.is_some_and(|o| o.controls.iter().any(|c| c.0 == n));
        c.curves.retain(|x| match x.param.base() {
            automation::Param::Control(n) => known(*n),
            _ => true,
        });
        let t = c.takes.clone();
        *self.lane.at_place_mut(p).context("Select a clip")? = c;
        self.relink(p);
        // What was written out is not played any more.
        if let (Some(old), Some(t)) = (written.filter(|_| tidy), t) {
            if self.alone(&t, p, old) {
                self.excise(old)?;
                gone = Some(old);
            }
        }
        Ok(gone)
    }
    /// Take audio of removed takes out of the media where nothing needs it.
    fn reclaim<'a>(&mut self, gone: impl Iterator<Item = &'a Take>) -> Result<()> {
        // What was imported may still be wanted: only recordings go.
        let gone = gone.filter(|k| !k.file.is_empty());
        let mut list: Vec<(u64, u64)> = gone.filter_map(Take::range).collect();
        // From the end on, so that the others stay where they are.
        list.sort_unstable_by(|a, b| b.cmp(a));
        list.dedup();
        for (a, b) in list {
            let slots = self.lane.slots.iter().flatten().flatten();
            let needed = self.lane.clips.iter().chain(slots).any(|c| c.needs((a, b)));
            if needed || b > self.media.frames || b - a == self.media.frames {
                continue;
            }
            let mut out = Build::new(&self.media, a);
            out.reuse(b, self.media.frames - b);
            self.media = Arc::new(out.finish()?);
            self.closed((a, b));
        }
        Ok(())
    }
    /// Rendered audio of the events of a clip.
    fn renders(&self, p: Place) -> Vec<(u64, u64)> {
        let c = self.lane.at_place(p);
        c.and_then(Clip::events).map_or(vec![], events::renders)
    }
    /// Whether a stretch of media belongs to this comp alone.
    fn alone(&self, t: &Takes, p: Place, range: (u64, u64)) -> bool {
        range.0 > 0
            && range.1 <= self.media.frames
            && !t
                .takes
                .iter()
                .filter_map(Take::range)
                .any(|t| meet(t, range))
            && !self.lane.others(p).any(|c| c.needs(range))
    }
    /// Media frames between `a` and `b` are gone. Look after everything on the
    /// track that names later ones.
    fn closed(&mut self, (a, b): (u64, u64)) {
        let to = |x: u64| if x >= b { x - (b - a) } else { x };
        self.relaid(&to);
    }
    /// Media frames have found another place, given by `to`.
    pub(super) fn relaid(&mut self, to: &dyn Fn(u64) -> u64) {
        self.lane.each_piece(|c| {
            c.moved(to(c.offset) as i64 - c.offset as i64);
            if let Some(w) = &mut c.elastic {
                w.relocate(to);
            }
        });
        for c in self.lane.all_clips_mut() {
            let own = c.reel.is_none();
            if let Some(t) = &mut c.takes {
                if own {
                    t.at = to(t.at);
                }
                t.takes.iter_mut().for_each(|k| k.from = k.from.map(to));
            }
        }
    }
    /// One take throughout needs no events. The clip plays it from where it was
    /// recorded.
    fn play_take(&mut self, t: &mut Takes, p: Place, tidy: bool) -> Result<Option<(u64, u64)>> {
        let k = t.whole().context("Missing audio of a take")?;
        let old = (t.at, t.at + t.grown.map_or(t.len, |g| g.0));
        t.at = t.takes[k].from.context("Missing audio of a take")?;
        // An older comp may have been written out. That can go now.
        if !tidy || !self.alone(t, p, old) {
            return Ok(None);
        }
        self.excise(old)?;
        let to = |x: u64| if x >= old.1 { x - (old.1 - old.0) } else { x };
        t.relocate(&to);
        t.at = to(t.at);
        Ok(Some(old))
    }
    /// Take a stretch that nothing needs out of the media.
    fn excise(&mut self, (a, b): (u64, u64)) -> Result<()> {
        let mut out = Build::new(&self.media, a);
        out.reuse(b, self.media.frames - b);
        self.media = Arc::new(out.finish()?);
        self.closed((a, b));
        Ok(())
    }
    /// The notes of a comp in its place in the track's sequence.
    fn compose_notes(&mut self, t: &mut Takes, p: Place, changed: &[(u64, u64)]) -> Result<()> {
        let mut seq = self.sequence()?;
        let (bpm, swing) = (seq.bpm, self.lane.swing);
        let tick = |f: u64| ticks(f, bpm);
        let size = tick(t.len).max(1);
        let old = seq.tick_at(t.at, swing).round() as u32;
        let (was, shift) = t.grown.map_or((size, 0), |g| (tick(g.0), g.1));
        let notes = rewritten(t, &seq, (old, was, shift), changed);
        let range = (t.at, t.at + t.grown.map_or(t.len, |g| g.0));
        let alone = !self.lane.others(p).any(|c| c.needs(range));
        let last = !self.lane.others(p).any(|c| c.needs((t.at, u64::MAX / 4)));
        // Its place among the sixteenths stays, for the swing.
        let phase = (PAIR - shift % PAIR) % PAIR;
        let end = seq.ticks();
        let base = match (alone, last) {
            (true, _) if t.grown.is_none() => old,
            (true, true) => old + phase,
            _ => end + (old + phase) % PAIR,
        };
        if base + size > end {
            self.extend((base + size - end).div_ceil(BAR), vec![])?;
            seq = self.sequence()?;
        }
        if alone {
            seq.notes.retain(|n| n.tick < old || n.tick >= old + was);
        }
        seq.notes.retain(|n| n.tick < base || n.tick >= base + size);
        for n in seq.notes.iter_mut().filter(|n| n.tick < base) {
            clip_note(n, base);
        }
        seq.notes.extend(notes.into_iter().map(|n| Note {
            tick: n.tick + base,
            ..n
        }));
        seq.holds(0)?;
        seq.tidy();
        t.at = seq.frame(base, swing);
        // Rounding may leave the last bar a frame short.
        t.len = t.len.min(seq.frames() - t.at);
        for x in &mut t.takes {
            x.start = x.start.min(t.len - 1);
            x.len = x.len.min(t.len - x.start);
        }
        self.renote(seq)
    }
    /// The same for a clip with a phrase of its own, which grows with the comp.
    /// A new clip gets one. Returns how the clip looks at it.
    fn compose_phrase(
        &mut self,
        t: &mut Takes,
        p: Place,
        changed: &[(u64, u64)],
    ) -> Result<Box<clips::View>> {
        let mut seq = self.sequence()?;
        let (bpm, swing) = (seq.bpm, self.lane.swing);
        let size = ticks(t.len, bpm).max(1);
        let old = seq.tick_at(t.at, swing).round() as u32;
        let (was, shift) = t.grown.map_or((size, 0), |g| (ticks(g.0, bpm), g.1));
        let c = self.lane.at_place(p).context("Select a clip")?;
        let (base, notes, phrase, view);
        match c.notes.clone() {
            None => {
                // Its place among the sixteenths stays, for the swing.
                let phase = (old + (PAIR - shift % PAIR) % PAIR) % PAIR;
                notes = rewritten(t, &seq, (old, 0, shift), changed);
                let bars = (phase + size).div_ceil(BAR);
                phrase = self.add_phrase(&mut seq, bars, 0, [])?;
                base = phrase.start() + phase;
                view = Box::new(clips::View {
                    phrase: phrase.id,
                    ..Default::default()
                });
            }
            Some(v) => {
                let own = *seq.phrase(v.phrase).context("Missing notes of a clip")?;
                let place = old.saturating_sub(own.start());
                let front = shift.saturating_sub(place).div_ceil(BAR);
                let end = (place + size).saturating_sub(shift);
                let back = end.saturating_sub(own.ticks()).div_ceil(BAR);
                self.grow(own.id, front, back)?;
                seq = self.sequence()?;
                phrase = *seq.phrase(own.id).context("Missing notes of a clip")?;
                let old = phrase.start() + front * BAR + place;
                base = old - shift;
                notes = rewritten(t, &seq, (old, was, shift), changed);
                seq.notes.retain(|n| n.tick < old || n.tick >= old + was);
                // Growing may have told the clip about its new bars.
                let c = self.lane.at_place(p).context("Select a clip")?;
                view = c.notes.clone().unwrap_or(v);
            }
        }
        seq.notes.retain(|n| n.tick < base || n.tick >= base + size);
        let inside = phrase.start()..base;
        for n in seq.notes.iter_mut().filter(|n| inside.contains(&n.tick)) {
            clip_note(n, base);
        }
        seq.notes.extend(notes.into_iter().map(|n| Note {
            tick: n.tick + base,
            ..n
        }));
        seq.holds(0)?;
        seq.tidy();
        t.at = seq.frame(base, swing);
        // Rounding may leave the last bar a frame short.
        t.len = t.len.min(seq.frame(phrase.end(), swing) - t.at);
        for x in &mut t.takes {
            x.start = x.start.min(t.len - 1);
            x.len = x.len.min(t.len - x.start);
        }
        self.retape(seq)?;
        Ok(view)
    }
    /// Other notes under the same settings.
    fn renote(&mut self, seq: Sequence) -> Result<()> {
        let (voice, swing) = (self.lane.voice, self.lane.swing);
        let mut desk = Session {
            tracks: vec![self.clone()],
            ..Session::default()
        };
        desk.resequence(0, seq, voice, swing)?;
        *self = desk.tracks.pop().context("Missing track")?;
        Ok(())
    }
    /// Put some audio behind the media. `fill` gives `len` frames by position.
    pub(crate) fn append_audio(
        &mut self,
        len: u64,
        mut fill: impl FnMut(u64, &mut [f32]) -> Result<()>,
    ) -> Result<u64> {
        if self.takes_notes() {
            return self.on_audio(|t| t.append_audio(len, fill));
        }
        ensure!(
            self.media.frames + len <= MAX_MEDIA,
            "A track holds up to 24 hours of audio"
        );
        let at = self.media.frames;
        let mut out = Build::new(&self.media, at);
        let slot = out.reserve(len)?;
        let mut block = vec![0f32; 1 << 15];
        for k in (0..len).step_by(block.len() / 2) {
            let n = (len - k).min(block.len() as u64 / 2) as usize * 2;
            fill(k, &mut block[..n])?;
            slot.write(k, &block[..n])?;
        }
        self.media = Arc::new(out.finish()?);
        self.lane.has_appended_audio = true;
        Ok(at)
    }
    /// A stretch of a recording behind the media, without a copy. `skip` is
    /// where it starts there. Frames the recording does not have are silent.
    pub fn append_tape(&mut self, tape: &Tape, skip: i64, len: u64) -> Result<u64> {
        if self.takes_notes() {
            return self.on_audio(|t| t.append_tape(tape, skip, len));
        }
        ensure!(
            len > 0 && self.media.frames + len <= MAX_MEDIA,
            "A track holds up to 24 hours of audio"
        );
        let lead = (-skip).clamp(0, len as i64) as u64;
        let first = skip.max(0) as u64;
        let have = tape.frames()?.saturating_sub(first).min(len - lead);
        let at = self.media.frames;
        let mut out = Build::new(&self.media, at);
        out.settle(tape, skip)?;
        let at = out.frames();
        if lead > 0 {
            out.reserve(lead)?.rest()?;
        }
        if have > 0 {
            out.attach(tape, first, have)?;
        }
        if lead + have < len {
            out.reserve(len - lead - have)?.rest()?;
        }
        self.media = Arc::new(out.finish()?);
        self.lane.has_appended_audio = true;
        Ok(at)
    }
    /// Lay a pass over a clip that it touches. The clip grows to hold it.
    fn admit(&mut self, c: &mut Clip, pass: &Pass) -> Result<(u64, u64)> {
        self.stack(c)?;
        let keys = self.takes_notes();
        let bpm = if keys { self.sequence()?.bpm } else { Bpm::MIN };
        let events = c.reel.is_some();
        let t = c.takes.as_ref().context("This clip has no takes")?;
        // Where the comp begins on the timeline.
        let zero = c.start as i64 - (c.offset as i64 - t.at as i64);
        if events && (t.at as i64) < zero - pass.start as i64 {
            c.lead_in(zero.saturating_sub_unsigned(pass.start) as u64);
        }
        let mut t = c.takes.take().context("This clip has no takes")?;
        t.remember();
        let a = pass.start as i64 - zero;
        let before = (-a).max(0) as u64;
        let after = (a + pass.len as i64 - t.len as i64).max(0) as u64;
        t.grow(before, after, if keys { ticks(before, bpm) } else { 0 });
        if events {
            // The content stays where it is, and the comp starts ahead of it.
            t.at -= before;
        }
        let at = (a + before as i64) as u64;
        let mut take = pass.take.clone();
        (take.start, take.len) = (at, pass.len);
        for p in take.lines.iter_mut().flat_map(|c| &mut c.points) {
            p.at += at;
        }
        if keys {
            let (lead, end) = (ticks(at, bpm), ticks(at + pass.len, bpm));
            take.notes.iter_mut().for_each(|n| n.tick += lead);
            if pass.over {
                take.notes.extend(self.written_notes(&t, (lead, end))?);
                take.notes.sort_unstable();
                take.notes
                    .dedup_by(|b, a| (a.tick, a.key) == (b.tick, b.key));
            }
        }
        t.add(take)?;
        // The clip shows at least what was recorded.
        let left = zero - before as i64;
        let start = (c.start as i64).min(pass.start as i64);
        let end = (c.end() as i64).max((pass.start + pass.len) as i64);
        if start < c.start as i64 {
            c.fade_in = None;
        }
        if end > c.end() as i64 {
            c.fade_out = None;
        }
        // Whatever is anchored to the source goes with it.
        if !events {
            c.moved(before as i64);
        }
        c.start = start.max(0) as u64;
        c.offset = (t.at as i64 + start - left).max(0) as u64;
        c.len = (end - start) as u64;
        c.takes = Some(t);
        Ok((at, at + pass.len))
    }
    /// What a comp plays now between two of its ticks, for overdubs.
    fn written_notes(&self, t: &Takes, (from, to): (u32, u32)) -> Result<Vec<Note>> {
        let seq = self.sequence()?;
        let base = seq.tick_at(t.at, self.lane.swing).round() as u32;
        let (was, shift) = t.grown.unwrap_or((t.len, 0));
        // Ticks of the grown comp against those of its old place.
        let (a, b) = (from.max(shift), to.min(shift + ticks(was, seq.bpm)));
        if a >= b {
            return Ok(vec![]);
        }
        let notes = seq.part(base + a - shift, base + b - shift).into_iter();
        Ok(notes
            .map(|n| Note {
                tick: n.tick + a,
                ..n
            })
            .collect())
    }
}
/// Ranges of media after another one was cut out of it.
fn relocated(mut all: Vec<(u64, u64)>, gone: Option<(u64, u64)>) -> Vec<(u64, u64)> {
    if let Some((a, b)) = gone {
        for r in all.iter_mut().filter(|r| r.0 >= b) {
            *r = (r.0 - (b - a), r.1 - (b - a));
        }
    }
    all
}
/// The notes of a comp with ticks from its start, where only the takes between
/// some frames are written again. `old` says where on the tape it was, how long
/// in ticks, and how many have been put before it since.
fn rewritten(
    t: &Takes,
    seq: &Sequence,
    (old, was, shift): (u32, u32, u32),
    changed: &[(u64, u64)],
) -> Vec<Note> {
    let tick = |f: u64| ticks(f, seq.bpm);
    let size = tick(t.len).max(1);
    // The comp as it is, with edits that were made in the piano roll.
    let mut notes = seq.part(old, old + was);
    notes.iter_mut().for_each(|n| n.tick += shift);
    let all = [(0, t.len)];
    for &(a, b) in if was == 0 { &all[..] } else { changed } {
        let (ta, tb) = (tick(a), tick(b).min(size));
        // What was struck here goes, and what rings into it ends.
        notes.retain(|n| n.tick < ta || n.tick >= tb);
        for n in notes.iter_mut().filter(|n| n.tick < ta) {
            clip_note(n, ta);
        }
        for (from, to, take) in t.regions() {
            let (from, to) = (from.max(a), to.min(b));
            let Some(take) = take.filter(|_| from < to) else {
                continue;
            };
            let (from, to) = (tick(from), tick(to).min(size));
            let own = t.takes[take].notes.iter();
            notes.extend(own.filter(|n| (from..to).contains(&n.tick)).map(|n| {
                let mut n = *n;
                clip_note(&mut n, to);
                n
            }));
        }
    }
    notes
}
fn clip_note(n: &mut Note, end: u32) {
    if n.tick + n.len > end {
        let len = end.saturating_sub(n.tick).max(1);
        n.expression = Expression::part(n.expression, 0., len as f64 / n.len as f64);
        n.len = len;
    }
}

impl Session {
    /// Put recorded passes on a track, in order. Every clip that a pass touches
    /// keeps its part as another take, and grows over free time beside it. Time
    /// without a clip gets one. Returns the clips that were recorded into.
    ///
    /// Notes go into clips of notes and audio goes into clips of audio, which
    /// may lie at the same place.
    pub fn lay_passes(&mut self, track: usize, passes: &[Pass]) -> Result<Vec<usize>> {
        let t = self.tracks.get(track).context("Choose a track")?;
        if !passes.iter().all(|p| t.only(p.kind())) {
            return self.lay_kinds(track, passes);
        }
        if self.winds(track) {
            return self.straight(track, |s, to| {
                let all: Vec<Pass> = passes.iter().map(|p| p.placed(to)).collect();
                s.lay_passes(0, &all)
            });
        }
        let mut t = self.tracks.get(track).context("Choose a track")?.clone();
        let keys = t.takes_notes();
        let bpm = if keys { t.sequence()?.bpm } else { Bpm::MIN };
        t.lane.clips.retain(|c| !c.is_blank());
        // Every repeat of a clip may get other notes now.
        for j in 0..t.lane.clips.len() {
            let c = &t.lane.clips[j];
            let hit = |p: &Pass| p.len > 0 && meet((c.start, c.end()), (p.start, p.start + p.len));
            if c.heard() && passes.iter().any(hit) {
                t.write_out(Place::Clip(j))?;
            }
        }
        // Clips by a number of their own, as their order changes on the way.
        let mut clips: Vec<(usize, Clip)> = std::mem::take(&mut t.lane.clips)
            .into_iter()
            .enumerate()
            .collect();
        let mut fresh = clips.len();
        let mut changed: Vec<(usize, Vec<(u64, u64)>)> = vec![];
        for pass in passes.iter().filter(|p| p.len > 0) {
            ensure!(
                pass.start + pass.len <= MAX_FRAMES,
                "The recording goes past the end of the timeline"
            );
            let (from, to) = (pass.start, pass.start + pass.len);
            let mut hit: Vec<(u64, usize)> = clips
                .iter()
                .filter(|(_, c)| c.heard() && meet((c.start, c.end()), (from, to)))
                .map(|(id, c)| (c.start, *id))
                .collect();
            hit.sort_unstable();
            if hit.is_empty() {
                let c = self.fresh_clip(&t, &clips, pass, false)?;
                clips.push((fresh, c.0));
                changed.push((fresh, vec![(0, c.1)]));
                fresh += 1;
                continue;
            }
            for k in 0..hit.len() {
                let (start, id) = hit[k];
                let a = if k == 0 { from } else { start.max(from) };
                let b = hit.get(k + 1).map_or(to, |n| n.0.min(to));
                if a >= b {
                    continue;
                }
                let part = pass.part(a, b, bpm);
                let c = clips.iter_mut().find(|c| c.0 == id);
                let c = &mut c.context("Missing clip")?.1;
                let range = t.admit(c, &part)?;
                match changed.iter_mut().find(|x| x.0 == id) {
                    // It may have grown at the front, so all of it is written.
                    Some(x) => x.1 = vec![(0, u64::MAX)],
                    None => changed.push((id, vec![range])),
                }
            }
        }
        clips.sort_by_key(|(id, c)| (c.start, *id));
        t.lane.clips = clips.iter().map(|c| c.1.clone()).collect();
        let place = |id: usize| clips.iter().position(|c| c.0 == id);
        for (id, ranges) in &changed {
            let j = place(*id).context("Missing clip")?;
            let len = t.lane.clips[j].takes.as_ref().map_or(0, |t| t.len);
            let ranges: Vec<_> = ranges.iter().map(|r| (r.0, r.1.min(len))).collect();
            let renders = t.renders(Place::Clip(j));
            let gone = t.compose(Place::Clip(j), &ranges)?;
            t.forget(relocated(renders, gone))?;
        }
        t.lane.settle_clips();
        let mut out: Vec<usize> = changed.iter().filter_map(|c| place(c.0)).collect();
        out.sort_unstable();
        self.tracks[track] = t;
        Ok(out)
    }
    fn lay_kinds(&mut self, track: usize, passes: &[Pass]) -> Result<Vec<usize>> {
        let mut next = self.clone();
        let mut done = vec![];
        for kind in Kind::ALL {
            let own: Vec<Pass> = passes.iter().filter(|p| p.kind() == kind).cloned().collect();
            if !own.is_empty() {
                let laid = next.on_half(track, kind, |s| s.lay_passes(track, &own))?;
                done.extend(laid.into_iter().map(|n| (kind, n)));
            }
        }
        *self = next;
        let lane = &self.tracks[track].lane;
        let mut out: Vec<usize> = done.iter().filter_map(|d| lane.nth(d.0, d.1)).collect();
        out.sort_unstable();
        Ok(out)
    }
    /// A clip for a pass over empty time. Clips of notes begin on a bar and
    /// last whole ones, where there is room for that. Returns the clip and the
    /// length of its comp.
    fn fresh_clip(
        &self,
        t: &Track,
        all: &[(usize, Clip)],
        pass: &Pass,
        exact: bool,
    ) -> Result<(Clip, u64)> {
        let (from, to) = (pass.start, pass.start + pass.len);
        let mut take = pass.take.clone();
        take.name = match take.name.is_empty() {
            true => say("Take 1").into(),
            false => take.name,
        };
        if !t.takes_notes() {
            (take.start, take.len) = (0, pass.len);
            let at = take.from.context("Missing audio of a take")?;
            let c = Clip {
                start: from,
                offset: at,
                len: pass.len,
                takes: Some(Box::new(Takes::of(at, pass.len, take))),
                ..Clip::default()
            };
            return Ok((c, pass.len));
        }
        let bpm = t.sequence()?.bpm;
        let heard = || all.iter().map(|c| &c.1).filter(|c| c.heard());
        let before = heard().map(Clip::end).filter(|e| *e <= from).max();
        let after = heard().map(|c| c.start).filter(|s| *s >= to).min();
        let map = self.sections();
        let first = tempo::last_line(&map, from, Section::measure);
        let (mut start, mut end) = (from, to);
        if !exact {
            start = first.max(before.unwrap_or(0));
            let mut line = first;
            while line + 1 < to || line <= first {
                line = tempo::next_line(&map, line, Section::measure);
            }
            end = line.max(to);
            end = end.min(after.unwrap_or(u64::MAX)).min(MAX_FRAMES);
        }
        let len = end - start;
        let lead = ticks(from - start, bpm);
        take.notes.iter_mut().for_each(|n| n.tick += lead);
        for p in take.lines.iter_mut().flat_map(|c| &mut c.points) {
            p.at += from - start;
        }
        (take.start, take.len) = (0, len);
        // It is given a place among the notes when it is written.
        let seq = t.sequence()?;
        let mut takes = Takes::of(seq.frames(), len, take);
        takes.at = seq.frames();
        let off = ticks(start - first.min(start), bpm) % PAIR;
        takes.grown = Some((0, (PAIR - off) % PAIR));
        let c = Clip {
            start,
            offset: takes.at,
            len,
            takes: Some(Box::new(takes)),
            ..Clip::default()
        };
        Ok((c, len))
    }
    /// Put recorded passes into a slot, over the clip that it may have. They
    /// count from the start of the slot's clip.
    /// `tidy` takes audio that nothing plays any more out of the media, which
    /// an engine that plays the slots has to be told about. A slot holds one
    /// clip: notes take the place of audio that was there, and the reverse.
    pub fn lay_in_slot(
        &mut self,
        track: usize,
        slot: usize,
        passes: &[Pass],
        tidy: bool,
    ) -> Result<()> {
        self.lay_rounds(track, slot, passes, None, tidy)
    }
    /// The same for the rounds of one recording. None of them joins the others,
    /// and the one at `plays` sounds throughout, in place of the last.
    pub fn lay_rounds(
        &mut self,
        track: usize,
        slot: usize,
        passes: &[Pass],
        plays: Option<usize>,
        tidy: bool,
    ) -> Result<()> {
        let kind = passes.first().context("Nothing was recorded")?.kind();
        ensure!(
            passes.iter().all(|p| p.kind() == kind),
            "A slot takes notes or audio, not both at once"
        );
        let t = self.tracks.get(track).context("Choose a track")?;
        if !t.only(kind) {
            let at = (kind, Place::Slot(slot));
            return self.at_half(track, at, |s, _| s.lay_rounds(track, slot, passes, plays, tidy));
        }
        if self.winds(track) {
            // Slots are at one tempo, but the notes are shared with the clips.
            return self.straight(track, |s, _| s.lay_rounds(0, slot, passes, plays, tidy));
        }
        let count = self.scene_count().max(slot + 1);
        ensure!(count <= launcher::MAX_SCENES, "Choose a slot");
        let mut t = self.tracks.get(track).context("Choose a track")?.clone();
        let mut ranges = vec![];
        let mut now = t.lane.slot(slot).cloned();
        for pass in passes.iter().filter(|p| p.len > 0) {
            now = Some(match now {
                Some(mut c) => {
                    let start = std::mem::take(&mut c.start);
                    ranges.push(t.admit(&mut c, pass)?);
                    c.start = start;
                    c
                }
                None => {
                    let c = self.fresh_clip(&t, &[], pass, true)?;
                    ranges.push((0, c.1));
                    c.0
                }
            });
        }
        let mut clip = now.context("Nothing was recorded")?;
        if let (Some(k), Some(t)) = (plays, &mut clip.takes) {
            let k = (t.takes.len() + k).checked_sub(ranges.len());
            t.choose(0, t.len, Some(k.context("Choose one of the takes")?))?;
        }
        let swept = self.sweep(launcher::Rail::Track(track), slot).is_some();
        ensure!(!swept, "This slot has an automation clip");
        let all: Vec<Option<Clip>> = {
            let lane = &t.lane;
            let old = |j: usize| lane.slot(j).cloned();
            (0..count).map(old).collect()
        };
        let slots = t.lane.slots.insert(all);
        slots[slot] = Some(clip);
        if ranges.len() > 1 {
            ranges = vec![(0, u64::MAX)];
        }
        let len = slots[slot].as_ref().and_then(|c| c.takes.as_ref());
        let len = len.map_or(0, |t| t.len);
        ranges.iter_mut().for_each(|r| r.1 = r.1.min(len));
        t.rewrite(Place::Slot(slot), &ranges, tidy)?;
        self.tracks[track] = t;
        Ok(())
    }

    // -------------------------------------------------------------- comping

    pub fn takes(&self, track: usize, p: Place) -> Result<&Takes> {
        let t = self.tracks.get(track).context("Select a clip")?;
        t.lane.at_place(p).context("Select a clip")?.comp()
    }
    /// Change the takes or the comp of a clip and write it again. `edit` gives
    /// the frames that may sound different.
    pub fn edit_takes(
        &mut self,
        track: usize,
        p: Place,
        edit: impl FnOnce(&mut Takes) -> Result<Vec<(u64, u64)>>,
    ) -> Result<()> {
        if let Some(at) = self.halved(track, p) {
            return self.at_half(track, at, |s, p| s.edit_takes(track, p, edit));
        }
        self.takes(track, p)?;
        if self.winds(track) {
            return self.straight_takes(track, p, edit, Track::resume, |t, p, changed| {
                t.compose(p, changed).map(|_| ())
            });
        }
        let mut t = self.tracks[track].clone();
        t.resume(p)?;
        let c = t.lane.at_place_mut(p).context("Select a clip")?;
        let takes = c.takes.as_mut().context("This clip has no takes")?;
        takes.remember();
        let changed = edit(takes)?;
        let renders = t.renders(p);
        let gone = t.compose(p, &changed)?;
        t.forget(relocated(renders, gone))?;
        self.tracks[track] = t;
        Ok(())
    }
    /// Keep what the comp plays and let go of its takes. Audio that is chosen
    /// stays as events. Takes of notes stay below what was written, until they
    /// are removed.
    pub fn flatten_takes(&mut self, track: usize, p: Place) -> Result<()> {
        if let Some(at) = self.halved(track, p) {
            return self.at_half(track, at, |s, p| s.flatten_takes(track, p));
        }
        let t = self.takes(track, p)?;
        ensure!(!t.flat, "This comp is written out already");
        if !self.tracks[track].takes_notes() {
            return self.drop_takes(track, p);
        }
        let mut t = self.tracks[track].clone();
        let c = t.lane.at_place_mut(p).context("Select a clip")?;
        c.takes.as_mut().context("This clip has no takes")?.flat = true;
        self.tracks[track] = t;
        Ok(())
    }
    /// Let go of the takes. The clip goes on playing what it does.
    pub fn drop_takes(&mut self, track: usize, p: Place) -> Result<()> {
        if let Some(at) = self.halved(track, p) {
            return self.at_half(track, at, |s, p| s.drop_takes(track, p));
        }
        let mut t = self.tracks.get(track).context("Select a clip")?.clone();
        let old = t.leave_takes(p)?;
        t.reclaim(old.iter())?;
        self.tracks[track] = t;
        Ok(())
    }
    /// Remove one take, and its audio if nothing else plays it.
    pub fn remove_take(&mut self, track: usize, p: Place, k: usize) -> Result<()> {
        if let Some(at) = self.halved(track, p) {
            return self.at_half(track, at, |s, p| s.remove_take(track, p, k));
        }
        self.takes(track, p)?;
        if self.winds(track) {
            return self.straight(track, |s, _| s.remove_take(0, p, k));
        }
        let mut t = self.tracks[track].clone();
        let c = t.lane.at_place_mut(p).context("Select a clip")?;
        let takes = c.takes.as_mut().context("This clip has no takes")?;
        let mut gone = takes
            .takes
            .get(k)
            .context("Choose one of the takes")?
            .clone();
        let heard: Vec<_> = takes.regions().filter(|r| r.2 == Some(k)).collect();
        takes.remember();
        takes.remove(k)?;
        let flat = takes.flat;
        let mut renders = t.renders(p);
        t.renumber(p, k);
        if !heard.is_empty() && !flat {
            let changed: Vec<_> = heard.iter().map(|r| (r.0, r.1)).collect();
            let cut = t.compose(p, &changed)?;
            renders = relocated(renders, cut);
            if let Some((a, b)) = cut.filter(|c| gone.from >= Some(c.1)) {
                gone.from = gone.from.map(|f| f - (b - a));
            }
        } else {
            if let Some(t) = t.lane.at_place_mut(p).and_then(|c| c.takes.as_mut()) {
                t.was = None;
            }
            t.relink(p);
        }
        // What was imported may still be wanted: only recordings go.
        renders.extend(gone.range().filter(|_| !gone.file.is_empty()));
        t.forget(renders)?;
        self.tracks[track] = t;
        Ok(())
    }
    /// Places inside a comp where a take could change: bar lines, or where a
    /// take has its onsets.
    pub fn comp_cuts(
        &self,
        track: usize,
        p: Place,
        take: Option<usize>,
        cut: Cut,
        progress: &Progress,
    ) -> Result<Vec<u64>> {
        if let Some((s, p)) = self.aside(track, p)? {
            return s.comp_cuts(track, p, take, cut, progress);
        }
        let takes = self.takes(track, p)?;
        let t = &self.tracks[track];
        let c = t.lane.at_place(p).context("Select a clip")?;
        let zero = c.start as i64 - (c.offset as i64 - takes.at as i64);
        let within = |at: i64| (at > 0 && (at as u64) < takes.len).then_some(at as u64);
        if let (Cut::Onsets, Some(take)) = (cut, take.and_then(|k| takes.takes.get(k))) {
            if t.takes_notes() {
                let bpm = t.sequence()?.bpm;
                let place = |n: &Note| c.comp_frame(bpm, t.lane.swing, takes.at, n.tick);
                let mut at: Vec<u64> = match c.flow {
                    Some(_) => take.notes.iter().map(place).collect(),
                    None => take.notes.iter().map(|n| frames(n.tick, bpm)).collect(),
                };
                at.dedup_by(|b, a| *b < *a + 1200);
                return Ok(at.into_iter().filter(|a| *a > 0).collect());
            }
            let range = take.range().context("Missing audio of a take")?;
            let found = onsets::analyze(&t.media, range, progress)?.onsets(50);
            let found = found.into_iter().filter(|f| *f >= range.0);
            return Ok(found
                .filter_map(|f| within((f - range.0 + take.start) as i64))
                .collect());
        }
        let Cut::Grid(beats) = cut else {
            bail!("Choose a take first");
        };
        let map = self.sections();
        let step = |s: &Section| if beats > 0. { beats } else { s.measure() };
        let mut out = vec![];
        let mut at = tempo::last_line(&map, zero.max(0) as u64, step);
        while (at as i64) < zero + takes.len as i64 && out.len() <= MAX_REGIONS {
            out.extend(within(at as i64 - zero));
            at = tempo::next_line(&map, at, step);
        }
        Ok(out)
    }
    /// Move the notes of the last take to a grid, in the take and where it is
    /// heard. Their lengths stay.
    pub fn quantize_take(&mut self, track: usize, p: Place, grid: u32) -> Result<()> {
        self.quantize_last(track, p, grid, 1)
    }
    /// The same for the last few takes.
    pub fn quantize_last(&mut self, track: usize, p: Place, grid: u32, n: usize) -> Result<()> {
        if let Some(at) = self.halved(track, p) {
            return self.at_half(track, at, |s, p| s.quantize_last(track, p, grid, n));
        }
        let t = self.tracks.get(track).context("Choose a track")?;
        ensure!(t.takes_notes(), "Select takes of notes");
        if self.winds(track) {
            return self.straight(track, |s, _| s.quantize_last(0, p, grid, n));
        }
        let seq = t.sequence()?;
        let c = t.lane.at_place(p).context("Select a clip")?;
        let takes = c.comp()?;
        // Lines are those of the bar, wherever the clip begins.
        let zero = c.start as i64 - (c.offset as i64 - takes.at as i64);
        let s = self.section(zero.max(0) as u64);
        let rest = (s.lead + s.gone(zero as f64)).rem_euclid(s.measure());
        let bpm = (seq.bpm.f64(), s.bpm_at(zero.max(0) as u64).f64());
        let phase = (rest * bpm.0 / bpm.1 * PPQ as f64).round() as u32;
        self.edit_takes(track, p, |t| {
            let end = ticks(t.len, seq.bpm);
            let first = t.takes.len().saturating_sub(n);
            for take in &mut t.takes[first..] {
                for n in &mut take.notes {
                    let at = n.tick + phase;
                    let line = (at + grid / 2) / grid * grid;
                    let to = line.saturating_sub(phase);
                    n.tick = if to < end { to } else { n.tick };
                    clip_note(n, end);
                }
                take.notes.sort_unstable();
                take.notes
                    .dedup_by(|b, a| (a.tick, a.key) == (b.tick, b.key));
            }
            let heard = t.regions().filter(|r| r.2 >= Some(first));
            Ok(heard.map(|r| (r.0, r.1)).collect())
        })
    }
    /// The identity of a track, for others that record its output.
    pub fn track_id(&mut self, track: usize) -> Result<u16> {
        match routing::track_key(self, track)? {
            Key::Track(id) => Ok(id),
            _ => bail!("Choose a track"),
        }
    }
}
impl Pass {
    /// This pass on a timeline where everything is elsewhere.
    fn placed(&self, to: &dyn Fn(u64) -> u64) -> Self {
        let mut out = self.clone();
        let start = to(self.start);
        out.start = start;
        out.len = (to(self.start + self.len) - start).max(1);
        for p in out.take.lines.iter_mut().flat_map(|c| &mut c.points) {
            p.at = to(self.start + p.at) - start;
        }
        out
    }
    /// The part of a pass between two frames of the timeline.
    fn part(&self, a: u64, b: u64, bpm: Bpm) -> Self {
        let skip = a - self.start;
        let mut take = self.take.clone();
        take.from = take.from.map(|f| f + skip);
        let (from, to) = (ticks(skip, bpm), ticks(b - self.start, bpm));
        take.notes.retain(|n| (from..to).contains(&n.tick));
        for n in &mut take.notes {
            clip_note(n, to);
            n.tick -= from;
        }
        for c in &mut take.lines {
            c.points.retain(|p| (skip..b - self.start).contains(&p.at));
            c.points.iter_mut().for_each(|p| p.at -= skip);
        }
        take.lines.retain(|c| !c.points.is_empty());
        Self {
            start: a,
            len: b - a,
            take,
            over: self.over,
        }
    }
}
impl Track {
    /// `graft` for a clip with takes: they come along, with their audio. None
    /// if there is nothing special about it.
    pub(super) fn graft_takes(&mut self, from: &Track, c: &Clip) -> Result<Option<Clip>> {
        let Some(old) = c.takes.as_deref() else {
            return Ok(None);
        };
        let keys = from.takes_notes();
        let inside = c.offset >= old.at && c.offset + c.len <= old.at + old.len;
        if Arc::ptr_eq(&self.media, &from.media) {
            return Ok(None);
        }
        if !inside || c.elastic_bounds().is_some() || keys != self.takes_notes() {
            // It sounds like none of its takes any more, so they stay behind.
            let bare = Clip {
                takes: None,
                ..c.clone()
            };
            return self.graft(from, &bare).map(Some);
        }
        if !keys && transfer::equal(&self.media, &from.media, 0, old.reach()) {
            // A copy on its own track, which holds all of this already.
            return Ok(Some(c.clone().unprinted()));
        }
        let whole = Clip {
            offset: old.at,
            len: old.len,
            ..Clip::default()
        };
        let there = self.graft(from, &whole)?;
        let ratio = match keys {
            true => from.sequence()?.bpm.f64() / self.sequence()?.bpm.f64(),
            false => 1.,
        };
        let scale = |x: u64| (x as f64 * ratio).round() as u64;
        let mut new = old.clone();
        (new.at, new.len) = (there.offset, there.len);
        new.comp.iter_mut().for_each(|r| r.from = scale(r.from));
        new.comp.dedup_by_key(|r| r.from);
        new.comp.retain(|r| r.from < there.len);
        let mut reader = from.media.reader()?;
        for t in &mut new.takes {
            t.start = scale(t.start).min(there.len - 1);
            t.len = scale(t.len).min(there.len - t.start).max(1);
            for p in t.lines.iter_mut().flat_map(|c| &mut c.points) {
                p.at = scale(p.at);
            }
            let Some(at) = t.from else { continue };
            t.from = Some(if at >= old.at && at + t.len <= old.at + old.len {
                // It is part of the comp that came along.
                at - old.at + there.offset
            } else {
                let new = self.append_audio(t.len, |k, out| reader.read(at + k, out))?;
                let to = Arc::get_mut(&mut self.media).context("This audio is in use")?;
                to.bring(&from.media, (at, at + t.len), new);
                new
            });
        }
        let mut clip = c.clone().unprinted();
        let base = there.offset + scale(c.offset - old.at);
        clip.len = scale(c.len).clamp(1, there.offset + there.len - base);
        clip.moved(base as i64 - c.offset as i64);
        if ratio != 1. {
            (clip.fade_in, clip.fade_out) = (None, None);
            clip.set_cue(|c| {
                c.loop_start = scale(c.loop_start);
                c.loop_len = scale(c.loop_len);
                c.entry = scale(c.entry);
            });
            clip.follow(c, |at| base + scale(at));
        }
        clip.offset = base;
        clip.elastic = None;
        clip.takes = Some(Box::new(new));
        Ok(Some(clip))
    }
}
/// The takes of a clip whose offset is another one now, in media of `whole`
/// frames.
pub(super) fn shifted(c: &Clip, offset: u64, whole: u64) -> Option<Box<Takes>> {
    let mut t = c.takes.clone()?;
    let by = offset as i64 - c.offset as i64;
    let ours = t.takes.iter_mut().filter_map(|k| k.from.as_mut());
    for x in ours.chain([&mut t.at]) {
        *x = (*x as i64 + by).max(0) as u64;
    }
    t.valid(whole).then_some(t)
}
/// Look after references to tracks and buses when tracks are put elsewhere.
pub(super) fn relisten(
    s: &mut Setup,
    track: impl Fn(u16) -> Option<u16>,
    bus: impl Fn(u16) -> Option<u16>,
) {
    s.input = match s.input {
        Input::Track(id) => track(id).map_or(Input::default(), Input::Track),
        Input::Bus(id) => bus(id).map_or(Input::default(), Input::Bus),
        other => other,
    };
}

#[cfg(test)]
#[path = "takes/tests.rs"]
mod tests;
