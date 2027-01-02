// SPDX-License-Identifier: GPL-3.0-or-later
//! Several events of audio in one clip.
//!
//! A clip of audio that nobody has cut up plays one stretch of its track's tape,
//! as it always did. The first edit of its events gives it a `Reel`: a list of
//! events on a timeline of its own, the *content* of the clip. From then on
//! `Clip::offset`, its fades, its envelope, its automation, its brace and the
//! place of its takes count frames of that content instead of frames of the
//! tape. The clip looks at its content as a window does: it may show less, and
//! where it shows more there is silence. Its own gain, pan and fades act on all
//! of its events together.
//!
//! An event is itself a plain clip, whose `start` counts content frames. So it
//! has a region of the tape, a gain, a pan, shaped fades, a stretch with warp
//! markers and a pitch, may be reversed or muted, and everything that works on a
//! clip works on it. What only events have is in its `Tag`, which also says that
//! it is one: then its curves of gain and pan are its own, and not automation of
//! the track. Events may lie on each other and then sound together.
//!
//! What repeats is a stretch of the content. Content frames count on through
//! the rounds as if these had been written out, as those of notes do.
//!
//! Linked clips have the same number in their reels and the same list. An edit
//! of one is an edit of all of them. Copies that are not linked only share the
//! memory, until one of them is changed.
//!
//! `Track::laid` gives every event as a plain stretch, which knows the clip it
//! is from through its `Over`. A launched clip plays its reel directly. Both go
//! through `Reel::each`, the one place that knows which event sounds when.
use super::*;
mod carry;
mod edit;
mod operators;
mod outline;
mod shape;
mod spread;
mod whole;
pub(super) use carry::{merged, renders};
pub use edit::*;
pub use operators::*;
pub use shape::*;
use crate::audio::automation::{self, Param, Point};
use carried::Carry;
use notefx::Operators;

/// Most events of one clip.
pub const MAX_EVENTS: usize = 65_536;
/// Content ahead of a clip that gets its first events, so that it can grow and
/// its events can move to the left. The first frame of the tape is here.
pub const LEAD: u64 = RATE as u64 * 3600;
/// Shortest stretch that repeats.
pub const LEAST: u64 = 256;
const MILLION: u128 = 1_000_000;

/// What a clip that is an event has besides.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tag {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Zero is the colour of its clip.
    #[serde(skip_serializing_if = "is_zero")]
    pub color: u32,
    /// The take it was chosen from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onsets: Option<Box<Onsets>>,
    /// When it plays, and how often. See `events/operators.rs`.
    #[serde(skip_serializing_if = "Operators::is_default")]
    pub ops: Operators,
    /// What random choices know it by in its clip, if it has operators. Zero
    /// is none yet.
    #[serde(skip_serializing_if = "is_zero")]
    pub number: u32,
    /// Curves that move settings of the track. See `session/carried.rs`.
    #[serde(skip_serializing_if = "Carry::is_empty")]
    pub carry: Carry,
    /// Frames of the event that lie ahead of one of the stretches that a clip is
    /// laid out in, where it carries curves. Never kept.
    #[serde(skip)]
    pub gone: u64,
}
fn is_zero<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

/// Onsets of an event: how strong they have to be, and what was changed by hand.
/// All of them media frames of the original audio.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Onsets {
    /// 0 to 100. More finds more.
    pub sense: u8,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<u64>,
}

