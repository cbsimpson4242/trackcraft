// SPDX-License-Identifier: GPL-3.0-or-later
//! The window in which every drawn curve can be edited in the same way: those
//! of modulators, of modules of a patch and of the spectral curve. Beside the
//! curve is a list with a picture of each curve that comes with the program or
//! was saved. The curve itself stays where it is played. The window reads it
//! from there each time, and every change goes back as one step of the history.
use super::*;
use crate::{
    audio::{
        automation::Owner,
        curves::{places, places::Limits, Drawing, Grid, Line},
        modulation as model,
        sound::{Kind as Sort, Module},
    },
    session::{
        library::{Catalogue, Item, Origin, What},
        preset::{content::Content, Kind},
        rig::Way,
    },
    studio::patch::Home,
};
use anyhow::bail;
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

/// The curve that is meant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::studio) enum Goal {
    /// A module, by its track, chain, patch and number.
    Node(usize, Way, Home, u16),
    Modulator(Owner, Way, u16),
    /// A sound device, by its number, and which of its curves.
    Device(Owner, Way, u16, usize),
    /// The drawn wave of an instrument, by its track and chain.
    Instrument(usize, Way),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// To another point, or picture where those have the keys.
    Point(i32),
    /// To the first or the last one.
    Edge(bool),
    /// By a line of the grid, or a little.
    Across(i32, bool),
    Up(i32, bool),
    Add,
    Remove,
    /// The line from the point to the next: another kind, or this one.
    Line(i32),
    Kind(u8),
    Bend(i32, bool),
    /// Lines of the grid across and up.
    Time(i32),
    Level(i32),
    Backward,
    Turned,
    /// The other curve of a device with two.
    Other,
    /// From the curve to the pictures and back.
    Side,
    /// Pictures of another category.
    Category(i32),
    Use,
    Save,
    Close,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Outside the window, and the window where nothing else is.
    Back,
    Panel,
    Canvas,
    /// A picture, counted from the first in view.
    Row(u16),
    Do(Key),
}
/// What the pointer holds.
#[derive(Clone, Debug)]
struct Held {
    /// The state of the project that it began with, and what it is by now.
    from: u64,
    drawing: Drawing,
    grip: Grip,
    changed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// A point, and how far from its middle it was taken.
    Point(usize, f64, f64),
    /// The line behind a point, bent from this height of the pointer.
    Bend(usize, f64, f32),
    /// Levels of all points that the pointer passes.
    Paint(usize),
}
/// The window of one curve.
pub struct Board {
    pub(in crate::studio) goal: Goal,
    pub title: String,
    /// The point that the keys move.
    pub at: usize,
    pub grid: Grid,
    /// The pictures have the keys.
    pub listing: bool,
    /// The category on show, all for zero.
    pub sort: usize,
    pub pick: usize,
    pub top: Cell<usize>,
    /// Pictures in view, as they were drawn last.
    pub shown: Cell<usize>,
    held: Option<Held>,
    /// The pictures of the catalogue that they were taken from.
    list: RefCell<(usize, Arc<Vec<Arc<Item>>>)>,
}
/// Pictures side by side.
pub const COLUMNS: usize = 2;
/// Sorts of curves that the list can be narrowed to, after those of the
/// program.
pub const OWN: &str = "Yours";

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}
/// How near the pointer has to be to a point, in pixels.
const NEAR: f32 = 11.;
/// One step without a grid, of the whole width and height.
const STEP: f64 = 1. / 64.;
const FINE: f64 = 1. / 512.;

/// Places of a curve on its canvas.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub low: f64,
}
/// What is left around the curve, so that points at the ends can be taken.
pub const RIM: f32 = 12.;
impl Frame {
    pub fn of(hit: Hit, low: f64) -> Self {
        Self {
            x: hit.x + RIM,
            y: hit.y + RIM,
            w: hit.w - 2. * RIM,
            h: hit.h - 2. * RIM,
            low,
        }
    }
    pub fn spot(&self, at: f64, level: f64) -> (f32, f32) {
        let up = (level - self.low) / (1. - self.low);
        (
            self.x + at as f32 * self.w,
            self.y + (1. - up as f32) * self.h,
        )
    }
    pub fn read(&self, x: f32, y: f32) -> (f64, f64) {
        let at = ((x - self.x) / self.w) as f64;
        let up = 1. - ((y - self.y) / self.h) as f64;
        (at, self.low + up * (1. - self.low))
    }
}

