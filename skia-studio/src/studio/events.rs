// SPDX-License-Identifier: GPL-3.0-or-later
//! The events inside a clip of audio, in the audio editor and on tall clips of
//! the arrangement: which of them are chosen, and what keys and buttons do to
//! them. The pointer is in `events/pointer.rs`, the drawing in
//! `workspace/events.rs`, and what an edit does in `session/events/`.
//!
//! An edit runs away from the window like those of the audio editor, on the
//! same queue. While a key is held or the pointer drags, the project shows
//! what comes out, and one undo step is made in the end.
use super::{bounce::After, *};
use crate::session::bounce::Tail;
use crate::{
    audio::automation::{self, Param, Point, Shape},
    session::{
        edits::Cut,
        elastic::{Edit, Warp, MAX_CENTS, MAX_FORMANT},
        events::{onsets_of, Cross, Knob, Mark, Onset, Op, SENSE},
        level::MAX_GAIN,
        stretch::{Progress, GLIDE, THROAT},
        takes::Place,
        Clip as Audio,
    },
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

#[path = "events/acts.rs"]
mod acts;
pub use acts::{on_slices, rate_name, Act, Side};
#[path = "events/fingers.rs"]
mod fingers;
#[path = "events/pointer.rs"]
mod pointer;
pub(super) use pointer::strokes;
pub use pointer::{fade_len, Stage, Zone, GRIP};
#[cfg(test)]
#[path = "events/tests.rs"]
mod tests;

pub const INTRO: &str =
    "Click an event, drag it or its edges   •   S splits at the cursor, H lists the keys";
/// Most events whose onsets are looked for at once.
const LISTENED: usize = 64;
/// Lengths that a crossfade can have, in frames. Zero is as long as the events
/// lie on each other.
const CROSSES: [u64; 11] = [
    0, 96, 240, 480, 960, 2_400, 4_800, 9_600, 24_000, 48_000, 96_000,
];

/// What is drawn over the events and edited with points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Events,
    Gain,
    Pan,
    Pitch,
    Formant,
    /// A setting of the stretch mode.
    Setting(stretch::Setting),
    Onsets,
}
impl Lane {
    pub fn name(self) -> &'static str {
        match self {
            Self::Events => "Events",
            Self::Gain => "Gain",
            Self::Pan => "Pan",
            Self::Pitch => "Pitch",
            Self::Formant => "Formants",
            Self::Setting(s) => s.lane_name(),
            Self::Onsets => "Onsets",
        }
    }
    /// Whether it has points that can be moved up and down.
    pub fn curved(self) -> bool {
        !matches!(self, Self::Events | Self::Onsets)
    }
    /// A value from 0 to 1 as it is shown.
    pub fn text(self, v: f32) -> String {
        let v = f64::from(v);
        match self {
            Self::Gain => clip::decibels((v * 2.) as f32),
            Self::Pan => clip::pan_name((v * 2. - 1.) as f32),
            Self::Pitch => told!("{what:+.2} st", what = (v * 2. - 1.) * GLIDE / 100.),
            Self::Formant => told!("{what:+.2} st", what = (v * 2. - 1.) * THROAT / 100.),
            Self::Setting(s) => s.at(v as f32),
            _ => String::new(),
        }
    }
}
/// Values that are turned, for all chosen events together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Gain,
    Pan,
    Pitch,
    Formant,
    Sense,
    Strength,
    Cross,
    /// A value of their operators.
    Act(Act),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    // Only what is shown or chosen.
    Cursor(i8),
    Edge(bool),
    Pick(i8),
    Extend(i8),
    All,
    Escape,
    Onset(i8),
    Lane(i8),
    Grid(i8),
    Zoom(i8),
    Scroll(i8),
    Whole,
    Help,
    Locate,
    /// Show the events of a clip that has none of its own, or the clip again.
    Page,
    Auto,
    Shape(i8),
    Copy,
    /// What the panel beside the events shows.
    Panel(i8),
    /// The pass of the recurrence that `Turn` is about.
    Pass(i8),
    /// Operators that slices get.
    OnSlices(i8),
    // Steps that go on while the key is held.
    /// By the grid, or finely.
    Move(i8, bool),
    Trim(bool, i8),
    Slide(i8),
    Dial(Dial, i8, bool),
    Fade(bool, i8),
    /// A point up or down.
    Level(i8, bool),
    // Whole edits.
    Stretch(bool, i8),
    FadeShape(bool),
    Order(bool),
    Split,
    Slice(clip::Slices),
    Join,
    Print,
    Duplicate,
    Delete(bool),
    Cut,
    Paste,
    Mute,
    Reverse,
    Normalize(bool),
    Swap,
    Shuffle,
    Even,
    Quantize,
    Cross,
    Mode(i8),
    Option(i8),
    Color(i8),
    /// A point or an onset at the cursor.
    Add,
    /// How the curve goes on behind the point.
    Bend,
    Reset,
    Loop,
    Kit,
    Sampler,
    Bounce,
    /// When events play, and one pass of their recurrence, or the chosen one.
    When(i8),
    Turn(Option<u8>),
    Plain,
    Reseed,
    /// All that the clip plays, or the marked stretch of time.
    WriteOut(bool),
    Fills(i8),
}
impl Key {
    pub fn views(self) -> bool {
        matches!(
            self,
            Self::Cursor(_)
                | Self::Edge(_)
                | Self::Pick(_)
                | Self::Extend(_)
                | Self::All
                | Self::Escape
                | Self::Onset(_)
                | Self::Lane(_)
                | Self::Grid(_)
                | Self::Zoom(_)
                | Self::Scroll(_)
                | Self::Whole
                | Self::Help
                | Self::Locate
                | Self::Page
                | Self::Auto
                | Self::Shape(_)
                | Self::Copy
                | Self::Panel(_)
                | Self::Pass(_)
                | Self::OnSlices(_)
                | Self::Dial(Dial::Strength | Dial::Cross, ..)
        )
    }
    /// Steps repeated while the key is held form one edit.
    fn held(self) -> bool {
        matches!(
            self,
            Self::Move(..)
                | Self::Trim(..)
                | Self::Slide(_)
                | Self::Dial(..)
                | Self::Fade(..)
                | Self::Level(..)
        )
    }
    fn repeats(self) -> bool {
        self.held()
            || matches!(
                self,
                Self::Cursor(_)
                    | Self::Pick(_)
                    | Self::Extend(_)
                    | Self::Onset(_)
                    | Self::Zoom(_)
                    | Self::Scroll(_)
            )
    }
}
/// Areas that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The events of a clip of the arrangement.
    Clip(usize, usize),
    /// Those in the editor, and its other areas.
    Area,
    Ruler,
    Marks,
    Bar,
    Knob(Dial),
    Do(Key),
    /// Not on screen: a key that is held down.
    Keyboard,
}

/// Edits one after the other, each of some events by number.
pub(super) type Steps = Vec<(Vec<usize>, Op)>;
/// A point curve that is being drawn: the event, and where it goes.
pub struct Draft {
    pub event: usize,
    pub lane: Lane,
    pub points: Vec<Point>,
}
struct Listen {
    key: u64,
    handle: JoinHandle<Result<Vec<Vec<Onset>>>>,
    progress: Arc<Progress>,
}