/// The events of a clip in order of their start. It never changes: an edit
/// makes another one, so copies cost nothing.
#[derive(Clone, Default)]
pub struct List(Arc<Inner>);
#[derive(Default)]
struct Inner {
    events: Vec<Clip>,
    /// Where the last of the events up to each one is over.
    reach: Vec<u64>,
    /// Some of them have operators, or carry curves.
    acting: bool,
    carrying: bool,
}
impl List {
    pub fn new(mut events: Vec<Clip>) -> Self {
        events.sort_by_key(|e| e.start);
        let acting = operators::number(&mut events);
        let carrying = events.iter().any(|e| !e.carry().is_empty());
        let mut end = 0;
        let reach = events
            .iter()
            .map(|e| {
                end = e.end().max(end);
                end
            })
            .collect();
        Self(Arc::new(Inner {
            events,
            reach,
            acting,
            carrying,
        }))
    }
    /// The events that touch a stretch of the content, with others among them.
    fn near(&self, from: u64, to: u64) -> std::ops::Range<usize> {
        let first = self.0.reach.partition_point(|end| *end <= from);
        let last = self.0.events.partition_point(|e| e.start < to);
        first..last.max(first)
    }
    /// Where the last event is over.
    pub fn end(&self) -> u64 {
        self.0.reach.last().copied().unwrap_or(0)
    }
    /// What tells it from every other list, as long as it is there.
    pub(super) fn id(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
    /// The same events with other frames, in the same order.
    pub(super) fn each(&self, f: impl FnMut(&Clip) -> Clip) -> Self {
        let events: Vec<Clip> = self.0.events.iter().map(f).collect();
        let ends = events.iter().scan(0, |end, e| {
            *end = e.end().max(*end);
            Some(*end)
        });
        Self(Arc::new(Inner {
            reach: ends.collect(),
            acting: self.0.acting,
            carrying: self.0.carrying,
            events,
        }))
    }
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl std::ops::Deref for List {
    type Target = [Clip];
    fn deref(&self) -> &[Clip] {
        &self.0.events
    }
}
impl PartialEq for List {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || self.0.events == other.0.events
    }
}
impl std::fmt::Debug for List {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.events.fmt(f)
    }
}
impl Serialize for List {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.events.serialize(s)
    }
}
impl<'de> Deserialize<'de> for List {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::new(Vec::deserialize(d)?))
    }
}

/// The stretch of the content that repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub from: u64,
    pub len: u64,
    /// Millionths of a frame that every round is longer, where beats are no
    /// whole frames.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub part: u32,
}
impl Turn {
    /// A stretch of so many frames.
    pub fn of(from: u64, len: f64) -> Self {
        let all = (len.max(0.) * 1e6).round() as u64;
        Self {
            from,
            len: all / 1_000_000,
            part: (all % 1_000_000) as u32,
        }
    }
    pub fn frames(&self) -> f64 {
        self.len as f64 + self.part as f64 / 1e6
    }
    pub fn end(&self) -> u64 {
        self.from + self.len
    }
    /// The content frame where a round begins.
    pub fn begins(&self, round: u64) -> u64 {
        let all = self.len as u128 * MILLION + self.part as u128;
        self.from + (round as u128 * all / MILLION) as u64
    }
    /// The round that a content frame belongs to. Everything ahead of the
    /// second one is the first.
    pub fn round(&self, at: u64) -> u64 {
        let all = self.len as u128 * MILLION + self.part as u128;
        let guess = (at.saturating_sub(self.from) as u128 * MILLION / all) as u64;
        match self.begins(guess + 1) <= at {
            true => guess + 1,
            false => guess,
        }
    }
    fn valid(&self) -> bool {
        self.len >= LEAST && self.part < 1_000_000 && self.end() <= MAX_FRAMES * 2
    }
}

/// How a clip looks at its events.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reel {
    /// Clips with the same number are linked. Zero is none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub link: u32,
    /// Start of the random choices of its events. Linked clips and copies have
    /// the same.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Turn>,
    /// A file holds the list of linked clips once, with the first of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    list: Option<List>,
}

/// The clip that a stretch laid out by `Track::laid` is from: what it does to
/// everything in it. Never kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub host: Arc<Clip>,
    /// Content frames that the stretch is ahead of the media it plays.
    pub by: i64,
    /// The event it is, by position.
    pub event: usize,
}
impl Over {
    pub fn content(&self, frame: u64) -> u64 {
        (frame as i64 + self.by).max(0) as u64
    }
}

/// Part of an event as it sounds: from which content frame on, from which media
/// frame, and for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub event: usize,
    pub at: u64,
    pub offset: u64,
    pub len: u64,
    pub round: u64,
}