/// Points of a place that sets their times itself go back to them.
fn settle(d: &mut Drawing, limits: Limits) {
    if limits.steps {
        let n = d.points.len() as f64;
        for (i, p) in d.points.iter_mut().enumerate() {
            (p.at, p.line, p.bend) = (i as f64 / n, Line::Hold, 0.);
        }
    }
}
/// The next place on a grid of so many parts, or a step further without one.
fn along(parts: usize, x: f64, d: i32, fine: bool) -> f64 {
    let by = match (parts, fine) {
        (_, true) => return x + d as f64 * FINE,
        (0, _) => return x + d as f64 * STEP,
        (n, _) => x * n as f64,
    };
    let near = by.round();
    let on = (by - near).abs() < 1e-6;
    let next = match (on, d > 0) {
        (true, _) => near + d as f64,
        (false, true) => by.ceil() + (d - 1) as f64,
        (false, false) => by.floor() + (d + 1) as f64,
    };
    next / parts as f64
}
const FIXED: &str = "The points of this curve stand at fixed places";
const STEPS: &str = "Steps have no lines between them";
/// The shortest way that a new point halves, as a part of the whole curve.
const NARROW: f64 = 1. / 32.;
/// The grid line closest to the middle of a gap, or the middle itself where no
/// line is inside.
fn between(parts: usize, (a, b): (f64, f64)) -> f64 {
    let (middle, parts) = ((a + b) / 2., parts as f64);
    let line = (middle * parts).round() / parts;
    let inside = parts > 0. && line - a > 1e-6 && b - line > 1e-6;
    if inside {
        line
    } else {
        middle
    }
}
/// Change a curve by a key. Returns the point that has the focus afterwards.
fn edited(d: &mut Drawing, limits: Limits, grid: Grid, at: usize, k: Key) -> Result<usize> {
    let n = d.points.len();
    let at = at.min(n.saturating_sub(1));
    let low = d.low();
    let p = *d.points.get(at).context("This curve has no points")?;
    let set = |k: Line| (!limits.steps).then_some(k);
    let last = at + 1 >= n;
    match k {
        Key::Across(by, fine) => {
            ensure!(!limits.even, FIXED);
            ensure!(
                !limits.ends || at > 0 && !last,
                "The first and the last point stay at the ends"
            );
            d.shift(at, along(grid.across, p.at, by, fine), p.level, limits.ends);
        }
        Key::Up(by, fine) => {
            let up = (p.level - low) / (1. - low);
            let level = low + along(grid.up, up, by, fine) * (1. - low);
            d.shift(at, p.at, level, true);
        }
        Key::Add if limits.steps => {
            ensure!(n < limits.most, "There are {} steps already", limits.most);
            d.points.insert(at + 1, p);
            settle(d, limits);
            return Ok(at + 1);
        }
        Key::Add => {
            ensure!(!limits.even, FIXED);
            ensure!(n < limits.most, "This curve has {} points already", n);
            // In the middle of the way to the next point. When that is full, the
            // widest gap is next, so that a held key fills the whole curve.
            let gap = |i: usize| Some((d.points.get(i)?.at, d.points.get(i + 1)?.at));
            let wide = |g: &(f64, f64)| g.1 - g.0;
            let widest = (0..n)
                .filter_map(gap)
                .max_by(|a, b| wide(a).total_cmp(&wide(b)));
            let behind = gap(at).or_else(|| at.checked_sub(1).and_then(gap));
            let middle = match behind.filter(|g| wide(g) >= NARROW).or(widest) {
                _ if last && p.at < 1. => 1.,
                Some(g) => between(grid.across, g),
                None => 1.,
            };
            return d.add(middle, None).context("There is no room for a point");
        }
        Key::Remove => {
            ensure!(!limits.even || limits.steps, FIXED);
            ensure!(
                n > limits.least,
                "This curve needs at least {}",
                plural(limits.least, if limits.steps { "step" } else { "point" })
            );
            ensure!(
                !limits.ends || at > 0 && !last,
                "The first and the last point stay at the ends"
            );
            d.points.remove(at);
            settle(d, limits);
            return Ok(at.min(n - 2));
        }
        Key::Line(_) | Key::Kind(_) => {
            ensure!(
                !limits.even || limits.steps,
                "This curve is smooth by itself"
            );
            ensure!(!last, "No line leaves the last point");
            let next = match k {
                Key::Kind(k) => k as usize % Line::NAMES.len(),
                Key::Line(by) => {
                    choices::pick(p.line.choice(), by, Line::NAMES.len(), |i| Line::NAMES[i])?
                }
                _ => 0,
            };
            let kind = match next {
                0 => Line::Hold,
                1 => Line::Straight,
                2 if p.line == Line::Curved => Line::Curved,
                2 => Line::Bent,
                _ => Line::Smooth,
            };
            let q = &mut d.points[at];
            q.line = set(kind).context(STEPS)?;
            q.bend = match next {
                // Something to see at once.
                2 if q.bend == 0. => 0.5,
                2 => q.bend,
                _ => 0.,
            };
        }
        Key::Bend(by, fine) => {
            ensure!(
                !limits.even || limits.steps,
                "This curve is smooth by itself"
            );
            ensure!(!last, "No line leaves the last point");
            let step = if fine { 0.01 } else { 0.1 };
            // Up is always earlier, whichever formula the line has.
            bend(&mut d.points[at], limits, step * by as f32)?;
        }
        Key::Backward => {
            if limits.steps {
                // Steps have no last point to come from.
                let all: Vec<f64> = d.points.iter().rev().map(|p| p.level).collect();
                for (p, v) in d.points.iter_mut().zip(all) {
                    p.level = v;
                }
            } else {
                *d = d.backward();
            }
            return Ok(n - 1 - at);
        }
        Key::Turned => *d = d.turned(),
        _ => {}
    }
    Ok(at)
}
fn bend(p: &mut crate::audio::curves::Dot, limits: Limits, by: f32) -> Result<()> {
    ensure!(!limits.steps, STEPS);
    let way = if p.line == Line::Curved { -1. } else { 1. };
    if !matches!(p.line, Line::Bent | Line::Curved) {
        (p.line, p.bend) = (Line::Bent, 0.);
    }
    let next = (p.bend + way * by).clamp(-1., 1.);
    // Steps add up without a rest.
    p.bend = (next * 1000.).round() / 1000.;
    Ok(())
}

