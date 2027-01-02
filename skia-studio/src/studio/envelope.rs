// SPDX-License-Identifier: GPL-3.0-or-later
//! The automation page: which curve of the selected track or of a bus is
//! shown, how its points are edited, and the list that finds a parameter.
//! `record` writes curves while the song plays.
use super::{
    commands::{LIVE, NO_TRACKS, TAKING},
    *,
};
use crate::audio::automation::{self as auto, Owner, Param, Point, Scale, Shape};
use crate::session::{launcher::sweeps::Rail, preset::content::Drawn, tempo};
use std::time::Duration;

#[path = "envelope/record.rs"]
mod record;
#[path = "envelope/slots.rs"]
mod slots;
#[path = "tools/curve.rs"]
pub(super) mod strokes;
pub(super) use record::{one_move, Hold};
pub use slots::Whole;

pub const MODES: [&str; 4] = ["Read", "Touch", "Latch", "Write"];
/// What a curve of tempo cannot do.
const STRAIGHT: &str = "Tempo moves in straight lines";
const DRAWN: &str = "Tempo is drawn, typed or set by a controller. Playback does not write it";
const WHOLE: &str = "A clip in a slot is always shown from its beginning to its end";
/// Distance in which the pointer finds a point.
const REACH: f32 = 10.;

/// Controls of the panel in focus order. A left click or Enter raises them, a
/// right click or Shift+Enter lowers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Owner,
    Lanes,
    Add,
    Remove,
    Shape,
    Bend,
    Value,
    Scale,
    Mode,
    Learn,
    Kind,
    Flatten,
    Range,
    Dice,
    Graph,
}
const CONTROLS: [Control; 15] = [
    Control::Owner,
    Control::Lanes,
    Control::Add,
    Control::Remove,
    Control::Shape,
    Control::Bend,
    Control::Value,
    Control::Scale,
    Control::Mode,
    Control::Learn,
    Control::Kind,
    Control::Flatten,
    Control::Range,
    Control::Dice,
    Control::Graph,
];

/// Parts of the page that take a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Do(Control),
    /// A curve in the list.
    Lane(usize),
    /// A parameter in the chooser, by position among those shown.
    Pick(usize),
    /// Move through the chooser by this many parameters.
    Turn(i32),
    /// Automate whatever has the keyboard focus on a tool page.
    Focused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Focus(i32),
    Adjust(i32),
    /// To another point, or take it along.
    Step(i32),
    Extend(i32),
    /// Move in time, by the grid or finely.
    Shift(i32),
    ShiftFine(i32),
    /// Change the value, by a hundredth or finely.
    Raise(i32),
    RaiseFine(i32),
    /// Spread values around their middle, or times from the first point.
    Grow(i32),
    Stretch(i32),
    Bend(i32),
    /// Wider or narrower random ranges, and new dice for them.
    Range(i32),
    Dice,
    Lane(i32),
    Owner(i32),
    Insert,
    Delete,
    All,
    Copy,
    Cut,
    Paste,
    Escape,
    Choose,
    Scroll(i32),
    /// Last character of the filter.
    Erase,
    /// A key that is being typed. The registry has none, as text comes by
    /// itself.
    Typed,
    /// The list of keys.
    Help,
}
impl Key {
    fn repeats(self) -> bool {
        use Key::*;
        !matches!(
            self,
            Focus(_)
                | Adjust(_)
                | Insert
                | Delete
                | Copy
                | Cut
                | Paste
                | Escape
                | Choose
                | Help
                | Dice
        )
    }
}

// ------------------------------------------------------------- what is drawn

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub value: String,
    pub points: usize,
    /// The parameter no longer exists.
    pub stale: bool,
    pub writing: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub group: String,
    pub name: String,
    pub value: String,
    pub used: bool,
    /// Shown so that nobody looks for it in vain, but no curve can move it.
    pub fixed: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chooser {
    pub filter: String,
    pub items: Vec<Item>,
    pub at: usize,
}
/// Everything the workspace draws, brought up to date once per frame.
#[derive(Default)]
pub struct Page {
    pub owner: String,
    pub bus: bool,
    /// Where the clip is whose curves are shown.
    pub clip: Option<(u64, u64)>,
    /// The time of an automation clip of the launcher, if that is shown.
    pub whole: Option<Whole>,
    pub rows: Vec<Row>,
    pub lane: usize,
    /// Empty without a curve to show.
    pub name: String,
    pub scale: Option<Scale>,
    pub stale: bool,
    pub points: Vec<Point>,
    /// The curve of a clip with all of its repeats.
    pub heard: Option<auto::Heard>,
    /// Lowest and highest value of the graph, unless it shows all of them.
    pub range: Option<(f32, f32)>,
    /// The value while there are no points.
    pub rest: f32,
    /// Times of the selected points.
    pub selected: Vec<u64>,
    /// Corners of a selection being drawn, as time and value.
    pub frame: Option<[(u64, f32); 2]>,
    pub focus: Option<Control>,
    pub mode: usize,
    pub writing: bool,
    pub shape: String,
    pub bend: String,
    pub value: String,
    pub random: String,
    pub learn: String,
    pub learning: bool,
    pub kind: Option<auto::Layer>,
    pub chooser: Option<Chooser>,
    /// The list of keys takes the place of the graph.
    pub help: bool,
    /// Volume and pan of tracks whose fader follows a curve.
    pub strips: Vec<Option<[f64; 2]>>,
    /// The selected track's devices where their curves have them.
    pub chain: Option<Vec<Device>>,
}
impl Page {
    pub fn show(&self, norm: f32) -> String {
        self.scale
            .map_or_else(|| format!("{:.0}%", norm * 100.), |s| s.show(norm))
    }
}

// -------------------------------------------------------------------- state

/// What the pointer holds.
enum Grab {
    /// The chosen points as they were picked up, by the one at `at`.
    Points {
        at: u64,
        all: Vec<Point>,
        chosen: Vec<u64>,
    },
    /// The way from one point to the next.
    Bend { at: u64, all: Vec<Point> },
    /// The random range of the chosen points, by its upper end or its lower
    /// one, with the chance for new dice.
    Range {
        up: bool,
        all: Vec<Point>,
        chosen: Vec<u64>,
        chance: u32,
    },
    /// A frame around points, added to these.
    Frame { from: (u64, f32), keep: Vec<u64> },
    /// The parameter itself, while curves are being written.
    Hand,
}
pub(super) struct Finder {
    filter: String,
    at: usize,
}
pub(super) struct Editor {
    pub mode: usize,
    pub(super) bus: Option<u16>,
    /// The selected clip's own curves instead of its track's.
    pub(super) clip: bool,
    /// The automation clip in the slot of the launcher that has the focus.
    pub(super) slot: bool,
    pub(super) param: Param,
    pub(super) selected: Vec<u64>,
    copied: Vec<Point>,
    focus: Option<Control>,
    pub(super) finder: Option<Finder>,
    pub(super) help: bool,
    grab: Option<Grab>,
    /// How far the first round is from the repeat that the pointer is in.
    away: i64,
    /// The last edit by key, which a repeated one continues.
    step: Option<(u64, Key, Instant)>,
    pass: Option<record::Pass>,
    /// The project before a drag was made to begin on its curve.
    before: Option<Revision>,
    /// The next rebuild has nothing to do.
    quiet: bool,
    page: Page,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            mode: 0,
            bus: None,
            clip: false,
            slot: false,
            param: Param::Gain,
            selected: vec![],
            copied: vec![],
            focus: None,
            finder: None,
            help: false,
            grab: None,
            away: 0,
            step: None,
            pass: None,
            before: None,
            quiet: false,
            page: Page::default(),
        }
    }
}

impl Editor {
    /// Another page is shown.
    pub fn leave(&mut self) {
        self.finder = None;
        self.focus = None;
        self.help = false;
    }
}

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
/// Every word of the filter is somewhere in the text.
pub(super) fn matches(filter: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|w| text.contains(w))
}
/// A value the parameter can really take.
pub(super) fn land(scale: Option<Scale>, v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    match scale {
        Some(s) if s.steps() > 0 => s.norm(s.plain(v)),
        _ => v,
    }
}
/// The points with some of them at other places. Times stay unique: what is
/// moved replaces what it lands on.
pub(super) fn moved(
    all: &[Point],
    chosen: &[u64],
    f: impl Fn(&Point) -> Point,
) -> (Vec<Point>, Vec<u64>) {
    let mut now: Vec<_> = all
        .iter()
        .filter(|p| chosen.contains(&p.at))
        .map(f)
        .collect();
    now.sort_by_key(|p| p.at);
    now.dedup_by_key(|p| p.at);
    let times: Vec<_> = now.iter().map(|p| p.at).collect();
    let rest = all.iter().filter(|p| !chosen.contains(&p.at));
    now.extend(rest.filter(|p| !times.contains(&p.at)));
    now.sort_by_key(|p| p.at);
    (now, times)
}

