// SPDX-License-Identifier: GPL-3.0-or-later
//! The clip launcher: its grid of tracks and scenes, launch settings, slot
//! editing by keyboard and pointer, and printing a performance.
//!
//! The grid may be edited while clips play. Such edits reach the engine track
//! by track, and the transport never restarts for them.
use super::clips::patterns::Aim;
use super::looper::{Dub, Take};
use super::*;
use crate::audio::automation as auto;
use audio::Launch;
use session::{
    follow::{Follow, Then, MAX_BARS, MAX_BEATS},
    launcher::{
        After, Cue, Mode, Motion, Quantum, Rail, Scene as Info, Start, Sweep, MAX_COLOR,
    },
    Clip as Region,
};
use std::collections::BTreeMap;
use ways::{
    ALL_AT_2, ALL_RELEASE, ALL_RELEASE_2, ALL_START, ALL_START_2, AT, AT_2, RELEASE, RELEASE_2, START,
    START_2,
};

#[path = "launch/again.rs"]
mod again;
#[path = "launch/comp.rs"]
pub mod comp;
#[path = "launch/counts.rs"]
mod counts;
#[path = "launch/groups.rs"]
pub mod groups;
#[path = "launch/sweeps.rs"]
pub mod sweeps;
#[path = "launch/blocks.rs"]
pub mod blocks;
#[path = "launch/ways.rs"]
pub mod ways;

pub const INTRO: &str =
    "Arrows move • Enter launches • Tab goes to the settings • H lists all keys";

/// The settings of both ways in the order in which they are shown: of a clip,
/// and of the project.
pub const WAYS: [Knob; 6] = [AT, AT_2, START, START_2, RELEASE, RELEASE_2];
const ALL_WAYS: [Knob; 5] = [ALL_START, ALL_START_2, ALL_RELEASE, ALL_RELEASE_2, ALL_AT_2];

const ONE_ROUND: &str = "A recording goes round once. Choose more rounds first";

/// Everything in the grid that can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The whole grid, behind its cells.
    Area,
    /// The body of a slot launches on release and can be dragged. Its play
    /// mark launches at once.
    Cell(usize, usize),
    Play(usize, usize),
    Scene(usize),
    Label(usize),
    Arm(usize),
    Stop(usize),
    Back(usize),
    /// The same for the tracks of a folder: one of its scenes, its name, the
    /// key that folds it, and those that stop or return its tracks.
    Group(u16, usize),
    GroupLabel(u16),
    GroupFold(u16),
    GroupStop(u16),
    GroupBack(u16),
    /// The same for a bus without a folder, whose slots hold automation.
    Rail(u16, usize),
    RailLabel(u16),
    RailStop(u16),
    RailBack(u16),
    StopAll,
    BackAll,
    AddScene,
    Chip(usize),
    /// Goes to this page of the settings, where they are too many for one.
    More(usize),
    /// The takes of the chosen slot, and the field that they lie in.
    Comp(takes::Part),
    Lanes,
    /// The key list, while it covers the grid.
    Help,
    /// Scroll bars, and the keys beside the scene names.
    Across,
    Down,
    Turn(i32),
}

/// What the keys of the grid do. `commands.rs` says which keys these are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Move(i32, i32),
    Page(i32, i32),
    Edge(bool),
    /// To the next block of filled slots, or to the one before.
    Block(i32),
    Tab(i32),
    Enter(bool),
    /// Launch the slot, or the scene, the second way.
    Second(bool),
    Copy,
    Cut,
    Paste,
    Duplicate,
    Delete,
    Carry(i32, i32),
    Insert(bool),
    Name,
    Color(i32),
    Stop(bool),
    Back(bool),
    Arm,
    Arrange,
    Pin,
    Overdub,
    /// Record into every armed track, or another take of what is there.
    Record(bool),
    Help,
    Escape,
}
impl Key {
    /// Keys that act again while held.
    fn repeats(self) -> bool {
        matches!(self, Self::Move(..) | Self::Page(..) | Self::Tab(_) | Self::Block(_))
    }
}
/// Where everything in the grid lies. Drawing and input share it.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Slots shown across and down, and their size.
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    pub row: f32,
}
impl Layout {
    pub const LABEL: f32 = 222.;
    pub const HEAD: f32 = 27.;
    pub const BAR: f32 = 10.;
    pub const CHIPS: f32 = 38.;
    pub fn new((x, y, w, h): (f32, f32, f32, f32), tracks: usize, scenes: usize) -> Self {
        let across = (w - Self::LABEL - Self::BAR - 8.).max(80.);
        let fit = ((across / 84.) as usize).max(1);
        let cols = fit.min(scenes.max(1));
        let least = crate::touch::room::or(28., 35.);
        let down = (h - Self::HEAD - Self::BAR - Self::CHIPS).max(28.);
        let rows = ((down / least) as usize).max(1);
        // Few tracks get taller rows, up to a comfortable size.
        let shown = rows.min(tracks.max(4)).max(1);
        Self {
            x,
            y,
            w,
            h,
            cols,
            rows,
            cell: (across / cols as f32).min(150.),
            row: (down / shown as f32).min(46.),
        }
    }
    pub fn col(&self, i: usize) -> f32 {
        self.x + Self::LABEL + i as f32 * self.cell
    }
    pub fn line(&self, i: usize) -> f32 {
        self.y + Self::HEAD + i as f32 * self.row
    }
    /// How many settings of a slot, or of a scene, stand side by side in so
    /// much room. That is the same for all of them, so that none moves away
    /// under the pointer when a choice brings others along.
    pub fn columns(room: f32, head: bool) -> usize {
        let (least, most) = if head { (100., 8) } else { (92., 18) };
        ((room / least) as usize).clamp(2, most)
    }
    /// Which of so many settings are on show, if `fit` of them have room. With
    /// more than one page, also this page and how many there are. The setting
    /// with the focus is always there.
    pub fn leaf(
        own: usize,
        fit: usize,
        focus: Option<usize>,
        leaf: usize,
    ) -> (std::ops::Range<usize>, Option<[usize; 2]>) {
        if own <= fit {
            return (0..own, None);
        }
        // The key to the next page takes the place of one.
        let each = fit - 1;
        let pages = own.div_ceil(each);
        let focus = focus.filter(|k| *k < own).map(|k| k / each);
        let now = focus.unwrap_or(leaf.min(pages - 1));
        let from = now * each;
        (from..(from + each).min(own), Some([now, pages]))
    }
    /// Lower edge of the last row.
    pub fn foot(&self) -> f32 {
        self.line(self.rows)
            .min(self.y + self.h - Self::CHIPS - Self::BAR)
    }
}
impl Default for Layout {
    fn default() -> Self {
        Self::new((12., 0., 1136., 236.), 6, 16)
    }
}

/// What a slot is doing. Each has a mark of its own as well as a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    Idle,
    Queued,
    Playing,
    Stopping,
    /// A take that waits for its first bar, and one that is being recorded.
    Armed,
    Recording,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Length,
    Quantum,
    Mode,
    Loop,
    LoopFrom,
    LoopFor,
    Entry,
    /// Whether the clip takes over the place of the one before it, as a switch.
    Legato,
    /// The ways to launch, of a clip and of the project.
    Way(ways::Way),
    Then,
    Plays,
    /// The next action waits for bars and beats instead of plays.
    Bars,
    Beats,
    /// How often it is the first action, and what happens otherwise.
    Chance,
    Second,
    SceneThen,
    SceneBars,
    /// Where random actions begin to draw.
    Seed,
    Name,
    Color,
    SceneName,
    SceneColor,
    SceneAdd,
    SceneCopy,
    SceneRemove,
    PinClip,
    Take,
    /// Which take of a slot plays.
    Which,
    Global,
    TakeBars,
    /// How often a recording goes round, and which round plays on.
    Rounds,
    Keeps,
    /// How good the round or the take is.
    Mark,
    /// The lanes with the takes of the slot.
    Comp,
    Overdub,
    /// When edits of a clip that plays are heard.
    Edits,
    /// Start the clip that plays once more.
    Again,
    /// What an automation clip leaves behind, its curves, and a new one.
    Ending,
    /// Choose another pattern, and link clips that are equal.
    Pattern,
    Equal,
    Curves,
    Automate,
    /// The automation of a folder's bus without its tracks.
    Alone,
    /// What the clips of a track do at their end that do not say it themselves.
    TrackThen,
    /// Keys of a MIDI input launch scenes, and whether its clock is followed.
    Pads,
    Clock,
    Print,
}
/// What `Lane::follow` asks for, as the setting shows it.
const FOLLOWS: [&str; 3] = ["Go on", "Arrange", "Next"];

/// One setting under the grid.
pub struct Chip {
    pub knob: Knob,
    pub label: &'static str,
    pub value: String,
    pub on: bool,
    /// Belongs to the project rather than to the focused slot.
    pub global: bool,
}
impl Chip {
    /// Everything that a setting of the project can say, so that its place
    /// does not move while it is changed. Numbers are as wide as zeros.
    pub fn sayings(&self) -> Vec<String> {
        let mut all: Vec<String> = match self.knob {
            Knob::Global => Quantum::ALL.iter().map(|q| q.name().into()).collect(),
            Knob::Rounds => session::takes::rounds::Rounds::ALL.iter().map(|r| r.name()).collect(),
            Knob::Edits => settings::Edits::ALL.iter().map(|e| e.name().into()).collect(),
            Knob::TakeBars => vec!["Open end".into(), "00 bars".into()],
            Knob::Print => vec!["On stop".into()],
            _ => vec![],
        };
        let zeros = |c: char| if c.is_ascii_digit() { '0' } else { c };
        all.push(self.value.chars().map(zeros).collect());
        all
    }
}

#[derive(Clone)]
pub enum Clipboard {
    Slot(Box<session::Track>, Box<Region>),
    /// Automation, and the name of the row that it is from.
    Sweep(Box<Sweep>),
    Scene(Info, Vec<(usize, session::Track, Region)>, Vec<(Rail, Sweep)>),
}
/// A pointer press that may become a drag.
#[derive(Clone, Copy)]
pub struct Grab {
    pub part: Part,
    from: (f32, f32),
    pub at: (f32, f32),
    pub moved: bool,
    /// It was pressed for the second way to launch.
    second: bool,
    scrolled: Instant,
}

/// What has the focus: the selected track, whole scenes, or those of a folder
/// or of a bus.
pub(super) type Chosen = (usize, bool, Option<u16>, Option<u16>);