impl Reel {
    pub fn new(events: Vec<Clip>) -> Self {
        Self {
            list: Some(List::new(events)),
            ..Self::default()
        }
    }
    pub fn list(&self) -> &[Clip] {
        self.list.as_deref().unwrap_or(&[])
    }
    /// Where the last event is over.
    pub fn end(&self) -> u64 {
        self.list.as_ref().map_or(0, List::end)
    }
    /// Whether some of its events carry curves.
    pub fn carrying(&self) -> bool {
        self.list.as_ref().is_some_and(|l| l.0.carrying)
    }
    pub(super) fn set(&mut self, list: List) {
        self.list = Some(list);
    }
    pub(super) fn shared(&self) -> List {
        self.list.clone().unwrap_or_default()
    }
    /// What sounds between two content frames, in order of rounds and events.
    /// Takes nothing from the heap.
    pub fn each<E>(
        &self,
        (from, to): (u64, u64),
        mut f: impl FnMut(Piece) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(list) = &self.list else {
            return Ok(());
        };
        // Events between two frames that sound `by` further on.
        let parts = |(a, b): (u64, u64), by: u64, round: u64| {
            list.near(a, b).filter_map(move |event| {
                let e = &list[event];
                let (first, last) = (a.max(e.start), b.min(e.end()));
                (first < last).then(|| Piece {
                    event,
                    at: first + by,
                    offset: e.offset + first - e.start,
                    len: last - first,
                    round,
                })
            })
        };
        let Some(t) = self.repeat else {
            return parts((from, to), 0, 0).try_for_each(f);
        };
        let mut round = t.round(from);
        let mut at = from;
        while at < to {
            let (begins, next) = (t.begins(round), t.begins(round + 1));
            let by = begins - t.from;
            let end = next.min(to);
            let last = begins + t.len;
            if at < last {
                parts((at - by, end.min(last) - by), by, round).try_for_each(&mut f)?;
            }
            if end > last {
                // The odd frame that keeps rounds on the beat repeats the one
                // before it.
                let at = t.end() - 1;
                for p in parts((at, t.end()), by, round) {
                    f(Piece { at: last, ..p })?;
                }
            }
            (at, round) = (end, round + 1);
        }
        Ok(())
    }
    /// Frames of the timeline at which a clip with this reel starts over.
    pub fn turns(&self, c: &Clip, (a, b): (u64, u64), most: usize) -> Option<Vec<u64>> {
        let Some(t) = self.repeat else {
            return Some(vec![]);
        };
        let place = |x: u64| c.offset + x.clamp(c.start, c.end()) - c.start;
        let (first, last) = (t.round(place(a)), t.round(place(b)));
        if last - first > most as u64 {
            return None;
        }
        let starts = (first..=last).filter(|r| *r > 0).map(|r| t.begins(r));
        let inside = starts.filter(|x| *x > c.offset && *x < c.offset + c.len);
        Some(inside.map(|x| c.start + x - c.offset).collect())
    }
    /// The content frame that a round plays, for one of the unrolled content.
    pub fn fold(&self, at: u64) -> u64 {
        match self.repeat {
            Some(t) => {
                let round = t.round(at);
                let by = t.begins(round) - t.from;
                (at - by).min(if round > 0 || at >= t.from {
                    t.end() - 1
                } else {
                    at
                })
            }
            None => at,
        }
    }
}