/// Where a curve, or the control without points, has a setting at a frame.
pub(super) fn stands(s: &Session, owner: Owner, param: &Param, frame: u64) -> Option<f32> {
    let frame = auto::home(s, owner, frame);
    auto::points(s, owner, param)
        .filter(|_| s.reads(owner, param))
        .and_then(|p| auto::value(&p, frame))
        .or_else(|| auto::read(s, owner, param))
}

impl Studio {
    /// The track or bus whose curves are shown.
    pub(super) fn curve_owner(&self) -> Owner {
        // The project itself counts as the bus without a number.
        let known = |id: &u16| *id == 0 || self.now.session.routing.index(*id).is_some();
        let slot = || self.sweep_here().filter(|_| self.envelope.slot);
        match self.envelope.bus.filter(known) {
            Some(id) => Owner::Bus(id),
            None if slot().is_some() => {
                let (rail, j) = slot().unwrap_or((Rail::Track(0), 0));
                Owner::Slot(rail, j)
            }
            None if self.envelope.clip => Owner::Clip(self.now.track, self.now.clip),
            None => Owner::Track(self.now.track),
        }
    }
    /// Its curves in list order. A track begins with its two envelopes.
    fn curve_lanes(&self) -> Vec<Param> {
        let owner = self.curve_owner();
        let first = match owner {
            Owner::Track(i) if i < self.now.session.tracks.len() => vec![Param::Gain, Param::Pan],
            Owner::PROJECT => vec![Param::Tempo],
            _ => vec![],
        };
        let more = auto::curves(&self.now.session, owner).iter();
        let more = more.map(|c| &c.param);
        let more = more.filter(|p| !first.contains(p)).cloned();
        let more: Vec<_> = more.collect();
        first.into_iter().chain(more).collect()
    }
    /// The tempo of the project is shown.
    pub(super) fn on_tempo(&self) -> bool {
        self.curve_owner() == Owner::PROJECT && self.curve_param() == Some(Param::Tempo)
    }
    /// The curve that is shown.
    pub(super) fn curve_param(&self) -> Option<Param> {
        let lanes = self.curve_lanes();
        let now = lanes.iter().find(|p| **p == self.envelope.param);
        now.or(lanes.first()).cloned()
    }
    pub(super) fn curve_points(&self) -> Vec<Point> {
        if self.on_tempo() {
            return self.tempo_points();
        }
        self.curve_param()
            .and_then(|p| auto::points(&self.now.session, self.curve_owner(), &p))
            .unwrap_or_default()
    }
    fn curve_scale(&self) -> Option<Scale> {
        let param = self.curve_param()?;
        auto::info(&self.now.session, self.curve_owner(), &param).map(|i| i.scale)
    }
    /// What the curve gives at a frame, or the control without points.
    pub(super) fn curve_at(&self, owner: Owner, param: &Param, frame: u64) -> f32 {
        if *param == Param::Tempo {
            return self.tempo_value(frame);
        }
        if let Some(v) = self.hand_on(owner, param) {
            return v;
        }
        stands(&self.now.session, owner, param, frame).unwrap_or(0.)
    }
    /// Where a parameter with a curve, or a hand on it, is now.
    pub(super) fn curve_now(&self, owner: Owner, param: &Param) -> Option<f32> {
        let s = &self.now.session;
        let moves = || auto::points(s, owner, param).is_some_and(|p| !p.is_empty());
        let held = self.hand_on(owner, param).is_some();
        if !held {
            if let Some(v) = self.live.covered(owner, param) {
                return Some(v);
            }
        }
        (held || s.reads(owner, param) && moves() && auto::fixed(s, owner, param).is_none())
            .then(|| self.curve_at(owner, param, self.cursor))
    }
    /// The shape a new point gets: like the one before it.
    fn curve_shape(&self, points: &[Point], at: u64) -> Shape {
        if self.curve_scale().is_some_and(|s| s.steps() > 0) {
            return Shape::Hold;
        }
        let i = points.partition_point(|p| p.at <= at).max(1) - 1;
        match points.get(i).map(|p| p.shape) {
            Some(Shape::Hold) => Shape::Hold,
            _ => Shape::Linear,
        }
    }
    fn curve_ready_to_edit(&self) -> Result<()> {
        // What lies in a slot can change while clips play.
        ensure!(
            !(self.recording() || self.midi_recording() || self.live.running && self.curve_slot().is_none()),
            "Finish recording or launching before editing"
        );
        Ok(())
    }
    /// Let playback hear the points that were just stored.
    fn curve_play(&self, owner: Owner, param: &Param) {
        if *param == Param::Tempo {
            // Playback goes by the map, which has been built again.
            return;
        }
        self.strand_play(owner, param);
    }
    /// Store other points for the shown curve as an undo step. The same key
    /// again goes on with its last one.
    fn curve_edit(&mut self, key: Option<Key>, points: Vec<Point>) -> Result<bool> {
        self.curve_ready_to_edit()?;
        if self.on_tempo() {
            return self.tempo_curve(key, &points);
        }
        self.curve_hands_off();
        let owner = self.curve_owner();
        let param = self.curve_param().context("Add a curve first")?;
        if auto::points(&self.now.session, owner, &param).as_ref() == Some(&points) {
            return Ok(false);
        }
        let base = self.now.clone();
        auto::store(&mut self.now.session, owner, &param, points)?;
        let recent = Duration::from_millis(900);
        let goes_on = self.envelope.step.as_ref().is_some_and(|(id, k, at)| {
            Some(*k) == key && *id == self.now.id && at.elapsed() < recent
        });
        if !goes_on || self.saved == self.now.id || self.busy() {
            self.curve_commit(base);
        }
        self.envelope.step = key.map(|k| (self.now.id, k, Instant::now()));
        self.curve_settle()?;
        self.curve_play(owner, &param);
        Ok(true)
    }
    /// Select points that an edit has just put somewhere.
    fn curve_pick(&mut self, times: Vec<u64>) {
        match self.on_tempo() {
            true => self.tempo_pick(times),
            false => self.envelope.selected = times,
        }
    }
    /// One point has the keys.
    pub(super) fn curve_choose(&mut self, times: Vec<u64>) {
        self.envelope.focus = Some(Control::Graph);
        self.curve_pick(times);
        self.curve_refresh();
    }
    /// Lowest and highest value of the graph.
    fn curve_range(&self) -> (f32, f32) {
        match self.on_tempo() {
            true => self.tempo_range(),
            false => (0., 1.),
        }
    }
    /// The stretch of the curve on show that a shape is about: the selected
    /// points, or the whole curve.
    fn curve_stretch(&self) -> Option<(u64, u64)> {
        let mut all: Vec<u64> = self.curve_points().iter().map(|p| p.at).collect();
        let chosen = &self.envelope.selected;
        if all.iter().filter(|t| chosen.contains(t)).count() > 1 {
            all.retain(|t| chosen.contains(t));
        }
        Some((*all.first()?, *all.last()?))
    }
    pub(super) fn curve_drawn(&self) -> Result<Drawn> {
        let (from, to) = self.curve_stretch().context("There is no curve on show")?;
        ensure!(from < to, "A shape takes two points or more");
        let map = self.curve_map();
        Drawn::of(&self.curve_points(), (from, to), &map)
    }
    /// Draw a shape over the selected points, or from the playhead on.
    pub(super) fn curve_take(&mut self, d: &Drawn) -> Result<()> {
        let points = self.curve_points();
        let chosen = self.envelope.selected.len() > 1;
        let (from, to) = match self.curve_stretch().filter(|s| chosen && s.0 < s.1) {
            Some(s) => s,
            None => {
                let from = self.curve_cursor().min(MAX_FRAMES);
                // As many beats from there on, wherever the tempo goes.
                let to = tempo::ahead(&self.curve_map(), from, d.beats.max(0.25));
                match self.curve_slot() {
                    Some(_) => (from, to.min(self.curve_end())),
                    None => (from, to),
                }
            }
        };
        ensure!(from < to, "There is no room behind the playhead");
        let scale = self.curve_scale();
        let steps = scale.is_some_and(|s| s.steps() > 0);
        let mut new = d.over((from, to));
        for p in &mut new {
            p.value = land(scale, p.value);
            if steps {
                p.shape = Shape::Hold;
            }
        }
        let times = new.iter().map(|p| p.at).collect();
        let mut all = points;
        all.retain(|p| p.at < from || p.at > to);
        all.extend(new);
        all.sort_by_key(|p| p.at);
        self.curve_edit(None, all)?;
        self.envelope.selected = times;
        self.curve_says();
        Ok(())
    }
    /// Add or drop a curve: playback is prepared again for that.
    fn curve_lane(&mut self, edit: impl FnOnce(&mut Session) -> Result<()>) -> Result<()> {
        self.curve_ready_to_edit()?;
        self.curve_hands_off();
        let base = self.now.clone();
        if let Err(e) = edit(&mut self.now.session) {
            self.now = base;
            return Err(e);
        }
        self.curve_commit(base);
        self.rebuild()
    }
    pub(super) fn curve_select(&mut self, param: Param) {
        self.curve_hands_off();
        if self.envelope.param != param {
            self.envelope.selected.clear();
        }
        self.envelope.param = param;
    }
    /// Show the curve of a parameter, adding an empty one if there is none.
    pub(super) fn automate(&mut self, owner: Owner, param: Param) -> Result<()> {
        let name = auto::info(&self.now.session, owner, &param)
            .context("This control has no parameter to automate")?
            .label();
        if let Some(why) = auto::fixed(&self.now.session, owner, &param) {
            anyhow::bail!(why);
        }
        if self.tab != Tab::Tools(10) {
            self.action(Action::Tab(Tab::Tools(10)))?;
        }
        self.envelope.slot = matches!(owner, Owner::Slot(..));
        match owner {
            Owner::Slot(rail, j) => {
                self.rail_focus(rail, j);
                (self.envelope.bus, self.envelope.clip) = (None, false);
            }
            Owner::Track(i) => {
                if i != self.now.track {
                    self.action(Select(i))?;
                }
                self.envelope.bus = None;
                self.envelope.clip = false;
            }
            Owner::Clip(..) => {}
            Owner::Bus(id) => {
                if self.envelope.bus != Some(id) {
                    self.finish_write();
                    self.envelope.mode = 0;
                }
                self.envelope.bus = Some(id);
            }
        }
        self.envelope.finder = None;
        if auto::points(&self.now.session, owner, &param).is_none() {
            self.curve_lane(|s| auto::store(s, owner, &param, vec![]))?;
        }
        self.curve_select(param);
        self.status = format!("{name}   •   Click the graph or press N to add a point");
        Ok(())
    }
    /// The parameter of the control with the focus, or of the point of a graph
    /// that the keys move, or of the strip that has the keys in the mixer, or
    /// of the row that has them in the inspector.
    pub(super) fn focused(&self) -> Option<(Owner, Param)> {
        if self.inspector.focus {
            return self.inspected_param();
        }
        if self.mixer_ready() {
            return self.mixer_focused();
        }
        let tool = self.panel.focus.and_then(|i| self.parameter(Tool(i)));
        tool.or_else(|| self.plain_focus().and_then(|a| self.parameter(a)))
            .or_else(|| self.device_focus())
            .or_else(|| self.patch_focus())
    }
    /// Why its curve cannot be shown now.
    pub(super) fn focused_refusal(&self) -> Option<&'static str> {
        let (owner, param) = self.focused()?;
        let s = &self.now.session;
        let new = auto::points(s, owner, &param).is_none();
        auto::fixed(s, owner, &param).or_else(|| match new {
            _ if !new => None,
            true if self.live.running => Some(commands::LIVE),
            _ => self.capturing().then_some(commands::TAKING),
        })
    }
    /// What a control on any page stands for.
    pub(super) fn parameter(&self, a: Action) -> Option<(Owner, Param)> {
        use auto::Knob;
        let device = |n: usize, knob| {
            let l = &self.now.session.tracks.get(self.now.track)?.lane;
            Some((
                Owner::Track(self.now.track),
                auto::device_param(l, n, knob)?,
            ))
        };
        match a {
            Volume(i) => Some((Owner::Track(i), Param::Volume)),
            Pan(i) => Some((Owner::Track(i), Param::Balance)),
            Mute(i) => Some((Owner::Track(i), Param::Mute)),
            Strip(part) => self.mixer_param(part),
            Amount(n) => device(n, Knob::Amount),
            Feedback(n) => device(n, Knob::Feedback),
            Mix(n) => device(n, Knob::Mix),
            Device(part) => self.device_param(part),
            Action::Patch(part) => self.patch_param(part),
            Sway(part) => self.sway_part(part),
            Action::Nest(part) => self.nest_param(part),
            Action::Rows(part) => self.rows_part_param(part),
            Tool(i) => {
                let track = |p| (Owner::Track(self.now.track), p);
                match self.tab {
                    _ if self.panel.browser.is_some() => None,
                    Tab::Tools(0) if self.phones.open => self.cue_param(i),
                    Tab::Tools(3) if self.control_page().is_some() => self.control_param(i),
                    Tab::Tools(3) if self.groove_param(i).is_some() => self.groove_param(i),
                    Tab::Tools(3) => self.midi_param(i).map(track),
                    Tab::Tools(5) if self.routes => self.routing_param(i),
                    Tab::Tools(5) => self.mix_param(i).map(track),
                    Tab::Tools(6) if self.hosted_open() => self.hosted_param(i),
                    Tab::Tools(6) => self.sound_param(i),
                    Tab::Tools(11) => self.modular_param(i).map(track),
                    Tab::Tools(modulation::PAGE) => self.sway_param(i),
                    _ => None,
                }
            }
            _ => None,
        }
        .filter(|(owner, p)| auto::info(&self.now.session, *owner, p).is_some())
    }

    /// The first and the last place for points of the shown curve.
    fn curve_bounds(&self) -> (u64, u64) {
        auto::bounds(&self.now.session, self.curve_owner()).unwrap_or((0, MAX_FRAMES))
    }
    /// How far points from `first` to `last` can go. Those of a clip that
    /// repeats stay where each place is played for the first time.
    fn curve_reach(&self, (first, last): (u64, u64), dt: i64) -> i64 {
        let (a, b) = self.curve_bounds();
        let (low, high) = (a as i64 - first as i64, b as i64 - last as i64);
        dt.clamp(low.min(high), high.max(low))
    }

    // --------------------------------------------------------------- pointer

    fn curve_near(&self, h: Hit, points: &[Point], x: f32, y: f32) -> Option<u64> {
        let (low, high) = self.curve_range();
        let (start, span) = self.curve_view();
        let x = x + (self.envelope.away as f64 / span as f64) as f32 * h.w;
        let place = |p: &Point| {
            let t = (p.at as f64 - start as f64) / span as f64;
            let up = (p.value - low) / (high - low);
            (h.x + h.w * t as f32, h.y + h.h * (1. - up))
        };
        points
            .iter()
            .filter_map(|p| {
                let (px, py) = place(p);
                let d = (px - x).powi(2) + (py - y).powi(2);
                (d <= REACH * REACH).then_some((d, p.at))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }
    /// Time and value under the pointer.
    fn curve_spot(&self, h: Hit, x: f32, y: f32) -> (u64, f32) {
        let t = ((x - h.x) / h.w.max(1.)).clamp(0., 1.) as f64;
        let (start, span) = self.curve_view();
        let at = self
            .curve_grid(start as f64 + span as f64 * t)
            .min(self.curve_end());
        let at = at.saturating_add_signed(self.envelope.away);
        let mut up = 1. - (y - h.y) / h.h.max(1.);
        let (low, high) = self.curve_range();
        if !self.on_tempo() {
            up = up.clamp(0., 1.);
        }
        (at, land(self.curve_scale(), low + up * (high - low)))
    }
    /// A level by the pressure of a pen, if that is what draws curves.
    pub(super) fn curve_inked(&self, value: f32) -> f32 {
        let (low, high) = self.curve_range();
        match self.touch_level() {
            Some(p) => {
                let layer = self.curve_param().and_then(|p| p.layer());
                let v = strands::fingers::pressed(layer, p, value >= (low + high) / 2.);
                land(self.curve_scale(), low + v * (high - low))
            }
            None => value,
        }
    }
    pub(super) fn curve_press(&mut self, h: Hit, x: f32, y: f32, remove: bool) -> Result<()> {
        self.curve_ready_to_edit()?;
        self.envelope.focus = Some(Control::Graph);
        let param = self
            .curve_param()
            .context("Add a curve first. Press A to choose a parameter")?;
        let points = self.curve_points();
        let t = ((x - h.x) / h.w.max(1.)).clamp(0., 1.) as f64;
        let (start, span) = self.curve_view();
        let here = (start as f64 + span as f64 * t) as u64;
        // What is done to a repeat is done to the first round. A frame around
        // points goes where it is drawn.
        let home = auto::home(&self.now.session, self.curve_owner(), here);
        self.envelope.away = match self.midi.roll.mods.shift && !remove {
            true => 0,
            false => home as i64 - here as i64,
        };
        let found = self.curve_near(h, &points, x, y);
        if remove {
            let at = found.context("Right click a point to remove it")?;
            let left = points.into_iter().filter(|p| p.at != at).collect();
            self.envelope.selected.retain(|t| *t != at);
            self.curve_edit(None, left)?;
            return Ok(());
        }
        let mods = self.midi.roll.mods;
        if self.on_tempo() && !mods.shift && !mods.ctrl {
            // A point can be looked at whoever sets the tempo, but not dragged.
            let new = found.filter(|at| !self.envelope.selected.contains(at));
            if let (Some(at), false) = (new, mods.alt) {
                self.envelope.selected = vec![at];
            }
            self.tempo_free()?;
        }
        let spot = self.curve_spot(h, x, y);
        let base = self.now.clone();
        let mut changed = false;
        let on_clip = self.curve_owner().host() != self.curve_owner();
        let writes = self.strand_writes(self.curve_owner());
        let grab = if writes && !on_clip && !self.on_tempo() {
            Grab::Hand
        } else if let Some((up, at)) = self.curve_range_hit(h, &points, (x, y), found)? {
            if at.is_some_and(|at| !self.envelope.selected.contains(&at)) {
                self.envelope.selected = at.into_iter().collect();
            }
            let chosen = self.envelope.selected.clone();
            let chance = super::dice::chance();
            Grab::Range {
                up,
                all: points,
                chosen,
                chance,
            }
        } else if mods.shift {
            let keep = self.envelope.selected.clone();
            Grab::Frame { from: spot, keep }
        } else if mods.ctrl {
            let at = found.context("Ctrl+click a point to add it to the selection")?;
            let list = &mut self.envelope.selected;
            match list.iter().position(|t| *t == at) {
                Some(i) => {
                    list.remove(i);
                }
                None => list.push(at),
            }
            return Ok(());
        } else if mods.alt {
            let frame = home;
            let i = points.partition_point(|p| p.at <= frame);
            ensure!(
                i > 0 && i < points.len(),
                "Alt+drag between two points to bend the line"
            );
            let steps = self.curve_scale().is_some_and(|s| s.steps() > 0);
            ensure!(!steps, "This parameter only takes steps");
            ensure!(!self.on_tempo(), STRAIGHT);
            Grab::Bend {
                at: points[i - 1].at,
                all: points,
            }
        } else if let Some(at) = found {
            if !self.envelope.selected.contains(&at) {
                self.envelope.selected = vec![at];
            }
            Grab::Points {
                at,
                all: points,
                chosen: self.envelope.selected.clone(),
            }
        } else {
            let (mut at, value) = spot;
            if let Owner::Clip(i, j) = self.curve_owner() {
                let c = &self.now.session.tracks[i].lane.clips[j];
                ensure!(
                    (c.start..c.end()).contains(&at),
                    "Click inside the selected clip"
                );
                at = auto::home(&self.now.session, self.curve_owner(), at);
            }
            let mut all = points;
            let shape = self.curve_shape(&all, at);
            all.retain(|p| p.at != at);
            let i = all.partition_point(|p| p.at < at);
            all.insert(i, Point::new(at, value, shape));
            self.curve_hands_off();
            let owner = self.curve_owner();
            if param == Param::Tempo {
                // Whole beats per minute, as for one that is dragged.
                all[i].value = auto::song::norm(auto::song::plain(value).round());
                self.tempo_draft(all.clone());
            } else {
                auto::store(&mut self.now.session, owner, &param, all.clone())?;
                self.curve_play(owner, &param);
            }
            self.envelope.selected = vec![at];
            changed = true;
            Grab::Points {
                at,
                all,
                chosen: vec![at],
            }
        };
        let hand = matches!(grab, Grab::Hand);
        self.envelope.grab = Some(grab);
        self.drag = Some(Drag {
            hit: h,
            x,
            y,
            base,
            changed,
        });
        if hand {
            self.curve_motion(x, y);
        }
        Ok(())
    }
    pub(super) fn curve_motion(&mut self, x: f32, y: f32) {
        let Some(d) = &self.drag else { return };
        let (h, from) = (d.hit, d.y);
        let Some(param) = self.curve_param() else {
            return;
        };
        let owner = self.curve_owner();
        let spot = self.curve_spot(h, x, y);
        let scale = self.curve_scale();
        let points = match &self.envelope.grab {
            None => return,
            Some(Grab::Hand) => {
                let value = 1. - ((y - h.y) / h.h.max(1.)).clamp(0., 1.);
                self.take_hold_in(owner, param, land(scale, value), Hold::Drag);
                return;
            }
            Some(Grab::Frame { from, keep }) => {
                let (a, b) = (from.0.min(spot.0), from.0.max(spot.0));
                let (low, high) = (from.1.min(spot.1), from.1.max(spot.1));
                let mut list = keep.clone();
                let inside = self
                    .curve_points()
                    .into_iter()
                    .filter(|p| (a..=b).contains(&p.at) && (low..=high).contains(&p.value));
                for p in inside {
                    if !list.contains(&p.at) {
                        list.push(p.at);
                    }
                }
                self.envelope.page.frame = Some([*from, spot]);
                self.envelope.selected = list;
                return;
            }
            Some(Grab::Bend { at, all }) => {
                let mut all = all.clone();
                if let Some(i) = all.iter().position(|p| p.at == *at) {
                    // Up lifts the middle of the line, whichever way it goes.
                    let up = (from - y) / h.h.max(1.) * 2.;
                    let rises = all.get(i + 1).is_some_and(|b| b.value >= all[i].value);
                    let by = if rises { -up } else { up };
                    let by = match all[i].shape {
                        Shape::Smooth(..) => up,
                        _ => by,
                    };
                    all[i].shape = all[i].shape.turn(by);
                }
                all
            }
            Some(Grab::Range {
                up,
                all,
                chosen,
                chance,
            }) => {
                let by = (from - y) / h.h.max(1.) * if *up { 1. } else { -1. };
                let by = match scale.map_or(0, |s| s.steps()) {
                    0 => by,
                    n => (by * n as f32).round() / n as f32,
                };
                super::dice::widened(all, chosen, super::dice::Turn::By(by), *chance)
            }
            Some(Grab::Points { at, all, chosen }) => {
                let Some(held) = all.iter().find(|p| p.at == *at) else {
                    return;
                };
                let (first, last) = chosen
                    .iter()
                    .fold((u64::MAX, 0), |(a, b), t| (a.min(*t), b.max(*t)));
                let dt = self.curve_reach((first, last), spot.0 as i64 - held.at as i64);
                let dv = spot.1 - held.value;
                if param == Param::Tempo {
                    let points = self.tempo_dragged(all, chosen, *held, (dt, dv));
                    let still = chosen.contains(&0);
                    let times = chosen.iter().map(|t| (*t as i64 + dt) as u64);
                    let times = if still {
                        chosen.clone()
                    } else {
                        times.collect()
                    };
                    self.envelope.selected = times;
                    self.tempo_draft(points);
                    self.drag.as_mut().unwrap().changed = true;
                    self.curve_says();
                    return;
                }
                let (points, times) = moved(all, chosen, |p| Point {
                    at: (p.at as i64 + dt) as u64,
                    value: land(scale, p.value + dv),
                    ..*p
                });
                self.envelope.selected = times;
                points
            }
        };
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let from = &drag.base.session;
        let s = &mut self.now.session;
        if s.store_over(from, owner, &param, points).is_ok() {
            drag.changed = true;
            self.curve_play(owner, &param);
        }
    }
    /// The pointer let go of the graph.
    pub(super) fn curve_release(&mut self, d: Drag) {
        self.envelope.page.frame = None;
        self.envelope.away = 0;
        match self.envelope.grab.take() {
            Some(Grab::Hand) => self.let_go(),
            _ if d.changed && self.on_tempo() => match self.tempo_drop() {
                Ok(()) => self.curve_says(),
                Err(e) => self.status = format!("{e:#}"),
            },
            _ if d.changed => {
                self.curve_commit(d.base);
                match self.curve_settle() {
                    Ok(()) => self.curve_says(),
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
            _ => self.curve_says(),
        }
    }
    /// Name the selection in the status line.
    fn curve_says(&mut self) {
        let points = self.curve_points();
        let chosen = &self.envelope.selected;
        let mut picked = points.iter().filter(|p| chosen.contains(&p.at));
        let show = |v| self.curve_scale().map_or(String::new(), |s| s.show(v));
        self.status = match (picked.next(), chosen.len()) {
            (Some(p), 1) => {
                let i = points.iter().position(|q| q.at == p.at).unwrap_or(0);
                format!(
                    "Point {} of {}   •   {}{}   •   {:.3} s",
                    i + 1,
                    points.len(),
                    show(p.value),
                    match p.spread() {
                        0. => String::new(),
                        s => format!(" {}", super::dice::show(s)),
                    },
                    p.at as f64 / RATE as f64
                )
            }
            (Some(_), n) => format!("{n} of {} points selected", points.len()),
            _ => format!("{} points", points.len()),
        };
    }

    // ------------------------------------------------------------------ keys

    /// Whether the page takes keys now.
    pub fn curve_ready(&self) -> bool {
        self.tab == Tab::Tools(10) && !self.now.session.tracks.is_empty()
    }
    /// Whether the parameter chooser takes text.
    pub fn choosing(&self) -> bool {
        self.curve_ready() && self.envelope.finder.is_some()
            || self.strand_choosing()
            || self.carried_choosing()
    }
    pub fn curve_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        self.release()?;
        if self.strand_choosing() {
            return self.strand_find_key(k);
        }
        if self.carried_choosing() {
            return self.carried_find_key(k);
        }
        if self.choosing() {
            return self.finder_key(k);
        }
        match k {
            Key::Focus(d) => {
                let at = self
                    .envelope
                    .focus
                    .and_then(|f| CONTROLS.iter().position(|c| *c == f));
                let at = at.map_or(if d > 0 { 0 } else { CONTROLS.len() - 1 }, |i| {
                    cycle(i, d, CONTROLS.len())
                });
                self.envelope.focus = Some(CONTROLS[at]);
                self.status = hint(CONTROLS[at]).into();
            }
            Key::Adjust(d) => {
                // Without focus Enter changes the mode, and with Shift the shape.
                let free = if d > 0 { Control::Mode } else { Control::Shape };
                let (c, d) = self.envelope.focus.map_or((free, 1), |c| (c, d));
                return self.curve_control(c, d);
            }
            Key::Step(d) | Key::Extend(d) => {
                let points = self.curve_points();
                ensure!(!points.is_empty(), "No points yet. Press N to add one");
                let cursor = self.curve_cursor();
                let (start, span) = self.curve_view();
                let chosen = &mut self.envelope.selected;
                let from = if d > 0 {
                    chosen.iter().max()
                } else {
                    chosen.iter().min()
                };
                let from = from.copied().unwrap_or(cursor);
                let fresh = chosen.is_empty();
                let next = if d > 0 {
                    points.iter().find(|p| p.at > from || fresh && p.at == from)
                } else {
                    points
                        .iter()
                        .rfind(|p| p.at < from || fresh && p.at == from)
                };
                let end = if d > 0 { points.last() } else { points.first() };
                let at = next.or(end).map_or(0, |p| p.at);
                if !matches!(k, Key::Extend(_)) {
                    chosen.clear();
                }
                if !chosen.contains(&at) {
                    chosen.push(at);
                }
                if (at < start || at >= start + span) && self.curve_slot().is_none() {
                    self.start = at.saturating_sub(self.span / 2);
                }
                self.curve_says();
            }
            Key::Shift(d) | Key::ShiftFine(d) => {
                let chosen = self.curve_chosen()?;
                let all = self.curve_points();
                let first = *chosen.iter().min().unwrap_or(&0);
                let last = *chosen.iter().max().unwrap_or(&0);
                ensure!(
                    !self.on_tempo() || first > 0,
                    "The tempo at the start stays there"
                );
                let step = if matches!(k, Key::ShiftFine(_)) {
                    48
                } else {
                    self.curve_wide(first, 0.25).round() as i64
                };
                let dt = self.curve_reach((first, last), d as i64 * step);
                let (all, times) = moved(&all, &chosen, |p| Point {
                    at: (p.at as i64 + dt) as u64,
                    ..*p
                });
                self.curve_edit(Some(k), all)?;
                self.curve_pick(times);
                self.curve_says();
            }
            Key::Raise(d) => return self.curve_raise(k, d as f32 * 0.01),
            Key::RaiseFine(d) => return self.curve_raise(k, d as f32 * 0.001),
            Key::Grow(d) => {
                let by = if d > 0 { 1.1 } else { 1. / 1.1 };
                let chosen = self.curve_chosen()?;
                let all = self.curve_points();
                let picked = || all.iter().filter(|p| chosen.contains(&p.at));
                let low = picked().fold(1f32, |a, p| a.min(p.value));
                let high = picked().fold(0f32, |a, p| a.max(p.value));
                let middle = (low + high) / 2.;
                let scale = self.curve_scale();
                let (all, _) = moved(&all, &chosen, |p| Point {
                    value: land(scale, middle + (p.value - middle) * by),
                    ..*p
                });
                self.curve_edit(Some(k), all)?;
                self.status = format!("Values spread by {:.0}%", by * 100.);
            }
            Key::Stretch(d) => {
                let by = if d > 0 { 1.1 } else { 1. / 1.1 };
                let chosen = self.curve_chosen()?;
                ensure!(
                    chosen.len() > 1,
                    "Select two points or more to stretch them"
                );
                let all = self.curve_points();
                let first = chosen.iter().copied().min().unwrap_or(0);
                let end = self.curve_bounds().1;
                let (all, times) = moved(&all, &chosen, |p| Point {
                    at: (first + ((p.at - first) as f64 * by).round() as u64).min(end),
                    ..*p
                });
                self.curve_edit(Some(k), all)?;
                self.curve_pick(times);
                self.status = format!("Times stretched by {:.0}%", by * 100.);
            }
            Key::Bend(d) => return self.curve_bend(Some(k), d as f32 * 0.05),
            Key::Range(d) => return self.curve_range_step(d),
            Key::Dice => return self.curve_dice(),
            Key::Lane(d) => return self.curve_control(Control::Lanes, d),
            Key::Owner(d) => return self.curve_control(Control::Owner, d),
            Key::Insert if self.on_tempo() => {
                self.tempo_point()?;
                self.curve_says();
            }
            Key::Insert => {
                let owner = self.curve_owner();
                let param = self
                    .curve_param()
                    .context("Add a curve first. Press A to choose a parameter")?;
                let at = self.curve_cursor().min(self.curve_end());
                let at = auto::home(&self.now.session, owner, at);
                let mut all = self.curve_points();
                if all.iter().all(|p| p.at != at) {
                    let value = self.curve_at(owner, &param, at);
                    match auto::cut(&mut all, at) {
                        Some(i) if all.len() > 1 => {
                            if self.curve_scale().is_some_and(|s| s.steps() > 0) {
                                all[i].shape = Shape::Hold;
                            }
                        }
                        _ => {
                            let shape = self.curve_shape(&all, at);
                            all = vec![Point::new(at, value, shape)];
                        }
                    }
                    self.curve_edit(None, all)?;
                }
                self.envelope.selected = vec![at];
                self.curve_says();
            }
            Key::Delete => {
                let chosen = self.curve_chosen()?;
                let mut all = self.curve_points();
                all.retain(|p| !chosen.contains(&p.at));
                self.curve_edit(None, all)?;
                self.envelope.selected.clear();
                self.status = format!("{} points removed", chosen.len());
            }
            Key::All => {
                self.envelope.selected = self.curve_points().iter().map(|p| p.at).collect();
                self.curve_says();
            }
            Key::Copy | Key::Cut => {
                let chosen = self.curve_chosen()?;
                let first = chosen.iter().copied().min().unwrap_or(0);
                let all = self.curve_points();
                let picked = all.iter().filter(|p| chosen.contains(&p.at));
                self.envelope.copied = picked
                    .map(|p| Point {
                        at: p.at - first,
                        ..*p
                    })
                    .collect();
                if k == Key::Cut {
                    self.curve_key(Key::Delete, false)?;
                }
                self.status = format!(
                    "{} points copied   •   Ctrl+V pastes at the playhead",
                    chosen.len()
                );
            }
            Key::Paste => {
                ensure!(!self.envelope.copied.is_empty(), "Copy some points first");
                let scale = self.curve_scale();
                let steps = scale.is_some_and(|s| s.steps() > 0);
                let from = auto::home(&self.now.session, self.curve_owner(), self.curve_cursor());
                let last = self.curve_bounds().1;
                let new: Vec<_> = self
                    .envelope
                    .copied
                    .iter()
                    .filter(|p| from + p.at <= last)
                    .map(|p| Point {
                        at: from + p.at,
                        value: land(scale, p.value),
                        shape: if steps { Shape::Hold } else { p.shape },
                        ..*p
                    })
                    .collect();
                let end = new.last().map_or(from, |p| p.at);
                // What was under the pasted stretch gives way to it.
                let mut all = self.curve_points();
                all.retain(|p| p.at < from || p.at > end);
                let times = new.iter().map(|p| p.at).collect();
                all.extend(new);
                all.sort_by_key(|p| p.at);
                self.curve_edit(None, all)?;
                self.curve_pick(times);
                self.curve_says();
            }
            Key::Escape if self.envelope.help => self.envelope.help = false,
            Key::Help => self.envelope.help ^= true,
            Key::Escape => {
                self.envelope.selected.clear();
                self.envelope.focus = None;
                self.status = "Nothing selected".into();
            }
            Key::Choose => self.finder_open(),
            Key::Scroll(_) if self.curve_slot().is_some() => anyhow::bail!(WHOLE),
            Key::Scroll(d) => {
                let action = if d > 0 { Next } else { Previous };
                return self.action(action);
            }
            Key::Erase | Key::Typed => {}
        }
        Ok(())
    }
    /// Why a key cannot do anything now, as the palette tells it.
    pub(super) fn curve_refusal(&self, k: Key) -> Option<&'static str> {
        use Key::*;
        let points = self.curve_points();
        let chosen = points
            .iter()
            .filter(|p| self.envelope.selected.contains(&p.at))
            .count();
        let here = auto::home(&self.now.session, self.curve_owner(), self.curve_cursor());
        let aimed = chosen > 0 || points.iter().any(|p| p.at == here);
        let views = matches!(
            k,
            Focus(_)
                | Adjust(_)
                | Step(_)
                | Extend(_)
                | Lane(_)
                | Owner(_)
                | All
                | Copy
                | Escape
                | Choose
                | Scroll(_)
                | Erase
                | Typed
                | Help
        );
        if self.now.session.tracks.is_empty() {
            return Some(NO_TRACKS);
        }
        if !views {
            if let Some(why) = self.curve_locked() {
                return Some(why);
            }
        }
        match k {
            Adjust(d) => {
                let free = if d > 0 { Control::Mode } else { Control::Shape };
                let (c, d) = self.envelope.focus.map_or((free, 1), |c| (c, d));
                self.control_refusal(c, d)
            }
            Lane(d) => self.control_refusal(Control::Lanes, d),
            Scroll(_) if self.curve_slot().is_some() => Some(WHOLE),
            Bend(d) => self.control_refusal(Control::Bend, d),
            Range(d) => self.control_refusal(Control::Range, d),
            Dice => self.control_refusal(Control::Dice, 1),
            Insert if self.curve_param().is_none() => Some("Add a curve first"),
            Paste if self.curve_param().is_none() => Some("Add a curve first"),
            Paste if self.envelope.copied.is_empty() => Some("Copy some points first"),
            Step(_) | Extend(_) if points.is_empty() => Some("There are no points yet"),
            Stretch(_) if chosen < 2 => Some("Select two or more points first"),
            Shift(_) | ShiftFine(_) | Raise(_) | RaiseFine(_) | Grow(_) | Delete | Copy | Cut
                if !aimed =>
            {
                Some("Select points first")
            }
            _ => None,
        }
    }
    fn curve_locked(&self) -> Option<&'static str> {
        let live = self.live.running && self.curve_slot().is_none();
        live.then_some(LIVE).or_else(|| self.capturing().then_some(TAKING))
    }
    /// The same for a control of the page.
    pub(super) fn control_refusal(&self, c: Control, d: i32) -> Option<&'static str> {
        use Control::*;
        if self.now.session.tracks.is_empty() {
            return Some(NO_TRACKS);
        }
        let param = self.curve_param();
        if matches!(
            c,
            Remove | Shape | Bend | Value | Scale | Kind | Flatten | Range | Dice | Graph
        ) {
            if let Some(why) = self.curve_locked() {
                return Some(why);
            }
        }
        if param.is_none() && !matches!(c, Owner | Add | Mode) {
            return Some("Add a curve first");
        }
        let points = self.curve_points();
        let steps = self.curve_scale().is_some_and(|s| s.steps() > 0);
        let fixed = matches!(self.curve_owner(), auto::Owner::Track(_))
            && param.as_ref().is_some_and(Param::envelope);
        match c {
            Remove if points.is_empty() && fixed => Some("This curve is always there"),
            Remove if self.on_tempo() && points.len() < 2 => Some("This curve is always there"),
            Bend if self.on_tempo() => Some(STRAIGHT),
            Mode if self.on_tempo() => Some(DRAWN),
            Shape | Bend if steps => Some("This parameter only takes steps"),
            Shape if points.is_empty() => Some("Add a point first"),
            Bend if points.len() < 2 => Some("A curve needs two points"),
            Scale if points.is_empty() => Some("There are no points yet"),
            Kind => self.curve_kind_refusal(d),
            Range => self.curve_range_refusal(false),
            Dice => self.curve_range_refusal(true),
            Flatten => self.curve_flatten_refusal(d),
            Graph => self.curve_refusal(if d > 0 { Key::Insert } else { Key::Delete }),
            Learn if self.curve_scale().is_none() => Some("This parameter no longer exists"),
            Learn if d > 0 && !self.midi_ready_to_learn() => {
                Some("Choose a MIDI input on F4 first")
            }
            _ => None,
        }
    }
    /// Selected points that still exist, or the one at the playhead.
    fn curve_chosen(&mut self) -> Result<Vec<u64>> {
        let points = self.curve_points();
        let at = auto::home(&self.now.session, self.curve_owner(), self.curve_cursor());
        let chosen = &mut self.envelope.selected;
        chosen.retain(|t| points.iter().any(|p| p.at == *t));
        if chosen.is_empty() {
            let here = points.iter().find(|p| p.at == at);
            let here = here.context("Select points with the arrow keys, or all with Ctrl+A")?;
            chosen.push(here.at);
        }
        Ok(chosen.clone())
    }
    fn curve_raise(&mut self, key: Key, by: f32) -> Result<()> {
        let chosen = self.curve_chosen()?;
        if self.on_tempo() {
            // One beat per minute, or a hundredth of one.
            let small = matches!(key, Key::RaiseFine(_));
            let by = by.signum() as f64 * if small { 0.01 } else { 1. };
            let all = self.tempo_raised(&self.curve_points(), &chosen, by);
            self.curve_edit(Some(key), all)?;
            self.curve_pick(chosen);
            self.curve_says();
            return Ok(());
        }
        let scale = self.curve_scale();
        let steps = scale.map_or(0, |s| s.steps());
        let by = if steps > 0 {
            by.signum() / steps as f32
        } else {
            by
        };
        let (all, _) = moved(&self.curve_points(), &chosen, |p| Point {
            value: land(scale, p.value + by),
            ..*p
        });
        self.curve_edit(Some(key), all)?;
        self.curve_says();
        Ok(())
    }
    /// Points whose way to the next one is meant: the selected ones, or all.
    /// The last point alone stands for the way that leads to it.
    fn curve_ways(&self, all: &[Point]) -> Vec<u64> {
        let chosen = &self.envelope.selected;
        let picked: Vec<_> = all
            .iter()
            .filter(|p| chosen.is_empty() || chosen.contains(&p.at))
            .map(|p| p.at)
            .collect();
        match (&picked[..], all) {
            ([at], [.., before, last]) if *at == last.at => vec![before.at],
            _ => picked,
        }
    }
    /// Bend the ways that begin at the selected points, or all of them.
    fn curve_bend(&mut self, key: Option<Key>, by: f32) -> Result<()> {
        let steps = self.curve_scale().is_some_and(|s| s.steps() > 0);
        ensure!(!steps, "This parameter only takes steps");
        ensure!(!self.on_tempo(), STRAIGHT);
        let mut all = self.curve_points();
        ensure!(all.len() > 1, "A curve needs two points");
        let chosen = self.curve_ways(&all);
        let mut amount = 0.;
        for p in all.iter_mut() {
            if chosen.contains(&p.at) {
                p.shape = p.shape.turn(by);
                amount = p.shape.amount();
            }
        }
        self.curve_edit(key, all)?;
        self.status = format!("Curve {:+.0}%", amount * 100.);
        Ok(())
    }

    // -------------------------------------------------------------- controls

    /// Raise or lower a control of the panel.
    fn curve_control(&mut self, c: Control, d: i32) -> Result<()> {
        match c {
            Control::Owner => {
                self.finish_write();
                // As with another track, writing has to be armed again.
                self.envelope.mode = 0;
                let i = self.now.track;
                let mut all = vec![Owner::Track(i), Owner::Clip(i, self.now.clip)];
                // An automation clip that has the focus in the launcher.
                all.extend(self.sweep_here().map(|(rail, j)| Owner::Slot(rail, j)));
                all.push(Owner::PROJECT);
                let buses = &self.now.session.routing.buses;
                all.extend(buses.iter().map(|b| Owner::Bus(b.id)));
                let name = |o: &Owner| match o {
                    Owner::Track(_) => choices::Row::new("The selected track"),
                    Owner::Clip(..) => choices::Row::new("The selected clip"),
                    Owner::Slot(..) => choices::Row::new("The clip in the launcher"),
                    Owner::Bus(id) if *o != Owner::PROJECT => {
                        let b = self.now.session.routing.bus(*id);
                        let name = b.map_or("", |b| &b.name);
                        choices::Row::new(name).within("Buses").id(*id)
                    }
                    _ => choices::Row::new("The whole project"),
                };
                let next = choices::turn(&all, &self.curve_owner(), d, name)?;
                self.envelope.bus = match next {
                    Owner::Bus(id) => Some(id),
                    _ => None,
                };
                self.envelope.clip = matches!(next, Owner::Clip(..));
                self.envelope.slot = matches!(next, Owner::Slot(..));
                self.status = match next {
                    Owner::Track(_) => "Curves of the selected track",
                    Owner::Clip(..) => "Curves inside the selected clip. They move, split and repeat with it",
                    Owner::Slot(..) => "Curves of the automation clip that has the focus in the launcher",
                    Owner::PROJECT => "Curves of the whole project: its tempo, the crossfader, the cue and the knobs that all tracks share",
                    _ => "Curves of a bus",
                }
                .into();
                self.envelope.selected.clear();
            }
            Control::Lanes => {
                let lanes = self.curve_lanes();
                let param = self.curve_param().context("Press A to add a curve")?;
                let owner = self.curve_owner();
                let row = |p: &Param| {
                    let info = auto::info(&self.now.session, owner, p);
                    info.map_or(choices::Row::new("No setting"), |i| {
                        choices::Row::new(i.name).within(i.group)
                    })
                };
                let next = choices::turn(&lanes, &param, d, row)?;
                self.curve_select(next);
            }
            Control::Add => self.finder_open(),
            Control::Remove => {
                let param = self.curve_param().context("No curve to remove")?;
                let owner = self.curve_owner();
                if param == Param::Tempo {
                    let mut all = self.curve_points();
                    ensure!(
                        all.len() > 1,
                        "This curve is always there. It has one tempo"
                    );
                    all.truncate(1);
                    self.curve_edit(None, all)?;
                    self.envelope.selected.clear();
                    self.status = "One tempo from start to end   •   Ctrl+Z to undo".into();
                    return Ok(());
                }
                if auto::points(&self.now.session, owner, &param).is_some_and(|p| p.is_empty())
                    && param.envelope()
                    && matches!(owner, Owner::Track(_))
                {
                    anyhow::bail!("This curve is always there. It has no points");
                }
                let lanes = self.curve_lanes();
                let at = lanes.iter().position(|p| *p == param).unwrap_or(0);
                self.curve_lane(|s| {
                    auto::remove(s, owner, &param);
                    Ok(())
                })?;
                if lanes.len() > 1 && !(param.envelope() && matches!(owner, Owner::Track(_))) {
                    self.curve_select(lanes[at.saturating_sub(1)].clone());
                }
                self.envelope.selected.clear();
                self.status = "Curve removed   •   Ctrl+Z to undo".into();
            }
            Control::Shape => {
                let steps = self.curve_scale().is_some_and(|s| s.steps() > 0);
                ensure!(!steps, "This parameter only takes steps");
                let mut all = self.curve_points();
                ensure!(!all.is_empty(), "Add a point first");
                let chosen = self.curve_ways(&all);
                let picked = |p: &Point| chosen.contains(&p.at);
                let now = all.iter().find(|p| picked(p)).map(|p| p.shape);
                let s = Shape::Smooth(0.5, 0., 1.);
                let kinds = [Shape::Linear, Shape::Hold, Shape::Curve(0.5), s];
                let kinds = &kinds[..if self.on_tempo() { 2 } else { 4 }];
                let at = match now {
                    Some(Shape::Hold) => 1,
                    Some(Shape::Curve(_)) => 2,
                    Some(Shape::Smooth(..)) => 3,
                    _ => 0,
                };
                let names = ["Straight", "Hold", "Curve", "Smooth"];
                let next = kinds[choices::pick(at, d, kinds.len(), |i| names[i])?];
                for p in all.iter_mut().filter(|p| picked(p)) {
                    p.shape = next;
                }
                self.curve_edit(None, all)?;
            }
            Control::Range => return self.curve_range_step(d),
            Control::Dice => return self.curve_dice(),
            Control::Bend => return self.curve_bend(Some(Key::Bend(d)), d as f32 * 0.1),
            Control::Value => {
                if self.curve_chosen().is_err() {
                    self.curve_key(Key::Insert, false)?;
                }
                return self.curve_raise(Key::Raise(d), d as f32 * 0.01);
            }
            Control::Scale => {
                if self.envelope.selected.is_empty() {
                    self.curve_key(Key::All, false)?;
                }
                return self.curve_key(Key::Grow(d), false);
            }
            Control::Mode => {
                self.finish_write();
                ensure!(!self.on_tempo(), DRAWN);
                self.envelope.mode =
                    choices::pick(self.envelope.mode, d, MODES.len(), |i| MODES[i])?;
                self.status = [
                    "Read and edit",
                    "Touch • move a control on any page during playback, let go to return",
                    "Latch • move a control to begin, stop to finish",
                    "Write • overwrites this curve from playback start",
                ][self.envelope.mode]
                    .into();
            }
            Control::Learn => {
                let owner = self.curve_owner();
                let param = self.curve_param().context("Add a curve first")?;
                let owner = match owner {
                    Owner::Slot(..) => owner.host(),
                    _ => owner,
                };
                return self.learn(owner, param, d);
            }
            Control::Kind => return self.curve_kind_step(d),
            Control::Flatten => return self.curve_flatten(d),
            Control::Graph if d > 0 => return self.curve_key(Key::Insert, false),
            Control::Graph => return self.curve_key(Key::Delete, false),
        }
        Ok(())
    }
    /// A click on part of the page: `d` is 1 for a left click and -1 for a
    /// right click.
    pub(super) fn curve_part(&mut self, part: Part, d: i32) -> Result<()> {
        match part {
            Part::Do(c) => {
                self.envelope.focus = Some(c);
                if c != Control::Add {
                    self.envelope.finder = None;
                }
                self.curve_control(c, d)
            }
            Part::Lane(i) => {
                self.envelope.finder = None;
                self.envelope.focus = Some(Control::Lanes);
                let lanes = self.curve_lanes();
                let param = lanes.get(i).context("Curve list changed")?.clone();
                self.curve_select(param);
                Ok(())
            }
            Part::Pick(i) => {
                if let Some(f) = &mut self.envelope.finder {
                    f.at = i;
                }
                self.finder_key(Key::Adjust(1))
            }
            Part::Turn(n) => self.finder_key(Key::Lane(n * d)),
            Part::Focused => match self.focused() {
                Some((owner, param)) => self.automate(owner, param),
                None => {
                    self.action(Action::Tab(Tab::Tools(10)))?;
                    self.finder_open();
                    Ok(())
                }
            },
        }
    }

    // --------------------------------------------------------------- chooser

    fn finder_open(&mut self) {
        self.envelope.finder = Some(Finder {
            filter: String::new(),
            at: 0,
        });
        self.status =
            "Type to filter   •   Up and Down choose   •   Enter adds   •   Esc closes".into();
    }
    /// Parameters of the shown track or bus that fit the filter.
    fn finder_list(&self, filter: &str) -> Vec<(Param, auto::Info)> {
        let owner = self.curve_owner();
        let s = &self.now.session;
        let lanes = self.curve_lanes();
        let kinds = |p: Param| {
            // Where a setting has a curve, others can be laid over it.
            let over = auto::Layer::ALL.map(|l| p.kind(Some(l)));
            let some = lanes.iter().any(|x| *x.base() == p);
            let takes = |p: &Param| auto::fixed(s, owner.host(), p).is_none();
            let over = over.into_iter().filter(|p| some && takes(p));
            std::iter::once(p).chain(over.collect::<Vec<_>>())
        };
        auto::list(s, owner)
            .into_iter()
            .flat_map(kinds)
            // Nothing of the whole project is in a clip.
            .filter(|p| !(p.project() && matches!(owner, Owner::Slot(..))))
            .filter_map(|p| Some((auto::info(s, owner, &p)?, p)))
            .filter(|(i, _)| matches(filter, &format!("{} {}", i.group, i.name)))
            .map(|(i, p)| (p, i))
            .collect()
    }
    pub fn choose_text(&mut self, text: &str) -> Result<()> {
        if self.strand_choosing() {
            self.strand_find(text);
            return Ok(());
        }
        if self.carried_choosing() {
            self.carried_find(text);
            return Ok(());
        }
        if let Some(f) = &mut self.envelope.finder {
            f.filter.extend(text.chars().filter(|c| !c.is_control()));
            f.filter = f.filter.chars().take(60).collect();
            f.at = 0;
        }
        Ok(())
    }
    fn finder_key(&mut self, k: Key) -> Result<()> {
        let Some(f) = &self.envelope.finder else {
            return Ok(());
        };
        let list = self.finder_list(&f.filter);
        let at = f.at.min(list.len().saturating_sub(1));
        let mut go = at;
        match k {
            Key::Escape => {
                self.envelope.finder = None;
                self.status = "Nothing added".into();
                return Ok(());
            }
            Key::Adjust(_) => {
                let (param, _) = list
                    .into_iter()
                    .nth(at)
                    .context("Nothing fits the filter")?;
                return self.automate(self.curve_owner(), param);
            }
            Key::Lane(d) => {
                go = (at as i64 + d as i64).clamp(0, list.len().max(1) as i64 - 1) as usize
            }
            Key::Focus(d) if !list.is_empty() => {
                // The first parameter of the next or previous device.
                let here = &list[at].1.group;
                let first = |i: usize| list.iter().position(|x| x.1.group == list[i].1.group);
                go = if d > 0 {
                    (at..list.len())
                        .find(|&i| list[i].1.group != *here)
                        .unwrap_or(0)
                } else {
                    let start = first(at).unwrap_or(0);
                    first(start.checked_sub(1).unwrap_or(list.len() - 1)).unwrap_or(0)
                };
            }
            Key::Owner(d) => return self.curve_control(Control::Owner, d),
            Key::Erase => {
                if let Some(f) = &mut self.envelope.finder {
                    f.filter.pop();
                }
                go = 0;
            }
            _ => {}
        }
        if let Some(f) = &mut self.envelope.finder {
            f.at = go;
        }
        Ok(())
    }

    // ----------------------------------------------------------------- page

    pub(super) fn curve_page(&self) -> &Page {
        &self.envelope.page
    }
    /// Bring what is drawn up to date.
    pub(super) fn curve_refresh(&mut self) {
        let s = &self.now.session;
        let mut page = Page {
            mode: self.envelope.mode,
            help: self.envelope.help,
            writing: self.envelope_writing(),
            frame: self.envelope.page.frame,
            ..Page::default()
        };
        let at = self.cursor;
        page.strips = (0..s.tracks.len())
            .map(|i| {
                let owner = Owner::Track(i);
                let follows = |p: &Param| {
                    let mut all = auto::curves(s, owner).iter();
                    let used = all.any(|c| c.param == *p && !c.points.is_empty());
                    used && s.reads(owner, p)
                        || self.hand_on(owner, p).is_some()
                        || self.live.covered(owner, p).is_some()
                };
                if !follows(&Param::Volume) && !follows(&Param::Balance) {
                    return None;
                }
                Some([&Param::Volume, &Param::Balance].map(|p| {
                    let v = self.curve_now(owner, p);
                    let v = v.unwrap_or_else(|| self.curve_at(owner, p, at));
                    auto::info(s, owner, p).map_or(0., |i| i.scale.plain(v))
                }))
            })
            .collect();
        if self.tab == Tab::Devices {
            let inserts = |c: &auto::Curve| matches!(c.param, Param::Insert { .. });
            let owner = Owner::Track(self.now.track);
            let mut moving: Vec<_> = auto::curves(s, owner)
                .iter()
                .filter(|c| inserts(c) && !c.points.is_empty() && s.reads(owner, &c.param))
                .map(|c| (c.param.clone(), self.curve_at(owner, &c.param, at)))
                .collect();
            let covered = self.live.all_covered(owner).into_iter();
            moving.extend(covered.filter(|(p, _)| matches!(p, Param::Insert { .. })));
            if !moving.is_empty() {
                let mut lane = s.tracks[self.now.track].lane.clone();
                for (p, v) in moving {
                    auto::set_device(&mut lane, &p, v);
                }
                page.chain = Some(lane.chain);
            }
        }
        if self.curve_ready() {
            self.curve_fill(&mut page);
        }
        self.envelope.page = page;
    }
    fn curve_fill(&self, page: &mut Page) {
        let s = &self.now.session;
        let e = &self.envelope;
        let owner = self.curve_owner();
        page.bus = matches!(owner, Owner::Bus(_) | Owner::Slot(Rail::Bus(_), _));
        page.whole = self.curve_whole();
        page.owner = match owner {
            Owner::Track(i) => format!("Track {}   {}", i + 1, s.tracks[i].lane.name),
            Owner::Clip(i, j) => {
                let l = &s.tracks[i].lane;
                if let Some(c) = l.clips.get(j) {
                    page.clip = Some((c.start, c.end()));
                }
                format!("Clip {} of {}   {}", j + 1, l.clips.len(), l.name)
            }
            Owner::Slot(rail, j) => format!("Slot {}   {}", j + 1, self.rail_name(rail)),
            Owner::PROJECT if self.on_tempo() => "Song".into(),
            Owner::PROJECT if matches!(self.curve_param(), Some(Param::Global(_))) => {
                "Project knobs".into()
            }
            Owner::PROJECT if matches!(self.curve_param(), Some(Param::Groove(_))) => {
                "Groove of the song".into()
            }
            Owner::PROJECT => "Master   crossfader and cue".into(),
            Owner::Bus(id) => {
                let name = s.routing.bus(id).map_or("", |b| b.name.as_str());
                format!("Bus   {name}")
            }
        };
        let lanes = self.curve_lanes();
        let shown = self.curve_param();
        let at = self.curve_cursor();
        for (n, p) in lanes.iter().enumerate() {
            let info = auto::info(s, owner, p);
            let stored = auto::curves(s, owner).iter().find(|c| c.param == *p);
            let name = match &info {
                Some(i) => i.label(),
                None => stored.map_or(String::new(), |c| c.label.clone()),
            };
            let value = self.curve_at(owner, p, at);
            page.rows.push(Row {
                value: info
                    .as_ref()
                    .map_or("Missing".into(), |i| i.scale.show(value)),
                points: match stored {
                    Some(c) => c.points.len(),
                    None => auto::points(s, owner, p).map_or(0, |p| p.len()),
                },
                stale: info.is_none(),
                writing: self.hand_on(owner, p).is_some(),
                name,
            });
            if Some(p) == shown.as_ref() {
                page.lane = n;
            }
        }
        page.focus = e.focus;
        page.points = self.curve_points();
        if let (Owner::Clip(i, j), Some(p)) = (owner, &shown) {
            let l = &s.tracks[i].lane;
            let seen = (self.start, self.start + self.span.max(1));
            let c = l.clips.get(j).filter(|c| l.cycle(c).repeats());
            page.heard = c.and_then(|c| auto::heard(l, c, p, seen, 400));
        }
        page.range = self.on_tempo().then(|| self.tempo_range());
        let steps = self.curve_scale().is_some_and(|s| s.steps() > 0);
        let picked: Vec<_> = page
            .points
            .iter()
            .filter(|p| e.selected.contains(&p.at))
            .collect();
        page.selected = picked.iter().map(|p| p.at).collect();
        let ways = self.curve_ways(&page.points);
        let lead = page.points.iter().find(|p| ways.contains(&p.at));
        let shape = if steps {
            Shape::Hold
        } else {
            lead.map_or(Shape::Linear, |p| p.shape)
        };
        page.shape = match shape {
            Shape::Hold => "Hold",
            Shape::Linear => "Linear",
            Shape::Curve(_) => "Curve",
            Shape::Smooth(..) => "S-shape",
        }
        .into();
        page.bend = format!("{:+.0}%", shape.amount() * 100. + 0.);
        if let Some(p) = &shown {
            page.scale = self.curve_scale();
            page.kind = p.layer();
            page.stale = page.scale.is_none();
            page.name = page.rows[page.lane].name.clone();
            page.rest = match owner {
                Owner::Track(_) | Owner::Clip(..) if p.envelope() => 0.5,
                _ => auto::read(s, owner, p).unwrap_or(0.),
            };
            let value = match picked.first() {
                Some(p) => p.value,
                None => self.curve_at(owner, p, at),
            };
            page.value = page.show(value);
            page.random = self.curve_range_shown(&page.points);
            let host = match owner {
                Owner::Slot(..) => owner.host(),
                _ => owner,
            };
            (page.learn, page.learning) = self.learned(host, p);
        }
        if let Some(f) = &e.finder {
            let items: Vec<_> = self
                .finder_list(&f.filter)
                .into_iter()
                .map(|(p, i)| Item {
                    value: match auto::fixed(s, owner, &p) {
                        Some(_) => "Cannot move".into(),
                        None => i.scale.show(self.curve_at(owner, &p, at)),
                    },
                    fixed: auto::fixed(s, owner, &p).is_some(),
                    used: lanes.contains(&p),
                    group: i.group,
                    name: i.name,
                })
                .collect();
            page.chooser = Some(Chooser {
                filter: f.filter.clone(),
                at: f.at.min(items.len().saturating_sub(1)),
                items,
            });
        }
    }
}