#[derive(Default)]
pub struct Live {
    /// The takes of the chosen slot are on show below the grid, and their lanes.
    pub comp: bool,
    pub lanes: takes::Lanes,
    /// Focused scene. The focused track is the selected one, unless the scene
    /// key above the slots or a setting below them has the focus.
    pub slot: usize,
    pub head: bool,
    /// Whole scenes have the focus, but only for the tracks of this folder.
    pub folder: Option<u16>,
    /// The same for the slots of a bus that has no folder.
    pub bus: Option<u16>,
    pub chip: Option<usize>,
    /// Page of the settings.
    pub leaf: usize,
    pub pads: bool,
    pub running: bool,
    pub capture: bool,
    /// First row and scene in view.
    pub top: usize,
    pub left: usize,
    /// Rows that had room when the grid was last drawn.
    room: usize,
    /// Whose row it last showed.
    pub(super) shown: Option<Chosen>,
    pub armed: Vec<bool>,
    pub chips: Vec<Chip>,
    pub help: bool,
    pub grab: Option<Grab>,
    /// Performance frame of the last refresh.
    pub now: u64,
    /// The last transition heard on every track, and in every row with
    /// automation by its number, and those announced.
    pub(super) heard: BTreeMap<usize, Launch>,
    pub(super) announced: Vec<Launch>,
    turns: BTreeMap<usize, counts::Turn>,
    /// Settings that automation clips have left somewhere.
    left_at: Vec<sweeps::Left>,
    ground: counts::Ground,
    pub(super) events: Vec<Launch>,
    /// What was written to curves since the clips were launched.
    pub(super) written: Vec<auto::Written>,
    overflow: bool,
    pub(super) clipboard: Option<Clipboard>,
    /// A slot held down that does something once it is let go, and whether by
    /// the pointer.
    gate: Option<(usize, usize, bool)>,
    /// Every slot that is held, by whatever launched it.
    pub(super) held: Vec<(usize, usize)>,
    /// What is launched now is launched the second way.
    second: bool,
    /// Where clips stopped.
    places: BTreeMap<(usize, usize), ways::Stopped>,
    /// The session as the engine knows it.
    pub(super) base: Option<Session>,
    pub(super) take: Option<Take>,
    pub(super) dub: Option<Dub>,
    /// The present, where a test sets it.
    pub(super) moment: Option<Instant>,
    /// The tracks that open with the transport, if that is a folder's.
    among: Option<((usize, usize), Option<u16>)>,
    /// Stands in for devices in tests: every output opened so far.
    #[cfg(test)]
    pub(super) desk: Option<Vec<audio::simulated::Output>>,
}
impl Live {
    pub fn listen(&mut self, play: &Playback) {
        self.now = play.performed();
        self.ground_on(play);
        for e in play.drain_launches() {
            self.hear(e);
        }
        self.announced = play.queued();
        let (tracks, from) = play.drain_banked();
        self.turn_with(tracks, from);
        self.turn_on();
    }
    fn hear(&mut self, e: Launch) {
        self.stopped_at(e.track, e.frame);
        self.leave_to(&e);
        self.turn_to(&e);
        if let Some(dub) = &mut self.dub {
            dub.follow(&e);
        }
        self.heard.insert(e.track, e.clone());
        if self.capture {
            if self.events.len() < 60_000 {
                self.events.push(e)
            } else {
                self.overflow = true
            }
        }
    }
    /// Remember what a hand has done, for the print. More of the same movement
    /// takes the place of what is known of it.
    pub(super) fn note(&mut self, w: auto::Written) {
        if !self.capture {
            return;
        }
        let same = |x: &&mut auto::Written| {
            (x.owner, &x.param, x.shift, x.from) == (w.owner, &w.param, w.shift, w.from)
        };
        let room = self.written.len() < 60_000;
        match self.written.iter_mut().rev().find(same) {
            Some(x) => *x = w,
            None if room => self.written.push(w),
            None => self.overflow = true,
        }
    }
    pub fn armed(&self, track: usize) -> bool {
        self.armed.get(track) == Some(&true)
    }
    /// The slot heard on a track.
    pub fn sounding(&self, track: usize) -> Option<usize> {
        self.heard.get(&track)?.slot
    }
    /// Whether the launcher rather than the arrangement has this track.
    pub fn owns(&self, track: usize) -> bool {
        self.heard
            .get(&track)
            .is_some_and(|e| e.slot.is_some() || e.stop)
    }
    /// The same for any track or row.
    pub fn owns_any(&self) -> bool {
        self.heard.values().any(|e| e.slot.is_some() || e.stop)
    }
    fn waiting(&self, track: usize) -> Option<&Launch> {
        self.announced.iter().rev().find(|e| e.track == track)
    }
    pub fn state(&self, track: usize, slot: usize) -> Now {
        self.seated(self.seat(track, slot), slot)
    }
    /// The same for exactly this number.
    fn seated(&self, track: usize, slot: usize) -> Now {
        if let Some(t) = self.take.as_ref().filter(|t| t.is(track, slot)) {
            return if self.now < t.start {
                Now::Armed
            } else if self.sounding(track) == Some(slot) {
                Now::Playing
            } else {
                Now::Recording
            };
        }
        let queued = self.waiting(track);
        let playing = self.sounding(track) == Some(slot) && self.progress(track).is_some();
        match (playing, queued) {
            (_, Some(e)) if e.slot == Some(slot) => Now::Queued,
            (true, Some(_)) => Now::Stopping,
            (true, None) => Now::Playing,
            _ => Now::Idle,
        }
    }
    /// Frames from the clip's start to where it plays. None once it is over.
    pub fn progress(&self, track: usize) -> Option<u64> {
        let e = self.heard.get(&track)?;
        let clip = e.clip.as_ref()?;
        let age = self.now.saturating_sub(e.frame);
        Motion::new(clip, e.bpm, e.rate).at(e.from, age).map(|s| s.pos)
    }
    /// How much of a take is recorded, in frames.
    pub fn recorded(&self) -> u64 {
        let take = self.take.as_ref();
        take.map_or(0, |t| self.now.saturating_sub(t.start))
    }
    /// Whether a transition of this track is announced.
    pub fn queued(&self, track: usize) -> bool {
        self.waiting(track).is_some()
    }
    /// A take is being recorded into a slot.
    pub fn taping(&self) -> bool {
        self.take.as_ref().is_some_and(|t| self.now >= t.start)
    }
    pub fn overdubbing(&self) -> bool {
        self.dub.is_some()
    }
}

/// Whether two states of a project differ only in what the launcher may change
/// while clips play.
pub(super) fn launcher_only(a: &Session, b: &Session) -> bool {
    // Points of curves reach the engine by themselves, if it has the curves.
    let bare = |curves: &[auto::Curve]| -> Vec<auto::Curve> {
        let bare = |c: &auto::Curve| auto::Curve {
            points: vec![],
            ..c.clone()
        };
        curves.iter().map(bare).collect()
    };
    let buses = |s: &Session| {
        let mut r = s.routing.clone();
        for b in &mut r.buses {
            b.curves = bare(&b.curves);
            // Comments never reach the engine, and the cue has its own way.
            (b.comment, b.cue) = (String::new(), false);
            b.sweeps = vec![];
        }
        r.master = audio::routing::Master {
            curves: bare(&r.master.curves),
            modulation: std::mem::take(&mut r.master.modulation),
            ..Default::default()
        };
        r
    };
    let same_params = |a: &session::Lane, b: &session::Lane| {
        let (a, b) = (auto::params(a), auto::params(b));
        b.iter().all(|p| a.contains(p))
    };
    let clips = |l: &session::Lane| -> Vec<Region> {
        let quiet = |c: &Region| Region {
            comment: String::new(),
            ..c.clone()
        };
        l.clips.iter().map(quiet).collect()
    };
    let rest = |l: &session::Lane| session::Lane {
        automation: vec![],
        pan_curve: vec![],
        stepped: false,
        curves: bare(&l.curves),
        slots: None,
        sweeps: vec![],
        sequence: None,
        notes: vec![],
        has_appended_audio: false,
        follow: 0,
        // Names and looks never reach the engine, and the mixer has a way of
        // its own.
        name: String::new(),
        folder: 0,
        look: Default::default(),
        volume: 0.,
        pan: 0.,
        mute: false,
        solo: false,
        comment: String::new(),
        clips: clips(l),
        routing: audio::routing::Channel {
            cue: false,
            ..l.routing.clone()
        },
        ..l.clone()
    };
    a.tracks.len() == b.tracks.len()
        && a.time_same(b)
        && (a.bus_gain, &a.extra_groups) == (b.bus_gain, &b.extra_groups)
        && buses(a) == buses(b)
        && a.tracks.iter().zip(&b.tracks).all(|(x, y)| {
            let same = x.same_audio(y);
            same_params(&x.lane, &y.lane)
                && audio::modulation::carried::fits(&x.lane, &y.lane)
                && auto::note_ahead(&y.lane) <= auto::note_ahead(&x.lane)
                && (same || x.continues(y) || y.continues(x) || x.takes_notes() && y.takes_notes())
                && x.lane.skips() == y.lane.skips()
                && rest(&x.lane) == rest(&y.lane)
        })
}
fn sixteenths(frames: u64, bpm: Bpm) -> f64 {
    frames as f64 * bpm.f64() / (RATE as f64 * 15.)
}
/// Move by sixteenths from the nearest one, so that frames never add up wrong.
fn stepped(frames: u64, bpm: Bpm, d: i32) -> u64 {
    let at = sixteenths(frames, bpm).round() as i64 + d as i64;
    (at.max(0) as f64 * RATE as f64 * 15. / bpm.f64()).round() as u64
}
/// A length in bars and sixteenths of them.
pub(super) fn span_text(frames: u64, bpm: Bpm, bar: f64) -> String {
    let bar = 4. * bar;
    let n = sixteenths(frames, bpm);
    if (n / bar - (n / bar).round()).abs() < 1e-3 && n >= bar {
        let bars = (n / bar).round();
        return format!("{bars} bar{}", if bars == 1. { "" } else { "s" });
    }
    let n = (n * 100.).round() / 100.;
    if n > 0. && n % 4. == 0. {
        return format!("{} beat{}", n / 4., if n == 4. { "" } else { "s" });
    }
    format!("{n}/16")
}

impl Studio {
    pub(super) fn moment(&self) -> Instant {
        self.live.moment.unwrap_or_else(Instant::now)
    }
    /// How far the performance is ahead of a place on the timeline that is heard
    /// about now.
    pub(super) fn live_ahead(&self, at: u64) -> u64 {
        let Some(p) = &self.play else { return 0 };
        let Some(lap) = p.lap() else { return 0 };
        // Both clocks may have moved on over the wrap since `at` was read.
        let now = p.performed();
        let round = (now + lap.len() / 2).saturating_sub(at) / lap.len();
        round * lap.len()
    }
    pub fn performing(&self) -> bool {
        self.live.running
    }
    pub fn grid_ready(&self) -> bool {
        self.tab == Tab::Tools(9) && !self.now.session.tracks.is_empty()
    }
    pub(super) fn grid_layout(&self) -> Layout {
        let area = self.hits.iter().find(|h| h.action == Grid(Part::Area));
        let (tracks, scenes) = (self.grid_rows().len(), self.now.session.scene_count());
        area.map_or(Layout::default(), |h| {
            Layout::new((h.x, h.y, h.w, h.h), tracks, scenes)
        })
    }
    /// Keep focus and scrolling inside a project that may have changed.
    pub(super) fn grid_tidy(&mut self) {
        let (tracks, scenes) = (
            self.now.session.tracks.len(),
            self.now.session.scene_count(),
        );
        if self.live.armed.len() != tracks {
            // Tracks have moved. Never record onto a neighbour.
            self.live.armed = vec![false; tracks];
        }
        self.grid_settle();
        let (l, rows) = (self.grid_layout(), self.grid_rows().len());
        let row = self.grid_row();
        let live = &mut self.live;
        live.slot = live.slot.min(scenes - 1);
        live.left = live.left.min(scenes.saturating_sub(l.cols));
        // Takes below the grid and a smaller window leave less room. Then the
        // chosen row stays in view, if it was.
        let had = std::mem::replace(&mut live.room, l.rows);
        let seen = |i: &usize| (live.top..live.top + had).contains(i);
        if let Some(i) = row.filter(|i| (1..had).contains(&l.rows) && seen(i)) {
            live.top = live.top.max((i + 1).saturating_sub(l.rows));
        }
        live.top = live.top.min(rows.saturating_sub(l.rows));
        self.slot_lanes_follow();
    }
    /// A track that was chosen anywhere else comes into view, once. Then the
    /// grid can be scrolled away from it.
    pub(super) fn grid_follow(&mut self) {
        self.grid_tidy();
        let l = &self.live;
        let now = Some((self.now.track, l.head, l.folder, l.bus));
        if std::mem::replace(&mut self.live.shown, now) != now && self.grid_row().is_some() {
            self.grid_reveal();
        }
    }
    /// Scroll as little as possible to show the focused slot.
    fn grid_reveal(&mut self) {
        self.grid_settle();
        let l = self.grid_layout();
        let row = self.grid_row();
        let live = &mut self.live;
        live.left = live
            .left
            .min(live.slot)
            .max((live.slot + 1).saturating_sub(l.cols));
        if let Some(i) = row {
            live.top = live.top.min(i).max((i + 1).saturating_sub(l.rows));
        }
        self.grid_tidy();
    }
    /// Show a scene without launching it.
    pub(super) fn grid_scene(&mut self, slot: usize) {
        self.live.slot = slot.min(self.now.session.scene_count() - 1);
        self.live.chip = None;
        self.grid_reveal();
    }
    pub(super) fn grid_focus(&mut self, track: usize, slot: usize) {
        if self.now.track != track {
            if !self.live.running {
                self.finish_write();
            } else if self.envelope.mode == 3 {
                // It writes whatever curve is shown, and must not go astray.
                self.finish_write();
                self.envelope.mode = 0;
            }
            self.now.track = track;
            self.now.clip = 0;
        }
        self.live.slot = slot;
        self.live.head = false;
        (self.live.folder, self.live.bus) = (None, None);
        self.live.chip = None;
        self.grid_reveal();
    }