/// The state of all this. The view of the editor is that of the audio editor.
#[derive(Default)]
pub struct Events {
    /// Chosen events, by their place in time.
    pub picks: Vec<usize>,
    /// The clip that they are in.
    host: Option<(usize, Place)>,
    /// A slot that the editor shows instead of the clip in the arrangement.
    pub slot: Option<(usize, usize)>,
    /// Clips without events of their own are shown as one event too.
    pub open: bool,
    /// Events in the arrangement have the keys.
    pub focus: bool,
    pub lane: Lane,
    /// Chosen point of the first chosen event.
    pub point: Option<usize>,
    /// Chosen onset, as a content frame.
    pub mark: Option<u64>,
    pub cross: Cross,
    /// A split makes a crossfade.
    pub auto: bool,
    pub help: bool,
    pub panel: Side,
    /// Marked pass of the recurrence, and what slices get.
    pub pass: u8,
    pub slices: u8,
    /// The curve or the edge that is on its way.
    pub draft: Option<Draft>,
    pub ghost: Option<(u64, u64)>,
    /// Marks events between two content frames.
    pub band: Option<(f64, f64)>,
    grab: Option<pointer::Grab>,
    /// What is under the pointer, and in which clip.
    pub hover: Option<(usize, Place, Zone)>,
    /// Length of crossfades when its drag began.
    cross_before: u64,
    /// Steps of a held key, and what they come to once it is let go.
    held: Option<(Key, i32)>,
    later: Option<(Steps, &'static str)>,
    /// What is chosen once the edit that is under way is done.
    coming: Arc<Mutex<Option<Vec<usize>>>>,
    /// The track that events were copied from, and a clip with them.
    copied: Option<(session::Track, Audio)>,
    /// Onsets by event, for the events that were chosen then.
    heard: Option<(u64, Vec<usize>, Vec<Vec<Onset>>)>,
    listen: Option<Listen>,
    shuffled: u64,
    shown: Option<(usize, Place)>,
}
impl Events {
    /// Draw this over the events.
    pub(super) fn show(&mut self, lane: Lane) {
        self.lane = lane;
        (self.point, self.mark) = (None, None);
    }
    pub fn is_picked(&self, k: usize) -> bool {
        self.picks.binary_search(&k).is_ok()
    }
    /// Onsets that are known, of the events they belong to.
    pub fn onsets(&self) -> impl Iterator<Item = (usize, &[Onset])> {
        let all = self.heard.iter();
        all.flat_map(|(_, picks, all)| picks.iter().copied().zip(all.iter().map(Vec::as_slice)))
    }
}
impl Drop for Listen {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// The clip on show, with its events.
#[derive(Clone)]
pub struct Scene {
    pub track: usize,
    pub place: Place,
    /// As it is once it has events of its own.
    pub c: Audio,
    /// It has them already.
    pub own: bool,
}
impl Scene {
    pub fn events(&self) -> &[Audio] {
        self.c.events().unwrap_or(&[])
    }
    /// Timeline frame of content zero. Clips in slots begin at zero.
    pub fn zero(&self) -> i64 {
        match self.place {
            Place::Slot(_) => -(self.c.offset as i64),
            Place::Clip(_) => self.c.start as i64 - self.c.offset as i64,
        }
    }
    /// First and last frame of the clip's own time that can be shown.
    pub fn limits(&self) -> (f64, f64) {
        let zero = self.c.offset as f64;
        let first = self.events().first().map_or(zero, |e| e.start as f64);
        let end = self.c.reel.as_ref().map_or(0, |r| r.end()) as f64;
        let len = self.c.len as f64;
        // Some room beyond, to move events to.
        let room = len * 0.1;
        ((first - zero).min(0.) - room, (end - zero).max(len) + room)
    }
}
/// The points that a lane shows of an event: content frames and values.
pub fn points(e: &Audio, lane: Lane) -> Vec<(f64, Point)> {
    let own = |p: Param| {
        let c = e.curves.iter().find(|c| c.param == p);
        let all = c.map_or(&[][..], |c| &c.points);
        let zero = e.start as f64 - e.offset as f64;
        all.iter().map(|p| (zero + p.at as f64, *p)).collect()
    };
    let deep = |f: &dyn Fn(&Warp) -> &[Point]| {
        let Some(w) = &e.elastic else { return vec![] };
        let at = |p: &Point| {
            let seen = w.seen([p.at].into_iter())[0];
            (e.start as f64 + w.time_of(seen as f64), *p)
        };
        let mut all: Vec<_> = f(w).iter().map(at).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    };
    match lane {
        Lane::Gain => own(Param::Gain),
        Lane::Pan => own(Param::Pan),
        Lane::Pitch => deep(&Warp::glide),
        Lane::Formant => deep(&Warp::throat),
        Lane::Setting(s) => match (s.curve(), &e.elastic) {
            (Some(c), Some(w)) if s.is_in(w) => deep(&|w| w.curve(c)),
            _ => vec![],
        },
        _ => vec![],
    }
}
/// Whether a point is where the event plays. Cut events keep those beside it.
pub fn inside(e: &Audio, at: f64) -> bool {
    e.start as f64 <= at && at <= e.end() as f64
}
/// The frame that a point has for the curve of a lane at a content frame.
fn point_frame(e: &Audio, lane: Lane, at: f64) -> Result<u64> {
    let at = at.clamp(e.start as f64, (e.end() - 1) as f64).round() as u64;
    match lane {
        Lane::Gain | Lane::Pan => Ok(e.offset + at - e.start),
        _ => e.source_of(at),
    }
}
/// The edit that gives an event these points.
fn curve_op(lane: Lane, points: Vec<Point>) -> Op {
    match lane {
        Lane::Gain => Op::Curve(Param::Gain, points),
        Lane::Pan => Op::Curve(Param::Pan, points),
        Lane::Pitch => Op::Warp(vec![Edit::Glide(points)]),
        Lane::Setting(s) => Op::Warp(s.curve().map(|c| Edit::Curve(c, points)).into_iter().collect()),
        _ => Op::Warp(vec![Edit::Throat(points)]),
    }
}
fn raw_points(e: &Audio, lane: Lane) -> Vec<Point> {
    let mut all: Vec<Point> = points(e, lane).into_iter().map(|p| p.1).collect();
    all.sort_by_key(|p| p.at);
    all
}

impl Studio {
    // ------------------------------------------------------- what is shown