impl Board {
    fn new(goal: Goal, title: String, was: &displays::Sketch) -> Self {
        // A later version may have more of either.
        let part = |n: usize, usual: usize| match Grid::PARTS.contains(&n) {
            true => n,
            false => usual,
        };
        let usual = Grid::default();
        let sort = Self::sorts().iter().position(|s| *s == was.sort);
        Self {
            goal,
            title,
            at: 0,
            grid: Grid {
                across: part(was.across, usual.across),
                up: part(was.up, usual.up),
            },
            listing: false,
            sort: sort.unwrap_or(0),
            pick: 0,
            top: Cell::new(0),
            shown: Cell::new(1),
            held: None,
            list: RefCell::default(),
        }
    }
    /// What the next one in the same window begins with.
    fn sketch(&self) -> displays::Sketch {
        let sorts = Self::sorts();
        let sort = sorts.get(self.sort).filter(|_| self.sort > 0);
        displays::Sketch {
            across: self.grid.across,
            up: self.grid.up,
            sort: sort.map_or(String::new(), |s| (*s).into()),
        }
    }
    /// What the list can be narrowed to.
    pub fn sorts() -> Vec<&'static str> {
        let own = crate::audio::curves::built_in::CATEGORIES.iter().copied();
        ["All curves", OWN].into_iter().chain(own).collect()
    }
    fn wants(&self, i: &Item) -> bool {
        let own = !matches!(i.origin, Origin::Factory(_));
        match self.sort {
            0 => true,
            1 => own,
            k => Self::sorts().get(k) == Some(&i.about.category.as_str()),
        }
    }
    fn gather(&self, all: &Arc<Catalogue>) -> Arc<Vec<Arc<Item>>> {
        let mark = Arc::as_ptr(all) as usize ^ (self.sort + 1).rotate_right(8);
        let mut list = self.list.borrow_mut();
        if list.0 != mark {
            let curve = |i: &&Arc<Item>| i.what == What::Preset(Kind::Shape) && self.wants(i);
            let mut out: Vec<Arc<Item>> = all.items.iter().filter(curve).cloned().collect();
            // The user's come first. The others stay in the order of the
            // program.
            out.sort_by_key(|i| match i.origin {
                Origin::Factory(_) => (true, String::new()),
                _ => (false, i.about.name.to_lowercase()),
            });
            *list = (mark, Arc::new(out));
        }
        list.1.clone()
    }
    /// Keep the chosen picture in view.
    fn follow(&mut self) {
        let (row, shown) = (self.pick / COLUMNS, self.shown.get().max(1));
        let top = self.top.get().min(row).max((row + 1).saturating_sub(shown));
        self.top.set(top);
    }
}
/// The module, if it is still there.
fn node_of(s: &Session, goal: Goal) -> Option<&crate::audio::modular::Node> {
    let Goal::Node(track, way, home, id) = goal else {
        return None;
    };
    let lane = s.tracks.get(track)?.lane.within(way.path())?;
    if let Home::Notes(k) = home {
        // Not the one of the track, if the note effect is gone.
        lane.sequence.as_ref()?.fx.get(k)?.patch.as_ref()?;
    }
    patch::shown_of(lane, home).node(id)
}
fn module_of(s: &Session, goal: Goal) -> Option<&Module> {
    let Goal::Device(owner, way, id, _) = goal else {
        return None;
    };
    let patch = match owner {
        Owner::Track(i) => &s.tracks.get(i)?.lane.within(way.path())?.sound,
        Owner::Bus(id) => &s.routing.buses.get(s.routing.index(id)?)?.effects,
        _ => return None,
    };
    patch.module(patch.index_of(id)?)
}
fn modulator_of(s: &Session, goal: Goal) -> Option<&model::Modulator> {
    let Goal::Modulator(owner, way, id) = goal else {
        return None;
    };
    model::all_in(s, owner, way)?.get(id)
}
/// The module that an instrument plays its drawn wave with, if it plays one.
fn wave_of(s: &Session, goal: Goal) -> Option<crate::audio::modular::Node> {
    let Goal::Instrument(track, way) = goal else {
        return None;
    };
    let lane = s.tracks.get(track)?.lane.within(way.path())?;
    let p = lane.sequence.as_ref()?.patch.as_ref()?;
    p.drawn_node().filter(|_| p.draws())
}
/// The curve as it is played, and what can be done with it.
fn curve_in(s: &Session, goal: Goal) -> Option<(Drawing, Limits)> {
    match goal {
        Goal::Node(..) => {
            let n = node_of(s, goal)?;
            let mut d = places::of_node(n)?;
            // A curve that happens to be above zero may go below it all the
            // same.
            d.both = true;
            Some((d, places::node_limits(n)?))
        }
        Goal::Modulator(..) => {
            let m = modulator_of(s, goal)?;
            Some((places::of_modulator(m)?, places::modulator_limits(m)?))
        }
        Goal::Device(_, _, _, which) => {
            let m = module_of(s, goal)?;
            Some((places::of_module(m, which)?, places::module_limits(m)?))
        }
        Goal::Instrument(..) => {
            let n = wave_of(s, goal)?;
            Some((places::of_node(&n)?, places::node_limits(&n)?))
        }
    }
}
fn there(s: &Session, goal: Goal) -> bool {
    match goal {
        Goal::Node(..) => node_of(s, goal).is_some_and(|n| places::node_limits(n).is_some()),
        Goal::Modulator(..) => {
            modulator_of(s, goal).is_some_and(|m| places::modulator_limits(m).is_some())
        }
        Goal::Device(..) => module_of(s, goal).is_some_and(|m| places::module_limits(m).is_some()),
        Goal::Instrument(..) => wave_of(s, goal).is_some(),
    }
}
/// Draw another curve there.
fn curve_set(s: &mut Session, goal: Goal, d: &Drawing) -> Result<()> {
    match goal {
        Goal::Node(track, ..) | Goal::Instrument(track, _) => {
            super::tables::heard(s, track, |s| curve_put(s, goal, d))
        }
        _ => curve_put(s, goal, d),
    }
}
fn curve_put(s: &mut Session, goal: Goal, d: &Drawing) -> Result<()> {
    const GONE: &str = "This curve is gone";
    match goal {
        Goal::Node(track, way, home, id) => {
            let lane = s.tracks.get_mut(track).context(GONE)?;
            let lane = lane.lane.within_mut(way.path()).context(GONE)?;
            match home {
                Home::Track => {
                    let n = lane.modular.node_mut(id).context(GONE)?;
                    places::to_node(n, d)?;
                    lane.modular.check()
                }
                Home::Notes(k) => {
                    let fx = lane.sequence.as_mut().context(GONE)?;
                    let own = &mut fx.fx.get_mut(k).context(GONE)?.patch;
                    let mut p = own.as_ref().context(GONE)?.patch().clone();
                    places::to_node(p.node_mut(id).context(GONE)?, d)?;
                    *own = Some(session::notefx::Program::new(p)?);
                    Ok(())
                }
            }
        }
        Goal::Modulator(owner, way, id) => {
            let all = model::all_mut_in(s, owner, way).context(GONE)?;
            places::to_modulator(all.get_mut(id).context(GONE)?, d)
        }
        Goal::Device(owner, way, id, which) => {
            let patch = match owner {
                Owner::Track(i) => {
                    let lane = &mut s.tracks.get_mut(i).context(GONE)?.lane;
                    &mut lane.within_mut(way.path()).context(GONE)?.sound
                }
                Owner::Bus(id) => {
                    let at = s.routing.index(id).context(GONE)?;
                    &mut s.routing.buses[at].effects
                }
                _ => bail!(GONE),
            };
            let at = patch.index_of(id).context(GONE)?;
            let m = patch.module_mut(at).context(GONE)?;
            places::to_module(m, which, d)
        }
        Goal::Instrument(track, way) => {
            let mut n = wave_of(s, goal).context(GONE)?;
            places::to_node(&mut n, d)?;
            let lane = &mut s.tracks.get_mut(track).context(GONE)?.lane;
            let lane = lane.within_mut(way.path()).context(GONE)?;
            let p = lane.sequence.as_mut().and_then(|q| q.patch.as_mut());
            // As the module keeps it.
            p.context(GONE)?.drawn = places::of_node(&n);
            Ok(())
        }
    }
}
pub(in crate::studio) const NONE: &str =
    "Choose a module, a modulator or a device that draws a curve first";