impl Clip {
    /// The events of this clip, if it has any of its own.
    pub fn events(&self) -> Option<&[Clip]> {
        self.reel.as_ref().map(|r| r.list())
    }
    pub fn is_event(&self) -> bool {
        self.tag.is_some()
    }
    /// The event's curve of a parameter of its own.
    fn own_curve(&self, param: &Param) -> Option<&[Point]> {
        self.tag.as_ref()?;
        let c = self.curves.iter().find(|c| c.param == *param)?;
        (!c.points.is_empty()).then_some(&c.points)
    }
    /// Factor of its gain curve at a media frame.
    pub(super) fn lifted(&self, frame: u64) -> f32 {
        match self.own_curve(&Param::Gain) {
            Some(p) => automation::softened(p, frame).map_or(1., |v| v * 2.),
            None => 1.,
        }
    }
    /// Factors for the left and right channel at a media frame, with those of
    /// the clip that this is an event of.
    pub fn sides_at(&self, frame: u64) -> [f32; 2] {
        let mut out = self.level.sides();
        let mut also = |more: [f32; 2]| out = [out[0] * more[0], out[1] * more[1]];
        if let Some(p) = self.own_curve(&Param::Pan) {
            let pan = automation::softened(p, frame).map_or(0., |v| v * 2. - 1.);
            also([1. - pan.max(0.), 1. + pan.min(0.)]);
        }
        if let Some(o) = &self.over {
            also(o.host.sides_at(o.content(frame)));
        }
        out
    }
    /// Whether it sounds the same on both sides all the way.
    fn steady(&self) -> bool {
        let own = |c: &Clip| c.own_curve(&Param::Pan).is_none();
        own(self) && self.over.as_ref().is_none_or(|o| own(&o.host))
    }
    /// The part of `lay` that adds plain audio: media frames from `at` on, with
    /// their own gain and that of `host`, whose content they are `by` behind.
    /// `look` says what takes the place of its own gain and fades.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pour(
        &self,
        host: Option<(&Clip, i64)>,
        look: Look,
        media: &mut impl Frames,
        at: u64,
        out: &mut [f32],
        scratch: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) -> Result<()> {
        let input = &mut scratch[..out.len()];
        media.read(at, input)?;
        let content = |frame: u64, by: i64| (frame as i64 + by).max(0) as u64;
        let silent = self.silent || host.is_some_and(|h| h.0.silent);
        let gain = |frame: u64| match (silent, host) {
            (true, _) => 0.,
            (_, Some((h, by))) => self.shade_as(&look, frame) * h.shade(content(frame, by)),
            _ => self.shade_as(&look, frame),
        };
        let sides = |frame: u64| {
            let own = self.sides_at(frame);
            match host {
                Some((h, by)) => {
                    let also = h.sides_at(content(frame, by));
                    [own[0] * also[0], own[1] * also[1]]
                }
                None => own,
            }
        };
        let steady = self.steady().then(|| sides(at));
        for (i, (y, x)) in out
            .chunks_exact_mut(2)
            .zip(input.chunks_exact(2))
            .enumerate()
        {
            let frame = at + i as u64;
            let gain = shape(i as u64, gain(frame));
            let [left, right] = steady.unwrap_or_else(|| sides(frame));
            y[0] += x[0] * (gain * left);
            y[1] += x[1] * (gain * right);
        }
        Ok(())
    }
    /// Add what its events play from content frame `at` on.
    pub(super) fn lay_events(
        &self,
        reel: &Reel,
        media: &mut impl Frames,
        at: u64,
        out: &mut [f32],
        scratch: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) -> Result<()> {
        let end = at + out.len() as u64 / 2;
        reel.each((at, end), |p| {
            let first = p.at - at;
            let out = &mut out[first as usize * 2..(first + p.len) as usize * 2];
            let by = p.at as i64 - p.offset as i64;
            let e = &reel.list()[p.event];
            let look = Look::of(e);
            e.pour(Some((self, by)), look, media, p.offset, out, scratch, |i, g| {
                shape(first + i, g)
            })
        })
    }
    /// The same once their operators have been asked. A clip without any plays
    /// as ever.
    #[allow(clippy::too_many_arguments)]
    pub fn lay_heard(
        &self,
        pass: &Pass,
        media: &mut impl Frames,
        at: u64,
        out: &mut [f32],
        scratch: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) -> Result<()> {
        let Some(reel) = self.reel.as_ref().filter(|r| r.acting()) else {
            return self.lay(media, at, out, scratch, shape);
        };
        let end = at + out.len() as u64 / 2;
        reel.each_heard(pass, (at, end), |h| {
            let first = h.at - at;
            let out = &mut out[first as usize * 2..(first + h.len) as usize * 2];
            let by = h.at as i64 - h.offset as i64;
            let e = &reel.list()[h.event];
            e.pour(Some((self, by)), h.look, media, h.offset, out, scratch, |i, g| {
                shape(first + i, g)
            })
        })
    }
    /// What its events have to say about, without them.
    fn host(&self) -> Clip {
        Clip {
            reel: None,
            takes: None,
            curves: vec![],
            launch: None,
            brace: None,
            elastic: None,
            comment: String::new(),
            ..self.clone()
        }
    }
    /// Its events between two frames of the timeline as plain stretches there.
    /// None if there would be more than `most`.
    pub fn stretches(&self, (a, b): (u64, u64), most: usize) -> Option<Vec<Clip>> {
        let mut out = vec![];
        let Some(reel) = &self.reel else {
            return Some(vec![self.clone()]);
        };
        let (a, b) = (a.max(self.start), b.min(self.end()));
        if a >= b {
            return Some(out);
        }
        let place = |frame: u64| self.offset + frame - self.start;
        let plain = self.level.is_default()
            && self.fade_in.is_none()
            && self.fade_out.is_none()
            && self.blend.is_empty();
        let host = (!plain).then(|| Arc::new(self.host()));
        reel.each((place(a), place(b)), |p| {
            if out.len() == most {
                return Err(());
            }
            let e = &reel.list()[p.event];
            out.push(Clip {
                start: self.start + p.at - self.offset,
                offset: p.offset,
                len: p.len,
                silent: e.silent || self.silent,
                off: self.off,
                audio: self.audio,
                past: self.past,
                over: host.as_ref().map(|host| Over {
                    host: host.clone(),
                    by: p.at as i64 - p.offset as i64,
                    event: p.event,
                }),
                ..e.clone()
            });
            if p.offset > e.offset && !e.carry().is_empty() {
                let last = out.len() - 1;
                out[last].tag_mut().gone = p.offset - e.offset;
            }
            Ok(())
        })
        .ok()?;
        Some(out)
    }
    /// The plain stretches of audio that it needs: its events, or itself.
    pub fn pieces(&self) -> &[Clip] {
        match &self.reel {
            Some(r) => r.list(),
            None => std::slice::from_ref(self),
        }
    }
    /// Whether something in it repeats.
    pub fn loops(&self) -> bool {
        self.repeat().is_some() || self.reel.as_ref().is_some_and(|r| r.repeat.is_some())
    }
    /// The same clip with what it plays as its one event.
    pub fn opened(&self) -> Self {
        if self.reel.is_some() {
            return self.clone();
        }
        let mut c = self.clone();
        c.moved(LEAD as i64);
        if let Some(t) = &mut c.takes {
            t.at += LEAD;
        }
        let only = (self.takes.as_ref())
            .filter(|t| !t.flat && self.elastic.is_none())
            .and_then(|t| t.whole());
        let event = Clip {
            start: c.offset,
            offset: self.offset,
            len: self.len,
            elastic: c.elastic.take(),
            tag: Some(Box::new(Tag {
                take: only.map(|k| k as u16),
                ..Tag::default()
            })),
            ..Clip::default()
        };
        c.reel = Some(Box::new(Reel::new(vec![event])));
        c
    }
    /// Whether its events fit a tape of so many frames.
    pub(super) fn valid_reel(&self, frames: u64) -> bool {
        let Some(r) = &self.reel else {
            return self.tag.is_none();
        };
        self.elastic.is_none()
            && self.notes.is_none()
            && self.tag.is_none()
            && r.repeat.is_none_or(|t| t.valid())
            && r.list().len() <= MAX_EVENTS
            && r.list().iter().all(|e| e.valid_event(frames))
    }
    pub(super) fn valid_event(&self, frames: u64) -> bool {
        let Some(t) = &self.tag else {
            return false;
        };
        let bare = Self {
            start: self.start,
            offset: self.offset,
            len: self.len,
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            silent: self.silent,
            level: Default::default(),
            ..Self::default()
        };
        let only = Self {
            level: Default::default(),
            curves: vec![],
            elastic: None,
            tag: None,
            ..self.clone()
        };
        let known = |p: &Param| matches!(p, Param::Gain | Param::Pan);
        let names = |x: &str| x.chars().count() <= 200;
        let rising = |x: &[u64]| x.windows(2).all(|w| w[0] < w[1]);
        let mut fades = [self.fade_in, self.fade_out].into_iter().flatten();
        bare == only
            && self.len > 0
            && self.len <= frames
            && self.offset <= frames - self.len
            && self.start <= MAX_FRAMES * 2 - self.len
            && self.level.valid()
            && automation::valid(&self.curves)
            // They belong to the sound, which is the same every time.
            && self.curves.iter().all(|c| known(&c.param) && !automation::dice::diced(&c.points))
            && self.elastic.as_ref().is_none_or(|w| w.valid(self, frames))
            && fades.all(|(a, b)| a < b && b <= frames)
            && t.ops.valid_event()
            && !t.ops.mute
            && names(&t.name)
            && t.onsets.as_ref().is_none_or(|o| {
                o.sense <= 100 && rising(&o.added) && rising(&o.removed)
            })
    }
}