    /// Where the events are that all of this is about.
    pub(super) fn events_host(&self) -> Option<(usize, Place)> {
        let here = self.now.track;
        if let Some((i, j)) = self.events.slot.filter(|_| self.tab == Tab::Notes) {
            let t = self.now.session.tracks.get(i)?;
            if i == here && !self.events.focus && t.lane.slot(j).is_some() {
                return Some((i, Place::Slot(j)));
            }
        }
        let t = self.now.session.tracks.get(here)?;
        let c = t.lane.clips.get(self.now.clip)?;
        (!c.is_blank() && !t.keys(c)).then_some((here, Place::Clip(self.now.clip)))
    }
    fn events_clip(&self) -> Option<&Audio> {
        let (i, p) = self.events_host()?;
        self.now.session.tracks[i].lane.at_place(p)
    }
    pub fn events_scene(&self) -> Result<Scene> {
        let (track, place) = self.events_host().context("Select an audio clip first")?;
        let c = self.events_clip().context("Select an audio clip first")?;
        Ok(Scene {
            track,
            place,
            own: c.reel.is_some(),
            c: c.opened(),
        })
    }
    /// Whether the Notes tab shows events.
    pub fn events_shown(&self) -> bool {
        let slot = || matches!(self.events_host(), Some((_, Place::Slot(_))));
        self.tab == Tab::Notes
            && self
                .events_clip()
                .is_some_and(|c| c.reel.is_some() || self.events.open || slot())
    }
    /// Events of the arrangement have the keys.
    pub(super) fn events_focused(&self) -> bool {
        self.arrange.focus
            && self.events.focus
            && self.events_clip().is_some_and(|c| c.reel.is_some())
    }
    pub(super) fn events_help_off(&mut self) {
        self.events.help = false;
    }
    pub fn event_desk(&self) -> &Events {
        &self.events
    }
    /// The clip of the arrangement whose events have the keys.
    pub fn events_on_top(&self) -> Option<(usize, usize)> {
        self.events
            .focus
            .then_some((self.now.track, self.now.clip))
    }
    /// Give the keys to the events of the selected clip of the arrangement.
    pub(super) fn events_enter(&mut self) -> Result<()> {
        self.arrange.focus = true;
        self.inspector.focus = false;
        self.events.slot = None;
        self.events.focus = true;
        if self.notes_here() {
            return self.print_for(After::Stays, Tail::Silent, Self::events_enter);
        }
        self.events_tidy();
        if self.events_clip().is_some_and(|c| c.reel.is_none()) {
            // It gets its first event, which changes nothing that is heard.
            self.events_run(vec![(vec![], Op::Open)], "Opening", "Clip opened")?;
        }
        let s = self.events_scene()?;
        let at = Self::events_fold(&s, self.events_cursor(&s));
        let first = s.events().iter().rposition(|e| e.start <= at).unwrap_or(0);
        self.events.picks = vec![first];
        self.events_say();
        Ok(())
    }
    pub(super) fn events_enter_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let t = self.now.session.tracks.get(self.now.track);
        let c = t.and_then(|t| Some((t, t.lane.clips.get(self.now.clip)?)));
        match c {
            Some((t, c)) if t.keys(c) => self.notes_refusal(),
            Some((_, c)) if !c.is_blank() => None,
            _ => Some("Select a clip that plays something first"),
        }
    }
    /// Ask for a name for the chosen events.
    pub(super) fn events_name(&mut self) -> Result<()> {
        self.editable()?;
        let s = self.events_scene()?;
        let picks = self.events_picked(&s, false)?;
        let tag = s.events()[picks[0]].tag.as_ref();
        let name = tag.map_or(String::new(), |t| t.name.clone());
        let title = match picks.len() {
            1 => say("Name of this event").into(),
            n => told!("Name of {n} events", n),
        };
        self.events.picks = picks;
        self.enter(entry::What::Events, &title, name, "Empty shows its number");
        Ok(())
    }
    pub(super) fn events_named(&mut self, name: &str) -> Result<()> {
        let op = Op::Name(name.into());
        self.events_op(false, op, "Naming", "Event named")
    }
    /// Show the clip of a slot in the editor.
    pub(super) fn events_of_slot(&mut self, i: usize, j: usize) -> Result<()> {
        self.action(Tab(Tab::Notes))?;
        self.events.focus = false;
        self.events.slot = Some((i, j));
        self.events.picks = vec![0];
        self.wave.whole = true;
        self.status = said!("{slot_name} in the audio editor", slot_name = self.slot_name(i, j));
        Ok(())
    }
    /// The place that keys are about, as a content frame: the cursor of the
    /// editor, or the playhead for events in the arrangement.
    pub(super) fn events_cursor(&self, s: &Scene) -> u64 {
        let at = match self.events_focused() {
            true => self.cursor as i64 - s.zero(),
            false => s.c.offset as i64 + self.wave.cursor.round() as i64,
        };
        at.max(0) as u64
    }
    /// Content frames in the first round of a loop.
    pub(super) fn events_fold(s: &Scene, at: u64) -> u64 {
        s.c.reel.as_ref().map_or(at, |r| r.fold(at))
    }
    /// The next or last grid line from a content frame.
    fn events_line(&self, s: &Scene, at: u64, d: i8) -> u64 {
        let song = s.zero() + at as i64;
        if !self.snap || song < 0 {
            return (at as i64 + i64::from(d) * RATE as i64 / 200).max(0) as u64;
        }
        let beats = self.wave.grid_beats();
        let session = &self.now.session;
        let line = session.grid_line(song as f64, beats) as i64;
        let on = match d.signum() as i64 {
            1 if line > song => line,
            -1 if line < song => line,
            d => {
                let near = if d < 0 { (song - 1).max(0) } else { song } as u64;
                let step = session.stretch_of(near, beats) * d as f64;
                session.grid_line((song as f64 + step).max(0.), beats) as i64
            }
        };
        (on - s.zero()).max(0) as u64
    }
    /// A content frame on the grid, unless that is off or Alt is held.
    pub(super) fn events_snap(&self, s: &Scene, at: f64) -> i64 {
        let song = s.zero() as f64 + at;
        if !self.snap || self.midi.roll.mods.alt || song < 0. {
            return at.round() as i64;
        }
        let line = self.now.session.step_line(song, self.wave_grid());
        let area = self.wave_area();
        let per = self.wave.span.max(256.) / area.w.max(1.) as f64;
        self.held_in(song, line, per) as i64 - s.zero()
    }
    /// The same for something that is dragged there from another frame.
    fn events_from(&self, s: &Scene, from: u64, at: f64) -> i64 {
        let song = s.zero() + from as i64;
        if !self.snap_settings().relative || !self.snap || self.midi.roll.mods.alt || song < 0 {
            return self.events_snap(s, at);
        }
        let to = s.zero() as f64 + at;
        self.now.session.step_from(song as u64, to, self.wave_grid()) as i64 - s.zero()
    }
    pub(super) fn events_tick(&mut self) -> Result<()> {
        if let Some(picks) = self.events.coming.lock().ok().and_then(|mut c| c.take()) {
            self.events.picks = picks;
            self.events.point = None;
        }
        if self.events.focus && !self.arrange.focus {
            self.events.focus = false;
        }
        let gone = |(i, j): (usize, usize)| {
            let t = self.now.session.tracks.get(i);
            i != self.now.track || t.is_none_or(|t| t.lane.slot(j).is_none())
        };
        if self.tab != Tab::Notes || self.events.slot.is_some_and(gone) || self.arrange.focus {
            self.events.slot = None;
        }
        self.events_tidy();
        if self.drag.is_none() && self.now.chosen != self.events.picks {
            self.now.chosen.clone_from(&self.events.picks);
        }
        if self.events_shown() {
            let s = self.events_scene()?;
            let len = s.c.len as f64;
            if self.wave.whole {
                let room = len * 0.01;
                (self.wave.start, self.wave.span) = (-room, len + 2. * room);
            }
            self.wave.clamp(s.limits());
            let playhead = self.cursor as f64 - s.c.start as f64;
            let plays = self.play.is_some() && matches!(s.place, Place::Clip(_));
            if plays && self.drag.is_none() && (0. ..len).contains(&playhead) {
                self.wave.reveal(playhead, s.limits());
            }
        }
        self.events_listen();
        Ok(())
    }
    /// Choose what was chosen in the state that the project went back to.
    pub(super) fn events_recall(&mut self) {
        self.events_tidy();
        self.events.picks.clone_from(&self.now.chosen);
        self.events.point = None;
        self.events_tidy();
    }
    /// Keep what is chosen among the events that there are.
    pub(super) fn events_tidy(&mut self) {
        let host = self.events_host();
        if host != self.events.host {
            self.events.host = host;
            self.events.picks.clear();
            self.events.point = None;
            self.events.mark = None;
            self.events.draft = None;
            self.events.later = None;
            if self.drag.as_ref().is_none_or(|d| !is_event(d)) {
                self.events.grab = None;
                self.events.ghost = None;
                self.events.band = None;
            }
        }
        if self.events.shown != host && self.events_shown() {
            self.events.shown = host;
            self.wave.whole = true;
            self.wave.cursor = 0.;
        }
        let count = self
            .events_clip()
            .map_or(0, |c| c.events().map_or(1, <[_]>::len));
        self.events.picks.retain(|k| *k < count);
        self.events.picks.sort_unstable();
        self.events.picks.dedup();
        if count == 1 && self.events.picks.is_empty() && !self.events.focus {
            self.events.picks = vec![0];
        }
    }
    /// Find the onsets of the chosen events, once, in the background.
    fn events_listen(&mut self) {
        if let Some(mut l) = self
            .events
            .listen
            .take_if(|l| l.handle.is_finished())
        {
            let (key, picks) = (l.key, self.events.picks.clone());
            let handle = std::mem::replace(&mut l.handle, std::thread::spawn(|| Ok(vec![])));
            if let Ok(Ok(all)) = handle.join() {
                self.events.heard = Some((key, picks, all));
            }
        }
        let wanted = self.events_shown() && !self.events.picks.is_empty();
        if !wanted || self.drag.is_some() || self.wave.working() {
            return;
        }
        let Ok(s) = self.events_scene() else { return };
        let picks: Vec<Audio> = self.events.picks[..self.events.picks.len().min(LISTENED)]
            .iter()
            .filter_map(|k| s.events().get(*k).cloned())
            .collect();
        let t = &self.now.session.tracks[s.track];
        let mut hash = DefaultHasher::new();
        (Arc::as_ptr(t.media_for(session::mixed::Kind::Audio)) as usize, &self.events.picks).hash(&mut hash);
        for e in &picks {
            (e.start, e.offset, e.len).hash(&mut hash);
            format!("{tag:?}{elastic:?}", tag = e.tag, elastic = e.elastic).hash(&mut hash);
        }
        let key = hash.finish();
        let known = self.events.heard.as_ref().is_some_and(|h| h.0 == key);
        if known || self.events.listen.as_ref().is_some_and(|l| l.key == key) {
            return;
        }
        self.events.heard = None;
        let progress = Arc::new(Progress::default());
        let (t, shared) = (t.clone(), progress.clone());
        let handle = std::thread::Builder::new()
            .name("event onsets".into())
            .spawn(move || picks.iter().map(|e| onsets_of(&t, e, &shared)).collect());
        self.events.listen = handle.ok().map(|handle| Listen {
            key,
            handle,
            progress,
        });
    }
    pub(super) fn events_active(&self) -> bool {
        self.events.listen.is_some()
    }

    // --------------------------------------------------------------- edits