impl Studio {
    /// The window is open, whatever lies on it.
    pub fn drawing(&self) -> bool {
        let goal = self.desk.board.as_ref().map(|b| b.goal);
        // It is gone after an undo, or after an edit in another window.
        goal.is_some_and(|g| there(&self.now.session, g))
    }
    /// The curve of a window is still there.
    pub(in crate::studio) fn curves_there(&self, b: &Board) -> bool {
        there(&self.now.session, b.goal)
    }
    /// The curve that has the focus on the page now on show.
    pub(in crate::studio) fn curves_here(&self) -> Option<Goal> {
        let track = self.now.track;
        self.now.session.tracks.get(track)?;
        let real = |g: &Goal| curve_in(&self.now.session, *g).is_some();
        if self.tab == Tab::Tools(11) && !self.mixer_shown() {
            let id = self.patch.focus;
            let node = id.map(|id| Goal::Node(track, self.way(), self.patch_home(), id));
            if let Some(g) = node.filter(real) {
                return Some(g);
            }
        }
        if self.tab == Tab::Tools(6) && !self.mixer_shown() {
            let id = self.sound_here();
            let which = self.sound_side();
            let of = |id| Goal::Device(self.sound_owner(), self.sound_way(), id, which);
            if let Some(g) = id.map(of).filter(real) {
                return Some(g);
            }
        }
        let owner = self.sway_owner().filter(|_| self.sway_strip());
        if let Some((owner, m)) = owner.zip(self.sway_chosen()) {
            let g = Goal::Modulator(owner, self.sway_way(), m.id);
            if real(&g) {
                return Some(g);
            }
        }
        self.inst().filter(|_| !self.mixer_shown())?;
        Some(Goal::Instrument(track, self.way())).filter(real)
    }
    /// The one in the window, or else the one with the focus.
    fn curves_goal(&self) -> Option<Goal> {
        let open = self.desk.board.as_ref().map(|b| b.goal);
        open.or_else(|| self.curves_here())
    }
    pub(in crate::studio) fn curves_refusal(&self) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if self.live.running {
            return Some(commands::LIVE);
        }
        self.curves_goal().is_none().then_some(NONE)
    }
    fn curves_title(&self, goal: Goal) -> String {
        let s = &self.now.session;
        match goal {
            Goal::Node(..) => {
                let n = node_of(s, goal).map(|n| n.title().to_string());
                format!("Curve of the module {}", n.unwrap_or_default())
            }
            Goal::Instrument(track, _) => {
                let name = self.owner_name(Owner::Track(track));
                format!("Drawn wave on {name}")
            }
            Goal::Modulator(..) => {
                let m = modulator_of(s, goal).map(|m| match m.name.as_str() {
                    "" => m.kind.name().to_string(),
                    name => name.to_string(),
                });
                format!("Curve of the modulator {}", m.unwrap_or_default())
            }
            Goal::Device(_, _, _, which) => {
                let two = ["Both channels, or the middle", "The sides"][which.min(1)];
                let m = module_of(s, goal);
                let name = m.map_or("", |m| crate::audio::sound::catalog::title(m.kind));
                format!("{name}   •   {two}")
            }
        }
    }
    /// Open the window for the curve with the focus.
    pub(in crate::studio) fn curves_open(&mut self) -> Result<()> {
        self.editable()?;
        let goal = self.curves_here().context(NONE)?;
        self.curves_open_at(goal)
    }
    fn curves_open_at(&mut self, goal: Goal) -> Result<()> {
        self.release()?;
        self.hover = None;
        // A list that waits for a word would lie below the window and keep the
        // keys.
        self.arrange.strands.finder = None;
        self.envelope.finder = None;
        // The pictures come from the library.
        self.browser_start();
        let title = self.curves_title(goal);
        self.desk.board = Some(Board::new(goal, title, &self.desk.sketch));
        self.curves_say();
        Ok(())
    }
    /// The same with the keys on the pictures.
    pub(in crate::studio) fn curves_choose(&mut self) -> Result<()> {
        self.curves_open()?;
        if let Some(b) = &mut self.desk.board {
            b.listing = true;
        }
        self.curves_say_pick();
        Ok(())
    }
    /// The curve on show, as far as the pointer has got with it.
    pub fn curves_shown(&self) -> Option<(Drawing, Limits)> {
        let b = self.desk.board.as_ref()?;
        let (d, limits) = curve_in(&self.now.session, b.goal)?;
        match b.held.as_ref().filter(|h| h.from == self.now.id) {
            Some(h) => Some((h.drawing.clone(), limits)),
            None => Some((d, limits)),
        }
    }
    /// The curves that can be chosen in the window.
    pub fn curves_list(&self) -> Arc<Vec<Arc<Item>>> {
        let Some(b) = &self.desk.board else {
            return Arc::default();
        };
        b.gather(&self.browser.catalogue())
    }
    /// The device in the window has another curve.
    pub fn curves_two(&self) -> bool {
        let goal = self.desk.board.as_ref().map(|b| b.goal);
        matches!(goal, Some(Goal::Device(..)))
    }
    /// The curve may be gone, by an undo or by another window.
    pub(in crate::studio) fn curves_follow(&mut self) {
        let Some(b) = &self.desk.board else { return };
        match curve_in(&self.now.session, b.goal) {
            None => self.desk.board = None,
            Some((d, _)) => {
                let most = d.points.len().saturating_sub(1);
                if let Some(b) = &mut self.desk.board {
                    b.at = b.at.min(most);
                }
            }
        }
    }
    fn curves_keep(&mut self, label: &str, d: &Drawing) -> Result<()> {
        let goal = self.desk.board.as_ref().context(NONE)?.goal;
        self.curves_put(goal, label, d)
    }
    /// Draw it where it is played.
    fn curves_put(&mut self, goal: Goal, label: &str, d: &Drawing) -> Result<()> {
        self.arrange_change(label, |s| curve_set(s, goal, d))
    }
    /// A curve from the library, for the one in the window or with the focus.
    pub(in crate::studio) fn curves_take(&mut self, d: &Drawing) -> Result<String> {
        let goal = self.curves_goal().context(NONE)?;
        self.curves_put(goal, "Curve from the library", d)?;
        self.curves_follow();
        Ok(self.curves_title(goal).to_lowercase())
    }
    /// The curve that would be saved.
    pub(in crate::studio) fn curves_drawn(&self) -> Result<Drawing> {
        let goal = self.curves_goal().context(NONE)?;
        let s = &self.now.session;
        // As its place says it, which may be all above zero.
        let own = node_of(s, goal).and_then(places::of_node);
        let own = own.or_else(|| wave_of(s, goal).and_then(|n| places::of_node(&n)));
        let own = own.or_else(|| curve_in(s, goal).map(|c| c.0));
        own.context(NONE)
    }

    // --------------------------------------------------------------- input

    /// What the point with the focus is, for the status line.
    pub fn curves_point(&self) -> Option<String> {
        let b = self.desk.board.as_ref()?;
        let (d, limits) = self.curves_shown()?;
        let at = b.at.min(d.points.len().checked_sub(1)?);
        let p = d.points[at];
        let what = if limits.steps { "Step" } else { "Point" };
        let mut out = format!("{what} {} of {}", at + 1, d.points.len());
        out += &format!(
            "   •   at {:.1}%, level {:.1}%",
            p.at * 100.,
            p.level * 100.
        );
        if !limits.even && at + 1 < d.points.len() {
            out += &format!("   •   {}", p.line.name().to_lowercase());
            if p.line.choice() == 2 {
                let early = if p.line == Line::Curved {
                    -p.bend
                } else {
                    p.bend
                };
                out += &format!(" {:+.0}%", early * 100.);
            }
        }
        Some(out)
    }
    fn curves_say(&mut self) {
        if let Some(text) = self.curves_point() {
            self.status = text;
        }
    }
    fn curves_say_pick(&mut self) {
        let list = self.curves_list();
        let Some(b) = &self.desk.board else { return };
        self.status = match list.get(b.pick) {
            Some(i) => format!(
                "{}, {} of {}   •   Enter uses it",
                i.about.name,
                b.pick + 1,
                list.len()
            ),
            None => "No curve of this sort. Save one with S".into(),
        };
    }
    pub(in crate::studio) fn curves_key(&mut self, k: Key) -> Result<()> {
        self.curves_follow();
        let Some((mut d, limits)) = self.curves_shown() else {
            bail!("Open the curve window first");
        };
        let list = self.curves_list();
        let count = d.points.len();
        let Some(b) = &mut self.desk.board else {
            return Ok(());
        };
        b.held = None;
        let (at, grid) = (b.at.min(count - 1), b.grid);
        let last = list.len().saturating_sub(1);
        match k {
            Key::Close => {
                self.desk.board = None;
                self.status = "Curve window closed".into();
                return Ok(());
            }
            Key::Side => {
                b.listing = !b.listing;
                match b.listing {
                    true => self.curves_say_pick(),
                    false => self.curves_say(),
                }
                return Ok(());
            }
            Key::Category(by) => {
                let all = Board::sorts();
                b.sort = choices::pick(b.sort, by, all.len(), |i| all[i])?;
                (b.pick, b.listing) = (0, true);
                b.top.set(0);
                self.desk.sketch = b.sketch();
                self.curves_say_pick();
                return Ok(());
            }
            // The pictures take the keys that go somewhere.
            _ if b.listing => {
                let to = |by: i32| (b.pick as i64 + by as i64).clamp(0, last as i64) as usize;
                let next = match k {
                    Key::Point(by) | Key::Across(by, _) => Some(to(by)),
                    Key::Up(by, _) => Some(to(-by * COLUMNS as i32)),
                    Key::Edge(end) => Some(if end { last } else { 0 }),
                    _ => None,
                };
                if let Some(next) = next {
                    b.pick = next;
                    b.follow();
                    self.curves_say_pick();
                    return Ok(());
                }
                if matches!(k, Key::Add | Key::Use) {
                    let item = list.get(b.pick).cloned();
                    let item = item.context("There is no curve to use here")?;
                    return self.take_item(item, browser::Target::Drawn);
                }
            }
            Key::Point(by) => {
                b.at = cycle(at, by, count);
                self.curves_say();
                return Ok(());
            }
            Key::Edge(end) => {
                b.at = if end { count - 1 } else { 0 };
                self.curves_say();
                return Ok(());
            }
            _ => {}
        }
        match k {
            Key::Time(by) | Key::Level(by) => {
                let across = matches!(k, Key::Time(_));
                let now = if across { b.grid.across } else { b.grid.up };
                let name = |n: &usize| match n {
                    0 => "Off".to_string(),
                    n => n.to_string(),
                };
                let next = choices::turn(&Grid::PARTS, &now, by, name)?;
                let what = match across {
                    true => {
                        b.grid.across = next;
                        "across"
                    }
                    false => {
                        b.grid.up = next;
                        "up"
                    }
                };
                self.desk.sketch = b.sketch();
                self.status = match next {
                    0 => format!("No grid {what}"),
                    n => format!("Grid of {n} parts {what}"),
                };
                Ok(())
            }
            Key::Save => self.curves_save(),
            Key::Other => {
                let Goal::Device(owner, way, id, which) = b.goal else {
                    bail!("There is only one curve here");
                };
                let goal = Goal::Device(owner, way, id, 1 - which.min(1));
                b.goal = goal;
                let title = self.curves_title(goal);
                if let Some(b) = &mut self.desk.board {
                    b.title = title;
                }
                self.curves_say();
                Ok(())
            }
            Key::Use => Ok(()),
            _ => {
                b.listing = false;
                let next = edited(&mut d, limits, grid, at, k)?;
                let label = match k {
                    Key::Add => "Point added",
                    Key::Remove => "Point removed",
                    Key::Line(_) | Key::Kind(_) => "Line of a curve",
                    Key::Bend(..) => "Bend of a curve",
                    Key::Backward => "Curve backwards",
                    Key::Turned => "Curve upside down",
                    _ => "Point of a curve",
                };
                self.curves_keep(label, &d)?;
                if let Some(b) = &mut self.desk.board {
                    b.at = next;
                }
                self.curves_say();
                Ok(())
            }
        }
    }
    fn curves_frame(&self) -> Option<Frame> {
        let part = Action::Curves(Part::Canvas);
        let hit = self.hits.iter().rev().find(|h| h.action == part)?;
        Some(Frame::of(*hit, self.curves_shown()?.0.low()))
    }
    pub(in crate::studio) fn curves_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Back | Part::Panel => Ok(()),
            Part::Do(k) => {
                // The buttons below the curve are about the curve.
                let about = matches!(k, Key::Side | Key::Category(_) | Key::Use);
                if let Some(b) = self.desk.board.as_mut().filter(|_| !about) {
                    b.listing = false;
                }
                self.curves_key(k)
            }
            Part::Row(n) => {
                let Some(b) = &mut self.desk.board else {
                    return Ok(());
                };
                (b.pick, b.listing) = (b.top.get() * COLUMNS + n as usize, true);
                self.curves_key(Key::Use)
            }
            Part::Canvas => self.curves_grab(x, y),
        }
    }
    /// Give the keys to the point nearest to a place, without changing it.
    pub(in crate::studio) fn curves_near(&mut self, x: f32, y: f32) {
        let (Some(f), Some((d, limits))) = (self.curves_frame(), self.curves_shown()) else {
            return;
        };
        let far = |p: &crate::audio::curves::Dot| {
            let (px, py) = f.spot(p.at, p.level);
            (px - x).hypot(py - y)
        };
        let all = d.points.iter().enumerate().map(|(i, p)| (i, far(p)));
        let near = all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| n.0);
        let at = match limits.even {
            true => Some(under(&d, limits, f.read(x, y).0)),
            false => near,
        };
        if let Some(b) = &mut self.desk.board {
            (b.at, b.listing) = (at.unwrap_or(b.at), false);
        }
    }
    fn curves_grab(&mut self, x: f32, y: f32) -> Result<()> {
        self.editable()?;
        self.curves_follow();
        let mods = self.midi.roll.mods;
        let (Some(frame), Some((mut d, limits))) = (self.curves_frame(), self.curves_shown())
        else {
            return Ok(());
        };
        let from = self.now.id;
        let Some(b) = &mut self.desk.board else {
            return Ok(());
        };
        b.listing = false;
        let (at, level) = frame.read(x, y);
        let mut changed = false;
        let grip = if limits.even {
            let k = under(&d, limits, at);
            changed = paint(&mut d, (k, k), (level, level), b.grid, mods.shift);
            b.at = k;
            Grip::Paint(k)
        } else if mods.ctrl || mods.alt {
            // The line below the pointer.
            let k = d.points.iter().rposition(|p| p.at <= at).unwrap_or(0);
            ensure!(k + 1 < d.points.len(), "There is no line here");
            b.at = k;
            let now = d.points[k];
            let early = match now.line {
                Line::Curved => -now.bend,
                Line::Bent => now.bend,
                _ => 0.,
            };
            Grip::Bend(k, level, early)
        } else {
            let far = |p: &crate::audio::curves::Dot| {
                let (px, py) = frame.spot(p.at, p.level);
                (px - x).hypot(py - y)
            };
            let all = d.points.iter().enumerate().map(|(i, p)| (i, far(p)));
            let near = all.min_by(|a, b| a.1.total_cmp(&b.1));
            match near.filter(|n| n.1 <= NEAR) {
                Some((k, _)) => {
                    b.at = k;
                    Grip::Point(k, at - d.points[k].at, level - d.points[k].level)
                }
                None => {
                    ensure!(
                        d.points.len() < limits.most,
                        "This curve has {} points already",
                        limits.most
                    );
                    let grid = if mods.shift {
                        Grid { across: 0, up: 0 }
                    } else {
                        b.grid
                    };
                    let (at, level) = (at.clamp(0., 1.), level.clamp(d.low(), 1.));
                    let (at, level) = (grid.time(at), grid.level(d.low(), level));
                    let k = d.add(at, Some(level)).context("There is no room here")?;
                    // The ends of some curves stay the first and the last point.
                    let k = match (limits.ends, k) {
                        (true, k) if k + 1 == d.points.len() => {
                            d.points.swap(k, k - 1);
                            k - 1
                        }
                        (_, k) => k,
                    };
                    b.at = k;
                    changed = true;
                    Grip::Point(k, 0., 0.)
                }
            }
        };
        b.held = Some(Held {
            from,
            drawing: d,
            grip,
            changed,
        });
        self.curves_say();
        Ok(())
    }
    pub(in crate::studio) fn curves_motion(&mut self, x: f32, y: f32) -> bool {
        let mods = self.midi.roll.mods;
        let (frame, limits) = (self.curves_frame(), self.curves_shown().map(|s| s.1));
        let Some(b) = &mut self.desk.board else {
            return false;
        };
        let grid = if mods.shift {
            Grid { across: 0, up: 0 }
        } else {
            b.grid
        };
        let (Some(h), Some(frame), Some(limits)) = (&mut b.held, frame, limits) else {
            return false;
        };
        let (at, level) = frame.read(x, y);
        let d = &mut h.drawing;
        let before = d.clone();
        match h.grip {
            Grip::Point(k, dx, dy) => {
                let to = (at - dx).clamp(0., 1.);
                let up = (level - dy).clamp(d.low(), 1.);
                d.shift(k, grid.time(to), grid.level(d.low(), up), limits.ends);
            }
            Grip::Bend(k, from, early) => {
                let next = early + ((level - from) / (1. - d.low()) * 2.) as f32;
                let rising = d.points[k + 1].level >= d.points[k].level;
                let next = if rising { next } else { 2. * early - next };
                let p = &mut d.points[k];
                let curved = p.line == Line::Curved;
                p.line = if curved { Line::Curved } else { Line::Bent };
                p.bend = next.clamp(-1., 1.) * if curved { -1. } else { 1. };
            }
            Grip::Paint(last) => {
                let k = under(d, limits, at);
                let from = d.points[last].level;
                paint(d, (last, k), (from, level), grid, mods.shift);
                h.grip = Grip::Paint(k);
                b.at = k;
            }
        }
        h.changed |= *d != before;
        self.curves_say();
        true
    }
    pub(in crate::studio) fn curves_release(&mut self) -> Result<()> {
        let held = self.desk.board.as_mut().and_then(|b| b.held.take());
        let Some(h) = held.filter(|h| h.changed) else {
            return Ok(());
        };
        ensure!(
            h.from == self.now.id,
            "The project was changed in another window. Draw it again"
        );
        let label = match h.grip {
            Grip::Point(..) => "Point of a curve",
            Grip::Bend(..) => "Bend of a curve",
            Grip::Paint(_) => "Levels of a curve",
        };
        self.curves_keep(label, &h.drawing)?;
        self.curves_say();
        Ok(())
    }
    /// A right click takes the point under the pointer away, or turns a button
    /// the other way.
    pub(in crate::studio) fn curves_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Do(Key::Line(d)) => self.curves_key(Key::Line(-d)),
            Part::Canvas => {
                let (Some(f), Some((d, limits))) = (self.curves_frame(), self.curves_shown())
                else {
                    return Ok(());
                };
                if limits.even {
                    return Ok(());
                }
                let far = |p: &crate::audio::curves::Dot| {
                    let (px, py) = f.spot(p.at, p.level);
                    (px - x).hypot(py - y)
                };
                let Some(k) = d.points.iter().position(|p| far(p) <= NEAR) else {
                    return Ok(());
                };
                if let Some(b) = &mut self.desk.board {
                    (b.at, b.listing) = (k, false);
                }
                self.curves_key(Key::Remove)
            }
            _ => Ok(()),
        }
    }
    /// The wheel moves the pictures, and nothing below the window.
    pub(in crate::studio) fn curves_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let mine = matches!(self.hit(x, y).map(|h| h.action), Some(Action::Curves(_)));
        if !mine {
            return false;
        }
        let rows = self.curves_list().len().div_ceil(COLUMNS);
        if let Some(b) = &self.desk.board {
            let most = rows.saturating_sub(b.shown.get()) as f32;
            b.top
                .set((b.top.get() as f32 - up.round()).clamp(0., most) as usize);
        }
        true
    }
    /// Why a key of the window cannot do its work.
    pub(in crate::studio) fn curves_block(&self, k: Key) -> Option<&'static str> {
        if !self.drawing() {
            return Some("Open the curve window first");
        }
        let quiet = matches!(
            k,
            Key::Point(_)
                | Key::Edge(_)
                | Key::Time(_)
                | Key::Level(_)
                | Key::Side
                | Key::Category(_)
                | Key::Close
        );
        if quiet {
            return None;
        }
        self.curves_refusal()
    }
}
/// The point of an even curve below the pointer.
fn under(d: &Drawing, limits: Limits, at: f64) -> usize {
    let n = d.points.len();
    let k = match limits.steps {
        true => (at * n as f64).floor(),
        false => (at * (n - 1) as f64).round(),
    };
    k.clamp(0., (n - 1) as f64) as usize
}
/// Levels from one point to another, on a line between the two.
fn paint(
    d: &mut Drawing,
    (from, to): (usize, usize),
    (a, b): (f64, f64),
    grid: Grid,
    free: bool,
) -> bool {
    let low = d.low();
    let step = if to >= from { 1i64 } else { -1 };
    let count = to.abs_diff(from);
    let mut changed = false;
    for i in 0..=count {
        // Where it comes from is right already.
        if i == 0 && count > 0 {
            continue;
        }
        let k = (from as i64 + step * i as i64) as usize;
        let t = if count == 0 {
            1.
        } else {
            i as f64 / count as f64
        };
        let level = (a + (b - a) * t).clamp(low, 1.);
        let level = if free { level } else { grid.level(low, level) };
        changed |= d.points[k].level != level;
        d.points[k].level = level;
    }
    changed
}
impl Studio {
    /// Keep the curve in the library.
    pub(in crate::studio) fn curves_save(&mut self) -> Result<()> {
        let drawing = self.curves_drawn()?;
        self.shape_save(Content::Shape(drawing))
    }
    /// The kind of device whose curve is meant has two of them.
    pub(in crate::studio) fn sound_side(&self) -> usize {
        let m = self.sound_at().1.filter(|m| m.kind == Sort::Contour);
        m.map_or(0, |_| self.sound_curve())
    }
}

#[cfg(test)]
#[path = "curves/tests.rs"]
mod tests;