/// What a control does, for the status line.
pub fn hint(c: Control) -> &'static str {
    match c {
        Control::Owner => "Curves of the selected track, its selected clip, a slot, a bus or the song",
        Control::Lanes => "Choose a curve",
        Control::Add => "Add a curve for any parameter",
        Control::Remove => "Remove this curve",
        Control::Shape => "Line, hold, curve or S-shape after the selected points",
        Control::Bend => "How far the line bends. Alt+drag bends it too",
        Control::Value => "Value of the selected points",
        Control::Scale => "Spread the selected values around their middle",
        Control::Mode => "Read, touch, latch or write during playback",
        Control::Learn => "Move this parameter with a MIDI controller. Right click forgets it",
        Control::Kind => "Whether this curve is the value itself, moves it up and down, or scales it",
        Control::Flatten => "Put the curves over this setting into its own. Right click splits its own into a flat one and an offset",
        Control::Range => "How far the selected points may land from their values. Dragging the ends of a range, or a point with Ctrl+Alt, changes it too",
        Control::Dice => "Other places for the selected points inside their ranges, or for all of them",
        Control::Graph => "Points of this curve. Raise adds one at the playhead, lower removes",
    }
}

#[path = "envelope/dice.rs"]
mod dice;
#[path = "envelope/kinds.rs"]
mod kinds;
#[cfg(test)]
#[path = "envelope/kinds_tests.rs"]
mod kinds_tests;
#[cfg(test)]
#[path = "envelope/tests.rs"]
mod tests;