    /// Which events an edit is about: the chosen ones, or the one under the
    /// cursor, or all where the edit makes sense for that.
    pub(super) fn events_picked(&self, s: &Scene, all: bool) -> Result<Vec<usize>> {
        if !self.events.picks.is_empty() {
            return Ok(self.events.picks.clone());
        }
        if all {
            return Ok((0..s.events().len()).collect());
        }
        let at = Self::events_fold(s, self.events_cursor(s));
        let here = s.events().iter().rposition(|e| e.start <= at && at < e.end());
        Ok(vec![here.context("Choose an event first")?])
    }
    /// Edit as one undo step: at once if that needs no audio to be read or
    /// written, and otherwise away from the window.
    pub(super) fn events_run(&mut self, steps: Steps, doing: &'static str, done: impl Into<Said>) -> Result<()> {
        let done = done.into();
        let (track, place) = self.events_host().context("Select an audio clip first")?;
        let warps = steps.iter().filter(|s| matches!(s.1, Op::Warp(_))).count();
        if !self.wave.working() && steps.iter().all(|s| light(&s.1)) {
            self.editable()?;
            self.finish_write();
            let base = self.now.clone();
            let mut chosen = vec![];
            for (picks, op) in &steps {
                let s = &mut self.now.session;
                let now = s.edit_events(track, place, picks, op, &Progress::default());
                match now {
                    Ok(now) => chosen.extend(now),
                    Err(e) => {
                        self.now = base;
                        return Err(e);
                    }
                }
            }
            let lane = |r: &Revision| r.session.tracks[track].lane.clone();
            if lane(&self.now) == lane(&base) {
                self.now = base;
                bail!("That changes nothing");
            }
            self.events.picks = chosen;
            self.events.point = None;
            self.saying = Some(say("Edit events").into());
            self.commit(base);
            self.saying = None;
            self.rebuild()?;
            self.arrange_refresh();
            self.status = said!("{done}   •   Ctrl+Z to undo", done);
            return self.events_tick();
        }
        let coming = self.events.coming.clone();
        // Stretching makes no events and ends none, so those that had nothing to
        // change stay chosen as well.
        let kept = (warps == steps.len() && warps > 1).then(|| self.events.picks.clone());
        self.wave_submit(clip::Task {
            work: Box::new(move |s, progress| {
                let mut new = s.clone();
                let mut chosen = vec![];
                for (picks, op) in &steps {
                    let now = new.edit_events(track, place, picks, op, progress)?;
                    chosen = match steps.len() {
                        1 => now,
                        _ => [chosen, now].concat(),
                    };
                }
                new.check_whole()?;
                let (old, new) = (s.tracks[track].clone(), new.tracks.swap_remove(track));
                let lane = old.lane != new.lane;
                ensure!(lane || !old.same_audio(&new), "That changes nothing");
                Ok(Box::new(move |r: &mut Revision| {
                    let same = |t: &&mut session::Track| {
                        let l = &t.lane;
                        let clips = l.clips == old.lane.clips && l.slots == old.lane.slots;
                        clips && t.same_audio(&old)
                    };
                    let now = r.session.tracks.get_mut(track).filter(same);
                    let now = now.context("The clip changed meanwhile")?;
                    now.take_sound(new);
                    if let Ok(mut c) = coming.lock() {
                        *c = Some(kept.filter(|k| !k.is_empty()).unwrap_or(chosen));
                    }
                    Ok(())
                }))
            }),
            doing,
            done: told!("{done}   •   Ctrl+Z to undo", done),
            shown: None,
            tempo: None,
        })?;
        self.arrange_refresh();
        self.events_tick()
    }
    fn events_op(&mut self, all: bool, op: Op, doing: &'static str, done: &str) -> Result<()> {
        let s = self.events_scene()?;
        let picks = self.events_picked(&s, all)?;
        self.events_run(vec![(picks, op)], doing, known(done).show().into_owned())
    }
    /// Show what some edits of the project in `base` come to.
    fn events_live(&mut self, base: &Revision, steps: &Steps) -> Result<()> {
        let (track, place) = self.events_host().context("Select an audio clip first")?;
        let mut s = base.session.clone();
        let mut chosen = vec![];
        for (picks, op) in steps {
            chosen = s.edit_events(track, place, picks, op, &Progress::default())?;
        }
        self.now.session = s;
        if steps.len() == 1 {
            self.events.picks = chosen;
        }
        Ok(())
    }
    /// The stretch page, the inspector and the like change the map of a clip
    /// with events through this: that of the chosen ones, or of all.
    pub(super) fn events_warp(
        &mut self,
        edit: Edit,
        doing: &'static str,
        done: String,
    ) -> Result<()> {
        ensure!(!self.carried_desk().learning(), stretch::AHEAD);
        let s = self.events_scene()?;
        let some = self.events_shown() || self.events_focused();
        let all = s.events().len();
        let picks = match self.events.picks.clone() {
            p if some && !p.is_empty() && p.len() < all => p,
            _ if edit != Edit::Reverse => (0..all).collect(),
            _ => {
                // The whole clip turns around, with the order of its events.
                let (track, clip) = (self.now.track, self.now.clip);
                return self.wave_submit(clip::Task {
                    work: Box::new(move |s, progress| {
                        let done = s.warped(track, clip, &[edit], progress)?;
                        Ok(Box::new(move |r: &mut Revision| {
                            r.session.adopt_along(done, (track, clip), true)
                        }))
                    }),
                    doing,
                    done,
                    shown: None,
                    tempo: None,
                });
            }
        };
        self.events_run(vec![(picks, Op::Warp(vec![edit]))], doing, done)
    }
    /// The map of the event that such a page is about.
    pub(super) fn events_map(&self) -> Result<(u64, Warp, bool)> {
        let s = self.events_scene()?;
        let k = self.events.picks.first().copied().unwrap_or(0);
        let e = s.events().get(k).context("This clip has no events")?;
        let start = (s.zero() + e.start as i64).max(0) as u64;
        Ok((start, self.now.session.warp_of(e)?, e.elastic.is_some()))
    }

    /// What turning a value by some steps means. Nothing to do yet if the audio
    /// has to be rendered for it.
    fn events_dial(&mut self, k: Dial, base: &Revision, steps: f32) -> Result<()> {
        let s = self.events_scene()?;
        let old = {
            let t = &base.session.tracks[s.track];
            t.lane.at_place(s.place).context("Select an audio clip first")?.opened()
        };
        let old = old.events().unwrap_or(&[]).to_vec();
        let picks = self.events_picked(&s, true)?;
        let first = || old.get(picks[0]).context("Choose an event first");
        ensure!(!picks.is_empty(), "Choose an event first");
        let cents = |by: f32| (by * 100.).round() as i32;
        match k {
            Dial::Gain => {
                let gain = |g: f32| {
                    let now = 20. * g.max(1e-4).xlog10();
                    let db = ((now + steps * 0.5) * 10.).round() / 10.;
                    let gain = if db <= -72. { 0. } else { 10f32.xpowf(db / 20.) };
                    gain.min(MAX_GAIN)
                };
                self.status = said!("Event gain {what}", what = clip::decibels(gain(first()?.level.gain)));
                let to = |e: &Audio| gain(e.level.gain);
                let all = groups(&picks, &old, |e| Ok(to(e).to_bits()))?;
                let all = all.into_iter().map(|(g, k)| (k, Op::SetGain(f32::from_bits(g))));
                self.events_live(base, &all.collect())?;
                self.events.picks = picks;
            }
            Dial::Pan => {
                let to = |p: f32| ((p * 100. + steps * 2.).round() / 100.).clamp(-1., 1.);
                self.status = said!("Event pan {what}", what = clip::pan_name(to(first()?.level.pan)));
                let all = groups(&picks, &old, |e| Ok(to(e.level.pan).to_bits()))?;
                let all = all.into_iter().map(|(p, k)| (k, Op::Pan(f32::from_bits(p))));
                self.events_live(base, &all.collect())?;
                self.events.picks = picks;
            }
            Dial::Pitch | Dial::Formant => {
                ensure!(!self.carried_desk().learning(), stretch::AHEAD);
                let by = cents(steps * 0.5);
                let to = |e: &Audio| {
                    let w = Warp::of(e)?;
                    Ok::<_, anyhow::Error>(match k {
                        Dial::Pitch => (w.cents() + by).clamp(-MAX_CENTS, MAX_CENTS),
                        _ => (w.formant() + by).clamp(-MAX_FORMANT, MAX_FORMANT),
                    })
                };
                let now = to(first()?)?;
                let name = if k == Dial::Pitch { "Pitch" } else { "Formants" };
                self.status = said!("{name} {what:+.2} semitones", name, what = now as f32 / 100.);
                let edit = |to: i32| match k {
                    Dial::Pitch => Edit::Pitch(to),
                    _ => Edit::Formant(to),
                };
                let all = groups(&picks, &old, to)?.into_iter();
                let all = all.map(|(to, k)| (k, Op::Warp(vec![edit(to)])));
                self.events.later = Some((all.collect(), "Tuning"));
            }
            Dial::Sense => {
                let e = first()?;
                let own = e.tag.as_ref().and_then(|t| t.onsets.as_ref());
                let style = e.elastic.as_ref().map(|w| w.style().sense);
                let now = own.map(|o| o.sense).or(style).unwrap_or(SENSE);
                let to = (f32::from(now) + steps).round().clamp(0., 100.) as u8;
                self.status = said!("Onset sensitivity {to}%", to);
                self.events_live(base, &vec![(picks, Op::Onsets(Mark::Sense(to)))])?;
            }
            Dial::Strength => {
                let to = i32::from(self.wave.before) + steps.round() as i32;
                self.wave.strength = to.clamp(0, 100) as u8;
                self.status = said!("Quantize strength {strength}%", strength = self.wave.strength);
            }
            Dial::Cross => {
                let from = self.events.cross_before;
                let at = CROSSES.iter().position(|c| *c >= from);
                let to = at.unwrap_or(0) as i32 + steps.round() as i32;
                self.events.cross.len = CROSSES[to.clamp(0, CROSSES.len() as i32 - 1) as usize];
                self.status = said!("Crossfades take {events_cross_text}", events_cross_text = self.events_cross_text());
            }
            Dial::Act(a) => {
                let all = groups(&picks, &old, |e| Ok(a.turned(e.acts(), steps)))?;
                self.status = a.say(&a.turned(first()?.acts(), steps)).into();
                let all = all.into_iter().map(|(o, k)| (k, Op::Act(o)));
                self.events_live(base, &all.collect())?;
                self.events.picks = picks;
            }
        }
        Ok(())
    }
    pub fn events_cross_text(&self) -> String {
        match self.events.cross.len {
            0 => say("the overlap").into(),
            n => told!("{what} ms", what = n as f64 * 1000. / RATE as f64),
        }
    }

    // ---------------------------------------------------------------- keys