impl Lane {
    /// Every plain stretch of audio that something on this track plays or may
    /// play: its clips, those in slots, and the events of both.
    pub fn pieces(&self) -> impl Iterator<Item = &Clip> {
        self.all_clips().flat_map(|c| c.pieces())
    }
    /// Whether clips of it have events of their own.
    pub fn has_events(&self) -> bool {
        self.all_clips().any(|c| c.reel.is_some())
    }
    /// Whether events of theirs have operators.
    pub fn acting(&self) -> bool {
        self.all_clips().any(Clip::acting)
    }
    /// Change every plain stretch of audio on it.
    pub(super) fn each_piece(&mut self, mut f: impl FnMut(&mut Clip)) {
        // Lists that are shared stay so.
        let mut done: Vec<(List, List)> = vec![];
        for c in self.all_clips_mut() {
            let Some(r) = &mut c.reel else {
                f(c);
                continue;
            };
            let old = r.shared();
            if let Some(new) = done.iter().find(|d| d.0.is(&old)) {
                r.set(new.1.clone());
                continue;
            }
            let mut events = old.to_vec();
            events.iter_mut().for_each(&mut f);
            let new = List::new(events);
            r.set(new.clone());
            done.push((old, new));
        }
    }
    /// Leave out lists of linked clips that a file holds already.
    pub(super) fn thin(&mut self) {
        let mut known = std::collections::HashSet::new();
        for c in self.all_clips_mut() {
            if let Some(r) = c.reel.as_mut().filter(|r| r.link != 0) {
                if !known.insert(r.link) {
                    r.list = None;
                }
            }
        }
    }
    /// The opposite, after a file was read. False if clips are linked that
    /// have different events.
    pub(super) fn fill(&mut self) -> bool {
        let mut known: std::collections::HashMap<u32, List> = Default::default();
        for c in self.all_clips_mut() {
            let Some(r) = &mut c.reel else { continue };
            match (&r.list, known.get(&r.link).filter(|_| r.link != 0)) {
                (None, Some(list)) => r.list = Some(list.clone()),
                (None, None) => return false,
                (Some(own), Some(list)) if own != list => return false,
                (Some(own), _) => {
                    known.insert(r.link, own.clone());
                }
            }
        }
        true
    }
}

impl Track {
    /// The clips with their events as plain stretches, if there are any.
    pub(super) fn laid_events(&self, named: bool) -> Option<Vec<Clip>> {
        let clips = &self.lane.clips;
        if clips.iter().all(|c| c.reel.is_none()) {
            return None;
        }
        let mut out = Vec::with_capacity(clips.len());
        for c in clips {
            if c.reel.is_none() {
                out.push(c.clone());
                continue;
            }
            let first = out.len();
            out.extend(c.stretches((c.start, c.end()), usize::MAX)?);
            if named {
                out[first..].iter_mut().for_each(|x| x.called_like(c));
            }
        }
        if out.is_empty() {
            out.push(Clip::blank());
        }
        Some(out)
    }
}

impl Session {
    /// Whether some of its events have operators, which needs the newest form.
    pub(super) fn has_acts(&self) -> bool {
        self.tracks.iter().any(|t| t.lane.acting())
    }
    /// Whether it says anything that needs the third form of a project file.
    pub(super) fn has_events(&self) -> bool {
        self.tracks.iter().any(|t| t.lane.has_events())
    }
}

#[cfg(test)]
mod operator_tests;
#[cfg(test)]
pub(crate) mod sample;
#[cfg(test)]
mod tests;