    // -------------------------------------------------- engine and session

    /// Bring a running engine up to date without a restart. False if the change
    /// goes beyond the launcher.
    pub(super) fn live_sync(&mut self) -> Result<bool> {
        let (Some(p), Some(base)) = (&self.play, &self.live.base) else {
            return Ok(false);
        };
        let view = self.slot_heard()?;
        let s = view.as_ref().unwrap_or(&self.now.session);
        if !p.carries(s) || !launcher_only(base, s) {
            return Ok(false);
        }
        // Between stored audio and notes played live there is no crossfade.
        if (0..s.tracks.len()).any(|i| base.written(i).is_ok() != s.written(i).is_ok()) {
            return Ok(false);
        }
        let pairs = || base.tracks.iter().zip(&s.tracks);
        // One that takes the notes of another track plays them by itself.
        let taken: Vec<_> = (0..s.tracks.len()).flat_map(|i| s.posts(i)).collect();
        // Curves of the groove move notes as its settings do.
        let groove = (base.play.groove, auto::lilt::Lilt::of(base));
        let beat = groove == (s.play.groove, auto::lilt::Lilt::of(s));
        if !beat && audio::modulation::follows_groove(s) {
            return Ok(false);
        }
        let alike = beat && base.play == s.play;
        let mut other = taken
            .iter()
            .map(|(k, _)| (&base.tracks[*k].lane, &s.tracks[*k].lane));
        let differ = |(a, b): (&session::Lane, &session::Lane)| {
            (&a.clips, &a.slots, &a.sequence, a.follow)
                != (&b.clips, &b.slots, &b.sequence, b.follow)
        };
        if other.any(differ) || !alike && !taken.is_empty() {
            return Ok(false);
        }
        // Rows with other automation clips. The engine needs a line for each
        // setting that they move.
        let rails: Vec<Rail> = s
            .rails()
            .filter(|r| {
                let follow = |s| sweeps::follow_of(s, r.number());
                let none = s.sweeps(*r).is_empty() && base.sweeps(*r).is_empty();
                !none && (s.sweeps(*r) != base.sweeps(*r) || follow(s) != follow(base))
            })
            .collect();
        if !rails.is_empty() && !p.takes_sweeps(s) {
            return Ok(false);
        }
        // Tracks whose chords others listen to say them anew.
        let anew: Vec<u16> = pairs()
            .filter(|(a, b)| auto::notes_differ(a, b))
            .map(|(_, b)| b.lane.routing.id)
            .filter(|id| *id != 0)
            .collect();
        for (i, (old, new)) in pairs().enumerate() {
            let same = old.same_audio(new);
            let hears = new.lane.lanes().into_iter().flat_map(|l| &l.sequence);
            let hears = hears.flat_map(|q| q.fx.all());
            let told = hears
                .filter_map(session::notefx::source)
                .any(|id| anew.contains(&id));
            let kept = same
                && !told
                && (&old.lane.slots, old.lane.follow) == (&new.lane.slots, new.lane.follow)
                && old.lane.sequence == new.lane.sequence
                && (alike || !new.takes_notes() && !new.lane.acting());
            if !kept {
                match self.edits_wait() {
                    true => p.bank_later(i, old, new, s)?,
                    false => p.bank(i, old, new, s)?,
                }
            }
        }
        for rail in rails {
            p.sweep(s, rail, self.edits_wait())?;
        }
        for (owner, param) in auto::changed(base, s) {
            p.curve(s, owner, &param);
        }
        p.update(s);
        if (&base.launcher.scenes, base.launcher.seed) != (&s.launcher.scenes, s.launcher.seed) {
            p.follow_scenes(s)?;
        }
        if base.launch_quantum() != s.launch_quantum() {
            p.set_quantum(s.launch_quantum())?;
        }
        if base.launcher.habits() != s.launcher.habits() {
            p.set_habits(s.launcher.habits())?;
        }
        self.live.base = Some(s.clone());
        Ok(true)
    }
    /// Whether undo can go back without interrupting a performance.
    pub(super) fn live_can_restore(&self, r: Option<&Revision>) -> bool {
        if self.live.take.is_some() {
            return false;
        }
        match (&self.play, r) {
            (Some(p), Some(r)) => {
                let tempo = || !r.session.time_same(&self.now.session);
                p.carries(&r.session) || self.tempo_bound().is_none() && tempo()
            }
            _ => true,
        }
    }
    /// One undoable change to slots or scenes, also while clips play.
    pub(super) fn grid_change(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Session) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        // Whoever turns a knob goes on doing that while clips change.
        let live = self.live.running;
        if !live {
            self.finish_write();
        }
        let mut next = self.now.clone();
        next.session.use_phrases_everywhere()?;
        change(&mut next.session)?;
        next.session.conform()?;
        let base = std::mem::replace(&mut self.now, next);
        if live {
            self.commit_step(base);
        } else {
            self.commit(base);
        }
        self.grid_tidy();
        self.rebuild()?;
        self.status = format!("{status} • Ctrl+Z to undo");
        Ok(())
    }
    /// Start the transport for a launch, from the cursor. A stopped transport
    /// starts together with the clips, and true tells that it did.
    pub(super) fn live_start(&mut self, opening: audio::performance::Opening) -> Result<bool> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        if self.play.as_ref().is_some_and(Playback::done) {
            self.pause()?;
        }
        let fresh = self.play.is_none();
        if fresh {
            self.start_with(opening)?;
        }
        if let Some(play) = &self.play {
            play.cue.silence();
        }
        if !self.live.running {
            self.live.written.clear();
        }
        self.live.running = true;
        Ok(fresh && opening.is_some())
    }
    fn live_status(&mut self, what: &str) {
        let end = if self.live.capture {
            "Space prints it to the arrangement"
        } else {
            "Space ends the performance"
        };
        self.status = format!("{what} • {end}");
    }
    pub(super) fn open_output(&mut self, opening: audio::performance::Opening) -> Result<Playback> {
        let roll = audio::takes::Roll {
            mix: self.master_open()?,
            click: self.control.click,
            beat: self.phones.beat,
            among: self.live.among.take(),
            ..Default::default()
        };
        let play = self.open_rolling(opening, roll);
        if play.is_err() {
            self.master_undo();
        }
        play
    }
    fn open_rolling(
        &mut self,
        opening: audio::performance::Opening,
        mut roll: audio::takes::Roll,
    ) -> Result<Playback> {
        roll.begin = self.meet_start(roll.intro, false);
        self.hand_roll(&mut roll);
        (roll.second, roll.places) = (self.live.second, self.places());
        let alone = self.lanes_heard()?;
        let (at, cycle) = (self.cursor, self.looping);
        let s = alone.unwrap_or_else(|| self.now.session.clone());
        let s = &s;
        let roll = match self.hand_begin(s, (at, cycle), opening, roll)? {
            Ok(play) => return Ok(play),
            Err(roll) => roll,
        };
        #[cfg(test)]
        if let Some(desk) = &mut self.live.desk {
            let (play, out) = Playback::simulated_roll(s, at, cycle, RATE, opening, roll)?;
            desk.push(out);
            return Ok(play);
        }
        Playback::on(&self.rig(), s, at, cycle, opening, roll).context("Check the audio output")
    }
    fn player(&self) -> Result<&Playback> {
        self.play.as_ref().context("Start the transport first")
    }
    /// Press or let go of a filled slot, as its launch mode has it.
    pub(super) fn slot_press(&mut self, i: usize, j: usize, down: bool) -> Result<()> {
        // Automation is launched beside the music of its track, and no
        // recording ends for it.
        let i = self.slot_number(i, j);
        let mut begun = false;
        if down {
            begun = self.live_start(Some((Some(i), j)))?;
            self.take_make_way(Some(i), Some(j))?;
        } else if self.play.is_none() {
            return Ok(());
        }
        self.live.held.retain(|h| *h != (i, j));
        if down {
            self.live.held.push((i, j));
        }
        if !begun {
            let play = self.player()?;
            match down && self.live.second {
                true => play.press_second(i, j)?,
                false => play.press(i, j, down)?,
            }
        }
        if down {
            let name = self.slot_name(i, j);
            let way = if self.live.second { " the second way" } else { "" };
            self.live_status(&format!("Launching {name}{way}"));
        }
        Ok(())
    }
    /// Launch raw, whatever the mode: scenes, pads and the tool page.
    pub(super) fn launch(&mut self, track: Option<usize>, slot: Option<usize>) -> Result<()> {
        if let Some(j) = slot {
            let any = match track {
                Some(i) => self.cue_at(i, j).is_some(),
                None => self.scene_filled(j),
            };
            ensure!(any, "Empty slot or scene");
        }
        let begun = self.live_start(slot.map(|j| (track, j)))?;
        self.take_make_way(track, slot)?;
        match slot {
            Some(_) if begun => {}
            Some(j) if self.live.second => self.player()?.second(track, j)?,
            Some(_) => self.player()?.launch(track, slot)?,
            None => self.player()?.give_back(track)?,
        }
        let way = if self.live.second { " the second way" } else { "" };
        let what = match (track, slot) {
            (None, Some(j)) => format!("Launching scene {}{way}", j + 1),
            (Some(_), Some(j)) => format!("Launching slot {}{way}", j + 1),
            (Some(i), None) if i >= self.now.session.tracks.len() => "Returning this bus".into(),
            (Some(_), None) => "Returning this track".into(),
            _ => "Returning every track".into(),
        };
        self.live_status(&what);
        Ok(())
    }
    pub(super) fn halt(&mut self, track: Option<usize>) -> Result<()> {
        let any = match track {
            Some(i) => self.launched(i),
            None => self.launched_any(),
        };
        ensure!(any && self.play.is_some(), "No launched clip to stop");
        self.take_make_way(track, None)?;
        self.player()?.halt(track)?;
        self.live_status(match track.map(Rail::numbered) {
            Some(Some(Rail::Bus(_))) => "Stopping the automation of this bus",
            Some(_) => "Stopping this track",
            None => "Stopping every launched track",
        });
        Ok(())
    }
    /// Whether something of a track or row is launched, waits or is recorded.
    fn launched(&self, i: usize) -> bool {
        self.live.holds(i) || self.live.waits(i) || self.taking(i)
    }
    fn launched_any(&self) -> bool {
        let all = groups::numbers(&self.now.session, None);
        all.into_iter().any(|i| self.launched(i))
    }
    pub(super) fn slot_name(&self, i: usize, j: usize) -> String {
        match self.cue_at(i, j).map(|c| c.name.as_str()) {
            Some(name) if !name.is_empty() => name.into(),
            _ => format!("{} {}", self.rail_name(sweeps::rail_of(i)), j + 1),
        }
    }
    /// What Enter or a click does to a slot.
    pub(super) fn slot_act(&mut self, i: usize, j: usize) -> Result<()> {
        self.grid_focus(i, j);
        if self.live.take.as_ref().is_some_and(|t| t.is(i, j)) {
            return self.take_finish(true);
        }
        if self.cue_at(i, j).is_some() {
            return self.slot_press(i, j, true);
        }
        if self.live.armed(i) {
            return self.take_begin(i, j);
        }
        self.pin(i, j)
    }
    pub(super) fn pin(&mut self, i: usize, j: usize) -> Result<()> {
        let clip = self.now.clip;
        ensure!(self.now.track == i, "Select a clip on this track first");
        self.grid_change("Clip pinned", |s| s.set_slot(i, j, Some(clip)))
    }
    pub(super) fn arm(&mut self, i: usize) -> Result<()> {
        self.grid_tidy();
        ensure!(i < self.live.armed.len(), "Choose a track");
        let on = !self.live.armed[i];
        self.live.armed[i] = on;
        let lane = &self.now.session.tracks[i].lane;
        let kinds = session::mixed::Kind::ALL.map(|k| lane.records(k));
        self.status = match (on, kinds) {
            (false, _) => "Track no longer armed",
            (_, [true, true]) => {
                "Armed for notes and audio • press an empty slot to record into it and the next"
            }
            (_, [true, _]) => "Armed for notes • press an empty slot to record into it",
            _ => "Armed for audio • press an empty slot to record into it",
        }
        .into();
        Ok(())
    }

    // ------------------------------------------------------------- editing

    fn copy(&mut self) -> Result<()> {
        let (s, j) = (&self.now.session, self.live.slot);
        if self.live.folder.is_none() && self.sweep_here().is_some() {
            return self.sweep_copy();
        }
        ensure!(self.live.bus.is_none(), "This slot is empty");
        if self.live.head {
            let filled = |(i, t): (usize, &session::Track)| {
                t.lane.slot(j).map(|c| (i, t.clone(), c.clone()))
            };
            let own = self.grid_tracks();
            let tracks = s.tracks.iter().enumerate();
            let slots: Vec<_> = tracks
                .filter(|t| own.contains(&t.0))
                .filter_map(filled)
                .collect();
            let rails = groups::numbers(s, self.live.folder).into_iter();
            let sweeps: Vec<(Rail, Sweep)> = rails
                .map(sweeps::rail_of)
                .filter_map(|r| Some((r, s.sweep(r, j)?.clone())))
                .collect();
            let n = slots.len() + sweeps.len();
            ensure!(self.live.folder.is_none() || n > 0, groups::NONE);
            self.status = format!("Scene {} copied, {n} clips", j + 1);
            self.live.clipboard = Some(Clipboard::Scene(s.scene(j), slots, sweeps));
            return Ok(());
        }
        let t = &s.tracks[self.now.track];
        let c = t.lane.slot(j).context("This slot is empty")?.clone();
        self.live.clipboard = Some(Clipboard::Slot(Box::new(t.clone()), Box::new(c)));
        self.status = format!("{} copied", self.slot_name(self.now.track, j));
        Ok(())
    }
    fn paste(&mut self) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        match self.live.clipboard.clone() {
            None => anyhow::bail!("Copy a slot or scene first"),
            Some(Clipboard::Sweep(x)) => self.sweep_paste(&x),
            Some(Clipboard::Slot(..)) if self.live.bus.is_some() => anyhow::bail!(sweeps::TRACK),
            Some(Clipboard::Slot(from, clip)) => {
                ensure!(!self.live.head, "Choose a slot for this clip");
                self.grid_change("Slot pasted", |s| s.paste_slot(&from, &clip, i, j))
            }
            Some(Clipboard::Scene(info, slots, sweeps)) => {
                self.scenes_free()?;
                self.grid_change("Scene pasted", |s| {
                    s.insert_scene(j + 1)?;
                    s.scenes_mut()[j + 1] = info;
                    for (i, from, clip) in &slots {
                        // In another project a track may be missing. The clip
                        // brings its own then.
                        let mut i = *i;
                        if i >= s.tracks.len() {
                            let bare = session::transfer::Clips {
                                lanes: vec![(0, from.clone(), vec![])],
                                len: 0,
                                along: vec![],
                                blocks: vec![],
                            };
                            s.drop_clips(&bare, 0, usize::MAX)?;
                            i = s.tracks.len() - 1;
                        }
                        s.paste_slot(from, clip, i, j + 1)?;
                    }
                    Self::sweeps_paste(s, &sweeps, j + 1)
                })?;
                self.live.slot = j + 1;
                self.grid_reveal();
                Ok(())
            }
        }
    }
    fn duplicate(&mut self) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        ensure!(self.live.folder.is_none(), groups::WHOLE);
        if let Some((rail, j)) = self.sweep_here() {
            return self.sweep_duplicate(rail, j);
        }
        ensure!(self.live.bus.is_none(), "This slot is empty");
        if self.live.head {
            self.scenes_free()?;
            self.grid_change("Scene duplicated", |s| s.duplicate_scene(j))?;
            self.live.slot = j + 1;
        } else {
            let t = self.now.session.tracks[i].clone();
            let clip = t.lane.slot(j).context("This slot is empty")?.clone();
            let count = self.now.session.scene_count();
            let free = (j + 1..count).find(|&k| self.now.session.slot_free(i, k));
            let to = free.unwrap_or(count);
            self.grid_change("Slot duplicated", |s| {
                if to == count {
                    s.insert_scene(count)?;
                }
                s.paste_slot(&t, &clip, i, to)
            })?;
            self.live.slot = to;
        }
        self.grid_reveal();
        Ok(())
    }
    fn remove(&mut self) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        if let Some(id) = self.live.folder {
            return self.group_clear(id, j);
        }
        if let Some((rail, j)) = self.sweep_here() {
            return self.grid_change("Slot cleared", |s| s.put_sweep(rail, j, None));
        }
        ensure!(self.live.bus.is_none(), "This slot is empty");
        if self.live.head {
            self.scenes_free()?;
            return self.grid_change("Scene removed", |s| s.remove_scene(j));
        }
        ensure!(
            self.now.session.tracks[i].lane.slot(j).is_some(),
            "This slot is empty"
        );
        self.grid_change("Slot cleared", |s| s.put_slot(i, j, None))
    }
    /// Move or copy a slot. Two filled slots of one track change places.
    fn move_slot(&mut self, from: (usize, usize), to: (usize, usize), copy: bool) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let t = self.now.session.tracks[from.0].clone();
        let clip = t.lane.slot(from.1).context("This slot is empty")?.clone();
        let there = self.now.session.tracks[to.0].lane.slot(to.1).cloned();
        // Automation in the other slot changes places with it as well.
        let row = Rail::Track(from.0);
        let swept = self.now.session.sweep(row, to.1);
        let swept = swept.filter(|_| from.0 == to.0).cloned();
        let taken = there.is_some() || swept.is_some();
        let status = match (copy, from.0 == to.0, taken) {
            (true, ..) => "Slot copied",
            (_, true, true) => "Slots exchanged",
            _ => "Slot moved",
        };
        self.grid_change(status, |s| {
            s.bring_slot(&t, &clip, to.0, to.1, !copy)?;
            if !copy {
                match there.as_ref().filter(|_| from.0 == to.0) {
                    Some(back) => s.bring_slot(&t, back, from.0, from.1, true)?,
                    None if swept.is_some() => s.put_sweep(row, from.1, swept)?,
                    None => s.put_slot(from.0, from.1, None)?,
                }
            }
            Ok(())
        })?;
        self.grid_focus(to.0, to.1);
        Ok(())
    }
    fn carry(&mut self, dx: i32, dy: i32) -> Result<()> {
        let s = &self.now.session;
        let (i, j) = (self.now.track, self.live.slot);
        let next = j as i64 + dx as i64;
        let to = usize::try_from(next).ok().filter(|k| *k < s.scene_count());
        ensure!(self.live.folder.is_none(), groups::WHOLE);
        if let Some((rail, j)) = self.sweep_here() {
            let row = self.rail_beside(rail, dy);
            let (Some(row), Some(to)) = (row, to) else {
                anyhow::bail!("No room that way");
            };
            let free = match row {
                Rail::Track(i) => s.slot_free(i, to),
                row => s.sweep(row, to).is_none(),
            };
            ensure!(row == rail || free, "The slot on that track is taken");
            return self.sweep_move((rail, j), (row, to), false);
        }
        ensure!(self.live.bus.is_none(), "This slot is empty");
        if self.live.head {
            let to = to.filter(|_| dy == 0).context("No room that way")?;
            self.scenes_free()?;
            self.grid_change("Scene moved", |s| s.move_scene(j, to))?;
            self.live.slot = to;
            self.grid_reveal();
            return Ok(());
        }
        let row = self.grid_beside(i, dy);
        let (Some(row), Some(to)) = (row, to) else {
            anyhow::bail!("No room that way");
        };
        ensure!(
            row == i || s.slot_free(row, to),
            "The slot on that track is taken"
        );
        self.move_slot((i, j), (row, to), false)
    }
    /// Put the focused slot into the arrangement at a frame.
    fn arrange(&mut self, i: usize, j: usize, at: u64) -> Result<()> {
        if let Some((rail, _)) = self.sweep_at(i, j) {
            return self.sweep_arrange(rail, j, at);
        }
        ensure!(
            !self.live.running,
            "Stop the performance before changing the arrangement"
        );
        let mut end = 0;
        self.grid_change("Slot written into the arrangement", |s| {
            end = s.arrange_slot(i, j, at)?;
            Ok(())
        })?;
        let clips = &self.now.session.tracks[i].lane.clips;
        self.now.track = i;
        self.now.clip = clips.iter().position(|c| c.start == at).unwrap_or(0);
        // Pressing the key again writes the next pass behind this one.
        self.cursor = end.min(self.now.session.end());
        Ok(())
    }
    fn grid_color(&mut self, d: i32) -> Result<()> {
        let (i, j) = (self.grid_number(), self.live.slot);
        let turn = |c: u8| (c as i32 + d).rem_euclid(MAX_COLOR as i32 + 1) as u8;
        ensure!(self.live.bus.is_none() || self.cue_on().is_some(), "This slot is empty");
        if self.live.head && self.cue_on().is_none() {
            return self.grid_change("Scene colour changed", |s| {
                let scene = &mut s.scenes_mut()[j];
                scene.color = turn(scene.color);
                Ok(())
            });
        }
        self.slot_cue("Clip colour changed", i, j, |c| c.color = turn(c.color))
    }
    fn slot_cue(
        &mut self,
        status: &str,
        i: usize,
        j: usize,
        change: impl FnOnce(&mut Cue),
    ) -> Result<()> {
        match self.sweep_at(i, j).map(|x| x.0) {
            Some(rail) => {
                self.grid_change(status, |s| s.edit_sweep(rail, j, |x| x.set_cue(change)))
            }
            None => self.grid_change(status, |s| s.edit_slot(i, j, |c| c.set_cue(change))),
        }
    }
    fn grid_name(&mut self) -> Result<()> {
        let slot = !self.live.head || self.live.bus.is_some();
        ensure!(!slot || self.cue_on().is_some(), "This slot is empty");
        self.launch_name_open()
    }
    /// The name being edited: of the focused scene, or of the clip in a slot.
    pub(super) fn grid_label(&self) -> (Option<usize>, usize, String) {
        let j = self.live.slot;
        match self.cue_on() {
            Some(cue) => (Some(self.grid_number()), j, cue.name.clone()),
            None if self.live.head => (None, j, self.now.session.scene(j).name),
            None => (Some(self.now.track), j, String::new()),
        }
    }
    pub(super) fn grid_rename(&mut self, track: Option<usize>, j: usize, name: &str) -> Result<()> {
        let name: String = name.trim().chars().take(80).collect();
        match track {
            Some(i) => self.slot_cue("Clip renamed", i, j, |c| c.name = name),
            None => self.grid_change("Scene renamed", |s| {
                let scenes = s.scenes_mut();
                scenes.get_mut(j).context("Choose a scene")?.name = name;
                Ok(())
            }),
        }
    }

    // ------------------------------------------------------------ settings

    /// Settings of whatever has the focus, then those of the project.
    pub(super) fn grid_chips(&self) -> Vec<Chip> {
        let s = &self.now.session;
        let (i, j, live) = (self.now.track, self.live.slot, &self.live);
        let mut out = vec![];
        let mut add = |knob, label, value: String, on, global| {
            out.push(Chip {
                knob,
                label,
                value,
                on,
                global,
            })
        };
        let color = |c: u8| {
            if c == 0 {
                "Track".into()
            } else {
                c.to_string()
            }
        };
        let named = |n: &str| if n.is_empty() { "-".into() } else { n.into() };
        let swept = self.sweep_shown();
        let clip = match swept {
            Some((_, x)) => Some(std::borrow::Cow::Owned(x.clip((s.bpm, s.rate)))),
            None if live.head => None,
            None => s.tracks.get(i).and_then(|t| t.lane.launched(j)),
        };
        let free = clip.is_none();
        // One for the whole project. It stands with whatever draws by it.
        let seed = s.launcher.seed;
        if clip.is_none() && live.head && live.bus.is_none() {
            let scene = s.scene(j);
            add(Knob::SceneName, "Name", named(&scene.name), false, false);
            let hue = match scene.color {
                0 => "None".into(),
                n => n.to_string(),
            };
            add(Knob::SceneColor, "Color", hue, false, false);
            let then = scene.follow.map_or("Go on", |f| f.then.name());
            let set = scene.follow.is_some();
            add(Knob::SceneThen, "Then", then.into(), set, false);
            if let Some(f) = scene.follow {
                let bars = arrange::count(f.bars as usize, "bar");
                add(Knob::SceneBars, "After", bars, true, false);
                if f.then == Then::Random {
                    add(Knob::Seed, "Seed", seed.to_string(), seed > 0, false);
                }
            }
            add(Knob::SceneAdd, "Insert", "Before".into(), false, false);
            add(Knob::SceneCopy, "Duplicate", "After".into(), false, false);
            add(Knob::SceneRemove, "Delete", "Scene".into(), false, false);
            if self.sweep_refusal().is_none() {
                add(Knob::Automate, "Automation", "New".into(), false, false);
            }
            // What clips do that say nothing themselves, as scenes are for all.
            for knob in ALL_WAYS {
                if let Knob::Way(way) = knob {
                    let text = self.way_of_all(way);
                    add(knob, way.label(), text.into(), false, false);
                }
            }
        } else if let Some(c) = clip {
            let (cue, at) = (c.cue(), s.section(c.start));
            let len = |x| span_text(x, at.bpm, at.measure());
            let (a, b) = c.loop_range();
            // Automation knows its places better than in frames.
            let spans = match swept {
                Some((_, x)) => self.sweep_spans(x),
                None => [len(c.len), len(a), len(b - a), len(cue.entry)],
            };
            let [long, from, round, entry] = spans;
            add(Knob::Length, "Length", long, false, false);
            // Both ways stand side by side, in the same words.
            for knob in WAYS {
                let Knob::Way(way) = knob else { continue };
                let own = ways::shown(cue, way);
                let knob = match knob {
                    AT => Knob::Quantum,
                    knob => knob,
                };
                add(knob, way.label(), own.unwrap_or("Default").into(), own.is_some(), false);
            }
            let mode = format!("{:?}", cue.mode);
            add(Knob::Mode, "Mode", mode, cue.mode != Mode::Trigger, false);
            let on = if cue.looped { "On" } else { "Off" };
            add(Knob::Loop, "Loop", on.into(), false, false);
            add(Knob::LoopFrom, "Loop from", from, a > 0, false);
            add(
                Knob::LoopFor,
                "Loop for",
                round,
                cue.loop_len > 0,
                false,
            );
            add(
                Knob::Entry,
                "Start at",
                entry,
                cue.entry > 0,
                false,
            );
            let follow = sweeps::follow_of(s, self.grid_number());
            let next = match (cue.next, follow) {
                (Some(n), _) => n.name(),
                (_, 1) => "(Arrange)",
                (_, 2) => "(Next)",
                _ => "Go on",
            };
            add(Knob::Then, "Then", next.into(), cue.next.is_some(), false);
            let timed = cue.timed();
            let plays = match timed {
                true => "A time".into(),
                false => arrange::count(cue.plays as usize, "play"),
            };
            add(Knob::Plays, "After", plays, !timed && cue.plays > 1, false);
            if cue.next.is_some() {
                let label = if timed { "After bars" } else { "Or bars" };
                add(Knob::Bars, label, cue.bars.to_string(), timed, false);
                let label = if timed { "And beats" } else { "Or beats" };
                add(Knob::Beats, label, cue.beats.to_string(), timed, false);
                let split = cue.chance < 100;
                let text = format!("{}%", cue.chance);
                add(Knob::Chance, "Chance", text, split, false);
                if split {
                    let second = cue.second.map_or("Go on", After::name);
                    add(Knob::Second, "Else", second.into(), true, false);
                }
                if cue.draws() {
                    add(Knob::Seed, "Seed", seed.to_string(), seed > 0, false);
                }
            }
            if swept.is_none() {
                let text = self.link_text((i, session::takes::Place::Slot(j)));
                add(Knob::Pattern, "Pattern", text, false, false);
                add(Knob::Equal, "Equal clips", "Link".into(), false, false);
            }
            for (knob, label, text, on) in self.sweep_chips() {
                add(knob, label, text, on, false);
            }
            add(Knob::Name, "Name", named(&cue.name), false, false);
            add(Knob::Color, "Color", color(cue.color), false, false);
            if let Some(t) = &c.takes {
                let now = t.whole().map_or("Comp".into(), |k| format!("{}", k + 1));
                let text = format!("{now} of {}", t.takes.len());
                add(Knob::Which, "Take", text, true, false);
                let on = if live.comp { "On" } else { "Off" };
                add(Knob::Comp, "Lanes", on.into(), live.comp, false);
                if let Some(k) = t.whole() {
                    let mark = t.takes[k].mark;
                    let text = looper::rounds::marks_short(mark);
                    add(Knob::Mark, "Mark", text, mark > 0, false);
                }
            }
        } else if live.bus.is_some() {
            add(Knob::Automate, "Automation", "New".into(), false, false);
        } else if live.armed(i) {
            add(Knob::Take, "Record", "Into slot".into(), true, false);
        } else {
            add(Knob::PinClip, "Pin clip", "Selected".into(), false, false);
        }
        if let Some(t) = s.tracks.get(i).filter(|_| !live.head) {
            let text = FOLLOWS[t.lane.follow.min(2) as usize].into();
            add(Knob::TrackThen, "Track then", text, t.lane.follow > 0, false);
        }
        let empty = free && !live.head;
        if empty {
            add(Knob::Pattern, "Pattern", "Choose".into(), false, false);
            add(Knob::Automate, "Automation", "New".into(), false, false);
        }
        let q = s.launch_quantum().name();
        add(Knob::Global, "Default", q.into(), false, true);
        let bars = match s.launcher.take_bars {
            0 => "Open end".into(),
            n => format!("{n} bar{}", if n == 1 { "" } else { "s" }),
        };
        add(
            Knob::TakeBars,
            "Record for",
            bars,
            s.launcher.take_bars > 0,
            true,
        );
        let many = !s.launcher.rounds.is_one();
        add(Knob::Rounds, "Rounds", s.launcher.rounds.name(), many, true);
        if many {
            let text = s.launcher.plays.name().into();
            add(Knob::Keeps, "Then play", text, !s.launcher.plays.is_last(), true);
        }
        if let Some(mark) = live.take.as_ref().and_then(|t| t.mark_at(live.now)) {
            let text = looper::rounds::marks_short(mark);
            add(Knob::Mark, "Mark", text, mark > 0, true);
        }
        let on = live.overdubbing();
        let text = if on { "On" } else { "Off" };
        add(Knob::Overdub, "Overdub", text.into(), on, true);
        if self.again_refusal(false).is_none() {
            add(Knob::Again, "Again", "On grid".into(), false, true);
        }
        let later = self.edits_wait();
        let text = self.prefs.set.edits.name();
        add(Knob::Edits, "Edits", text.into(), later, true);
        let text = if live.pads { "36\u{2013}51" } else { "Off" };
        add(Knob::Pads, "MIDI pads", text.into(), live.pads, true);
        let sent = self.sync.enabled();
        let text = match sent {
            true => "Sent".into(),
            false => self.follow_text(),
        };
        add(Knob::Clock, "Clock", text, sent || self.following(), true);
        let text = if live.capture { "On stop" } else { "Off" };
        add(Knob::Print, "Print", text.into(), live.capture, true);
        out
    }
    /// Raise or lower a setting. `coarse` moves lengths by whole bars.
    pub(super) fn knob(&mut self, knob: Knob, d: i32, coarse: bool) -> Result<()> {
        let (i, j) = (self.now.track, self.live.slot);
        let own = self.grid_number();
        if let Some(why) = self.follow_refusal(knob) {
            anyhow::bail!(why);
        }
        let s = &self.now.session;
        let lane = s.tracks.get(i).map(|t| &t.lane);
        let clip = lane.and_then(|l| l.launched(j)).map(|c| c.into_owned());
        let at = s.section(clip.as_ref().map_or(0, |c| c.start));
        let steps = if coarse {
            d * (4. * at.measure()) as i32
        } else {
            d
        };
        let step = |x: u64| stepped(x, at.bpm, steps);
        let turn = |at: Option<usize>, count: usize| -> Option<usize> {
            // None comes before the first choice.
            let at = at.map_or(0, |k| k as i32 + 1);
            usize::try_from((at + d).rem_euclid(count as i32 + 1) - 1).ok()
        };
        use Knob::{Alone, Curves, Ending, Entry, Length, LoopFor, LoopFrom};
        if self.sweep_here().is_some() || matches!(knob, Ending | Curves | Alone) {
            if let Length | LoopFrom | LoopFor | Entry | Ending | Curves | Alone = knob {
                return self.sweep_knob(knob, d, steps);
            }
        }
        match knob {
            Knob::Way(way) => self.way_turn(way, d),
            Knob::Automate => self.sweep_open(),
            Knob::Name | Knob::SceneName => self.grid_name(),
            Knob::Color | Knob::SceneColor => self.grid_color(d),
            Knob::SceneAdd => self.scene_insert(false),
            Knob::SceneCopy => self.duplicate(),
            Knob::SceneRemove => self.remove(),
            Knob::PinClip => self.pin(i, j),
            Knob::Take => self.take_begin(i, j),
            Knob::Which => self.slot_take(i, j, d),
            Knob::Pattern => self.pattern_choose(Aim::Slot),
            Knob::Equal => self.equal_link(Aim::Slot),
            Knob::Global => {
                let q = s.launch_quantum().step(d);
                self.grid_change(&format!("Launches wait for {}", q.name()), |s| {
                    s.set_launch_quantum(q);
                    Ok(())
                })
            }
            Knob::TakeBars => {
                const BARS: [u8; 6] = [0, 1, 2, 4, 8, 16];
                let at = BARS.iter().position(|b| *b == s.launcher.take_bars);
                let at = (at.unwrap_or(0) as i32 + d).rem_euclid(BARS.len() as i32);
                let bars = BARS[at as usize];
                self.grid_change("Recording length changed", |s| {
                    s.launcher.take_bars = bars;
                    Ok(())
                })
            }
            Knob::Seed => {
                let seed = s.launcher.seed.wrapping_add_signed(d as i64);
                self.grid_change("Random actions draw in another order", |s| {
                    s.launcher.seed = seed;
                    Ok(())
                })
            }
            Knob::SceneThen => {
                let now = s.scene(j).follow;
                let at = now.and_then(|f| Then::ALL.iter().position(|t| *t == f.then));
                let next = turn(at, Then::ALL.len()).map(|k| Follow {
                    then: Then::ALL[k],
                    bars: now.map_or(4, |f| f.bars),
                });
                self.grid_change("Scene next action changed", |s| {
                    s.scenes_mut()[j].follow = next;
                    Ok(())
                })
            }
            Knob::SceneBars => self.grid_change("Scene next action changed", |s| {
                if let Some(f) = &mut s.scenes_mut()[j].follow {
                    let by = if coarse { 4 * d } else { d };
                    f.bars = (f.bars as i32 + by).clamp(1, MAX_BARS as i32) as u16;
                }
                Ok(())
            }),
            Knob::Rounds => {
                let rounds = s.launcher.rounds.step(d);
                self.grid_change(&format!("Recordings go round: {}", rounds.name()), |s| {
                    s.launcher.rounds = rounds;
                    Ok(())
                })
            }
            Knob::Keeps => {
                use session::takes::rounds::Plays;
                ensure!(!s.launcher.rounds.is_one(), ONE_ROUND);
                let plays = match s.launcher.plays {
                    Plays::Last => Plays::Best,
                    Plays::Best => Plays::Last,
                };
                self.grid_change("Another round plays on after a recording", |s| {
                    s.launcher.plays = plays;
                    Ok(())
                })
            }
            Knob::Mark => self.take_mark(d),
            Knob::Comp => self.slot_lanes_toggle(),
            Knob::Overdub => self.dub_toggle(),
            // Lowered, it waits for nothing.
            Knob::Again => self.again(false, d < 0),
            Knob::Edits => {
                self.edits_turn(d);
                Ok(())
            }
            Knob::TrackThen => {
                ensure!(i < s.tracks.len(), "Choose a slot of a track");
                self.grid_change("Next action of the track changed", |s| {
                    let lane = &mut s.tracks[i].lane;
                    lane.follow = (lane.follow as i32 + d).rem_euclid(3) as u8;
                    Ok(())
                })
            }
            Knob::Pads => {
                self.live.pads = !self.live.pads;
                self.status = match self.live.pads {
                    true => "The MIDI keys 36 to 51 launch scenes",
                    false => "MIDI keys only play notes",
                }
                .into();
                Ok(())
            }
            // Lowered, the clock goes out instead of in.
            Knob::Clock if d < 0 => self.sync_toggle(),
            Knob::Clock => self.follow_toggle(),
            Knob::Print => {
                self.live.capture = !self.live.capture;
                if self.live.capture && self.live.running {
                    // What plays already belongs to the performance.
                    self.live.events = self.live.heard.values().cloned().collect();
                    self.live.events.sort_by_key(|e| e.frame);
                }
                self.status = if self.live.capture {
                    "Print on stop • Space writes what you heard into the arrangement"
                } else {
                    "Performances are not printed"
                }
                .into();
                Ok(())
            }
            Knob::Length => {
                let clip = clip.context("This slot is empty")?;
                let room = s.tracks[i].room(&clip).saturating_sub(clip.offset);
                ensure!(room > 0, "Check the source range");
                let least = stepped(0, at.bpm, 1).min(room);
                let len = step(clip.len).clamp(least, room);
                self.grid_change("Clip length changed", |s| {
                    s.edit_slot(i, j, |c| c.len = len)
                })
            }
            Knob::LoopFrom | Knob::LoopFor | Knob::Entry => {
                let clip = clip.context("This slot is empty")?;
                let (a, b) = clip.loop_range();
                let least = stepped(0, at.bpm, 1).min(clip.len);
                self.slot_cue("Clip loop changed", i, j, |c| match knob {
                    Knob::LoopFrom => {
                        // The loop keeps its length while there is room.
                        c.loop_start = step(a).min(clip.len - least);
                        let rest = clip.len - c.loop_start;
                        c.loop_len = if b - a >= rest { 0 } else { b - a };
                    }
                    Knob::LoopFor => {
                        let len = step(b - a).clamp(least, clip.len - a);
                        c.loop_len = if a + len >= clip.len { 0 } else { len };
                    }
                    _ => {
                        let end = if c.looped { b } else { clip.len };
                        c.entry = step(c.entry).min(end.saturating_sub(least));
                    }
                })
            }
            _ => {
                self.cue_on().context("This slot is empty")?;
                self.slot_cue("Launch settings changed", own, j, |c| match knob {
                    Knob::Quantum => c.quantum = ways::turned(&Quantum::ALL, c.quantum, true, d),
                    Knob::Mode => {
                        let at = Mode::ALL.iter().position(|m| *m == c.mode).unwrap_or(0);
                        c.mode = Mode::ALL[(at as i32 + d).rem_euclid(3) as usize];
                    }
                    Knob::Loop => c.looped = !c.looped,
                    Knob::Legato => {
                        let on = c.starts() == Some(Start::Legato);
                        c.set_starts((!on).then_some(Start::Legato));
                    }
                    Knob::Then => {
                        let at = c.next.and_then(|n| After::ALL.iter().position(|x| *x == n));
                        c.then(turn(at, After::ALL.len()).map(|k| After::ALL[k]));
                    }
                    Knob::Second => {
                        let at = c
                            .second
                            .and_then(|n| After::ALL.iter().position(|x| *x == n));
                        c.second = turn(at, After::ALL.len()).map(|k| After::ALL[k]);
                    }
                    Knob::Chance => {
                        let by = if coarse { d } else { 5 * d };
                        c.chance = (c.chance as i32 + by).clamp(0, 100) as u8;
                    }
                    Knob::Bars => {
                        let by = if coarse { 4 * d } else { d };
                        c.bars = (c.bars as i32 + by).clamp(0, MAX_BARS as i32) as u16;
                    }
                    Knob::Beats => {
                        c.beats = (c.beats as i32 + d).clamp(0, MAX_BEATS as i32) as u8;
                    }
                    // Count plays again, and no time.
                    _ if c.timed() => (c.bars, c.beats) = (0, 0),
                    _ => c.plays = (c.plays as i32 + d).clamp(1, 999) as u16,
                })
            }
        }
    }
    fn chip(&mut self, k: usize, d: i32, coarse: bool) -> Result<()> {
        // Taken from the session, so a batched click never hits an old layout.
        let chip = self.grid_chips().into_iter().nth(k);
        self.live.chip = Some(k);
        self.knob(chip.context("Setting changed")?.knob, d, coarse)
    }
    /// Scenes keep their numbers while one of them records.
    fn scenes_free(&self) -> Result<()> {
        ensure!(self.live.take.is_none(), "Finish the take first");
        Ok(())
    }
    fn scene_insert(&mut self, last: bool) -> Result<()> {
        ensure!(last || self.scenes_free().is_ok(), "Finish the take first");
        let count = self.now.session.scene_count();
        let at = if last { count } else { self.live.slot };
        self.grid_change("Scene added", |s| s.insert_scene(at))?;
        self.live.slot = at;
        self.grid_reveal();
        Ok(())
    }

    // --------------------------------------------------------------- input

    /// Buttons of the grid, from the keyboard or a completed click.
    pub(super) fn grid_do(&mut self, part: Part) -> Result<()> {
        let s = &self.now.session;
        let (tracks, scenes) = (s.tracks.len(), s.scene_count());
        // Events may arrive in one batch with a change of the project.
        if let Some(done) = self.group_do(part).or_else(|| self.rail_do(part)) {
            return done;
        }
        let gone = match part {
            Part::Cell(i, j) | Part::Play(i, j) => i >= tracks || j >= scenes,
            Part::Scene(j) => j >= scenes,
            Part::Label(i) | Part::Arm(i) | Part::Stop(i) | Part::Back(i) => i >= tracks,
            _ => false,
        };
        if gone {
            return Ok(());
        }
        match part {
            Part::Cell(i, j) | Part::Play(i, j) => self.slot_act(i, j)?,
            Part::Scene(j) => {
                self.live.slot = j;
                self.live.look(None, None);
                self.live.chip = None;
                self.grid_reveal();
                self.launch(None, Some(j))?;
            }
            Part::Label(i) => {
                let j = self.live.slot;
                self.grid_focus(i, j);
            }
            Part::Arm(i) => self.arm(i)?,
            Part::Stop(i) => self.halt(Some(i))?,
            Part::Back(i) => self.launch(Some(i), None)?,
            Part::StopAll => self.halt(None)?,
            Part::BackAll => self.launch(None, None)?,
            Part::AddScene => self.scene_insert(true)?,
            Part::Chip(k) => self.chip(k, 1, self.midi.roll.mods.shift)?,
            Part::Turn(d) => self.grid_scroll(d, 0),
            Part::More(n) => (self.live.leaf, self.live.chip) = (n, None),
            Part::Help => self.live.help = false,
            _ => {}
        }
        Ok(())
    }
    /// Width of a slot and height of a row, as they are drawn.
    pub(super) fn grid_steps(&self) -> (f32, f32) {
        let l = self.grid_layout();
        (l.cell, l.row)
    }
    pub(super) fn grid_scroll(&mut self, dx: i32, dy: i32) {
        let add = |at: usize, d: i32| (at as i64 + d as i64).max(0) as usize;
        self.live.left = add(self.live.left, dx);
        self.live.top = add(self.live.top, dy);
        self.grid_tidy();
    }
    pub(super) fn grid_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        if let Part::Comp(p) = part {
            return self.comp_press(p, x);
        }
        // Everything else belongs to the grid again.
        self.live.lanes.focus &= matches!(part, Part::Lanes | Part::Chip(_) | Part::More(_));
        let slot = match part {
            Part::Cell(i, j) | Part::Play(i, j) => Some((i, j)),
            Part::Rail(id, j) => Some((Rail::Bus(id).number(), j)),
            _ => None,
        };
        // With Alt it is launched the second way.
        let second = self.midi.roll.mods.alt;
        let filled = slot.is_some_and(|(i, j)| self.cue_at(i, j).is_some());
        let holds = slot.filter(|(i, j)| self.slot_holds(*i, *j, second));
        let drags = match part {
            Part::Cell(..) | Part::Rail(..) => filled && holds.is_none(),
            Part::Scene(_) | Part::Group(..) | Part::Across | Part::Down => true,
            _ => false,
        };
        if drags {
            self.live.grab = Some(Grab {
                part,
                from: (x, y),
                at: (x, y),
                moved: false,
                second,
                scrolled: Instant::now(),
            });
            if matches!(part, Part::Across | Part::Down) {
                self.grid_bar(x, y);
            }
            return Ok(());
        }
        if let Some((i, j)) = holds {
            self.live.gate = Some((self.slot_number(i, j), j, true));
        }
        self.by_way(second, |a| a.grid_do(part))
    }
    /// Scroll so that a bar's thumb is centred on the pointer.
    fn grid_bar(&mut self, x: f32, y: f32) {
        let part = match self.live.grab {
            Some(g) if matches!(g.part, Part::Across | Part::Down) => g.part,
            _ => return,
        };
        let bar = self.hits.iter().find(|h| h.action == Grid(part)).copied();
        let Some(h) = bar else { return };
        let l = self.grid_layout();
        let s = &self.now.session;
        let place = |at: f32, all: usize, shown: usize| {
            ((at.clamp(0., 1.) * all as f32 - shown as f32 / 2.).max(0.)).round() as usize
        };
        if part == Part::Across {
            self.live.left = place((x - h.x) / h.w, s.scene_count(), l.cols);
        } else {
            self.live.top = place((y - h.y) / h.h, self.grid_rows().len(), l.rows);
        }
        self.grid_tidy();
    }
    pub(super) fn grid_motion(&mut self, x: f32, y: f32) -> bool {
        if self.live.lanes.focus && self.lanes_motion(x) {
            return true;
        }
        let Some(g) = &mut self.live.grab else {
            return false;
        };
        g.at = (x, y);
        let far = (x - g.from.0).abs().max((y - g.from.1).abs());
        g.moved |= far > 5.;
        self.hover = self
            .hits
            .iter()
            .rev()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .map(|h| h.action);
        self.grid_bar(x, y);
        true
    }
    /// Scroll while a slot is held at the edge of the grid.
    pub(super) fn grid_drift(&mut self) {
        if self.out.away() {
            return;
        }
        let l = self.grid_layout();
        let Some(g) = &mut self.live.grab else { return };
        let held = g.moved && matches!(g.part, Part::Cell(..) | Part::Rail(..) | Part::Scene(_));
        if !held || g.scrolled.elapsed().as_millis() < 120 {
            return;
        }
        g.scrolled = Instant::now();
        let ((x, y), scene) = (g.at, matches!(g.part, Part::Scene(_)));
        let past = |at: f32, from: f32, to: f32| i32::from(at > to) - i32::from(at < from);
        let dx = past(x, l.col(0), l.col(l.cols));
        // Above the grid lies the arrangement, another place to drop on.
        let below = y > l.foot() && y < l.y + l.h;
        let above = y >= l.y && y < l.line(0);
        let dy = i32::from(below) - i32::from(above);
        self.grid_scroll(dx, if scene { 0 } else { dy });
    }
    pub(super) fn grid_release(&mut self) -> Result<()> {
        if self.live.lanes.focus && self.lanes_release()? {
            return Ok(());
        }
        if let Some((i, j, true)) = self.live.gate {
            self.live.gate = None;
            self.slot_press(i, j, false)?;
        }
        let Some(g) = self.live.grab.take() else {
            return Ok(());
        };
        let (x, y) = g.at;
        if !g.moved {
            return match g.part {
                Part::Across | Part::Down => Ok(()),
                part => self.by_way(g.second, |a| a.grid_do(part)),
            };
        }
        let target = self.hit(x, y).map(|h| h.action);
        let copy = self.midi.roll.mods.ctrl;
        let from = match g.part {
            Part::Cell(i, j) => self.sweep_at(i, j).map(|x| (x.0, j)),
            Part::Rail(id, j) => Some((Rail::Bus(id), j)),
            _ => None,
        };
        let to = match target {
            Some(Grid(Part::Cell(i, j) | Part::Play(i, j))) => Some((Some(Rail::Track(i)), j)),
            Some(Grid(Part::Rail(id, j))) => Some((Some(Rail::Bus(id)), j)),
            Some(Grid(Part::Group(id, j))) => Some((self.group_bus(id).map(Rail::Bus), j)),
            _ => None,
        };
        if let (Some(from), Some((to, j))) = (from, to) {
            let to = to.context("This folder has no bus. Choose one of its tracks")?;
            return self.sweep_move(from, (to, j), copy);
        }
        // Whatever lies there, such as a clip, a lane or a curve over the clips.
        let timeline = matches!(target, Some(Seek | Clip(..)))
            || self.field().is_some_and(|h| {
                (h.x..h.x + h.w).contains(&x) && (h.y..h.y + h.h).contains(&y)
            });
        match (g.part, target) {
            (Part::Cell(..), Some(Grid(Part::Rail(..) | Part::Group(..)))) => {
                anyhow::bail!(sweeps::TRACK)
            }
            (Part::Cell(i, j), Some(Grid(Part::Cell(k, l) | Part::Play(k, l)))) => {
                self.move_slot((i, j), (k, l), copy)
            }
            (Part::Scene(j), Some(Grid(part))) => {
                let (Part::Scene(to) | Part::Cell(_, to) | Part::Play(_, to) | Part::Rail(_, to)) =
                    part
                else {
                    return Ok(());
                };
                if to == j {
                    return Ok(());
                }
                self.scenes_free()?;
                self.live.look(None, None);
                if copy {
                    self.grid_change("Scene copied", |s| {
                        s.duplicate_scene(j)?;
                        // Drop it where the pointer is, not beside the original.
                        s.move_scene(j + 1, if to > j { to + 1 } else { to })
                    })?;
                    self.live.slot = if to > j { to + 1 } else { to };
                } else {
                    self.grid_change("Scene moved", |s| s.move_scene(j, to))?;
                    self.live.slot = to;
                }
                self.grid_reveal();
                Ok(())
            }
            (part @ (Part::Cell(..) | Part::Scene(_) | Part::Group(..) | Part::Rail(..)), _)
                if timeline =>
            {
                let at = self.at(x);
                match part {
                    Part::Cell(i, j) => self.arrange(i, j, at),
                    Part::Scene(j) => self.scene_arrange(j, at),
                    Part::Group(id, j) => self.group_arrange(id, j, at),
                    Part::Rail(id, j) => self.sweep_arrange(Rail::Bus(id), j, at),
                    _ => Ok(()),
                }
            }
            (Part::Group(..), Some(Grid(_))) => {
                self.status = "Drag it to the ruler or a track to write it there".into();
                Ok(())
            }
            _ => {
                if !matches!(g.part, Part::Across | Part::Down) {
                    self.status = "Dropped outside the grid. Nothing moved".into();
                }
                Ok(())
            }
        }
    }
    /// Right click: focus a slot or scene without launching it. A second one
    /// clears the slot. Settings step down.
    pub(super) fn grid_secondary(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Comp(p) => {
                self.live.lanes.focus = true;
                self.lanes_secondary(p)
            }
            Part::Chip(k) => self.chip(k, -1, self.midi.roll.mods.shift),
            Part::Cell(i, j) | Part::Play(i, j) => {
                let s = &self.now.session;
                if i >= s.tracks.len() || j >= s.scene_count() {
                    return Ok(());
                }
                let filled = !s.slot_free(i, j);
                let on = !self.live.head && (self.now.track, self.live.slot) == (i, j);
                if on && filled && self.live.chip.is_none() {
                    return self.remove();
                }
                self.grid_focus(i, j);
                self.status = if filled {
                    format!(
                        "{} • settings below • right-click again to clear",
                        self.slot_name(i, j)
                    )
                } else {
                    "Empty slot".into()
                };
                Ok(())
            }
            Part::Group(id, j) if self.group_own(id).is_ok() => {
                self.group_focus(id, j);
                self.grid_say();
                Ok(())
            }
            Part::Rail(id, j) => {
                let s = &self.now.session;
                if s.routing.bus(id).is_none() || j >= s.scene_count() {
                    return Ok(());
                }
                let on = self.live.bus == Some(id) && self.live.slot == j;
                let filled = s.sweep(Rail::Bus(id), j).is_some();
                if on && filled && self.live.chip.is_none() {
                    return self.remove();
                }
                self.bus_focus(id, j);
                self.grid_say();
                Ok(())
            }
            Part::Scene(j) if j < self.now.session.scene_count() => {
                self.live.slot = j;
                self.live.look(None, None);
                self.live.chip = None;
                self.status = format!("Scene {} • settings below", j + 1);
                Ok(())
            }
            Part::Turn(d) => {
                self.grid_scroll(-d, 0);
                Ok(())
            }
            _ => Ok(()),
        }
    }
    pub(super) fn grid_wheel(&mut self, part: Part, across: f32, up: f32) -> Result<()> {
        let step = |x: f32| (x.abs().ceil() * x.signum()) as i32;
        if let Part::Chip(k) = part {
            return match step(up) {
                0 => Ok(()),
                d => self.chip(k, d.signum(), self.midi.roll.mods.shift),
            };
        }
        if matches!(part, Part::Lanes | Part::Comp(_)) {
            return self.lanes_scroll(-step(up));
        }
        let sideways = self.midi.roll.mods.shift || matches!(part, Part::Across | Part::Scene(_));
        if sideways {
            self.grid_scroll(step(across) - step(up), 0);
        } else {
            self.grid_scroll(step(across), -step(up));
        }
        Ok(())
    }
    pub fn grid_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        if k == Key::Escape {
            // Drop a drag where it began.
            if self.live.grab.take().is_none() && !std::mem::take(&mut self.live.help) {
                self.live.chip = None;
            }
            return Ok(());
        }
        self.release()?;
        if k == Key::Help {
            self.live.help = !self.live.help;
            return Ok(());
        }
        self.live.help = false;
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.grid_tidy();
        let s = &self.now.session;
        let (tracks, scenes) = (s.tracks.len(), s.scene_count());
        let (i, j) = (self.now.track.min(tracks - 1), self.live.slot);
        let folder = self.live.folder;
        // Stopping a track stops its music and its automation.
        let one = match self.live.bus {
            Some(id) => Rail::Bus(id).number(),
            None => i,
        };
        let l = self.grid_layout();
        let add = |at: usize, d: i32, count: usize| {
            (at as i64 + d as i64).clamp(0, count as i64 - 1) as usize
        };
        match k {
            Key::Move(dx, dy) => {
                if let Some(c) = self.live.chip.filter(|_| dx != 0) {
                    self.live.chip = Some(add(c, dx, self.grid_chips().len()));
                    return Ok(());
                }
                self.live.chip = None;
                if dy != 0 {
                    self.grid_walk(dy);
                }
                self.live.slot = add(j, dx, scenes);
                self.grid_reveal();
                self.grid_say();
            }
            Key::Page(dx, dy) => {
                if dy != 0 {
                    self.grid_leap(dy * l.rows as i32);
                }
                self.live.slot = add(j, dx * l.cols as i32, scenes);
                self.grid_reveal();
                self.grid_say();
            }
            Key::Edge(end) => {
                self.live.slot = if end { scenes - 1 } else { 0 };
                self.grid_reveal();
                self.grid_say();
            }
            Key::Block(d) => self.block_go(d)?,
            Key::Tab(d) => {
                let chips = self.grid_chips();
                // The grid itself is one stop, then every setting.
                let at = self.live.chip.map_or(0, |k| k as i32 + 1) + d;
                let at = at.rem_euclid(chips.len() as i32 + 1);
                self.live.chip = usize::try_from(at - 1).ok();
                match self.live.chip.and_then(|k| chips.get(k)) {
                    Some(c) => {
                        self.status = format!(
                            "{} • {}   Enter +   Shift+Enter −   Esc back to the grid",
                            c.label, c.value
                        )
                    }
                    None => self.grid_say(),
                }
            }
            Key::Enter(shift) => match self.live.chip {
                Some(k) => self.chip(k, if shift { -1 } else { 1 }, false)?,
                None if folder.is_some() && !shift => self.group_launch(folder, Some(j))?,
                None if shift || self.live.whole() => self.launch(None, Some(j))?,
                None => {
                    self.key_holds(j, false);
                    match self.live.bus {
                        Some(_) => self.bus_act()?,
                        None => self.slot_act(i, j)?,
                    }
                }
            },
            Key::Copy => self.copy()?,
            Key::Cut => {
                self.copy()?;
                self.remove()?;
            }
            Key::Paste => self.paste()?,
            Key::Duplicate => self.duplicate()?,
            Key::Delete => self.remove()?,
            Key::Carry(dx, dy) => self.carry(dx, dy)?,
            Key::Insert(last) => self.scene_insert(last)?,
            Key::Name => self.grid_name()?,
            Key::Color(d) => self.grid_color(d)?,
            Key::Stop(false) if folder.is_some() => self.group_halt(folder)?,
            Key::Back(false) if folder.is_some() => self.group_launch(folder, None)?,
            Key::Arm | Key::Pin if folder.is_some() => anyhow::bail!(groups::ONE),
            Key::Arm | Key::Pin if self.live.bus.is_some() => anyhow::bail!(sweeps::TRACK),
            Key::Stop(all) => self.halt((!all).then_some(one))?,
            Key::Back(all) => self.launch((!all).then_some(one), None)?,
            Key::Arm => self.arm(i)?,
            Key::Arrange if folder.is_some() => {
                self.group_arrange(folder.unwrap_or(0), j, self.cursor)?
            }
            Key::Arrange if self.live.whole() => self.scene_arrange(j, self.cursor)?,
            Key::Arrange => self.arrange(self.grid_number(), j, self.cursor)?,
            Key::Pin => self.pin(i, j)?,
            Key::Overdub => self.dub_toggle()?,
            Key::Record(over) => self.take_all(over)?,
            Key::Second(scene) => self.launch_second(scene)?,
            Key::Help | Key::Escape => {}
        }
        Ok(())
    }
    /// The same as one complete gesture, from the palette. A slot that plays
    /// while it is held is launched like a scene, or it would stop at once.
    pub(super) fn grid_command(&mut self, k: Key) -> Result<()> {
        if let Key::Enter(_) | Key::Second(_) = k {
            self.live.chip = None;
            let second = k == Key::Second(false);
            // Nobody holds it, so nothing of it is let go.
            if let (true, Some((i, j))) = (second || k == Key::Enter(false), self.held_here(second)) {
                self.release()?;
                return self.by_way(second, |a| a.launch(Some(i), Some(j)));
            }
        }
        self.grid_key(k, false)
    }
    /// One step of a setting under the grid, whether it is in view or not.
    pub(super) fn grid_knob(&mut self, knob: Knob, d: i32) -> Result<()> {
        self.release()?;
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.grid_tidy();
        // A scene has no clip of its own that such a setting could be of.
        let whole = self.knob_refusal(knob).filter(|why| *why == sweeps::WHOLE);
        whole.map_or(Ok(()), |why| Err(anyhow::anyhow!(why)))?;
        self.knob(knob, d, false)
    }
    /// Why a key of the grid would do nothing now.
    pub(super) fn grid_refusal(&self, k: Key) -> Option<&'static str> {
        let s = &self.now.session;
        let (i, j) = (self.now.track, self.live.slot);
        let bus = self.live.bus.is_some();
        let head = self.live.head && !bus;
        if let Some(id) = self.live.folder {
            if let Some(answer) = self.group_refusal(id, k) {
                return answer;
            }
        }
        let empty = !head && self.cue_on().is_none();
        let empty = empty.then_some("This slot is empty");
        let taken = self.scenes_free().is_err();
        let taken = taken.then_some("Finish the take first");
        let scenes = taken.filter(|_| head);
        match k {
            Key::Enter(whole) if whole || head => {
                (!self.scene_filled(j)).then_some("This scene is empty")
            }
            Key::Enter(_) if bus => empty,
            Key::Arm | Key::Pin if bus => Some(sweeps::TRACK),
            Key::Copy | Key::Name | Key::Color(_) => empty,
            Key::Duplicate => empty.or(scenes),
            Key::Cut | Key::Delete => empty.or(scenes).or_else(|| {
                let last = head && s.scene_count() < 2;
                last.then_some("Keep at least one scene")
            }),
            Key::Paste => match &self.live.clipboard {
                None => Some("Copy a slot or scene first"),
                Some(Clipboard::Slot(..)) if head => Some("Choose a slot for this clip"),
                Some(Clipboard::Slot(..)) if bus => Some(sweeps::TRACK),
                Some(Clipboard::Sweep(_)) => {
                    let none = self.grid_rail().is_none();
                    none.then_some("Choose a slot for this clip")
                }
                Some(Clipboard::Slot(..)) => None,
                Some(Clipboard::Scene(..)) => taken,
            },
            Key::Insert(last) => taken.filter(|_| !last),
            Key::Carry(dx, dy) => empty.or(scenes).or_else(|| {
                let at = |x: usize, d: i32, n: usize| {
                    usize::try_from(x as i64 + d as i64).ok().filter(|k| *k < n)
                };
                let to = at(j, dx, s.scene_count());
                if let Some((rail, _)) = self.sweep_here() {
                    let taken = |row: Rail, to: usize| match row {
                        Rail::Track(i) => !s.slot_free(i, to),
                        row => s.sweep(row, to).is_some(),
                    };
                    return match (self.rail_beside(rail, dy), to) {
                        (Some(row), Some(to)) => (row != rail && taken(row, to))
                            .then_some("The slot on that track is taken"),
                        _ => Some("No room that way"),
                    };
                }
                let row = self.grid_beside(i, dy);
                match (row, to) {
                    _ if head && dy != 0 => Some("No room that way"),
                    (_, Some(_)) if head => None,
                    (Some(row), Some(to)) => (row != i && !s.slot_free(row, to))
                        .then_some("The slot on that track is taken"),
                    _ => Some("No room that way"),
                }
            }),
            Key::Arrange => {
                let live = self.live.running;
                let live = live.then_some("Stop the performance first");
                let bare = self.sweep_shown().is_some_and(|x| x.1.curves.is_empty());
                let bare = bare.then_some("This automation clip is empty");
                live.or_else(|| match head {
                    true => (!self.scene_filled(j)).then_some("This scene is empty"),
                    false => empty.or(bare),
                })
            }
            Key::Stop(all) => {
                let any = match (all, self.live.bus) {
                    (true, _) => self.launched_any(),
                    (_, Some(id)) => self.launched(Rail::Bus(id).number()),
                    _ => self.launched(i),
                };
                (!any || self.play.is_none()).then_some("No launched clip to stop")
            }
            Key::Record(over) if self.live.take.is_none() => {
                let armed = (0..s.tracks.len()).any(|k| self.live.armed(k));
                (!armed && !over).then_some("Arm a track first with A")
            }
            Key::Overdub if !self.live.overdubbing() => {
                let ready = |i: usize| {
                    let lane = s.tracks.get(i).map(|t| &t.lane);
                    let slot = self.live.sounding(i).map(session::takes::Place::Slot);
                    lane.zip(slot).is_some_and(|(l, p)| l.keys_at(p))
                };
                let mut all = (0..s.tracks.len()).filter(|&k| k == i || self.live.armed(k));
                (!all.any(ready)).then_some("Launch a note clip on this track first")
            }
            _ => None,
        }
    }
    /// The same for a setting under the grid.
    pub(super) fn knob_refusal(&self, knob: Knob) -> Option<&'static str> {
        use Knob::{Global, Keeps, Print, Rounds, SceneBars, SceneThen, Seed, TakeBars};
        match knob {
            Knob::Mark => return self.mark_refusal(),
            Knob::Comp if self.live.comp => return None,
            Knob::Comp => return self.slot_lanes_refusal(),
            Knob::Automate => {
                let full = self.sweep_here().is_some();
                return full.then_some("This slot has one").or(self.sweep_refusal());
            }
            Knob::Pattern => return self.pattern_refusal(Aim::Slot),
            Knob::Equal => return self.equal_refusal(Aim::Slot),
            Knob::Alone if self.live.folder.is_none() => return Some("Choose a folder first"),
            Knob::Alone | Knob::Curves | Knob::Ending => {
                let none = self.sweep_here().is_none();
                return none.then_some("There is no automation clip in this slot");
            }
            // These belong to the track and to the whole launcher.
            Knob::TrackThen if self.live.head => return Some(sweeps::WHOLE),
            Knob::TrackThen | Knob::Pads | Knob::Clock => return None,
            Knob::Way(way) if way.all => return None,
            Keeps if self.now.session.launcher.rounds.is_one() => {
                return Some(ONE_ROUND);
            }
            _ => {}
        }
        if matches!(
            knob,
            Global | TakeBars | Rounds | Keeps | Print | Seed | SceneThen | SceneBars
        ) {
            return self.follow_refusal(knob);
        }
        if self.sweep_here().is_some() {
            let none = (knob == Knob::Which).then_some("Automation has no takes");
            return none.or_else(|| self.follow_refusal(knob));
        }
        if self.live.head {
            return Some(sweeps::WHOLE);
        }
        let t = self.now.session.tracks.get(self.now.track);
        let clip = t.and_then(|t| t.lane.slot(self.live.slot));
        let single = clip.is_some_and(|c| c.takes.is_none()) && knob == Knob::Which;
        if single {
            return Some("There is one take in this slot");
        }
        let empty = clip.is_none().then_some("This slot is empty");
        empty.or_else(|| self.follow_refusal(knob))
    }
    /// Why a setting of what follows a clip or a scene has no meaning now.
    fn follow_refusal(&self, knob: Knob) -> Option<&'static str> {
        let s = &self.now.session;
        let cue = || self.cue_on();
        match knob {
            Knob::SceneBars => {
                let none = s.scene(self.live.slot).follow.is_none();
                none.then_some("Choose what follows this scene first")
            }
            Knob::Bars | Knob::Beats | Knob::Chance | Knob::Second => {
                let none = cue().is_some_and(|c| c.next.is_none());
                let whole = cue().is_some_and(|c| c.chance == 100);
                let none = none.then_some("Choose a next action for this clip first");
                let whole = whole && knob == Knob::Second;
                none.or(whole.then_some("Lower the chance of the next action first"))
            }
            Knob::Seed => (!s.draws()).then_some("Nothing in this project follows by chance"),
            _ => None,
        }
    }
    /// The held launch key was let go.
    pub fn grid_key_up(&mut self) -> Result<()> {
        if let Some((i, j, false)) = self.live.gate {
            self.live.gate = None;
            self.slot_press(i, j, false)?;
        }
        Ok(())
    }
    /// Read out what the focus has moved to.
    fn grid_say(&mut self) {
        let (i, j) = (self.now.track, self.live.slot);
        let s = &self.now.session;
        self.status = if let Some(id) = self.live.folder {
            self.group_say(id, j)
        } else if self.live.bus.is_some() || self.sweep_here().is_some() {
            self.bus_say()
        } else if self.live.head {
            let n = (0..s.tracks.len()).filter(|i| !s.slot_free(*i, j));
            let n = n.count();
            let name = s.scene(j).name;
            let gap = if name.is_empty() { "" } else { " " };
            format!(
                "Scene {}{gap}{name}, {n} clip{}",
                j + 1,
                if n == 1 { "" } else { "s" }
            )
        } else {
            let track = &s.tracks[i].lane.name;
            let what = match self.live.state(i, j) {
                Now::Idle if s.tracks[i].lane.slot(j).is_some() => self.slot_name(i, j),
                Now::Idle if self.live.armed(i) => "empty, armed".into(),
                Now::Idle => "empty".into(),
                now => format!("{}, {now:?}", self.slot_name(i, j)).to_lowercase(),
            };
            format!("{track}, scene {}: {what}", j + 1)
        };
    }

    // --------------------------------------------------------- performance

    /// The transport has stopped. Print what was heard, if that is wanted.
    pub(super) fn finish_launch(&mut self, end: u64, cycle: bool) -> Result<()> {
        self.live.running = false;
        let now = self.live.now;
        for i in self.live.heard.keys().copied().collect::<Vec<_>>() {
            self.live.stopped_at(i, now);
        }
        self.live.held.clear();
        self.live.heard.clear();
        self.live.left_at.clear();
        self.live.announced.clear();
        self.live.turns_end();
        self.live.gate = None;
        self.live.base = None;
        self.dub_end();
        let mut events = std::mem::take(&mut self.live.events);
        let written = std::mem::take(&mut self.live.written);
        ensure!(
            !std::mem::take(&mut self.live.overflow),
            "Capture too dense. Arrangement unchanged"
        );
        if events.iter().any(|x| x.slot.is_some()) {
            events.sort_by_key(|x| x.frame);
            // A take that could not be kept leaves silence.
            for e in events.iter_mut().filter(|e| Rail::numbered(e.track).is_none()) {
                let held = self.now.session.tracks.get(e.track);
                let whole = |c: &Region| {
                    let ends = |c: &Region, t: &session::Track| c.offset + c.len <= t.media_of(c).frames;
                    held.is_some_and(|t| c.reel.is_some() || ends(c, t))
                };
                if e.clip.as_ref().is_some_and(|c| !whole(c)) {
                    (e.slot, e.clip, e.stop) = (None, None, true);
                }
            }
            let shown = self.span == self.now.session.end();
            let end = end.min(MAX_FRAMES);
            self.change(|s, _, _| s.capture_written(&events, end, cycle, &written))?;
            if shown {
                self.span = self.now.session.end();
            }
            self.status = "Performance printed to the arrangement • Ctrl+Z to undo".into();
        }
        Ok(())
    }

    /// A pad of the MIDI controller was struck.
    pub(super) fn launch_pad(&mut self, pad: usize) -> Result<()> {
        if pad < self.now.session.scene_count() {
            self.live.slot = pad;
            self.grid_reveal();
            self.launch(None, Some(pad))?;
        }
        Ok(())
    }
}