    /// Why a key cannot do anything now, as the palette tells it.
    pub(super) fn events_refusal(&self, k: Key) -> Option<&'static str> {
        if !k.views() {
            let live = self.live.running.then_some(commands::LIVE);
            let why = live.or_else(|| self.capturing().then_some(commands::TAKING));
            if why.is_some() {
                return why;
            }
        }
        let Ok(s) = self.events_scene() else {
            return Some(match self.notes_here() {
                true => "This clip has notes. Give keys to events bounces them first",
                false => "Select an audio clip first",
            });
        };
        let own = &self.events;
        let n = own.picks.len();
        let events = s.events();
        let at = Self::events_fold(&s, self.events_cursor(&s));
        let inside = |e: &Audio| e.start < at && at < e.end();
        let under = events.iter().any(|e| e.start <= at && at < e.end());
        const CHOOSE: Option<&str> = Some("Choose an event first");
        let point = own.lane.curved() && own.point.is_some();
        match k {
            Key::Pick(_) | Key::Extend(_) | Key::All if events.is_empty() => {
                Some("This clip has no events")
            }
            Key::Page if s.own => Some("This clip has events of its own"),
            Key::Level(..) | Key::Bend if !point => Some("Choose a point of a curve first"),
            Key::Onset(_) if own.onsets().all(|o| o.1.is_empty()) => Some("No onsets were found"),
            Key::Add if !own.lane.curved() && own.lane != Lane::Onsets => {
                Some("Show a curve or the onsets first")
            }
            Key::Add if self.events_lacks(&s).is_some() => self.events_lacks(&s),
            Key::Split if !events.iter().any(inside) => Some("Move the cursor inside an event"),
            Key::Join if n < 2 => Some("Choose two or more events"),
            Key::Even | Key::Shuffle if n < 2 => Some("Choose two or more events"),
            Key::Swap if n != 2 => Some("Choose two events to swap"),
            Key::Stretch(..) if n != 1 => Some("Choose one event to stretch"),
            Key::Order(later) => {
                let (first, last) = (own.picks.first(), own.picks.last());
                let free = match later {
                    true => last.is_some_and(|k| k + 1 < events.len()),
                    false => first.is_some_and(|k| *k > 0),
                };
                (!free).then_some("There is no event to trade places with")
            }
            Key::Cross if n < 2 && (n == 0 || own.picks[0] + 1 >= events.len()) => {
                Some("Choose two events that touch or overlap")
            }
            Key::Paste if own.copied.is_none() => Some("Copy some events first"),
            Key::Kit | Key::Sampler | Key::Bounce if matches!(s.place, Place::Slot(_)) => {
                Some("Put the clip into the arrangement first")
            }
            Key::Kit | Key::Sampler
                if self.now.session.tracks.len() >= session::MAX_TRACKS =>
            {
                Some("Track limit reached")
            }
            Key::Kit | Key::Sampler if events.len() < 2 => Some("Split the clip into events first"),
            Key::Loop if matches!(s.place, Place::Slot(_)) => {
                Some("Loop this clip with the settings of its slot")
            }
            Key::Option(_) => {
                let e = own.picks.first().and_then(|k| events.get(*k));
                let w = e.and_then(|e| self.now.session.warp_of(e).ok());
                let own = w.and_then(|w| stretch::Setting::main(w.style().mode));
                own.is_none().then_some(stretch::NO_OPTION)
            }
            Key::Reseed | Key::WriteOut(false) if !s.c.acting() => {
                Some("No event of this clip has operators")
            }
            Key::WriteOut(true) => self.events_stretch_refusal(),
            Key::Plain if !self.events_acting(&s) => Some("These events have no operators"),
            Key::When(_)
            | Key::Turn(_)
            | Key::Move(..)
            | Key::Trim(..)
            | Key::Slide(_)
            | Key::Fade(..)
            | Key::FadeShape(_)
            | Key::Duplicate
            | Key::Copy
            | Key::Cut
            | Key::Delete(_)
            | Key::Print
            | Key::Color(_)
            | Key::Mute
            | Key::Reverse
            | Key::Mode(_)
            | Key::Reset
            | Key::Add
                if n == 0 && !under =>
            {
                CHOOSE
            }
            _ => None,
        }
    }
    /// A key went down. Steps repeated while it is held form one edit, which
    /// ends in `events_key_up`.
    pub fn events_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        if let (Key::Level(d, _), None) = (k, self.events.point) {
            // Without points to move, up and down browse tracks as elsewhere.
            return self.action(if d > 0 { ScrollUp } else { ScrollDown });
        }
        self.events_step(k)
    }
    /// Run a command from a button or the palette, as one complete edit.
    pub(super) fn events_command(&mut self, k: Key) -> Result<()> {
        self.events_step(k)?;
        self.events_key_up()
    }
    pub(super) fn events_key_up(&mut self) -> Result<()> {
        let held = |d: &Drag| d.hit.action == Action::Event(Part::Keyboard);
        if self.drag.as_ref().is_some_and(held) {
            self.release()?;
        }
        Ok(())
    }
    fn events_step(&mut self, k: Key) -> Result<()> {
        let held = |d: &Drag| d.hit.action == Action::Event(Part::Keyboard);
        if k == Key::Escape {
            return self.events_escape();
        }
        // The pointer owns the clip until its drag ends.
        if self.drag.as_ref().is_some_and(|d| !held(d)) {
            return Ok(());
        }
        if let Some(why) = self.events_refusal(k) {
            bail!(why);
        }
        let continues = |old: Key| match (old, k) {
            (Key::Dial(a, ..), Key::Dial(b, ..)) => a == b,
            (Key::Trim(a, _), Key::Trim(b, _)) | (Key::Fade(a, _), Key::Fade(b, _)) => a == b,
            _ => std::mem::discriminant(&old) == std::mem::discriminant(&k),
        };
        if !k.held() || self.events.held.is_some_and(|h| !continues(h.0)) {
            self.events_key_up()?;
        }
        if !k.held() {
            return self.events_do(k);
        }
        self.editable()?;
        self.events_tidy();
        if self.drag.is_none() {
            self.finish_write();
            self.wave.before = self.wave.strength;
            self.events.cross_before = self.events.cross.len;
            self.events.held = None;
            self.events.later = None;
            self.drag = Some(Drag {
                hit: Hit {
                    action: Action::Event(Part::Keyboard),
                    x: 0.,
                    y: 0.,
                    w: 0.,
                    h: 0.,
                },
                x: 0.,
                y: 0.,
                base: Revision {
                    chosen: self.events.picks.clone(),
                    ..self.now.clone()
                },
                changed: true,
            });
        }
        let base = self.drag.as_ref().map(|d| d.base.clone());
        let base = base.context("Nothing is held")?;
        let result = self.events_held(k, &base);
        if result.is_err() && self.events.held.is_none() {
            self.drag = None;
            self.now = base;
        }
        result
    }
    /// One more step of a key that is held.
    fn events_held(&mut self, k: Key, base: &Revision) -> Result<()> {
        let s = self.events_scene()?;
        let picks = self.events_picked(&s, matches!(k, Key::Dial(..)))?;
        // Small steps, as they add up to one edit from the start.
        let (fine, d) = match k {
            Key::Dial(_, d, fine) | Key::Move(d, fine) | Key::Level(d, fine) => (fine, d),
            Key::Trim(_, d) | Key::Fade(_, d) | Key::Slide(d) => (false, d),
            _ => (false, 0),
        };
        let unit = if fine { 1 } else { 10 };
        let so_far = self.events.held.map_or(0, |h| h.1) + i32::from(d) * unit;
        let ms = |n: i64| n * RATE as i64 / 1000;
        match k {
            Key::Dial(dial, ..) => {
                let steps = match dial {
                    // A decibel or a tenth, a semitone or ten cents.
                    Dial::Gain | Dial::Pitch | Dial::Formant => so_far as f32 / 5.,
                    Dial::Sense | Dial::Strength => so_far as f32 / 2.,
                    Dial::Pan => so_far as f32 / 4.,
                    Dial::Cross => so_far as f32 / 10.,
                    Dial::Act(a) => a.steps(so_far),
                };
                self.events_dial(dial, base, steps)?;
            }
            Key::Move(d, fine) => {
                let first = &s.events()[picks[0]];
                let by = match fine {
                    true => ms(i64::from(d)),
                    false => self.events_line(&s, first.start, d) as i64 - first.start as i64,
                };
                self.events_more(vec![(picks, Op::Move(by))])?;
                self.events_say();
            }
            Key::Trim(left, d) => {
                let e = &s.events()[picks[0]];
                let edge = if left { e.start } else { e.end() };
                let by = self.events_line(&s, edge, d) as i64 - edge as i64;
                self.events_more(vec![(picks, Op::Trim { left, by })])?;
                self.events_say();
            }
            Key::Slide(d) => {
                self.events_more(vec![(picks, Op::Slide(-ms(10) * i64::from(d)))])?;
                self.status = say("The audio moved inside its events").into();
            }
            Key::Fade(out, d) => {
                let e = &s.events()[picks[0]];
                let now = fade_len(e, out) as i64;
                let len = (now + ms(5) * i64::from(d)).max(0) as u64;
                let shape = if out { e.level.shape.1 } else { e.level.shape.0 };
                self.events_more(vec![(picks, Op::Fade { out, len, shape })])?;
                let side = if out { "out" } else { "in" };
                self.status = said!("Fade {side} {what} ms", side, what = len * 1000 / RATE as u64);
            }
            Key::Level(d, fine) => {
                let (event, lane) = (picks[0], self.events.lane);
                let mut points = match &self.events.draft {
                    Some(draft) if draft.event == event && draft.lane == lane => {
                        draft.points.clone()
                    }
                    _ => raw_points(&s.events()[event], lane),
                };
                let i = self.events.point.context("Choose a point of a curve first")?;
                let p = points.get_mut(i).context("Choose a point of a curve first")?;
                let step = match (lane, fine) {
                    (Lane::Pitch, false) => 0.5 * 100. / GLIDE as f32,
                    (Lane::Pitch, true) => 0.05 * 100. / GLIDE as f32,
                    (Lane::Formant, false) => 0.5 * 100. / THROAT as f32,
                    (Lane::Setting(s), fine) => s.rung(fine),
                    (_, false) => 0.025,
                    _ => 0.0025,
                };
                p.value = (p.value + step * f32::from(d)).clamp(0., 1.);
                self.status = said!("{lane} {text}", lane = lane.name(), text = lane.text(p.value));
                self.events_draw(event, points)?;
            }
            _ => {}
        }
        self.events.held = Some((k, so_far));
        Ok(())
    }
    /// Go on with an edit from what is on show.
    fn events_more(&mut self, steps: Steps) -> Result<()> {
        let now = self.now.clone();
        self.events_live(&now, &steps)
    }
    /// Give an event another curve while it is being drawn: at once if that
    /// needs no new audio, or when it is let go.
    fn events_draw(&mut self, event: usize, points: Vec<Point>) -> Result<()> {
        let lane = self.events.lane;
        let step = vec![(vec![event], curve_op(lane, points.clone()))];
        if matches!(lane, Lane::Gain | Lane::Pan) {
            let picks = self.events.picks.clone();
            let point = self.events.point;
            self.events_more(step)?;
            (self.events.picks, self.events.point) = (picks, point);
        } else {
            let doing = match lane {
                Lane::Setting(_) => "Stretching",
                _ => "Tuning",
            };
            self.events.later = Some((step, doing));
            self.events.draft = Some(Draft {
                event,
                lane,
                points,
            });
        }
        Ok(())
    }
    /// The end of a held key or of a drag: one undo step for all of it.
    pub(super) fn events_release(&mut self, d: Drag) -> Result<()> {
        let point = self.events.point;
        self.events.held = None;
        if self.events_let_go() {
            // The playhead was dragged.
            let target = self.cursor;
            if self.play.is_some() {
                self.pause()?;
                self.cursor = target;
                self.start_playing()?;
            }
            return Ok(());
        }
        if let Some((steps, doing)) = self.events.later.take() {
            self.events.draft = None;
            self.now = d.base;
            let status = self.status.clone();
            self.events_run(steps, doing, status)?;
            self.events.point = point;
            return Ok(());
        }
        let lane = |r: &Revision| r.session.tracks.get(r.track).map(|t| t.lane.clone());
        if lane(&self.now) == lane(&d.base) {
            return Ok(());
        }
        let status = std::mem::take(&mut self.status);
        self.saying = Some(say("Edit events").into());
        self.commit(d.base);
        self.saying = None;
        self.rebuild()?;
        self.arrange_refresh();
        self.status = said!("{status}   •   Ctrl+Z to undo", status);
        Ok(())
    }
    fn events_escape(&mut self) -> Result<()> {
        if let Some(d) = self.drag.take() {
            if is_event(&d) {
                self.now = d.base;
                self.events_recall();
                let e = &mut self.events;
                (e.held, e.later, e.draft, e.grab) = (None, None, None, None);
                (e.ghost, e.band) = (None, None);
                self.events_tidy();
                self.status = say("Cancelled. Nothing changed").into();
                return Ok(());
            }
            self.drag = Some(d);
            return Ok(());
        }
        if self.wave_cancel() {
            self.status = say("Cancelled. Nothing changed").into();
            return Ok(());
        }
        let e = &mut self.events;
        if std::mem::take(&mut e.help) {
        } else if e.point.take().is_some() || e.mark.take().is_some() {
            self.status = say("No point chosen").into();
        } else if !e.picks.is_empty() {
            e.picks.clear();
            self.status = say("No event chosen").into();
        } else if e.focus {
            e.focus = false;
            self.status = say("Keys go to the arrangement").into();
        }
        Ok(())
    }
    /// Say what is chosen.
    fn events_say(&mut self) {
        let Ok(s) = self.events_scene() else { return };
        let Some(e) = self.events.picks.first().and_then(|k| s.events().get(*k)) else {
            return;
        };
        let secs = |f: i64| f as f64 / RATE as f64;
        let from = s.zero() + e.start as i64;
        let name = e.tag.as_ref().map_or("", |t| t.name.as_str());
        let name = match name {
            "" => told!("Event {events}", events = self.events.picks[0] + 1),
            name => name.to_string(),
        };
        let more = match self.events.picks.len() {
            1 => told!(" of {events}", events = s.events().len()),
            n => told!(" and {number} more", number = n - 1),
        };
        self.status = said!(
            "{name}{more}   •   {secs:.3} to {secs2:.3} s   •   {what}",
            name,
            more,
            secs = secs(from),
            secs2 = secs(from + e.len as i64),
            what = clip::decibels(e.level.gain),
        );
    }
    /// Choose one event and show it.
    pub(super) fn events_choose(&mut self, picks: Vec<usize>, shown: usize) {
        self.events.picks = picks;
        self.events.point = None;
        self.events.mark = None;
        let Ok(s) = self.events_scene() else { return };
        if let Some(e) = s.events().get(shown) {
            let t = e.start as f64 - s.c.offset as f64;
            if self.events_focused() {
                let song = s.zero() + e.start as i64;
                self.show_frame(song.max(0) as u64);
            } else {
                self.wave.cursor = t;
                self.wave.reveal(t, s.limits());
            }
        }
        self.events_say();
    }
    fn events_do(&mut self, k: Key) -> Result<()> {
        if !k.views() {
            self.editable()?;
        }
        let s = self.events_scene()?;
        let offset = s.c.offset;
        let count = s.events().len();
        let cursor = self.events_cursor(&s);
        let at = Self::events_fold(&s, cursor);
        let turn = |d: i8| i32::from(d);
        if self.events_focused() {
            // The arrangement has a view of its own.
            match k {
                Key::Zoom(d) => return self.action(if d > 0 { ZoomIn } else { ZoomOut }),
                Key::Scroll(d) => return self.action(if d > 0 { Next } else { Previous }),
                Key::Whole => return self.action(Fit),
                Key::Help => {
                    self.events.help = true;
                    return self.events_open_editor();
                }
                _ => {}
            }
        }
        match k {
            Key::Cursor(d) => {
                let to = self.events_line(&s, cursor, d);
                self.events_to(&s, to);
            }
            Key::Edge(end) => {
                let to = offset + if end { s.c.len } else { 0 };
                self.events_to(&s, to);
            }
            Key::Pick(d) => {
                let now = match d > 0 {
                    true => self.events.picks.last(),
                    false => self.events.picks.first(),
                };
                if self.events.lane.curved() && self.events.picks.len() == 1 {
                    // Points of the event come first, and then the next event.
                    let e = &s.events()[self.events.picks[0]];
                    let all = points(e, self.events.lane);
                    let seen = |i: &usize| inside(e, all[*i].0);
                    let mut seen: Vec<usize> = (0..all.len()).filter(seen).collect();
                    if d < 0 {
                        seen.reverse();
                    }
                    let past = |i: &&usize| match self.events.point {
                        Some(p) if d > 0 => **i > p,
                        Some(p) => **i < p,
                        None => true,
                    };
                    if let Some(&next) = seen.iter().find(past) {
                        self.events.point = Some(next);
                        let p = all[next];
                        let lane = self.events.lane;
                        self.wave.cursor = p.0 - offset as f64;
                        self.status = said!("Point {next}   •   {text}", next = next + 1, text = lane.text(p.1.value));
                        return Ok(());
                    }
                }
                let next = match now {
                    Some(k) => (*k as i32 + turn(d)).clamp(0, count as i32 - 1) as usize,
                    // From the cursor on.
                    None => {
                        let next = s.events().partition_point(|e| e.start < at);
                        if d > 0 { next.min(count - 1) } else { next.saturating_sub(1) }
                    }
                };
                self.events_choose(vec![next], next);
            }
            Key::Extend(d) => {
                let mut picks = self.events.picks.clone();
                let next = match d > 0 {
                    true => picks.last().map_or(0, |k| k + 1),
                    false => picks.first().map_or(count - 1, |k| k.saturating_sub(1)),
                }
                .min(count - 1);
                picks.push(next);
                picks.sort_unstable();
                picks.dedup();
                self.events_choose(picks, next);
            }
            Key::All => {
                self.events.picks = (0..count).collect();
                self.events.point = None;
                self.status = said!("{count} events chosen", count);
            }
            Key::Escape => {}
            Key::Onset(d) => {
                let mut all: Vec<u64> = vec![];
                for (k, list) in self.events.onsets() {
                    if let Some(e) = s.events().get(k) {
                        all.extend(list.iter().map(|o| e.start + o.at));
                    }
                }
                all.sort_unstable();
                let next = match d > 0 {
                    true => all.iter().find(|o| **o > at),
                    false => all.iter().rev().find(|o| **o < at),
                };
                let to = *next.context("No further onset")?;
                self.events_to(&s, to);
                if self.events.lane == Lane::Onsets {
                    self.events.mark = Some(to);
                }
            }
            Key::Lane(d) => {
                let all = self.events_lanes(&s);
                let now = all.iter().position(|l| *l == self.events.lane);
                let next = now.unwrap_or(0) as i32 + turn(d);
                self.events.lane = all[next.rem_euclid(all.len() as i32) as usize];
                (self.events.point, self.events.mark) = (None, None);
                self.status = match self.events.lane {
                    Lane::Events => say("Drags move events and their edges").into(),
                    Lane::Onsets => say("Drag an onset, Enter adds one at the cursor").into(),
                    l => said!("{what} curves   •   Click an event to add a point", what = l.name()),
                };
            }
            Key::Grid(d) => {
                self.wave.grid_step(turn(d));
                self.snap_follow((self.wave.grid_beats() * session::PPQ as f64).round() as u32);
                self.status = said!("Grid {grid_name}", grid_name = self.wave.grid_name());
            }
            Key::Zoom(d) => {
                self.view_keep(tools::Editor::Audio, true);
                let at = self.wave.cursor;
                self.wave.zoom(1.5f64.powi(-turn(d)), at, s.limits());
            }
            Key::Scroll(d) => {
                self.wave.start += self.wave.span * f64::from(d) / 4.;
                self.wave.whole = false;
                self.wave.clamp(s.limits());
            }
            Key::Whole => {
                self.view_keep(tools::Editor::Audio, false);
                self.wave.whole = true;
            }
            Key::Help => self.events.help = !self.events.help,
            Key::Locate => {
                let to = (s.zero() + cursor as i64).max(0) as u64;
                self.finish_write();
                self.seek_to(to);
            }
            Key::Page => {
                self.events.open = !self.events.open;
                self.status = if self.events.open { INTRO } else { clip::INTRO }.into();
            }
            Key::Auto => {
                self.events.auto = !self.events.auto;
                self.status = match self.events.auto {
                    true => "Splits make crossfades",
                    false => "Splits are hard cuts",
                }
                .into();
            }
            Key::Shape(d) => {
                self.events.cross.shape = self.events.cross.shape.step(turn(d));
                self.status = said!("Crossfades: {shape}", shape = self.events.cross.shape.name());
            }
            Key::Copy => {
                let picks = self.events_picked(&s, false)?;
                self.events_copy(&s, &picks);
            }
            Key::Cut => {
                let picks = self.events_picked(&s, false)?;
                self.events_copy(&s, &picks);
                let op = Op::Delete { close: false };
                return self.events_run(vec![(picks, op)], "Cutting", "Events cut");
            }
            Key::Paste => return self.events_paste(&s, at),
            Key::Split => {
                let mut picks = self.events.picks.clone();
                let inside = |k: &usize| {
                    let e = &s.events()[*k];
                    e.start < at && at < e.end()
                };
                picks.retain(inside);
                if picks.is_empty() {
                    picks = (0..count).filter(inside).collect();
                }
                let op = Op::Split(vec![at], self.events_auto());
                return self.events_run(vec![(picks, op)], "Splitting", "Event split");
            }
            Key::Slice(how) => {
                let cut = match how {
                    clip::Slices::Onsets => Cut::Onsets,
                    clip::Slices::Markers => Cut::Markers,
                    clip::Slices::Grid => Cut::Grid(self.wave.grid_beats()),
                };
                let op = match on_slices(self.events.slices).1 {
                    o if o.is_default() => Op::Slice(cut, self.events_auto()),
                    o => Op::Slices(cut, self.events_auto(), o),
                };
                return self.events_op(true, op, "Slicing", "Sliced inside the clip");
            }
            Key::Join => return self.events_op(false, Op::Join, "Joining", "Events joined"),
            Key::Print => {
                return self.events_op(false, Op::Print, "Printing", "Printed as one event")
            }
            Key::Duplicate => {
                return self.events_op(false, Op::Duplicate, "Copying", "Events duplicated")
            }
            Key::Delete(_) if self.events.lane.curved() && self.events.point.is_some() => {
                return self.events_unpoint();
            }
            Key::Delete(_) if self.events.mark.is_some() && self.events.lane == Lane::Onsets => {
                let at = self.events.mark.take().unwrap_or(0);
                let op = Op::Onsets(Mark::Remove(at));
                return self.events_op(false, op, "Listening", "Onset removed");
            }
            Key::Delete(close) => {
                let done = match close {
                    true => "Events deleted, and the gap closed",
                    false => "Events deleted",
                };
                return self.events_op(false, Op::Delete { close }, "Deleting", done);
            }
            Key::Mute => {
                return self.events_op(false, Op::Mute(None), "Muting", "Events muted, or heard")
            }
            Key::Reverse => {
                let op = Op::Warp(vec![Edit::Reverse]);
                return self.events_op(false, op, "Reversing", "Events reversed");
            }
            Key::Normalize(loudness) => {
                let target = if loudness { clip::TARGET } else { 0. };
                let op = Op::Normalize { loudness, target };
                let done = match loudness {
                    true => told!("Each event set for {target} LUFS", target),
                    false => say("Each event set for a 0 dB peak").into(),
                };
                return self.events_op(true, op, "Measuring", &done);
            }
            Key::Swap => return self.events_op(false, Op::Swap, "Swapping", "Events swapped"),
            Key::Shuffle => {
                // Another order every time, and the same one again in a test.
                self.events.shuffled = self.events.shuffled.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let op = Op::Shuffle(self.events.shuffled);
                return self.events_op(false, op, "Shuffling", "Events shuffled");
            }
            Key::Order(later) => {
                let done = if later { "One place later" } else { "One place earlier" };
                return self.events_op(false, Op::Shift(later), "Moving", done);
            }
            Key::Even => {
                return self.events_op(false, Op::Even, "Stretching", "Events are of one length")
            }
            Key::Quantize => {
                let strength = self.wave.strength;
                let op = Op::Quantize {
                    grid: self.wave.grid_beats(),
                    strength,
                };
                let done = told!("Events {strength}% on the {grid_name} grid", strength, grid_name = self.wave.grid_name());
                return self.events_op(true, op, "Moving", &done);
            }
            Key::Stretch(left, d) => {
                let e = &s.events()[self.events.picks[0]];
                let edge = if left { e.start } else { e.end() };
                let by = self.events_line(&s, edge, d) as i64 - edge as i64;
                let op = Op::Stretch { left, by };
                return self.events_op(false, op, "Stretching", "Event stretched, the rest stays");
            }
            Key::Cross => {
                let op = Op::Cross(self.events.cross);
                return self.events_op(false, op, "Crossfading", "Events cross over");
            }
            Key::FadeShape(out) => {
                let picks = self.events_picked(&s, false)?;
                let e = &s.events()[picks[0]];
                let shape = if out { e.level.shape.1 } else { e.level.shape.0 }.step(1);
                let len = fade_len(e, out);
                let op = Op::Fade { out, len, shape };
                let done = told!("Fade: {shape}", shape = shape.name());
                return self.events_run(vec![(picks, op)], "Fading", done);
            }
            Key::Mode(d) => {
                ensure!(!self.carried_desk().learning(), stretch::AHEAD);
                let picks = self.events_picked(&s, false)?;
                let w = self.now.session.warp_of(&s.events()[picks[0]])?;
                let mode = w.style().mode.step(turn(d));
                let op = Op::Warp(vec![Edit::Mode(mode)]);
                let done = told!("Mode: {mode}", mode = mode.name());
                return self.events_run(vec![(picks, op)], "Stretching", done);
            }
            Key::Option(d) => {
                ensure!(!self.carried_desk().learning(), stretch::AHEAD);
                let (edit, says) = stretch::option_edit(&self.events_map()?.1, turn(d))?;
                let op = Op::Warp(vec![edit]);
                return self.events_op(false, op, "Stretching", says);
            }
            Key::Color(d) => {
                let picks = self.events_picked(&s, false)?;
                let now = s.events()[picks[0]].tag.as_ref().map_or(0, |t| t.color);
                let most = i32::from(session::launcher::MAX_COLOR) + 1;
                let to = (i32::from(now) + turn(d)).rem_euclid(most) as u8;
                let step = vec![(picks, Op::Color(to))];
                return self.events_run(step, "Colouring", "Event colour changed");
            }
            Key::Add => {
                let picks = self.events_picked(&s, false)?;
                if self.events.lane == Lane::Onsets {
                    let op = Op::Onsets(Mark::Add(at));
                    return self.events_run(vec![(picks, op)], "Listening", "Onset added");
                }
                let e = picks[0];
                self.events.picks = vec![e];
                let points = self.events_with(&s, e, at as f64, None)?;
                let op = curve_op(self.events.lane, points);
                let point = self.events.point;
                self.events_run(vec![(vec![e], op)], "Drawing", "Point added")?;
                self.events.point = point;
            }
            Key::Bend => {
                let (event, lane) = (self.events.picks[0], self.events.lane);
                let mut all = raw_points(&s.events()[event], lane);
                let i = self.events.point.unwrap_or(0);
                let p = all.get_mut(i).context("Choose a point of a curve first")?;
                (p.shape, self.status) = match p.shape {
                    Shape::Hold => (Shape::Linear, say("Straight to the next point").into()),
                    Shape::Linear => (Shape::Curve(0.6), say("Curve to the next point").into()),
                    Shape::Curve(c) if c > 0. => {
                        (Shape::Curve(-0.6), say("Curve the other way").into())
                    }
                    Shape::Curve(_) => (
                        Shape::smooth(0.5),
                        say("S-shape to the next point, gentle at both ends").into(),
                    ),
                    _ => (Shape::Hold, say("Hold until the next point").into()),
                };
                let done = self.status.clone();
                let step = vec![(vec![event], curve_op(lane, all))];
                self.events_run(step, "Drawing", done)?;
                self.events.point = Some(i);
            }
            Key::Reset => {
                let picks = self.events_picked(&s, false)?;
                let lane = self.events.lane;
                let op = match lane {
                    Lane::Events => Op::Warp(vec![Edit::Reset]),
                    Lane::Onsets => Op::Onsets(Mark::Reset),
                    lane => curve_op(lane, vec![]),
                };
                let done = match lane {
                    Lane::Events => say("Played at its own speed and pitch again").to_string(),
                    Lane::Setting(_) => told!("{lane} has no curve any more", lane = lane.name()),
                    lane => told!("{lane} are as they were found", lane = lane.name()),
                };
                self.events.point = None;
                return self.events_run(vec![(picks, op)], "Resetting", done);
            }
            Key::Loop => {
                let (i, j) = (self.now.track, self.now.clip);
                let on = s.c.loops();
                let what = match on {
                    true => session::clips::Looping::Off,
                    false => session::clips::Looping::Shown,
                };
                let label = if on { "Clip loop off" } else { "Loop what the clip shows" };
                self.arrange_change(label, |s| s.loop_clips(&[(i, j)], what))?;
            }
            Key::Panel(_)
            | Key::Pass(_)
            | Key::OnSlices(_)
            | Key::When(_)
            | Key::Turn(_)
            | Key::Plain
            | Key::Reseed
            | Key::WriteOut(_)
            | Key::Fills(_) => return self.events_act(k, &s),
            Key::Kit | Key::Sampler => return self.wave_kit_of(Cut::Events, k == Key::Sampler),
            Key::Bounce => return self.wave_consolidate(),
            // These are held, and never get here.
            _ => {}
        }
        Ok(())
    }
    /// Move the cursor, or the playhead for events in the arrangement.
    fn events_to(&mut self, s: &Scene, at: u64) {
        if self.events_focused() {
            let to = (s.zero() + at as i64).max(0) as u64;
            self.finish_write();
            self.cursor = to.min(self.now.session.end());
            self.show_frame(to);
            return;
        }
        let (a, b) = s.limits();
        let t = (at as f64 - s.c.offset as f64).clamp(a, b);
        self.wave.cursor = t;
        self.wave.reveal(t, (a, b));
    }
    fn events_auto(&self) -> Option<Cross> {
        self.events.auto.then_some(self.events.cross)
    }
    fn events_copy(&mut self, s: &Scene, picks: &[usize]) {
        let events: Vec<Audio> = picks.iter().map(|k| s.events()[*k].clone()).collect();
        let n = events.len();
        let first = events.iter().map(|e| e.start).min().unwrap_or(0);
        let end = events.iter().map(Audio::end).max().unwrap_or(1);
        let c = Audio {
            offset: first,
            len: (end - first).max(1),
            reel: Some(Box::new(session::events::Reel::new(events))),
            ..Audio::default()
        };
        let mut t = self.now.session.tracks[s.track].clone();
        t.lane.slots = None;
        self.events.copied = Some((t, c));
        self.status = said!("{n} events copied   •   Ctrl+V puts them at the cursor", n);
    }
    fn events_paste(&mut self, s: &Scene, at: u64) -> Result<()> {
        let (from, c) = self.events.copied.clone().context("Copy some events first")?;
        let (track, place) = (s.track, s.place);
        let mut chosen = vec![];
        self.arrange_change("Paste events", |s| {
            // Their audio comes along where this track does not have it.
            let c = s.graft(track, &from, &c)?;
            let events = c.events().unwrap_or(&[]).to_vec();
            let op = Op::Paste(events, at);
            chosen = s.edit_events(track, place, &[], &op, &Progress::default())?;
            Ok(())
        })?;
        self.events.picks = chosen;
        Ok(())
    }
    /// The points of an event with one more, or with one moved to a content
    /// frame and value. It is chosen then.
    fn events_with(
        &mut self,
        s: &Scene,
        event: usize,
        at: f64,
        change: Option<(Option<usize>, f32)>,
    ) -> Result<Vec<Point>> {
        let (e, lane) = (&s.events()[event], self.events.lane);
        let map = self.now.session.warp_of(e)?;
        if let Lane::Setting(what) = lane {
            ensure!(what.is_in(&map), what.needs());
        }
        let mut all = match &self.events.draft {
            Some(d) if d.event == event && d.lane == lane => d.points.clone(),
            _ => raw_points(e, lane),
        };
        let frame = point_frame(e, lane, at)?;
        let (moved, value) = match change {
            Some((moved, value)) => (moved, value),
            // Without a change of what is heard.
            None => (None, automation::value(&all, frame).unwrap_or(lane.rest(&map))),
        };
        let mut shape = Shape::Linear;
        if let Some(i) = moved.filter(|i| *i < all.len()) {
            shape = all.remove(i).shape;
        }
        let i = all.partition_point(|p| p.at < frame);
        // Points stay in order: one that is dragged stops at its neighbours.
        let (i, frame) = match moved {
            Some(m) if i != m => {
                let m = m.min(all.len());
                let low = m.checked_sub(1).map_or(0, |k| all[k].at + 1);
                let high = all.get(m).map_or(u64::MAX, |p| p.at.saturating_sub(1));
                (m, frame.clamp(low.min(high), high))
            }
            _ => (i, frame),
        };
        if all.get(i).is_some_and(|p| p.at == frame) {
            all[i].value = value;
        } else {
            all.insert(i, Point::new(frame, value.clamp(0., 1.), shape));
        }
        self.events.point = Some(i);
        Ok(all)
    }
    fn events_unpoint(&mut self) -> Result<()> {
        let s = self.events_scene()?;
        let (event, lane) = (self.events.picks[0], self.events.lane);
        let mut all = raw_points(&s.events()[event], lane);
        let i = self.events.point.take().context("Choose a point of a curve first")?;
        ensure!(i < all.len(), "Choose a point of a curve first");
        all.remove(i);
        let step = vec![(vec![event], curve_op(lane, all))];
        self.events_run(step, "Drawing", "Point removed")
    }
}
/// Events that get the same value together, in order of the first of each.
fn groups<K: Copy + Eq + Hash>(
    picks: &[usize],
    events: &[Audio],
    key: impl Fn(&Audio) -> Result<K>,
) -> Result<Vec<(K, Vec<usize>)>> {
    let mut all: Vec<(K, Vec<usize>)> = vec![];
    let mut places = std::collections::HashMap::new();
    for &k in picks {
        let e = events.get(k).context("Choose an event first")?;
        let key = key(e)?;
        let i = *places.entry(key).or_insert_with(|| {
            all.push((key, vec![]));
            all.len() - 1
        });
        all[i].1.push(k);
    }
    Ok(all)
}
/// Edits that only change the list of events.
fn light(op: &Op) -> bool {
    matches!(
        op,
        Op::Open
            | Op::Move(_)
            | Op::Trim { .. }
            | Op::Slide(_)
            | Op::Split(..)
            | Op::Duplicate
            | Op::Delete { .. }
            | Op::SetGain(_)
            | Op::Pan(_)
            | Op::Each(Knob::Gain | Knob::Pan | Knob::FadeIn | Knob::FadeOut, _)
            | Op::Mute(_)
            | Op::Swap
            | Op::Shift(_)
            | Op::Quantize { .. }
            | Op::Cross(_)
            | Op::Fade { .. }
            | Op::Curve(..)
            | Op::Name(_)
            | Op::Color(_)
            | Op::Act(_)
            | Op::Carry(_)
            | Op::Reseed
    )
}
fn is_event(d: &Drag) -> bool {
    matches!(d.hit.action, Action::Event(_))
}
