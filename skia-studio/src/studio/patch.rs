// SPDX-License-Identifier: GPL-3.0-or-later
//! The patch canvas: nodes as boxes, cables between their ports, and every way
//! to change them by pointer and keyboard.
//!
//! `Canvas` holds what the editor looks at and works on copies of a patch. It
//! knows nothing of windows, sound or undo, so tests can use it directly. The
//! second half ties it to the project.
use super::{envelope::Hold, midi::instrument::waves::Goal, modular::turn, roll::Mods, *};
use crate::audio::automation::{self as auto, Owner, Param};
use crate::audio::modular::{
    self, preset_is_effect, preset_is_notes, Cable, Family, Kind, Many, Node, Patch, Picture,
    Sample, Signal, Trace, Unit, FEW, MAX_AMOUNT, MAX_DETUNE, MAX_GLIDE, MAX_NAME, MAX_PLACE,
    MAX_SECONDS, MAX_SLOTS, MAX_STACK, MAX_VOICES, POINT, PRESETS, STEPS, STEP_HEAD,
};
use crate::audio::{io::Jack, wavetable::{supply, Own}};
use session::preset;
use std::{borrow::Cow, collections::HashMap, fs, sync::OnceLock};

#[path = "patch/gear.rs"]
mod gear;
#[path = "patch/fingers.rs"]
mod fingers;
#[path = "patch/follow.rs"]
mod follow;
#[path = "patch/marks.rs"]
mod marks;
pub use marks::{
    frame_area, lines, mark_text, mark_whole, shown_of, text_area, Home, Mark, BAR, CORNER, LINE_H,
};

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;

pub const INTRO: &str =
    "A adds a module • Drag from port to port • Tab and arrows move the focus • H lists all keys";

/// Why W has nothing to do.
const TAKES: &str = "Move the focus to a Sample, wavetable or Pitch CV out module first";
/// Whether a kind plays audio or tables of the project, or uses a calibration.
fn takes(kind: Kind) -> bool {
    kind.records() || kind.tabled().is_some() || kind == Kind::PitchVoltsOut
}

/// Frames until a canvas that changes its size is there.
const SETTLE: u8 = 2;

/// Everything on the page that the pointer can meet. What lies on the canvas
/// is found by `Canvas::find`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Canvas,
    Popup,
    /// Settings of the whole patch, and its macro knobs.
    Setting(usize),
    Macro(usize),
    Do(Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Move(i32, i32),
    Extend(i32, i32),
    Nudge(i32, i32),
    /// Direction, and whether finely.
    Adjust(i32, bool),
    /// A setting of the whole patch by its place in `SETTINGS`, up or down.
    Set(usize, i32),
    Reset,
    Tab(i32),
    Enter,
    Toggle,
    Add,
    Delete,
    Cut,
    Copy,
    Paste,
    Duplicate,
    All,
    Power,
    Unplug,
    NextCable,
    /// To the other end of the picked cable.
    Follow,
    Load,
    Save,
    Record,
    Rename,
    /// Put a module into the picked cable, or in the place of the focused one.
    Insert,
    Swap,
    /// Take root and scale from the key of the project, or not.
    Tonal,
    /// Write a text, put a frame around nodes, and go through both.
    Write,
    Frame,
    Mark(i32),
    /// The track's own patch, or one among its note effects.
    Home,
    Settings,
    Full,
    List,
    Help,
    Fit,
    Zoom(i32),
    Pan(i32, i32),
    Escape,
    // While a list with a text field is open.
    /// Another family of modules.
    Family(i32),
    Pick(i32),
    Accept(bool),
    Erase,
}
impl Key {
    /// Keys that act again while held.
    fn repeats(self) -> bool {
        matches!(
            self,
            Self::Move(..)
                | Self::Extend(..)
                | Self::Nudge(..)
                | Self::Adjust(..)
                | Self::Tab(_)
                | Self::Zoom(_)
                | Self::Pan(..)
                | Self::Pick(_)
                | Self::Family(_)
                | Self::Mark(_)
                | Self::Erase
        )
    }
    /// Keys that only change what is shown.
    fn views(self) -> bool {
        !matches!(
            self,
            Self::Nudge(..)
                | Self::Adjust(..)
                | Self::Set(..)
                | Self::Reset
                | Self::Delete
                | Self::Cut
                | Self::Paste
                | Self::Duplicate
                | Self::Power
                | Self::Tonal
                | Self::Unplug
                | Self::Frame
                | Self::Accept(_)
        )
    }
}
// --------------------------------------------------------------- geometry

/// Canvas units between places a node can have.
pub const GRID: f32 = 8.;
pub const HEAD: f32 = 20.;
pub const ROW: f32 = 14.;
const SCREEN: f32 = 34.;
const CELL: (f32, f32) = (40., 40.);
const BARS: f32 = 62.;
/// Heights of a drawn curve and of a large picture, and the side of a pad.
const CURVE: f32 = 92.;
const PAD: f32 = 120.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
/// Where the parts of a kind of node lie, from its upper left corner.
pub struct Shape {
    pub w: f32,
    pub h: f32,
    pub screen: Option<Area>,
    /// Top of the first port row.
    pub ports: f32,
    pub knobs: Vec<Area>,
    pub bars: Option<Area>,
    /// A curve with its points, or a pad with one.
    pub curve: Option<Area>,
}
impl Shape {
    pub fn input(&self, i: usize) -> (f32, f32) {
        (0., self.ports + ROW * (i as f32 + 0.5))
    }
    pub fn output(&self, i: usize) -> (f32, f32) {
        (self.w, self.ports + ROW * (i as f32 + 0.5))
    }
}
/// Modules that draw what they do while the song plays.
pub fn has_screen(kind: Kind) -> bool {
    matches!(
        kind.family(),
        Family::Oscillator | Family::Envelope | Family::Phase
    ) || matches!(
        kind,
        Kind::Lfo
            | Kind::Clock
            | Kind::Drift
            | Kind::Dice
            | Kind::Scope
            | Kind::Hold
            | Kind::DrawnLfo
            | Kind::TableLfo
            | Kind::TwinScope
            | Kind::Spectrum
            | Kind::Readout
            | Kind::ValueOut
            | Kind::PeakHold
            | Kind::PitchFind
            | Kind::Tuner
    ) || answers(kind)
}
/// Filters that show how loud each frequency comes through.
pub fn answers(kind: Kind) -> bool {
    matches!(kind, Kind::Sixteen | Kind::Vowel) || kind.rough().is_some()
}
/// Those whose picture is larger than a trace.
fn large(kind: Kind) -> bool {
    kind.pictured() > 0 || answers(kind)
}
/// Modules that show a level instead.
pub fn has_meter(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Input | Kind::Output | Kind::Meter | Kind::Sides | Kind::Sidechain
    )
}
pub fn shape(kind: Kind) -> &'static Shape {
    static ALL: OnceLock<Vec<Shape>> = OnceLock::new();
    &ALL.get_or_init(|| Kind::ALL.iter().map(|k| measure(*k)).collect())[kind as usize]
}
fn measure(kind: Kind) -> Shape {
    let info = kind.info();
    let knobs = match kind.drawn() {
        _ if kind.sequence() => STEP_HEAD,
        // The number of points is a knob as well.
        Some(from) => from + 1,
        None => info.params.len(),
    };
    let small = knobs <= 2 && !has_screen(kind) && !has_meter(kind);
    let w = match kind {
        _ if kind.sequence() || kind.drawn().is_some() || large(kind) => 264.,
        _ if small => 112.,
        _ => 176.,
    };
    let mut y = HEAD;
    let screen = (has_screen(kind) || has_meter(kind)).then(|| {
        let h = match kind {
            _ if large(kind) => CURVE,
            _ if has_screen(kind) => SCREEN,
            _ => 10.,
        };
        let a = Area {
            x: 8.,
            y: y + 6.,
            w: w - 16.,
            h,
        };
        y += h + 8.;
        a
    });
    y += 4.;
    let ports = y;
    y += ROW * info.ins.len().max(info.outs.len()) as f32 + 2.;
    let bars = kind.sequence().then(|| {
        let a = Area {
            x: 4.,
            y: y + 2.,
            w: STEPS as f32 * 8.,
            h: BARS,
        };
        y += BARS + 6.;
        a
    });
    let curve = (kind.drawn().is_some() || kind == Kind::Pad).then(|| {
        let (w2, h) = if kind == Kind::Pad {
            (PAD, PAD)
        } else {
            (w - 16., CURVE)
        };
        let a = Area {
            x: ((w - w2) / 2.).round(),
            y: y + 4.,
            w: w2,
            h,
        };
        y += h + 10.;
        a
    });
    let across = (((w - 16.) / CELL.0) as usize).max(1);
    let wide = (w - 16.) / across.min(knobs.max(1)) as f32;
    let cells = (0..knobs)
        .map(|i| Area {
            x: 8. + (i % across) as f32 * wide.min(CELL.0 * 2.),
            y: y + (i / across) as f32 * CELL.1,
            w: wide.min(CELL.0 * 2.),
            h: CELL.1,
        })
        .collect();
    y += knobs.div_ceil(across) as f32 * CELL.1 + 4.;
    Shape {
        w,
        // Whole grid units, so edges of neighbours can line up.
        h: (y / GRID).ceil() * GRID,
        screen,
        ports,
        knobs: cells,
        bars,
        curve,
    }
}

/// Every node's place in grid units: its own, or one found from its cables.
pub fn places(p: &Patch) -> Vec<[i16; 2]> {
    if p.nodes.iter().all(|n| n.at.is_some()) {
        return p.nodes.iter().filter_map(|n| n.at).collect();
    }
    let (gap_x, gap_y) = (7i32, 3i32);
    let depths = p.depths();
    let most = depths.iter().max().map_or(0, |d| d + 1);
    let mut columns = vec![vec![]; most];
    for (i, d) in depths.iter().enumerate() {
        if p.nodes[i].at.is_none() {
            columns[*d].push(i);
        }
    }
    // Below whatever has a place already.
    let bottom = |n: &Node| {
        n.at.map(|at| at[1] as i32 + (shape(n.kind).h / GRID) as i32 + 6)
    };
    let top = p.nodes.iter().filter_map(bottom).max().unwrap_or(0);
    let index: HashMap<u16, usize> = (p.nodes.iter().enumerate())
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut near = vec![vec![]; p.nodes.len()];
    for c in &p.cables {
        if let (Some(&a), Some(&b)) = (index.get(&c.from), index.get(&c.to)) {
            near[a].push(b);
            near[b].push(a);
        }
    }
    let mut out: Vec<[i32; 2]> = p
        .nodes
        .iter()
        .map(|n| n.at.map_or([0, top], |a| a.map(i32::from)))
        .collect();
    // Stack each column, then order it by where its neighbours are.
    for round in 0..4 {
        let mut x = 0;
        for column in &mut columns {
            if round > 0 {
                let middle = |i: usize| {
                    let all = near[i].iter().filter(|&&j| depths[j] != depths[i]);
                    let (sum, n) = all.fold((0, 0), |(s, n), &j| (s + out[j][1], n + 1));
                    if n == 0 {
                        out[i][1]
                    } else {
                        sum / n
                    }
                };
                let mut keyed: Vec<_> = column.iter().map(|&i| (middle(i), i)).collect();
                keyed.sort_unstable();
                *column = keyed.into_iter().map(|k| k.1).collect();
            }
            let mut y = top;
            let mut wide = 0;
            for &i in column.iter() {
                let s = shape(p.nodes[i].kind);
                out[i] = [x, y];
                y += (s.h / GRID) as i32 + gap_y;
                wide = wide.max((s.w / GRID) as i32);
            }
            x += wide + if wide > 0 { gap_x } else { 0 };
        }
    }
    let limit = MAX_PLACE as i32;
    out.iter()
        .map(|a| a.map(|v| v.clamp(-limit, limit) as i16))
        .collect()
}
/// Give every node a place of its own before some of them move.
fn settle(p: &mut Patch) {
    let all = places(p);
    for (n, at) in p.nodes.iter_mut().zip(all) {
        n.at = Some(at);
    }
}
/// A cable as a cubic curve.
pub fn curve(a: (f32, f32), b: (f32, f32)) -> [(f32, f32); 4] {
    let pull = ((b.0 - a.0).abs() * 0.5).clamp(24., 160.);
    let pull = pull.min(24. + (b.1 - a.1).abs() + (b.0 - a.0).abs() * 0.5);
    [a, (a.0 + pull, a.1), (b.0 - pull, b.1), b]
}
pub fn along(c: &[(f32, f32); 4], t: f32) -> (f32, f32) {
    let u = 1. - t;
    let k = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
    let sum = |f: fn(&(f32, f32)) -> f32| (0..4).map(|i| f(&c[i]) * k[i]).sum();
    (sum(|p| p.0), sum(|p| p.1))
}

// ------------------------------------------------------------------ state

/// What lies under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Empty,
    Node(u16),
    In(u16, u8),
    Out(u16, u8),
    Knob(u16, u8),
    /// A step of a sequence.
    Step(u16, u8),
    /// A drawn curve, one of its points, and a pad.
    Curve(u16),
    Point(u16, u8),
    Pad(u16),
    Cable(Cable),
    Text(usize),
    Frame(usize),
    Corner(usize),
}
impl Spot {
    /// The module that this is a part of.
    pub fn node(self) -> Option<u16> {
        match self {
            Self::Node(id) | Self::Curve(id) | Self::Pad(id) => Some(id),
            Self::In(id, _) | Self::Out(id, _) | Self::Knob(id, _) => Some(id),
            Self::Step(id, _) | Self::Point(id, _) => Some(id),
            _ => None,
        }
    }
}
/// The part of the focused node that the keys act on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum At {
    #[default]
    Body,
    In(u8),
    Out(u8),
    Knob(u8),
    Step(u8),
    /// A setting without a knob: place, level or bend of a point of a curve.
    Param(u8),
}
/// One end of a cable that is being drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    In(u16, u8),
    Out(u16, u8),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loose {
    pub end: End,
    /// Kept when a cable is taken off one port and put on another.
    pub amount: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    /// Canvas position of the upper left corner.
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}
#[derive(Clone, Debug)]
pub enum Grab {
    Pan(View),
    /// A frame drawn around nodes, and those chosen before.
    Band((f32, f32), Vec<u16>),
    /// Nodes with the places they had.
    Move(Vec<(u16, [i16; 2])>),
    Wire(Loose),
    Knob(u16, u8, f32),
    Steps(u16),
    Point(u16, u8),
    Pad(u16),
    Mark(Mark),
    Size(usize),
    Amount(Cable),
    /// Nothing more until the button is let go.
    Done,
}
struct Drag {
    grab: Grab,
    from: (f32, f32),
    moved: bool,
    /// Without a move, only the node under the pointer stays chosen.
    single: bool,
    /// The patch before the gesture.
    base: Patch,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Kind(Kind),
    Factory(usize),
    Open(PathBuf),
    Save,
    Replace(PathBuf),
    Rename,
    /// Audio of a clip, by track and position.
    Clip(usize, usize),
    /// A wavetable that comes with the program.
    Supply(usize),
    /// Every zone of the sampler on a track.
    Zones(usize),
    /// A table of the project, and one that a file has.
    Table(usize),
    File,
    /// A connector of the audio device.
    Port(Jack),
    /// Take the recording, table or connector away again.
    Nothing,
}
#[derive(Clone)]
pub struct Row {
    pub label: String,
    pub side: String,
    pick: Pick,
}
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    /// A module for this place, to be tied to a loose cable.
    Add([i16; 2], Option<Loose>),
    Load,
    Save,
    Rename(u16),
    Record(u16),
    Waves(u16),
    /// A connector of the audio device, and a calibration of what is there.
    Connect(u16),
    Tune(u16),
    Into(Cable),
    Swap(u16),
    /// A text to change, or a new one for this place.
    Write(Option<usize>, [i16; 2]),
    Title(usize),
}
/// A list with a text field that narrows it down.
#[derive(Clone)]
pub struct Popup {
    ask: Ask,
    pub title: &'static str,
    pub text: String,
    /// The first key replaces the text.
    fresh: bool,
    all: Vec<Row>,
    /// Rows that match, best first.
    pub rows: Vec<usize>,
    pub pick: usize,
    pub top: usize,
    pub area: Area,
    /// Room for the list once it is long.
    most: f32,
    /// The only family of modules it shows, by its place in `Family::ALL`.
    pub family: Option<usize>,
    /// The first line of the column with the families that is in sight.
    pub side: usize,
}
impl Popup {
    pub const LINE: f32 = 20.;
    pub const HEAD: f32 = 58.;
    /// Width of the column with the families, where there is one. Small letters
    /// are wider than their share, so this is for the smallest scale.
    pub const SIDE: f32 = 150.;
    /// The list as it is drawn on a canvas that may have changed its size since
    /// it was drawn last.
    pub fn on(&self, was: Area, now: Area) -> Cow<'_, Self> {
        if was == now {
            return Cow::Borrowed(self);
        }
        let mut p = self.clone();
        p.fit(now);
        Cow::Owned(p)
    }
    /// Take the place that there is for it on a canvas.
    fn fit(&mut self, a: Area) {
        let modules = self.families().is_some();
        let w = if modules { 300. + Self::SIDE } else { 300. };
        let h = if modules { 410f32 } else { 330. };
        let (w, h) = (w.min(a.w), h.min(a.h - 8.).max(Self::HEAD + Self::LINE + 4.));
        let Area { x, y, .. } = self.area;
        self.area = Area {
            x: x.clamp(a.x, (a.x + a.w - w).max(a.x)),
            // On a canvas lower than one line it reaches over the buttons.
            y: y.max(a.y + 4.).min(a.y + a.h - h - 4.),
            w,
            h,
        };
        self.most = h;
        let pick = self.pick as i32;
        self.find();
        self.step(pick);
    }
    /// Whether what the marked module does stands above the rows. In a low
    /// window the rows come first.
    pub fn tells(&self) -> bool {
        self.families().is_some() && self.most >= Self::HEAD + 18. + Self::LINE * 2. + 4.
    }
    /// How far down the rows begin.
    pub fn head(&self) -> f32 {
        Self::HEAD + if self.tells() { 18. } else { 0. }
    }
    /// Families to choose from, if this is a list of modules.
    pub fn families(&self) -> Option<usize> {
        Canvas::families(self)
    }
    /// What the text field is for.
    pub fn hint(&self) -> &'static str {
        match self.ask {
            Ask::Write(..) => "Type the text",
            Ask::Title(_) => "Type a title",
            _ if self.families().is_some() => "Type a name, Left and Right choose a family",
            _ => "Type a name or a family",
        }
    }
    pub fn shown(&self) -> usize {
        (((self.area.h - self.head() - 4.) / Self::LINE) as usize).max(1)
    }
    /// Still without the rows that the project knows.
    fn waits(&self) -> bool {
        matches!(
            self.ask,
            Ask::Record(_) | Ask::Waves(_) | Ask::Connect(_) | Ask::Tune(_)
        ) && self.all.is_empty()
    }
    /// The marked module, if this is a list of modules.
    pub fn kind(&self) -> Option<Kind> {
        match self.row(self.pick)?.pick {
            Pick::Kind(k) => Some(k),
            _ => None,
        }
    }
    /// What the marked module is for.
    pub fn about(&self) -> Option<&'static str> {
        match self.row(self.pick)?.pick {
            Pick::Kind(k) => Some(k.info().about),
            _ => None,
        }
    }
    pub fn row(&self, i: usize) -> Option<&Row> {
        self.rows.get(i).map(|&k| &self.all[k])
    }
    fn find(&mut self) {
        let typed = self.text.trim().to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        let rank = |r: &Row| -> Option<usize> {
            let (label, side) = (r.label.to_lowercase(), r.side.to_lowercase());
            if matches!(r.pick, Pick::Save | Pick::Rename) {
                return Some(0);
            }
            if let (Pick::Kind(k), Some(f)) = (&r.pick, self.family) {
                if k.family() != Family::ALL[f] {
                    return None;
                }
            }
            if words.is_empty() || matches!(self.ask, Ask::Rename(_)) {
                return Some(1);
            }
            let hit = |label: &str, side: &str, w: &str| {
                let word = label.split_whitespace().position(|x| x.starts_with(w));
                match word {
                    Some(0) => Some(1),
                    Some(_) => Some(2),
                    None if label.contains(w) => Some(3),
                    None if side.contains(w) => Some(4),
                    None => match r.pick {
                        Pick::Kind(k) if [say(k.info().about), k.info().about].iter().any(|t| t.to_lowercase().contains(w)) => Some(5),
                        // Names may be typed without their spaces.
                        _ if label.replace(' ', "").contains(w) => Some(6),
                        _ => None,
                    },
                }
            };
            // By the name in the language in use and by the English one.
            let english = lang::english(&r.label).map(|t| t.to_lowercase());
            let either = |w: &&str| match (hit(&label, &side, w), &english) {
                (here, None) => here,
                (here, Some(e)) => here.into_iter().chain(hit(e, "", w)).min(),
            };
            words.iter().map(either).try_fold(0, |a, r| Some(a.max(r?)))
        };
        let mut found: Vec<(usize, usize)> = (self.all.iter().enumerate())
            .filter_map(|(i, r)| Some((rank(r)?, i)))
            .collect();
        found.sort_unstable();
        self.rows = found.into_iter().map(|f| f.1).collect();
        (self.pick, self.top) = (0, 0);
        let count = match self.families() {
            // The column beside it keeps its height.
            Some(n) => self.rows.len().max(n + 1),
            None => self.rows.len().max(1),
        };
        let lines = self.head() + count as f32 * Self::LINE + 6.;
        self.area.h = lines.min(self.most);
        // The chosen family stays in sight.
        let (at, shown) = (self.family.map_or(0, |f| f + 1), self.shown());
        self.side = self.side.min(at).max((at + 1).saturating_sub(shown));
    }
    fn step(&mut self, d: i32) {
        let last = self.rows.len().saturating_sub(1) as i32;
        self.pick = (self.pick as i32 + d).clamp(0, last) as usize;
        let shown = self.shown();
        self.top = self
            .top
            .min(self.pick)
            .max((self.pick + 1).saturating_sub(shown));
    }
}

/// What a gesture or key came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Outcome {
    #[default]
    Nothing,
    /// The gesture goes on. Let the knob be heard already.
    Turn(u16, u8, f32),
    /// A new version of the patch, as one undo step.
    Edit(&'static str, Box<Patch>),
    Say(String),
    Load(PathBuf, bool),
    Store(PathBuf, bool),
    Record(u16, usize, usize),
    /// The same with all zones of a sampler.
    Zones(u16, usize),
    Listen(u16),
    Connect(u16, Option<Jack>),
    /// A calibration for a module, by its row in the list.
    Tune(u16, Pick),
    /// A table for a module, by its row in the list.
    Waves(u16, Pick),
}
fn edit(label: &'static str, p: Patch) -> Outcome {
    Outcome::Edit(label, Box::new(p))
}

/// Settings of the whole patch, in the column beside the canvas.
pub const SETTINGS: [&str; 9] = [
    "Patch", "Voices", "Stack", "Detune", "Spread", "Glide", "Legato", "Ends", "Rate",
];
pub fn setting(p: &Patch, i: usize, own: session::Rate) -> String {
    match i {
        0 => match (p.enabled, p.active()) {
            (false, _) => say("Off").into(),
            (true, true) => say("On").into(),
            (true, false) if p.speaks() => say("Notes").into(),
            (true, false) if p.reaches() => say("To gear").into(),
            (true, false) => say("No output").into(),
        },
        1 => p.voices.to_string(),
        2 => p.stack.to_string(),
        3 => told!("{detune:.0} ct", detune = p.detune),
        4 => told!("{spread:.0}%", spread = p.spread * 100.),
        5 => told!("{glide_ms:.0} ms", glide_ms = p.glide_ms),
        6 => lang::say(if p.legato { "On" } else { "Off" }).into(),
        7 => match p.closer().and_then(|id| p.node(id)) {
            Some(n) => n
                .title()
                .chars()
                .take(12)
                .collect::<String>()
                .trim_end()
                .into(),
            None => say("Last envelope").into(),
        },
        _ => audio::khz(p.oversample as u32 * own.hz()),
    }
}
/// Turn a setting by one click, or say why it cannot go further.
fn change_setting(p: &mut Patch, i: usize, d: i32) -> &'static str {
    let step = |v: f32, by: f32, most: f32| (v + by * d as f32).clamp(0., most);
    match i {
        0 => {
            p.enabled = !p.enabled;
            return match (p.enabled, p.active()) {
                (false, _) => "Patch bypassed",
                (true, true) => "Patch on. It replaces the track's own audio",
                (true, false) if p.speaks() => {
                    "Patch on. As a note patch it sends notes to the instrument"
                }
                (true, false) => "Patch on. Connect an Audio out to hear it",
            };
        }
        1 | 2 => {
            let (slot, most) = if i == 1 {
                (&mut p.voices, MAX_VOICES)
            } else {
                (&mut p.stack, MAX_STACK)
            };
            let old = *slot;
            *slot = (old as i32 + d).clamp(1, most as i32) as u8;
            if p.slots() > MAX_SLOTS {
                if i == 1 {
                    p.voices = old;
                } else {
                    p.stack = old;
                }
                return "Voices times stack may reach 64";
            }
            if i == 2 && p.stack > 1 && old == 1 && p.detune == 0. {
                // Copies that are all the same would only be louder.
                (p.detune, p.spread) = (8., 0.5);
            }
        }
        3 => p.detune = step(p.detune, 1., MAX_DETUNE),
        4 => p.spread = (step(p.spread, 0.05, 1.) * 100.).round() / 100.,
        5 => {
            // Doubling steps from 10 ms, with zero below them.
            p.glide_ms = match (p.glide_ms, d > 0) {
                (g, true) if g < 10. => 10.,
                (g, true) => (g * 2.).min(MAX_GLIDE),
                (g, false) if g <= 10. => 0.,
                (g, false) => (g / 2.).max(10.),
            }
        }
        6 => {
            p.legato = !p.legato;
            return match (p.legato, p.voices) {
                (true, 2..) => "Legato on. It needs a patch with a single voice",
                (true, _) => "Legato on",
                (false, _) => "Legato off",
            };
        }
        7 => {
            // All of them, then each one.
            let all: Vec<u16> = p.closers().map(|n| n.id).collect();
            let at = p.closer().and_then(|id| all.iter().position(|x| *x == id));
            let at = at.map_or(0, |i| i + 1) as i32 + d;
            let at = at.rem_euclid(all.len() as i32 + 1) as usize;
            p.closes = at.checked_sub(1).map(|i| all[i]);
            return match (p.closes, all.is_empty()) {
                (_, true) => "This patch has no envelope to end its notes",
                (None, _) => "A note ends when all of its envelopes have closed",
                (Some(_), _) => "A note ends as soon as this envelope has closed",
            };
        }
        _ => {
            p.oversample = match (p.oversample, d > 0) {
                (1, true) | (4, false) => 2,
                (2, true) => 4,
                (1, false) => 4,
                (4, true) => 1,
                _ => 1,
            };
            return "Higher rates cost as many times the work and make distortion cleaner";
        }
    }
    ""
}

pub struct Canvas {
    pub view: View,
    /// The part of the window that shows it.
    pub area: Area,
    pub focus: Option<u16>,
    pub at: At,
    /// A setting beside the canvas that has the focus, macros last.
    pub panel: Option<usize>,
    pub chosen: Vec<u16>,
    /// A cable picked by pointer or with C.
    pub cable: Option<Cable>,
    /// Started with Enter, waiting for its other end.
    pub wire: Option<Loose>,
    pub popup: Option<Popup>,
    pub help: bool,
    pub full: bool,
    pub list: bool,
    pub pointer: Option<(f32, f32)>,
    pub hover: Option<Spot>,
    /// What the last frames sounded like, by node position.
    pub traces: Vec<Option<Trace>>,
    pub levels: Vec<f32>,
    /// Large pictures by their place, see `Patch::picture`.
    pub pictures: Vec<Option<Picture>>,
    /// The text or frame that has the focus.
    pub mark: Option<Mark>,
    /// Whose patch this is.
    pub home: Home,
    /// The rate of the engine that plays it.
    pub own: session::Rate,
    drag: Option<Drag>,
    /// The patch as it looks in the middle of a gesture.
    work: Option<Patch>,
    /// The patch with its settings where their curves have them now.
    heard: Option<Patch>,
    /// The gesture is written to curves, so it leaves no edit.
    written: bool,
    clip: Option<Patch>,
    /// The user's folder in the library, where patches are presets.
    pub(super) library: Option<PathBuf>,
    /// Where the last paste went, so that repeated ones do not cover it.
    pasted: i16,
    click: Option<(Instant, f32, f32)>,
    /// The track on show, and the frames until its patch is fitted into view.
    seen: Option<(usize, u8)>,
}
/// The part of the canvas that is in view.
pub struct Sight {
    view: View,
    area: Area,
    seen: Option<(usize, u8)>,
    full: bool,
    pointer: Option<(f32, f32)>,
    hover: Option<Spot>,
    levels: Vec<f32>,
}
impl Default for Sight {
    fn default() -> Self {
        let c = Canvas::default();
        Self {
            view: c.view,
            area: c.area,
            seen: None,
            full: false,
            pointer: None,
            hover: None,
            levels: vec![],
        }
    }
}
impl Sight {
    pub fn settles(&self) -> bool {
        self.seen.is_none_or(|s| s.1 > 0)
    }
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            view: View {
                x: 0.,
                y: 0.,
                zoom: 1.,
            },
            area: Area {
                x: 0.,
                y: 0.,
                w: 900.,
                h: 400.,
            },
            focus: None,
            at: At::Body,
            panel: None,
            chosen: vec![],
            cable: None,
            wire: None,
            popup: None,
            help: false,
            full: false,
            list: false,
            pointer: None,
            hover: None,
            traces: vec![],
            levels: vec![],
            pictures: vec![],
            mark: None,
            home: Home::Track,
            own: Default::default(),
            drag: None,
            work: None,
            heard: None,
            written: false,
            clip: None,
            library: None,
            pasted: 0,
            click: None,
            seen: None,
        }
    }
}

/// What the front of a patch has: its macro knobs, then its buttons, then the
/// lamps that belong to none of them.
pub fn macros(p: &Patch) -> impl Iterator<Item = &Node> {
    let of = |kind: Kind| p.nodes.iter().filter(move |n| n.kind == kind);
    let lone = move |n: &&Node| !of(Kind::ToggleIn).any(|b| b.params[1] == n.params[0]);
    of(Kind::Macro)
        .chain(of(Kind::ToggleIn))
        .chain(of(Kind::ToggleOut).filter(lone))
}
/// The module whose signal lights a button: the lamp of the same number, or
/// itself without one.
pub fn lamp(p: &Patch, n: &Node) -> Option<usize> {
    let mut all = p.nodes.iter();
    let lit = |o: &Node| o.kind == Kind::ToggleOut && o.params[0] == n.params[1];
    match n.kind {
        Kind::ToggleIn => all.clone().position(lit),
        _ => None,
    }
    .or_else(|| all.position(|o| o.id == n.id))
}
/// Whether a button or lamp on the front is lit.
pub fn lit(c: &Canvas, p: &Patch, n: &Node) -> bool {
    let trace = lamp(p, n).and_then(|i| c.traces.get(i)?.as_ref());
    match (trace, n.kind) {
        (Some(t), _) => t.now > 0.5,
        // Nothing plays yet.
        (None, Kind::ToggleIn) => n.params[0] > 0.,
        _ => false,
    }
}
fn signal(p: &Patch, end: End) -> Option<Signal> {
    let port = match end {
        End::In(id, i) => p.node(id)?.kind.info().ins.get(i as usize),
        End::Out(id, i) => p.node(id)?.kind.info().outs.get(i as usize),
    };
    port.map(|p| p.signal)
}
/// The port of a node that suits a loose cable best: free, and of its kind.
fn suited(p: &Patch, id: u16, wire: Loose) -> Option<End> {
    let n = p.node(id)?;
    let want = signal(p, wire.end)?;
    match wire.end {
        End::Out(..) => {
            let taken = |i: usize| p.cables.iter().any(|c| (c.to, c.input as usize) == (id, i));
            let ins = n.kind.info().ins.iter().enumerate();
            let best = ins.min_by_key(|(i, port)| (port.signal != want, taken(*i), *i))?;
            Some(End::In(id, best.0 as u8))
        }
        End::In(..) => {
            let outs = n.kind.info().outs.iter().enumerate();
            let best = outs.min_by_key(|(i, port)| (port.signal != want, *i))?;
            Some(End::Out(id, best.0 as u8))
        }
    }
}
/// Join a loose cable to a port.
fn join(p: &mut Patch, wire: Loose, to: End) -> Result<Cable> {
    let (from, to) = match (wire.end, to) {
        (End::Out(a, i), End::In(b, j)) | (End::In(b, j), End::Out(a, i)) => ((a, i), (b, j)),
        _ => bail!("Connect an output on the right of a node to an input on the left"),
    };
    let c = Cable {
        from: from.0,
        output: from.1,
        to: to.0,
        input: to.1,
        amount: wire.amount,
    };
    p.connect(c)?;
    Ok(c)
}
/// A patch in the place of another. Its nodes get addresses that the old one
/// never used, since automation may still name those.
pub(super) fn instead(old: &Patch, new: Patch) -> Result<Patch> {
    let last = old.nodes.iter().map(|n| n.id).max();
    let mut next = Patch {
        nodes: vec![],
        cables: vec![],
        retired: old.retired.max(last.map_or(0, |id| id.max(1))),
        ..new.clone()
    };
    next.insert(&new, [0, 0])?;
    Ok(next)
}
/// The setting that names a track or a connector, which is chosen from a list.
fn listens(p: &Patch, id: u16, param: u8) -> bool {
    let named = |k: Kind| k == Kind::Sidechain || k.gear();
    param == 0 && p.node(id).is_some_and(|n| named(n.kind))
}
fn snap(v: f32) -> i16 {
    (v / GRID)
        .round()
        .clamp(-MAX_PLACE as f32, MAX_PLACE as f32) as i16
}
/// The setting that goes on where a point beyond the sixteenth is meant.
pub fn beyond(kind: Kind, param: u8) -> Option<usize> {
    let count = kind.info().params.len();
    match param {
        4 if kind == Kind::DrawnEnv => Some(count - 2),
        5 if kind == Kind::DrawnEnv => Some(count - 1),
        _ => None,
    }
}
/// What the sampler of a track plays, if it has one.
fn zones_of(t: &session::Track) -> &[crate::audio::instruments::Zone] {
    let patch = t.lane.sequence.as_ref().and_then(|s| s.patch.as_ref());
    let patch = patch.filter(|p| p.kind == crate::audio::instruments::Kind::Sampler);
    patch.map_or(&[], |p| &p.zones)
}
/// Turn a button on the front over.
fn push_button(p: &Patch, id: u16) -> Outcome {
    let mut next = p.clone();
    let on = p.node(id).is_some_and(|n| n.params[0] > 0.);
    put(&mut next, id, 0, if on { 0. } else { 1. });
    edit(
        if on {
            "Button released"
        } else {
            "Button pressed"
        },
        next,
    )
}
/// Move a setting and keep the patch valid.
fn put(p: &mut Patch, id: u16, param: u8, v: f32) -> Option<f32> {
    let n = p.node_mut(id)?;
    let s = n.kind.info().params.get(param as usize)?;
    let v = if s.whole() { v.round() } else { v }.clamp(s.min, s.max);
    if n.kind.drawn() == Some(param as usize) {
        // Points come and go without bending the curve. The highest number
        // stands for more of them as well.
        let few = v as usize;
        marks::repoint(n, if few < FEW { few } else { n.points().max(FEW) });
        return Some(v);
    }
    if let Some(k) = beyond(n.kind, param).filter(|_| v < FEW as f32) {
        n.params[k] = 0.;
    }
    n.params[param as usize] = v;
    Some(v)
}

impl Canvas {
    /// The patch to draw: the one in the project, or that of a gesture.
    pub fn shown<'a>(&'a self, p: &'a Patch) -> &'a Patch {
        self.work.as_ref().unwrap_or(p)
    }
    /// The same for drawing, with what curves do to it.
    pub fn drawn<'a>(&'a self, p: &'a Patch) -> &'a Patch {
        self.work.as_ref().or(self.heard.as_ref()).unwrap_or(p)
    }
    /// The setting under a place on the canvas.
    fn setting_under(&self, p: &Patch, x: f32, y: f32) -> Option<(u16, u8)> {
        match self.find(p, x, y) {
            Spot::Knob(id, i) => Some((id, i)),
            Spot::Step(id, i) => Some((id, STEP_HEAD as u8 + i)),
            Spot::Point(id, i) => {
                let from = p.node(id)?.kind.drawn()?;
                Some((id, (from + 2 + i as usize * POINT) as u8))
            }
            _ => None,
        }
    }
    /// Why a key cannot do its work now, as far as that is known before.
    fn refusal(&self, p: &Patch, k: Key) -> Option<&'static str> {
        const NODE: &str = "Move the focus to a node first";
        const SETTING: &str = "Move the focus to a setting or a port first";
        let none = || self.picked().is_empty().then_some(NODE);
        let kind = self.focus.and_then(|id| p.node(id)).map(|n| n.kind);
        if self.mark.is_some() {
            // Whatever acts on nodes acts on the text or frame instead.
            let own = matches!(
                k,
                Key::Enter
                    | Key::Rename
                    | Key::Nudge(..)
                    | Key::Extend(..)
                    | Key::Adjust(..)
                    | Key::Toggle
                    | Key::Delete
                    | Key::Copy
                    | Key::Cut
                    | Key::Duplicate
            );
            if own {
                return None;
            }
        }
        match k {
            Key::Insert => {
                let cable = self.current(p).is_none();
                cable.then_some("Pick a cable with C first")
            }
            Key::Swap => kind.is_none().then_some(NODE),
            Key::Tonal => {
                let any = self.picked().iter().any(|id| tonal(p, *id));
                (!any).then_some(TONAL)
            }
            Key::Mark(_) => (p.remarks.is_empty() && p.regions.is_empty())
                .then_some("Write a text with E or frame nodes with Shift+E first"),
            Key::Extend(..) => self.anchor(p).is_none().then_some("Add a module first"),
            Key::Toggle | Key::Rename => kind.is_none().then_some(NODE),
            Key::Nudge(..) | Key::Copy | Key::Cut | Key::Duplicate | Key::Power => none(),
            Key::Delete if self.cable.is_none() => none(),
            Key::Paste => self.clip.is_none().then_some("Copy some nodes first"),
            Key::Adjust(..) if self.panel.is_some_and(|k| k < SETTINGS.len()) => None,
            Key::Adjust(..) | Key::Reset => match self.setting_at(p) {
                _ if self.given_here(p) => Some(GIVEN),
                (Some(id), Some(i)) if k != Key::Reset && listens(p, id, i) => {
                    Some(match kind.is_some_and(Kind::gear) {
                        true => "Enter lists the connectors of the audio device",
                        false => "Enter lists what it can listen to",
                    })
                }
                (Some(_), Some(_)) => None,
                _ => self.current(p).is_none().then_some(SETTING),
            },
            Key::Unplug if self.cable.is_none() && self.at_port(p).is_empty() => {
                Some("Move the focus to a connected port first")
            }
            Key::NextCable | Key::Follow => {
                let mine = |c: &Cable| self.focus.is_none_or(|id| c.from == id || c.to == id);
                let any = p.cables.iter().any(mine);
                (!any).then_some("Nothing is connected here")
            }
            Key::Record if !kind.is_some_and(takes) => Some(TAKES),
            Key::Enter if self.panel.is_some_and(|k| k < SETTINGS.len()) => None,
            Key::Enter => match (self.setting_at(p), self.wire) {
                _ if kind.is_none() && self.panel.is_none() => Some(NODE),
                (_, None) if self.given_here(p) => Some(GIVEN),
                ((Some(id), Some(i)), None) if !listens(p, id, i) => {
                    let kind = p.node(id)?.kind;
                    let named = matches!(kind.info().params[i as usize].unit, Unit::Choice(_));
                    (!named).then_some("Raise or lower this setting instead")
                }
                _ => None,
            },
            _ => None,
        }
    }
    pub fn grab(&self) -> Option<&Grab> {
        self.drag.as_ref().map(|d| &d.grab)
    }
    pub fn typing(&self) -> bool {
        self.popup.is_some() && !self.list
    }
    pub fn world(&self, x: f32, y: f32) -> (f32, f32) {
        let v = &self.view;
        (
            (x - self.area.x) / v.zoom + v.x,
            (y - self.area.y) / v.zoom + v.y,
        )
    }
    #[cfg(test)]
    pub fn screen(&self, x: f32, y: f32) -> (f32, f32) {
        let v = &self.view;
        (
            (x - v.x) * v.zoom + self.area.x,
            (y - v.y) * v.zoom + self.area.y,
        )
    }
    /// Forget whatever has left the patch, after undo or on another track.
    pub fn tidy(&mut self, p: &Patch) {
        self.chosen.retain(|id| p.index_of(*id).is_some());
        self.cable = self.cable.and_then(|c| {
            let now = p.cables.iter().find(|d| d.parallel(&c));
            now.copied()
        });
        let gone = match self.mark {
            Some(Mark::Text(i)) => i >= p.remarks.len(),
            Some(Mark::Frame(i)) => i >= p.regions.len(),
            None => false,
        };
        if gone {
            self.mark = None;
        }
        let kind = self.focus.and_then(|id| p.node(id)).map(|n| n.kind);
        let Some(kind) = kind else {
            (self.focus, self.at) = (None, At::Body);
            self.wire = None;
            return;
        };
        let info = kind.info();
        let there = match self.at {
            At::Body => true,
            At::In(i) => (i as usize) < info.ins.len(),
            At::Out(i) => (i as usize) < info.outs.len(),
            At::Knob(i) => (i as usize) < shape(kind).knobs.len(),
            At::Step(i) => kind.sequence() && (i as usize) < STEPS,
            At::Param(i) => kind.drawn().is_some_and(|from| {
                let id = self.focus.unwrap_or_default();
                let count = p.node(id).map_or(0, Node::points);
                (from + 1..=from + count * POINT).contains(&(i as usize))
            }),
        };
        if !there {
            self.at = At::Body;
        }
        let gone = |e: End| match e {
            End::In(id, _) | End::Out(id, _) => p.index_of(id).is_none(),
        };
        if self.wire.is_some_and(|w| gone(w.end)) {
            self.wire = None;
        }
    }
    /// Show the whole patch, no larger than life.
    pub fn fit(&mut self, p: &Patch) {
        let mut low = (f32::MAX, f32::MAX);
        let mut high = (f32::MIN, f32::MIN);
        for (n, at) in p.nodes.iter().zip(places(p)) {
            let s = shape(n.kind);
            let (x, y) = (at[0] as f32 * GRID, at[1] as f32 * GRID);
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x + s.w), high.1.max(y + s.h));
        }
        let texts = p.remarks.iter().map(text_area);
        for a in texts.chain(p.regions.iter().map(frame_area)) {
            low = (low.0.min(a.x), low.1.min(a.y));
            high = (high.0.max(a.x + a.w), high.1.max(a.y + a.h));
        }
        if low.0 > high.0 {
            (low, high) = ((0., 0.), (1., 1.));
        }
        let (w, h) = (high.0 - low.0 + 48., high.1 - low.1 + 32.);
        let zoom = (self.area.w / w).min(self.area.h / h).clamp(0.2, 1.);
        self.view = View {
            x: low.0 - 24. + (w - self.area.w / zoom) / 2.,
            y: low.1 - 16. + (h - self.area.h / zoom) / 2.,
            zoom,
        };
    }
    /// Zoom around a point of the window.
    pub fn zoom(&mut self, by: f32, x: f32, y: f32) {
        let (wx, wy) = self.world(x, y);
        self.view.zoom = (self.view.zoom * by).clamp(0.2, 2.);
        let (nx, ny) = self.world(x, y);
        self.view.x += wx - nx;
        self.view.y += wy - ny;
    }
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let far = MAX_PLACE as f32 * GRID;
        self.view.x = (self.view.x + dx / self.view.zoom).clamp(-far, far);
        self.view.y = (self.view.y + dy / self.view.zoom).clamp(-far, far);
    }
    /// Scroll as little as possible to show a node.
    fn reveal(&mut self, p: &Patch, id: u16) {
        let Some(i) = p.index_of(id) else { return };
        let (at, s) = (places(p)[i], shape(p.nodes[i].kind));
        self.show_area(Area {
            x: at[0] as f32 * GRID,
            y: at[1] as f32 * GRID,
            w: s.w,
            h: s.h,
        });
    }
    /// Scroll as little as possible to show a part of the canvas.
    fn show_area(&mut self, a: Area) {
        let (w, h) = (self.area.w / self.view.zoom, self.area.h / self.view.zoom);
        let slide = |view: f32, room: f32, from: f32, size: f32| {
            // The near edge wins where a node is larger than the view.
            view.max(from + size + 12. - room).min(from - 12.)
        };
        self.view.x = slide(self.view.x, w, a.x, a.w);
        self.view.y = slide(self.view.y, h, a.y, a.h);
    }
    fn focus_on(&mut self, p: &Patch, id: u16, at: At) {
        (self.focus, self.at) = (Some(id), at);
        (self.panel, self.cable, self.mark) = (None, None, None);
        self.reveal(p, id);
    }

    /// Canvas position of a port.
    pub fn port(p: &Patch, all: &[[i16; 2]], end: End) -> Option<(f32, f32)> {
        let (id, port) = match end {
            End::In(id, i) => (id, shape(p.node(id)?.kind).input(i as usize)),
            End::Out(id, i) => (id, shape(p.node(id)?.kind).output(i as usize)),
        };
        let at = all[p.index_of(id)?];
        Some((at[0] as f32 * GRID + port.0, at[1] as f32 * GRID + port.1))
    }
    /// What is at a point of the window. Ports reach a little past their node,
    /// and later nodes lie on top of earlier ones.
    pub fn find(&self, p: &Patch, x: f32, y: f32) -> Spot {
        let (x, y) = self.world(x, y);
        let all = places(p);
        // Small nodes on a wide view keep ports that can be hit.
        let reach = (7. / self.view.zoom).clamp(7., 10.);
        for (n, at) in p.nodes.iter().zip(&all).rev() {
            let s = shape(n.kind);
            let (x, y) = (x - at[0] as f32 * GRID, y - at[1] as f32 * GRID);
            if x < -reach || y < 0. || x > s.w + reach || y > s.h {
                continue;
            }
            let info = n.kind.info();
            let row = ((y - s.ports) / ROW).floor();
            if row >= 0. {
                let row = row as usize;
                if x < reach && row < info.ins.len() {
                    return Spot::In(n.id, row as u8);
                }
                if x > s.w - reach && row < info.outs.len() {
                    return Spot::Out(n.id, row as u8);
                }
            }
            if x < 0. || x >= s.w {
                continue;
            }
            if let Some(i) = s.knobs.iter().position(|k| k.has(x, y)) {
                return Spot::Knob(n.id, i as u8);
            }
            if let Some(b) = s.bars.filter(|b| b.has(x, y)) {
                let len = n.params[0].max(1.);
                let i = ((x - b.x) / b.w * len) as usize;
                return Spot::Step(n.id, i.min(STEPS - 1) as u8);
            }
            if let Some(a) = s.curve.filter(|a| a.has(x, y)) {
                let Some(curve) = n.curve() else {
                    return Spot::Pad(n.id);
                };
                let off = |k: &usize| {
                    let q = curve.place(*k);
                    let (px, py) = (a.x + a.w * q.0, a.y + a.h * (0.5 - q.1 / 2.));
                    (x - px).hypot(y - py)
                };
                let near = (0..curve.count()).min_by(|a, b| off(a).total_cmp(&off(b)));
                return match near.filter(|k| off(k) < reach + 1.) {
                    Some(k) => Spot::Point(n.id, k as u8),
                    None => Spot::Curve(n.id),
                };
            }
            return Spot::Node(n.id);
        }
        let near = 5. / self.view.zoom;
        for c in p.cables.iter().rev() {
            let a = Self::port(p, &all, End::Out(c.from, c.output));
            let b = Self::port(p, &all, End::In(c.to, c.input));
            let (Some(a), Some(b)) = (a, b) else { continue };
            let c4 = curve(a, b);
            let (left, right) = (c4.iter().map(|q| q.0), c4.iter().map(|q| q.0));
            let (low, high) = (
                left.fold(f32::MAX, f32::min),
                right.fold(f32::MIN, f32::max),
            );
            if x < low - near || x > high + near {
                continue;
            }
            let mut last = a;
            for i in 1..=24 {
                let q = along(&c4, i as f32 / 24.);
                let (dx, dy) = (q.0 - last.0, q.1 - last.1);
                let long = (dx * dx + dy * dy).max(1e-6);
                let t = (((x - last.0) * dx + (y - last.1) * dy) / long).clamp(0., 1.);
                let off = (x - last.0 - dx * t).hypot(y - last.1 - dy * t);
                if off < near {
                    return Spot::Cable(*c);
                }
                last = q;
            }
        }
        self.find_mark(p, x, y).unwrap_or(Spot::Empty)
    }

    // ------------------------------------------------------------- pointer

    fn begin(&mut self, p: &Patch, grab: Grab, x: f32, y: f32) {
        self.drag = Some(Drag {
            grab,
            from: self.world(x, y),
            moved: false,
            single: false,
            base: p.clone(),
        });
    }
    pub fn press(&mut self, p: &Patch, x: f32, y: f32, m: Mods) -> Outcome {
        self.pointer = Some((x, y));
        (self.wire, self.panel) = (None, None);
        let again = self.click.take().is_some_and(|(t, a, b)| {
            t.elapsed().as_millis() < 400 && (a - x).abs() + (b - y).abs() < 6.
        });
        self.click = Some((Instant::now(), x, y));
        let spot = self.find(p, x, y);
        (self.cable, self.mark) = (None, None);
        match spot {
            Spot::Text(_) | Spot::Frame(_) | Spot::Corner(_) => {
                self.press_mark(p, spot, x, y, again);
            }
            Spot::Curve(id) => {
                (self.focus, self.at) = (Some(id), At::Body);
                self.begin(p, Grab::Done, x, y);
                if again {
                    return self.add_point(p, id, x, y);
                }
                return Outcome::Say(
                    say("Drag a point, double-click to add one, right-click to remove one").into(),
                );
            }
            Spot::Point(id, k) => {
                let from = p.node(id).and_then(|n| n.kind.drawn()).unwrap_or(0);
                self.focus = Some(id);
                self.at = At::Param((from + 2 + k as usize * POINT) as u8);
                self.begin(p, Grab::Point(id, k), x, y);
            }
            Spot::Pad(id) => {
                (self.focus, self.at) = (Some(id), At::Knob(0));
                self.begin(p, Grab::Pad(id), x, y);
                return self.drag_shape(p, x, y);
            }
            Spot::Empty if m.alt => self.begin(p, Grab::Pan(self.view), x, y),
            Spot::Empty if again => {
                self.begin(p, Grab::Done, x, y);
                self.ask_add(None);
            }
            Spot::Empty => {
                if !(m.shift || m.ctrl) {
                    self.chosen.clear();
                }
                self.focus = None;
                let grab = Grab::Band(self.world(x, y), self.chosen.clone());
                self.begin(p, grab, x, y);
            }
            Spot::Node(id) if again && !(m.shift || m.ctrl || m.alt) => {
                (self.focus, self.at) = (Some(id), At::Body);
                self.begin(p, Grab::Done, x, y);
                // Nothing can go wrong with a node that was just hit.
                let _ = self.ask_swap(p);
            }
            Spot::Cable(c) if again => {
                self.cable = Some(c);
                self.begin(p, Grab::Done, x, y);
                let _ = self.ask_into(p);
            }
            Spot::Node(id) => {
                (self.focus, self.at) = (Some(id), At::Body);
                let held = self.chosen.contains(&id);
                if m.shift || m.ctrl {
                    if held {
                        self.chosen.retain(|c| *c != id);
                        self.begin(p, Grab::Done, x, y);
                        return Outcome::Nothing;
                    }
                    self.chosen.push(id);
                } else if !held {
                    self.chosen = vec![id];
                }
                let all = places(p);
                let chosen = p.nodes.iter().zip(all);
                let chosen = chosen.filter(|(n, _)| self.chosen.contains(&n.id));
                let grab = Grab::Move(chosen.map(|(n, at)| (n.id, at)).collect());
                self.begin(p, grab, x, y);
                if let Some(d) = &mut self.drag {
                    d.single = held;
                }
            }
            Spot::Out(id, i) => {
                (self.focus, self.at) = (Some(id), At::Out(i));
                let wire = Loose {
                    end: End::Out(id, i),
                    amount: 1.,
                };
                self.begin(p, Grab::Wire(wire), x, y);
            }
            Spot::In(id, i) => {
                (self.focus, self.at) = (Some(id), At::In(i));
                let last = p.cables.iter().rposition(|c| (c.to, c.input) == (id, i));
                let mut wire = Loose {
                    end: End::In(id, i),
                    amount: 1.,
                };
                if let Some(k) = last.filter(|_| !m.shift) {
                    // Take the end of the cable off the port.
                    let c = p.cables[k];
                    wire = Loose {
                        end: End::Out(c.from, c.output),
                        amount: c.amount,
                    };
                    let mut work = p.clone();
                    work.cables.remove(k);
                    self.work = Some(work);
                }
                self.begin(p, Grab::Wire(wire), x, y);
            }
            Spot::Knob(id, i) => {
                (self.focus, self.at) = (Some(id), At::Knob(i));
                if self.given_here(p) {
                    self.begin(p, Grab::Done, x, y);
                    return Outcome::Say(GIVEN.into());
                }
                if listens(p, id, i) {
                    self.begin(p, Grab::Done, x, y);
                    return self.ask_source(p, id);
                } else {
                    self.turn_from(p, id, i, x, y);
                }
            }
            Spot::Step(id, i) => {
                (self.focus, self.at) = (Some(id), At::Step(i));
                self.begin(p, Grab::Steps(id), x, y);
                return self.draw_step(p, x, y);
            }
            Spot::Cable(c) => {
                self.cable = Some(c);
                self.begin(p, Grab::Amount(c), x, y);
            }
        }
        Outcome::Nothing
    }
    fn turn_from(&mut self, p: &Patch, id: u16, i: u8, x: f32, y: f32) {
        if let Some(v) = p.node(id).and_then(|n| n.params.get(i as usize)) {
            self.begin(p, Grab::Knob(id, i, *v), x, y);
        }
    }
    /// Take hold of a macro knob beside the canvas.
    pub fn press_macro(&mut self, p: &Patch, k: usize, x: f32, y: f32) -> Outcome {
        self.panel = Some(SETTINGS.len() + k);
        match macros(p).nth(k) {
            Some(n) if n.kind == Kind::Macro => self.turn_from(p, n.id, 0, x, y),
            Some(n) if n.kind == Kind::ToggleIn => return push_button(p, n.id),
            _ => {}
        }
        Outcome::Nothing
    }
    /// The step under the pointer takes the height of the pointer.
    fn draw_step(&mut self, p: &Patch, x: f32, y: f32) -> Outcome {
        let Some(Drag {
            grab: Grab::Steps(id),
            ..
        }) = self.drag
        else {
            return Outcome::Nothing;
        };
        let mut work = self.shown(p).clone();
        let Some(i) = work.index_of(id) else {
            return Outcome::Nothing;
        };
        let (at, kind) = (places(&work)[i], work.nodes[i].kind);
        let Some(b) = shape(kind).bars else {
            return Outcome::Nothing;
        };
        let (wx, wy) = self.world(x, y);
        let len = work.nodes[i].params[0].max(1.);
        let across = (wx - at[0] as f32 * GRID - b.x) / b.w;
        let step = (across * len).clamp(0., len - 1.) as usize;
        let up = 1. - (wy - at[1] as f32 * GRID - b.y) / b.h;
        let param = STEP_HEAD + step;
        let spec = &kind.info().params[param];
        let v = spec.value(up);
        self.at = At::Step(step as u8);
        if work.nodes[i].params[param] == v {
            return Outcome::Nothing;
        }
        put(&mut work, id, param as u8, v);
        self.work = Some(work);
        if let Some(d) = &mut self.drag {
            d.moved = true;
        }
        Outcome::Turn(id, param as u8, v)
    }
    pub fn motion(&mut self, p: &Patch, x: f32, y: f32, m: Mods) -> Outcome {
        self.pointer = Some((x, y));
        let now = self.world(x, y);
        let Some(d) = &mut self.drag else {
            self.hover = Some(self.find(p, x, y));
            return Outcome::Nothing;
        };
        let (dx, dy) = (now.0 - d.from.0, now.1 - d.from.1);
        let far = dx.abs().max(dy.abs()) * self.view.zoom;
        if !d.moved && far < 3. && !matches!(d.grab, Grab::Steps(_)) {
            return Outcome::Nothing;
        }
        d.moved = true;
        match d.grab.clone() {
            Grab::Pan(view) => {
                // The view moves, so measure against where it was.
                let (sx, sy) = (x - self.area.x, y - self.area.y);
                self.view.x = d.from.0 - sx / view.zoom;
                self.view.y = d.from.1 - sy / view.zoom;
            }
            Grab::Band(from, before) => {
                let (l, r) = (from.0.min(now.0), from.0.max(now.0));
                let (t, b) = (from.1.min(now.1), from.1.max(now.1));
                let inside = p.nodes.iter().zip(places(p)).filter(|(n, at)| {
                    let s = shape(n.kind);
                    let (x, y) = (at[0] as f32 * GRID, at[1] as f32 * GRID);
                    x < r && x + s.w > l && y < b && y + s.h > t
                });
                let inside = inside.map(|(n, _)| n.id);
                let new: Vec<u16> = inside.filter(|id| !before.contains(id)).collect();
                self.chosen = before;
                self.chosen.extend(new);
            }
            Grab::Move(nodes) => {
                let mut work = d.base.clone();
                settle(&mut work);
                let (gx, gy) = (snap(dx), snap(dy));
                for (id, at) in nodes {
                    if let Some(n) = work.node_mut(id) {
                        let add = |v: i16, d: i16| v.saturating_add(d).clamp(-MAX_PLACE, MAX_PLACE);
                        n.at = Some([add(at[0], gx), add(at[1], gy)]);
                    }
                }
                self.work = Some(work);
            }
            Grab::Wire(_) => {
                let shown = self.shown(p);
                self.hover = Some(self.find(shown, x, y));
            }
            Grab::Knob(id, i, from) => {
                let Some(s) = p
                    .node(id)
                    .and_then(|n| n.kind.info().params.get(i as usize))
                else {
                    return Outcome::Nothing;
                };
                // The same distance on screen at any zoom.
                let travel = if m.shift { 1200. } else { 150. };
                let up = -dy * self.view.zoom / travel;
                let v = s.value(s.norm(from) + up);
                let mut work = d.base.clone();
                let before = self.shown(p).node(id).map(|n| n.params[i as usize]);
                put(&mut work, id, i, v);
                self.work = Some(work);
                if before != Some(v) {
                    return Outcome::Turn(id, i, v);
                }
            }
            Grab::Steps(_) => return self.draw_step(p, x, y),
            Grab::Point(..) | Grab::Pad(_) => return self.drag_shape(p, x, y),
            grab @ (Grab::Mark(_) | Grab::Size(_)) => {
                let by = [snap(dx) as i32, snap(dy) as i32];
                self.work = Some(marks::drag_mark(&d.base, &grab, by));
            }
            Grab::Amount(c) => {
                let mut work = d.base.clone();
                let travel = if m.shift { 0.002 } else { 0.01 };
                let v = c.amount - dy * self.view.zoom * travel;
                let v = ((v * 100.).round() / 100.).clamp(-MAX_AMOUNT, MAX_AMOUNT);
                if let Some(c) = work.cables.iter_mut().find(|d| d.parallel(&c)) {
                    c.amount = v;
                    self.cable = Some(*c);
                }
                self.work = Some(work);
            }
            Grab::Done => {}
        }
        Outcome::Nothing
    }
    pub fn release(&mut self, p: &Patch, x: f32, y: f32) -> Result<Outcome> {
        let Some(d) = self.drag.take() else {
            return Ok(Outcome::Nothing);
        };
        let work = self.work.take();
        let done = |label| match work.clone() {
            Some(w) if w != d.base => edit(label, w),
            _ => Outcome::Nothing,
        };
        Ok(match d.grab {
            Grab::Move(_) => {
                if !d.moved && d.single {
                    // A click picks one node out of a chosen group.
                    self.chosen = self.focus.into_iter().collect();
                }
                done("Nodes moved")
            }
            Grab::Knob(id, i, _) if !d.moved => {
                // A click steps through named choices.
                let mut next = p.clone();
                let n = next.node_mut(id).context("Missing node")?;
                let s = &n.kind.info().params[i as usize];
                if !matches!(s.unit, Unit::Choice(_)) {
                    return Ok(Outcome::Nothing);
                }
                n.params[i as usize] = turn(s, n.params[i as usize], 1, true);
                edit("Setting changed", next)
            }
            Grab::Knob(..) => done("Setting changed"),
            Grab::Steps(_) => done("Steps drawn"),
            Grab::Point(..) => done("Curve changed"),
            Grab::Pad(_) => done("Setting changed"),
            Grab::Mark(_) => done("Moved"),
            Grab::Size(_) => done("Frame sized"),
            Grab::Amount(_) => done("Cable amount changed"),
            Grab::Wire(wire) => {
                let mut next = work.unwrap_or_else(|| p.clone());
                let lifted = next.cables.len() < p.cables.len();
                let spot = self.find(&next, x, y);
                let end = match spot {
                    // Not moved: the cable goes back where it was.
                    _ if !d.moved => return Ok(Outcome::Nothing),
                    Spot::In(id, i) => Some(End::In(id, i)),
                    Spot::Out(id, i) => Some(End::Out(id, i)),
                    Spot::Node(id)
                    | Spot::Knob(id, _)
                    | Spot::Step(id, _)
                    | Spot::Curve(id)
                    | Spot::Point(id, _)
                    | Spot::Pad(id) => suited(&next, id, wire),
                    _ => None,
                };
                match end {
                    Some(end) if end == wire.end => Outcome::Nothing,
                    Some(end) => {
                        let c = join(&mut next, wire, end)?;
                        if next.cables.len() == p.cables.len() && p.cables.contains(&c) {
                            return Ok(Outcome::Nothing);
                        }
                        edit("Connected", next)
                    }
                    None if lifted => edit("Cable removed", next),
                    // A cable dropped on another one goes nowhere.
                    None if matches!(spot, Spot::Cable(_)) => Outcome::Nothing,
                    None => {
                        // A new module for the open end.
                        self.ask_add(Some(wire));
                        Outcome::Nothing
                    }
                }
            }
            _ => Outcome::Nothing,
        })
    }
    /// The other button: turn back, unplug, switch off, or add a module.
    pub fn secondary(&mut self, p: &Patch, x: f32, y: f32) -> Outcome {
        self.pointer = Some((x, y));
        let mut next = p.clone();
        match self.find(p, x, y) {
            Spot::Empty => {
                self.ask_add(None);
                Outcome::Nothing
            }
            Spot::Point(id, k) => self.drop_point(p, id, k),
            Spot::Curve(_) => Outcome::Nothing,
            Spot::Pad(id) => {
                for k in 0..2 {
                    put(&mut next, id, k, 0.5);
                }
                self.unless_same("Setting changed", p, next)
            }
            Spot::Text(i) => {
                next.remarks.remove(i);
                self.mark = None;
                edit("Text removed", next)
            }
            Spot::Frame(i) | Spot::Corner(i) => {
                next.regions.remove(i);
                self.mark = None;
                edit("Frame removed", next)
            }
            Spot::Node(id) => {
                let Some(n) = next.node_mut(id) else {
                    return Outcome::Nothing;
                };
                n.on = !n.on;
                edit(if n.on { "Node on" } else { "Node bypassed" }, next)
            }
            Spot::In(id, i) => {
                next.cables.retain(|c| (c.to, c.input) != (id, i));
                self.unplugged(p, next)
            }
            Spot::Out(id, i) => {
                next.cables.retain(|c| (c.from, c.output) != (id, i));
                self.unplugged(p, next)
            }
            Spot::Cable(c) => {
                next.cables.retain(|d| !d.parallel(&c));
                self.unplugged(p, next)
            }
            Spot::Knob(id, i) => {
                (self.focus, self.at) = (Some(id), At::Knob(i));
                if self.given_here(p) {
                    return Outcome::Say(GIVEN.into());
                }
                let Some(s) = p.node(id).map(|n| &n.kind.info().params[i as usize]) else {
                    return Outcome::Nothing;
                };
                let v = p.node(id).map_or(0., |n| n.params[i as usize]);
                let to = match s.unit {
                    Unit::Choice(_) => turn(s, v, -1, true),
                    _ => s.default,
                };
                put(&mut next, id, i, to);
                self.unless_same("Setting changed", p, next)
            }
            Spot::Step(id, i) => {
                let param = STEP_HEAD as u8 + i;
                let zero = p
                    .node(id)
                    .map(|n| n.kind.info().params[param as usize].default);
                put(&mut next, id, param, zero.unwrap_or(0.));
                self.unless_same("Step cleared", p, next)
            }
        }
    }
    fn unplugged(&mut self, p: &Patch, next: Patch) -> Outcome {
        self.cable = None;
        self.unless_same("Cable removed", p, next)
    }
    fn unless_same(&self, label: &'static str, p: &Patch, next: Patch) -> Outcome {
        if *p == next {
            Outcome::Nothing
        } else {
            edit(label, next)
        }
    }

    // ------------------------------------------------------------ keyboard

    /// Stops for Tab in the focused node: itself, inputs, settings, outputs.
    pub fn stops(&self, n: &Node) -> Vec<At> {
        let kind = n.kind;
        let info = kind.info();
        let ins = (0..info.ins.len()).map(|i| At::In(i as u8));
        let outs = (0..info.outs.len()).map(|i| At::Out(i as u8));
        match self.wire.map(|w| w.end) {
            // Only ports that can take the other end of the cable.
            Some(End::Out(..)) => ins.collect(),
            Some(End::In(..)) => outs.collect(),
            None => {
                let knobs = (0..shape(kind).knobs.len()).map(|i| At::Knob(i as u8));
                let steps = if kind.sequence() { STEPS } else { 0 };
                let steps = (0..steps).map(|i| At::Step(i as u8));
                let from = kind.drawn().unwrap_or(0);
                let points = n.points() * POINT;
                let points = (from + 1..=from + points).map(|i| At::Param(i as u8));
                let all = std::iter::once(At::Body).chain(ins).chain(knobs);
                all.chain(points).chain(steps).chain(outs).collect()
            }
        }
    }
    /// The nearest node in a direction, straight ahead before sideways.
    fn beside(&self, p: &Patch, id: u16, dx: i32, dy: i32) -> Option<u16> {
        let all = places(p);
        let middle = |i: usize| {
            let s = shape(p.nodes[i].kind);
            (
                all[i][0] as f32 * GRID + s.w / 2.,
                all[i][1] as f32 * GRID + s.h / 2.,
            )
        };
        let here = middle(p.index_of(id)?);
        let far = |i: usize| {
            let (x, y) = middle(i);
            let (x, y) = (x - here.0, y - here.1);
            let (ahead, aside) = if dx != 0 {
                (x * dx as f32, y.abs())
            } else {
                (y * dy as f32, x.abs())
            };
            (ahead > 1.).then_some(ahead + aside * 2.)
        };
        (0..p.nodes.len())
            .filter_map(|i| Some((far(i)?, p.nodes[i].id)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }
    /// The node keys start from: the focused one, a chosen one, or the first.
    fn anchor(&self, p: &Patch) -> Option<u16> {
        self.focus
            .or(self.chosen.last().copied())
            .or(p.nodes.first().map(|n| n.id))
    }
    fn picked(&self) -> Vec<u16> {
        if self.chosen.is_empty() {
            self.focus.into_iter().collect()
        } else {
            self.chosen.clone()
        }
    }
    /// The cable that amount keys change: the picked one, or the last at the
    /// focused port.
    fn current(&self, p: &Patch) -> Option<Cable> {
        self.cable.or_else(|| self.at_port(p).last().copied())
    }
    fn at_port(&self, p: &Patch) -> Vec<Cable> {
        let Some(id) = self.focus else { return vec![] };
        let here = |c: &&Cable| match self.at {
            At::In(i) => (c.to, c.input) == (id, i),
            At::Out(i) => (c.from, c.output) == (id, i),
            _ => false,
        };
        p.cables.iter().filter(here).copied().collect()
    }
    pub fn key(&mut self, p: &Patch, k: Key, repeat: bool) -> Result<Outcome> {
        if repeat && !k.repeats() {
            return Ok(Outcome::Nothing);
        }
        if k == Key::Escape {
            self.escape();
            return Ok(Outcome::Nothing);
        }
        if self.popup.is_some() {
            return self.popup_key(p, k);
        }
        // Keys never act in the middle of a drag.
        if self.drag.is_some() {
            return Ok(Outcome::Nothing);
        }
        if k == Key::Help {
            self.help = !self.help;
            return Ok(Outcome::Nothing);
        }
        self.help = false;
        self.tidy(p);
        if let Some(out) = self.mark_key(p, k)? {
            return Ok(out);
        }
        let turns = match k {
            Key::Adjust(..) | Key::Reset => true,
            Key::Enter => self.wire.is_none(),
            _ => false,
        };
        ensure!(!(turns && self.given_here(p)), GIVEN);
        let mut next = p.clone();
        match k {
            Key::Move(dx, dy) => return Ok(self.walk(p, dx, dy)),
            Key::Extend(dx, dy) => {
                let id = self.anchor(p).context("Add a module first")?;
                if !self.chosen.contains(&id) {
                    self.chosen.push(id);
                }
                if let Some(to) = self.focus.and_then(|id| self.beside(p, id, dx, dy)) {
                    if !self.chosen.contains(&to) {
                        self.chosen.push(to);
                    }
                    self.focus_on(p, to, At::Body);
                } else {
                    self.focus_on(p, id, At::Body);
                }
                return Ok(Outcome::Say(told!("{chosen} chosen", chosen = self.chosen.len())));
            }
            Key::Tab(d) => return Ok(self.tab(p, d)),
            Key::Settings => {
                self.panel = match self.panel {
                    None => Some(0),
                    Some(_) => None,
                };
                return Ok(self.tell(p));
            }
            Key::Enter => return self.enter(p),
            Key::Toggle => {
                let id = self.focus.context("Move the focus to a node first")?;
                if self.chosen.contains(&id) {
                    self.chosen.retain(|c| *c != id);
                } else {
                    self.chosen.push(id);
                }
                return Ok(Outcome::Say(told!("{chosen} chosen", chosen = self.chosen.len())));
            }
            Key::All => {
                self.chosen = p.nodes.iter().map(|n| n.id).collect();
                return Ok(Outcome::Say(told!("{chosen} chosen", chosen = self.chosen.len())));
            }
            Key::Nudge(dx, dy) => {
                let ids = self.picked();
                ensure!(!ids.is_empty(), "Move the focus to a node first");
                settle(&mut next);
                for id in ids {
                    if let Some(at) = next.node_mut(id).and_then(|n| n.at.as_mut()) {
                        let limit = MAX_PLACE as i32;
                        for (v, d) in at.iter_mut().zip([dx, dy]) {
                            *v = (*v as i32 + d).clamp(-limit, limit) as i16;
                        }
                    }
                }
                if let Some(id) = self.focus {
                    self.reveal(&next, id);
                }
                return Ok(edit("Nodes moved", next));
            }
            Key::Adjust(d, fine) => return self.adjust(p, d, fine),
            Key::Set(k, d) => {
                self.panel = Some(k);
                return Ok(self.set(p, k, d));
            }
            Key::Reset => {
                if let (Some(id), Some(param)) = self.setting_at(p) {
                    let v = p
                        .node(id)
                        .map(|n| n.kind.info().params[param as usize].default);
                    put(&mut next, id, param, v.unwrap_or(0.));
                    return Ok(self.unless_same("Setting changed", p, next));
                }
                let c = self
                    .current(p)
                    .context("Move the focus to a setting or a port first")?;
                if let Some(c) = next.cables.iter_mut().find(|d| d.parallel(&c)) {
                    c.amount = 1.;
                }
                return Ok(self.unless_same("Cable amount changed", p, next));
            }
            Key::Delete => {
                if let Some(c) = self.cable {
                    next.cables.retain(|d| !d.parallel(&c));
                    return Ok(self.unplugged(p, next));
                }
                let ids = self.picked();
                ensure!(!ids.is_empty(), "Move the focus to a node first");
                let beside = self.focus.and_then(|id| {
                    let ways = [(-1, 0), (1, 0), (0, -1), (0, 1)];
                    let mut all = ways.iter().filter_map(|w| self.beside(p, id, w.0, w.1));
                    all.find(|id| !ids.contains(id))
                });
                settle(&mut next);
                for id in &ids {
                    if let Some(i) = next.index_of(*id) {
                        next.remove(i);
                    }
                }
                self.chosen.clear();
                (self.focus, self.at) = (beside, At::Body);
                return Ok(edit("Nodes removed", next));
            }
            Key::Copy | Key::Cut => {
                let ids = self.picked();
                ensure!(!ids.is_empty(), "Move the focus to a node first");
                settle(&mut next);
                self.clip = Some(marks::piece(&next, &ids));
                self.pasted = 0;
                if k == Key::Cut {
                    marks::cut(&mut next, &ids);
                    self.chosen.clear();
                    (self.focus, self.at) = (None, At::Body);
                    return Ok(edit("Nodes cut", next));
                }
                return Ok(Outcome::Say(told!(
                    "{ids} nodes copied. Paste them here or in another track's patch",
                    ids = ids.len()
                )));
            }
            Key::Paste => {
                let piece = self.clip.clone().context("Copy some nodes first")?;
                self.pasted += 3;
                let by = match self.pointer.filter(|(x, y)| self.area.has(*x, *y)) {
                    // Under the pointer, or beside the last copy.
                    Some((x, y)) => {
                        let (x, y) = self.world(x, y);
                        let [left, top] = marks::corner(&piece);
                        [snap(x).saturating_sub(left), snap(y).saturating_sub(top)]
                    }
                    None => [self.pasted; 2],
                };
                return self.insert(next, &piece, by, "Nodes pasted");
            }
            Key::Duplicate => {
                let ids = self.picked();
                ensure!(!ids.is_empty(), "Move the focus to a node first");
                settle(&mut next);
                let piece = marks::piece(&next, &ids);
                return self.insert(next, &piece, [3, 3], "Nodes duplicated");
            }
            Key::Power => {
                let ids = self.picked();
                ensure!(!ids.is_empty(), "Move the focus to a node first");
                let on = !ids.iter().filter_map(|id| p.node(*id)).any(|n| n.on);
                for id in ids {
                    if let Some(n) = next.node_mut(id) {
                        n.on = on;
                    }
                }
                return Ok(edit(if on { "Nodes on" } else { "Nodes bypassed" }, next));
            }
            Key::Tonal => {
                let ids = self.picked().into_iter().filter(|id| tonal(p, *id));
                let ids: Vec<u16> = ids.collect();
                ensure!(!ids.is_empty(), TONAL);
                let on = !ids.iter().filter_map(|id| p.node(*id)).any(|n| n.tonal);
                for id in ids {
                    if let Some(n) = next.node_mut(id) {
                        n.tonal = on;
                    }
                }
                let text = match on {
                    true => "Follows the key of the project",
                    false => "Has a key of its own",
                };
                return Ok(edit(text, next));
            }
            Key::Unplug => {
                let gone = match self.cable {
                    Some(c) => vec![c],
                    None => self.at_port(p),
                };
                ensure!(!gone.is_empty(), "Move the focus to a connected port first");
                next.cables.retain(|c| !gone.iter().any(|g| g.parallel(c)));
                return Ok(self.unplugged(p, next));
            }
            Key::NextCable => {
                let mut all = self.at_port(p);
                if all.is_empty() {
                    let id = self.focus;
                    let mine = p.cables.iter();
                    let mine = mine.filter(|c| id.is_none_or(|id| c.from == id || c.to == id));
                    all = mine.copied().collect();
                }
                ensure!(!all.is_empty(), "Nothing is connected here");
                let now = self
                    .cable
                    .and_then(|c| all.iter().position(|d| d.parallel(&c)));
                let c = all[now.map_or(0, |i| (i + 1) % all.len())];
                self.cable = Some(c);
                return Ok(Outcome::Say(self.cable_text(p, &c)));
            }
            Key::Follow => return self.follow(p),
            Key::Add => self.ask_add(None),
            Key::Insert => self.ask_into(p)?,
            Key::Swap => self.ask_swap(p)?,
            Key::Write => self.ask_text(p, None),
            Key::Frame => return self.frame(p),
            Key::Mark(d) => return self.next_mark(p, d),
            Key::Load => self.ask_load(),
            Key::Save => self.ask_save(),
            Key::Record => {
                let id = self.focus.filter(|id| {
                    let kind = p.node(*id).map(|n| n.kind);
                    kind.is_some_and(takes)
                });
                let id = id.context(TAKES)?;
                let tabled = p.node(id).is_some_and(|n| n.kind.tabled().is_some());
                let gear = p.node(id).is_some_and(|n| n.kind.gear());
                let (ask, title) = match tabled {
                    _ if gear => (Ask::Tune(id), "Calibration of the gear"),
                    true => (Ask::Waves(id), "Wavetable for this module"),
                    false => (Ask::Record(id), "Recording for this module"),
                };
                self.ask(ask, title, vec![]);
            }
            Key::Rename => {
                let id = self.focus.context("Move the focus to a node first")?;
                let row = Row {
                    label: say("Use this name").into(),
                    side: say("Empty for its own").into(),
                    pick: Pick::Rename,
                };
                self.ask(Ask::Rename(id), "Name of the node", vec![row]);
                if let (Some(popup), Some(n)) = (&mut self.popup, p.node(id)) {
                    (popup.text, popup.fresh) = (n.title().into(), true);
                }
            }
            Key::Fit => self.fit(p),
            Key::Zoom(d) => {
                let a = self.area;
                self.zoom(1.25f32.powi(d), a.x + a.w / 2., a.y + a.h / 2.);
            }
            Key::Pan(dx, dy) => {
                self.pan(dx as f32 * self.area.w / 2., dy as f32 * self.area.h / 2.)
            }
            Key::Full => {
                self.full = !self.full;
                self.seen = self.seen.map(|s| (s.0, SETTLE));
            }
            Key::List => self.list = !self.list,
            Key::Help
            | Key::Escape
            | Key::Home
            | Key::Family(_)
            | Key::Pick(_)
            | Key::Accept(_)
            | Key::Erase => {}
        }
        Ok(Outcome::Nothing)
    }
    fn insert(
        &mut self,
        mut next: Patch,
        piece: &Patch,
        by: [i16; 2],
        label: &'static str,
    ) -> Result<Outcome> {
        settle(&mut next);
        // What is only written down switches nothing on.
        if next.nodes.is_empty() && !piece.nodes.is_empty() {
            next.enabled = true;
        }
        self.chosen = next.insert(piece, by)?;
        // A frame that comes alone, or a text, has the focus afterwards.
        if piece.nodes.is_empty() {
            self.mark_on(match piece.regions.is_empty() {
                true => Mark::Text(next.remarks.len() - 1),
                false => Mark::Frame(next.regions.len() - 1),
            });
            return Ok(edit(label, next));
        }
        self.mark = None;
        if let Some(&id) = self.chosen.first() {
            (self.focus, self.at) = (Some(id), At::Body);
            self.reveal(&next, id);
        }
        Ok(edit(label, next))
    }
    /// Close or give up the innermost thing that is open.
    fn escape(&mut self) {
        if self.popup.take().is_some() || self.drag.take().is_some() {
            self.work = None;
            return;
        }
        let closed = std::mem::take(&mut self.help)
            || self.wire.take().is_some()
            || self.panel.take().is_some()
            || self.mark.take().is_some()
            || self.cable.take().is_some();
        if closed {
            return;
        }
        if self.at != At::Body {
            self.at = At::Body;
        } else {
            self.chosen.clear();
        }
    }
    fn walk(&mut self, p: &Patch, dx: i32, dy: i32) -> Outcome {
        if let Some(k) = self.panel {
            let last = SETTINGS.len() + macros(p).count() - 1;
            self.panel = Some((k as i32 + dy).clamp(0, last as i32) as usize);
            return self.tell(p);
        }
        let Some(id) = self.focus else {
            if let Some(id) = self.anchor(p) {
                self.focus_on(p, id, At::Body);
            }
            return self.tell(p);
        };
        // Up and down run through ports first, and steps are side by side.
        let kind = p.node(id).map(|n| n.kind);
        if let (At::Step(i), Some(_)) = (self.at, kind) {
            if dx != 0 {
                let len = p.node(id).map_or(1., |n| n.params[0]) as i32;
                self.at = At::Step((i as i32 + dx).clamp(0, len - 1) as u8);
                return self.tell(p);
            }
        }
        if let (At::Param(i), Some(from)) = (self.at, kind.and_then(Kind::drawn)) {
            if dx != 0 {
                // The same setting of the point beside this one.
                let count = p.node(id).map_or(2, |n| n.points() as i32);
                let at = i as i32 - from as i32 - 1;
                let (k, part) = (at / POINT as i32, at % POINT as i32);
                let k = (k + dx).clamp(0, count - 1);
                self.at = At::Param((from as i32 + 1 + k * POINT as i32 + part) as u8);
                return self.tell(p);
            }
        }
        if let Some(to) = self.beside(p, id, dx, dy) {
            // A cable on its way wants a port at once.
            let at = match self.wire.and_then(|w| suited(p, to, w)) {
                Some(End::In(_, i)) => At::In(i),
                Some(End::Out(_, i)) => At::Out(i),
                None => At::Body,
            };
            self.focus_on(p, to, at);
        }
        self.tell(p)
    }
    fn tab(&mut self, p: &Patch, d: i32) -> Outcome {
        if let Some(k) = self.panel {
            let count = SETTINGS.len() + macros(p).count();
            self.panel = Some((k as i32 + d).rem_euclid(count as i32) as usize);
            return self.tell(p);
        }
        let Some(id) = self.focus.or(self.anchor(p)) else {
            return Outcome::Say(say("Add a module first").into());
        };
        if self.focus.is_none() {
            self.focus_on(p, id, At::Body);
            return self.tell(p);
        }
        if let Some(n) = p.node(id) {
            let mut stops = self.stops(n);
            // Steps past the end of a sequence are out of play.
            let len = n.params.first().map_or(0., |v| *v);
            stops.retain(|s| !matches!(s, At::Step(i) if *i as f32 >= len));
            let now = stops.iter().position(|s| *s == self.at);
            let count = stops.len().max(1) as i32;
            let next = match now {
                Some(i) => (i as i32 + d).rem_euclid(count),
                None => 0,
            };
            if let Some(at) = stops.get(next as usize) {
                (self.at, self.cable) = (*at, None);
            }
        }
        self.tell(p)
    }
    /// Start a cable at the focused port, or finish it there.
    fn enter(&mut self, p: &Patch) -> Result<Outcome> {
        if let Some(k) = self.panel {
            if k < SETTINGS.len() {
                return Ok(self.set(p, k, 1));
            }
            let own = macros(p).nth(k - SETTINGS.len());
            if let Some(n) = own.filter(|n| n.kind == Kind::ToggleIn) {
                return Ok(push_button(p, n.id));
            }
        }
        let id = self.focus.context("Move the focus to a node first")?;
        let here = match self.at {
            At::In(i) => Some(End::In(id, i)),
            At::Out(i) => Some(End::Out(id, i)),
            _ => None,
        };
        if let Some(wire) = self.wire {
            let to = here
                .or_else(|| suited(p, id, wire))
                .context("Nothing can be connected here")?;
            if to == wire.end {
                self.wire = None;
                return Ok(Outcome::Say(say("Cable dropped").into()));
            }
            let mut next = p.clone();
            let c = join(&mut next, wire, to)?;
            (self.wire, self.cable) = (None, Some(c));
            return Ok(edit("Connected", next));
        }
        match (here, self.at) {
            (Some(end), _) => {
                self.wire = Some(Loose { end, amount: 1. });
                Ok(Outcome::Say(
                    say("Cable started. Arrows choose a node, Tab a port, Enter connects, Esc drops it")
                        .into(),
                ))
            }
            (None, At::Knob(_) | At::Step(_) | At::Param(_)) => {
                // Named choices step on; a gate step opens and closes.
                let (Some(id), Some(param)) = self.setting_at(p) else {
                    return Ok(Outcome::Nothing);
                };
                if listens(p, id, param) {
                    return Ok(self.ask_source(p, id));
                }
                let n = p.node(id).context("Missing node")?;
                let s = &n.kind.info().params[param as usize];
                ensure!(
                    matches!(s.unit, Unit::Choice(_)),
                    "Raise or lower this setting instead"
                );
                let mut next = p.clone();
                put(
                    &mut next,
                    id,
                    param,
                    turn(s, n.params[param as usize], 1, true),
                );
                Ok(edit("Setting changed", next))
            }
            // On the node itself: begin at its first output.
            (None, _) => {
                let outs = p.node(id).map_or(0, |n| n.kind.info().outs.len());
                self.at = if outs > 0 { At::Out(0) } else { At::In(0) };
                Ok(self.tell(p))
            }
        }
    }
    /// Nodes that were copied go along to another project.
    pub fn take_copied(&mut self, from: &mut Self) {
        self.clip = from.clip.take();
        self.library = from.library.take();
    }
    /// What every window that shows the canvas has for itself.
    pub fn trade(&mut self, s: &mut Sight) {
        use std::mem::swap;
        swap(&mut self.view, &mut s.view);
        swap(&mut self.area, &mut s.area);
        swap(&mut self.seen, &mut s.seen);
        swap(&mut self.full, &mut s.full);
        swap(&mut self.pointer, &mut s.pointer);
        swap(&mut self.hover, &mut s.hover);
        swap(&mut self.levels, &mut s.levels);
    }
    /// Let go of a gesture, an open list and everything that was heard.
    pub fn rest(&mut self) {
        (self.drag, self.work, self.heard) = (None, None, None);
        (self.popup, self.wire) = (None, None);
        (self.traces, self.levels, self.pictures) = (vec![], vec![], vec![]);
    }
    /// The setting that has the focus, as node and position.
    fn setting_at(&self, p: &Patch) -> (Option<u16>, Option<u8>) {
        if let Some(k) = self.panel {
            let of = k.checked_sub(SETTINGS.len());
            let id = of.and_then(|k| macros(p).nth(k)).map(|n| n.id);
            return (id, id.map(|_| 0));
        }
        match self.at {
            At::Knob(i) => (self.focus, Some(i)),
            At::Step(i) => (self.focus, Some(STEP_HEAD as u8 + i)),
            At::Param(i) => (self.focus, Some(i)),
            _ => (None, None),
        }
    }
    /// The setting with the focus comes from the key of the project.
    fn given_here(&self, p: &Patch) -> bool {
        let (Some(id), Some(i)) = self.setting_at(p) else {
            return false;
        };
        p.node(id).is_some_and(|n| given(n, i.into()))
    }
    fn adjust(&mut self, p: &Patch, d: i32, fine: bool) -> Result<Outcome> {
        if let Some(k) = self.panel.filter(|k| *k < SETTINGS.len()) {
            return Ok(self.set(p, k, d));
        }
        let mut next = p.clone();
        if let (Some(id), Some(param)) = self.setting_at(p) {
            ensure!(
                !listens(p, id, param),
                "Enter lists what it can listen to"
            );
            let n = p.node(id).context("Missing node")?;
            let s = &n.kind.info().params[param as usize];
            let v = turn(s, n.params[param as usize], d, !fine);
            if n.kind.drawn() == Some(param.into()) && n.points() + d.max(0) as usize > FEW {
                // It goes on beyond what the setting can say.
                let count = n.points().saturating_add_signed(d.signum() as isize);
                if let Some(n) = next.node_mut(id) {
                    marks::repoint(n, count);
                }
            } else if let Some(k) = beyond(n.kind, param).filter(|k| {
                let all = n.params[param as usize] + n.params[*k];
                n.params[*k] > 0. || all as i32 + d.signum() > FEW as i32
            }) {
                let all = n.params[param as usize] + n.params[k] + d.signum() as f32;
                if let Some(n) = next.node_mut(id) {
                    n.params[param as usize] = FEW as f32;
                    n.params[k] = all.min(n.points() as f32) - FEW as f32;
                    n.params[k] = n.params[k].max(0.);
                }
            } else {
                put(&mut next, id, param, v);
            }
            return Ok(self.unless_same("Setting changed", p, next));
        }
        let c = self
            .current(p)
            .context("Move the focus to a setting or a port first")?;
        let size = if fine { 1. } else { 10. };
        if let Some(c) = next.cables.iter_mut().find(|x| x.parallel(&c)) {
            let v = ((c.amount * 100.).round() + d as f32 * size) / 100.;
            c.amount = v.clamp(-MAX_AMOUNT, MAX_AMOUNT);
            self.cable = Some(*c);
        }
        Ok(self.unless_same("Cable amount changed", p, next))
    }
    /// Turn a setting of the whole patch.
    pub fn set(&mut self, p: &Patch, k: usize, d: i32) -> Outcome {
        let mut next = p.clone();
        let say = change_setting(&mut next, k, d);
        match (*p == next, say) {
            (true, "") => Outcome::Nothing,
            (true, say) => Outcome::Say(say.into()),
            (false, "") => edit("Patch setting changed", next),
            (false, say) => edit(say, next),
        }
    }

    // ---------------------------------------------------------------- lists

    fn ask(&mut self, ask: Ask, title: &'static str, all: Vec<Row>) {
        let a = self.area;
        let (x, y) = match self.pointer.filter(|(x, y)| a.has(*x, *y)) {
            Some(at) => at,
            None => {
                let v = self
                    .focus
                    .map_or((a.x + a.w / 3., a.y + 8.), |_| (a.x + a.w / 2., a.y + 8.));
                (v.0, v.1)
            }
        };
        let mut popup = Popup {
            ask,
            title,
            text: String::new(),
            fresh: false,
            all,
            rows: vec![],
            pick: 0,
            top: 0,
            area: Area { x, y, w: 0., h: 0. },
            most: 0.,
            family: None,
            side: 0,
        };
        popup.fit(a);
        self.popup = Some(popup);
    }
    fn ask_add(&mut self, wire: Option<Loose>) {
        let at = match self.pointer.filter(|(x, y)| self.area.has(*x, *y)) {
            Some((x, y)) => self.world(x, y),
            None => (
                self.view.x + self.area.w / self.view.zoom / 3.,
                self.view.y + self.area.h / self.view.zoom / 4.,
            ),
        };
        // A loose end needs a port that takes it.
        let fits = |kind: Kind| match wire.map(|w| w.end) {
            Some(End::Out(..)) => !kind.info().ins.is_empty(),
            Some(End::In(..)) => !kind.info().outs.is_empty(),
            None => true,
        };
        let rows = Self::kinds(fits, |_| 0);
        let at = [snap(at.0), snap(at.1)];
        self.ask(Ask::Add(at, wire), "Add a module", rows);
    }
    fn ask_load(&mut self) {
        let mut rows: Vec<Row> = files(self.library.as_deref())
            .into_iter()
            .map(|path| Row {
                label: name_of(&path),
                side: say("Your patches").into(),
                pick: Pick::Open(path),
            })
            .collect();
        rows.extend(PRESETS.iter().enumerate().map(|(i, name)| {
            Row {
                label: (*name).into(),
                side: lang::say(if preset_is_notes(i) {
                    "Factory note patch"
                } else if preset_is_effect(i) {
                    "Factory effect"
                } else {
                    "Factory instrument"
                })
                .into(),
                pick: Pick::Factory(i),
            }
        }));
        self.ask(Ask::Load, "Load a patch", rows);
    }
    /// Where a patch of this name goes.
    fn file(&self, name: &str) -> Result<PathBuf> {
        match &self.library {
            Some(l) => Ok(browser::keep::path_for(l, preset::Kind::Patch, name)),
            None => file(name),
        }
    }
    fn ask_save(&mut self) {
        let mut rows = vec![Row {
            label: say("Save under this name").into(),
            side: String::new(),
            pick: Pick::Save,
        }];
        rows.extend(files(self.library.as_deref()).into_iter().map(|path| Row {
            label: name_of(&path),
            side: say("Replace").into(),
            pick: Pick::Replace(path),
        }));
        self.ask(Ask::Save, "Save the patch", rows);
    }
    /// Rows for a list that only the project can fill: clips for a Sample
    /// module, or tracks for a sidechain.
    fn offer(&mut self, rows: Vec<Row>) {
        if let Some(popup) = self.popup.as_mut().filter(|p| p.waits()) {
            popup.all = rows;
            popup.find();
            // The first row takes something away.
            popup.pick = popup.rows.len().min(2) - 1;
        }
    }
    fn ask_source(&mut self, p: &Patch, id: u16) -> Outcome {
        let kind = p.node(id).map(|n| n.kind);
        let (ask, title) = match kind.filter(|k| k.gear()) {
            Some(k) if k.hears_gear() => (Ask::Connect(id), "Input of the audio device"),
            Some(_) => (Ask::Connect(id), "Output of the audio device"),
            None => return Outcome::Listen(id),
        };
        self.ask(ask, title, vec![]);
        Outcome::Nothing
    }
    pub fn text(&mut self, text: &str) {
        let Some(popup) = &mut self.popup else { return };
        let new: String = text.chars().filter(|c| !c.is_control()).collect();
        if new.is_empty() {
            return;
        }
        if std::mem::take(&mut popup.fresh) {
            popup.text.clear();
        }
        let most = match popup.ask {
            Ask::Write(..) => modular::MAX_TEXT,
            _ => 60,
        };
        let room = most.saturating_sub(popup.text.chars().count());
        popup.text.extend(new.chars().take(room));
        popup.find();
    }
    fn popup_key(&mut self, p: &Patch, k: Key) -> Result<Outcome> {
        let Some(popup) = &mut self.popup else {
            return Ok(Outcome::Nothing);
        };
        match k {
            Key::Pick(d) => popup.step(d),
            Key::Family(d) => {
                if let Some(n) = popup.families() {
                    let now = popup.family.map_or(0, |f| f + 1) as i32;
                    let next = (now + d).rem_euclid(n as i32 + 1) as usize;
                    popup.family = next.checked_sub(1);
                    popup.find();
                }
            }
            Key::Accept(true) if matches!(popup.ask, Ask::Write(..)) => popup.text.push('\n'),
            Key::Erase => {
                if std::mem::take(&mut popup.fresh) {
                    popup.text.clear();
                }
                popup.text.pop();
                popup.find();
            }
            Key::Accept(other) => return self.accept(p, other),
            _ => {}
        }
        Ok(Outcome::Nothing)
    }
    /// A click into the open list, or beside it. True if it was on a row.
    pub fn popup_press(&mut self, x: f32, y: f32) -> bool {
        let Some(popup) = &mut self.popup else {
            return false;
        };
        if !popup.area.has(x, y) {
            self.popup = None;
            return false;
        }
        let row = ((y - popup.area.y - popup.head()) / Popup::LINE).floor();
        if let Some(n) = popup.families().filter(|_| x < popup.area.x + Popup::SIDE) {
            let at = popup.side + row.max(0.) as usize;
            if row >= 0. && (row as usize) < popup.shown() && at <= n {
                popup.family = at.checked_sub(1);
                popup.find();
            }
            return false;
        }
        if row < 0. || row as usize >= popup.shown() {
            return false;
        }
        let i = popup.top + row as usize;
        if i >= popup.rows.len() {
            return false;
        }
        popup.pick = i;
        true
    }
    pub fn popup_wheel(&mut self, x: f32, up: f32) {
        if let Some(p) = &mut self.popup {
            let by = (up * 3.).round() as i32;
            if let Some(n) = p.families().filter(|_| x < p.area.x + Popup::SIDE) {
                let last = (n + 1).saturating_sub(p.shown());
                p.side = (p.side as i32 - by).clamp(0, last as i32) as usize;
                return;
            }
            let last = p.rows.len().saturating_sub(p.shown());
            p.top = (p.top as i32 - by).clamp(0, last as i32) as usize;
            p.pick = p.pick.clamp(p.top, p.top + p.shown() - 1);
        }
    }
    /// Take the chosen row. A failure leaves the list open.
    pub fn accept(&mut self, p: &Patch, other: bool) -> Result<Outcome> {
        let popup = self.popup.as_ref().context("No list is open")?;
        let text = popup.text.trim().to_string();
        let pick = popup.row(popup.pick).map(|r| r.pick.clone());
        let pick = pick.context("Nothing matches. Change the text")?;
        let out = match (popup.ask.clone(), pick) {
            (Ask::Add(at, wire), Pick::Kind(kind)) => {
                let mut next = p.clone();
                settle(&mut next);
                if next.nodes.is_empty() {
                    next.enabled = true;
                }
                let mut n = Node::new(kind);
                n.at = Some(free(&next, at, kind));
                let i = next.add(n)?;
                let id = next.nodes[i].id;
                let mut label = "Module added";
                if let Some((wire, end)) = wire.and_then(|w| Some((w, suited(&next, id, w)?))) {
                    join(&mut next, wire, end)?;
                    label = "Module added and connected";
                }
                next.check()?;
                self.chosen = vec![id];
                self.popup = None;
                self.focus_on(&next, id, At::Body);
                return Ok(edit(label, next));
            }
            (Ask::Into(c), Pick::Kind(kind)) => return self.put_into(p, c, kind),
            (Ask::Swap(id), Pick::Kind(kind)) => {
                let mut next = p.clone();
                marks::swap(&mut next, id, kind)?;
                self.popup = None;
                self.focus_on(&next, id, At::Body);
                return Ok(edit("Module swapped", next));
            }
            (Ask::Write(i, at), _) => {
                // The text itself, with the lines that were typed.
                let text = popup.text.clone();
                self.write(p, i, at, &text)?
            }
            (Ask::Title(i), _) => {
                let mut next = p.clone();
                let f = next.regions.get_mut(i).context("The frame is gone")?;
                f.title = text;
                self.unless_same("Frame named", p, next)
            }
            (Ask::Load, Pick::Factory(i)) => self.take(p, Patch::preset(i), other)?,
            (Ask::Load, Pick::Open(path)) => Outcome::Load(path, other),
            (Ask::Save, Pick::Save) => {
                ensure!(!text.is_empty(), "Type a name for the patch first");
                Outcome::Store(self.file(&text)?, false)
            }
            (Ask::Save, Pick::Replace(path)) => Outcome::Store(path, true),
            (Ask::Rename(id), _) => {
                let mut next = p.clone();
                let n = next.node_mut(id).context("Missing node")?;
                n.name = text.chars().take(MAX_NAME).collect();
                if n.name == n.kind.name() {
                    n.name.clear();
                }
                self.unless_same("Node renamed", p, next)
            }
            (Ask::Record(id), Pick::Clip(track, clip)) => Outcome::Record(id, track, clip),
            (Ask::Record(id), Pick::Zones(track)) => Outcome::Zones(id, track),
            (Ask::Waves(id), pick) => Outcome::Waves(id, pick),
            (Ask::Connect(id), Pick::Port(jack)) => Outcome::Connect(id, Some(jack)),
            (Ask::Connect(id), _) => Outcome::Connect(id, None),
            (Ask::Tune(id), pick) => Outcome::Tune(id, pick),
            (Ask::Record(id), _) => {
                let mut next = p.clone();
                next.node_mut(id).context("Missing node")?.sample = None;
                self.unless_same("Recording removed", p, next)
            }
            _ => Outcome::Nothing,
        };
        self.popup = None;
        Ok(out)
    }
    /// Use a loaded patch in place of this one, or put it beside.
    pub fn take(&mut self, p: &Patch, new: Patch, beside: bool) -> Result<Outcome> {
        if beside && !p.nodes.is_empty() {
            let mut piece = new;
            settle(&mut piece);
            let mut next = p.clone();
            settle(&mut next);
            let bottom = (next.nodes.iter())
                .filter_map(|n| Some(n.at?[1] + (shape(n.kind).h / GRID) as i16))
                .max();
            let by = [0, bottom.unwrap_or(0).saturating_add(5)];
            return self.insert(next, &piece, by, "Patch added beside this one");
        }
        self.chosen.clear();
        (self.focus, self.at) = (None, At::Body);
        let next = instead(p, new)?;
        self.seen = self.seen.map(|s| (s.0, SETTLE));
        Ok(edit("Patch loaded", next))
    }

    // ---------------------------------------------------------------- words

    pub fn cable_text(&self, p: &Patch, c: &Cable) -> String {
        let name = |id, port: Option<&'static str>| {
            let title = p.node(id).map_or(lang::Name::Own("?"), |n| n.title());
            told!("{title} {name}", title, name = port.unwrap_or("?"))
        };
        let out = p
            .node(c.from)
            .and_then(|n| n.kind.info().outs.get(c.output as usize));
        let into = p
            .node(c.to)
            .and_then(|n| n.kind.info().ins.get(c.input as usize));
        told!(
            "{what} to {with}, amount {amount:+.2}",
            what = name(c.from, out.map(|x| x.name)),
            with = name(c.to, into.map(|x| x.name)),
            amount = c.amount
        )
    }
    /// What the focus is on, for the status line.
    fn tell(&self, p: &Patch) -> Outcome {
        if let Some(k) = self.panel {
            let text = match k.checked_sub(SETTINGS.len()) {
                None => told!("{what}: {setting}", what = SETTINGS[k], setting = setting(p, k, self.own)),
                Some(k) => match macros(p).nth(k) {
                    Some(n) => told!("{n}: {knob_text}", n = n.title(), knob_text = knob_text(n, 0)),
                    None => String::new(),
                },
            };
            return Outcome::Say(told!("{text} • Alt+arrows turn it", text));
        }
        if let Some(m) = self.mark {
            return Outcome::Say(mark_text(p, m));
        }
        let Some(n) = self.focus.and_then(|id| p.node(id)) else {
            return Outcome::Nothing;
        };
        Outcome::Say(describe(p, n, self.at))
    }
}
const TONAL: &str =
    "Move the focus to a Scale, Scale steps, Note picker or Ratio snap module first";
const GIVEN: &str = "The project gives it. K lets the module have its own key";
fn tonal(p: &Patch, id: u16) -> bool {
    p.node(id).is_some_and(|n| n.kind.tonal())
}
/// The key of the project stands in for a setting.
pub fn given(n: &Node, i: usize) -> bool {
    // The ratios of a pure tuning are a choice of their own.
    n.tonal
        && match n.kind {
            Kind::RatioSnap => i == 0,
            Kind::ScaleSteps => i < 2,
            _ => true,
        }
}
/// A setting's value in words.
pub fn knob_text(n: &Node, i: usize) -> String {
    let s = &n.kind.info().params[i];
    if given(n, i) {
        return say("Project").into();
    }
    if let Some(own) = n.waves.as_ref().filter(|_| n.kind.tabled() == Some(i)) {
        return own.name.chars().take(15).collect();
    }
    if n.kind.drawn() == Some(i) {
        return n.points().to_string();
    }
    if let Some(k) = beyond(n.kind, i as u8) {
        return s.show(n.params[i] + n.params[k]);
    }
    if n.kind.gear() && i == 0 && n.params[0] != 0. {
        let way = if n.kind.hears_gear() { "In" } else { "Out" };
        return told!("{way} {show}", way, show = s.show(n.params[0]));
    }
    if n.kind == Kind::Sidechain && i == 0 {
        use audio::routing::Key as From;
        return match n.ear().map(|t| t.key) {
            Some(From::Track(id)) => told!("Track, {id}", id),
            Some(From::Bus(id)) => told!("Bus, {id}", id),
            Some(From::Input(jack)) => told!("In {jack}", jack = jack.label()),
            _ => say("None").into(),
        };
    }
    s.show(n.params[i])
}
pub fn describe(p: &Patch, n: &Node, at: At) -> String {
    let info = n.kind.info();
    let joined = |f: &dyn Fn(&&Cable) -> bool| match p.cables.iter().filter(f).count() {
        0 => say("free").to_string(),
        1 => say("1 cable").into(),
        k => told!("{k} cables", k),
    };
    let title = n.title();
    match at {
        At::Body => format!("{} • {}", title.text(), say(info.about)),
        At::In(i) => told!(
            "{title}, input {name} • {joined}",
            title,
            name = info.ins[i as usize].name,
            joined = joined(&|c| (c.to, c.input) == (n.id, i))
        ),
        At::Out(i) => told!(
            "{title}, output {name} • {joined}",
            title,
            name = info.outs[i as usize].name,
            joined = joined(&|c| (c.from, c.output) == (n.id, i))
        ),
        At::Knob(i) => told!(
            "{title}, {name}: {knob_text}",
            title,
            name = info.params[i as usize].name,
            knob_text = knob_text(n, i as usize)
        ),
        At::Step(i) => {
            let k = STEP_HEAD + i as usize;
            told!("{title}, {name}: {knob_text}", title, name = info.params[k].name, knob_text = knob_text(n, k))
        }
        At::Param(i) => told!(
            "{title}, {name}: {knob_text}",
            title,
            name = info.params[i as usize].name,
            knob_text = knob_text(n, i as usize)
        ),
    }
}
/// The place itself, or the next one below that covers no other node.
fn free(p: &Patch, at: [i16; 2], kind: Kind) -> [i16; 2] {
    let size = |k: Kind| ((shape(k).w / GRID) as i32, (shape(k).h / GRID) as i32);
    let (w, h) = size(kind);
    let mut y = at[1] as i32;
    let x = at[0] as i32;
    loop {
        let hit = p.nodes.iter().find_map(|n| {
            let ([a, b], (nw, nh)) = (n.at?.map(i32::from), size(n.kind));
            let over = x < a + nw && a < x + w && y < b + nh && b < y + h;
            over.then_some(b + nh + 1)
        });
        match hit {
            Some(next) if next < MAX_PLACE as i32 => y = next,
            _ => return [at[0], y as i16],
        }
    }
}

// ------------------------------------------------------------------ files

fn shelf() -> Result<PathBuf> {
    Ok(home()?.join("Music/TrackCraft/Skia/Patches"))
}
/// The user's own patches by name.
fn files(library: Option<&Path>) -> Vec<PathBuf> {
    let (dir, ending) = match library {
        Some(l) => (Ok(l.join(preset::Kind::Patch.name())), preset::SUFFIX),
        None => (shelf(), "json"),
    };
    let Some(dir) = dir.ok().and_then(|d| fs::read_dir(d).ok()) else {
        return vec![];
    };
    let mut all: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ending))
        .take(2000)
        .collect();
    all.sort_by_cached_key(|p| name_of(p).to_lowercase());
    all
}
fn name_of(path: &Path) -> String {
    path.file_stem()
        .map_or(String::new(), |s| s.to_string_lossy().into())
}
fn file(name: &str) -> Result<PathBuf> {
    ensure!(
        !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && name.len() <= 100,
        "Use a name without slashes that does not begin with a dot"
    );
    Ok(shelf()?.join(format!("{name}.json")))
}
fn ours(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == preset::SUFFIX)
}
fn store(path: &Path, p: &Patch, replace: bool) -> Result<()> {
    ensure!(
        replace || !path.exists(),
        "A patch of this name is there already. Choose it in the list to replace it"
    );
    if ours(path) {
        let content = browser::slots::of_patch(p.clone());
        let old = preset::peek(path).ok().map(|h| h.about);
        let mut about = old.unwrap_or_else(|| preset::About::named(&name_of(path)));
        about.date = session::library::day(session::library::now());
        return browser::keep::write(path, about, &content, replace);
    }
    let data = p.to_json()?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    session::atomic_file(path, replace, |f| {
        use std::io::Write;
        Ok(f.write_all(&data)?)
    })
}
pub(super) fn recall(path: &Path) -> Result<Patch> {
    use std::io::Read;
    if ours(path) {
        let (mut content, _) = preset::Preset::read(path)?.content()?;
        let rack = content.rack_mut().context("This preset is no patch")?;
        ensure!(!rack.modular.nodes.is_empty(), "This preset is no patch");
        return Ok(std::mem::take(&mut rack.modular));
    }
    let mut data = vec![];
    // Bounded, as the file may be anything by now.
    fs::File::open(path)?
        .take((32 << 20) + 1)
        .read_to_end(&mut data)?;
    Patch::from_json(&data)
}

// ---------------------------------------------------------------- project

pub(super) const PAGE: Tab = Tab::Tools(11);
impl Canvas {
    /// A knob on it is held.
    pub(super) fn turns(&self) -> bool {
        let d = self.drag.as_ref();
        d.is_some_and(|d| matches!(d.grab, Grab::Knob(..) | Grab::Amount(_)))
    }
}
impl Studio {
    /// The canvas is on show.
    pub fn patch_ready(&self) -> bool {
        self.tab == PAGE
            && !self.patch.list
            && !self.layout.mixing()
            && !self.now.session.tracks.is_empty()
    }
    /// The view is still to be fitted, so another frame is needed.
    pub(super) fn patch_settles(&self) -> bool {
        self.patch_ready() && self.patch.seen.is_none_or(|s| s.1 > 0)
            || self.windows.others().any(|o| o.patch().1)
    }
    /// Letters go to a list on the canvas.
    pub fn patch_typing(&self) -> bool {
        self.patch_ready() && self.patch.typing()
    }
    /// Why a key cannot do its work now.
    pub(super) fn patch_refusal(&self, k: Key) -> Option<&'static str> {
        if !k.views() && self.capturing() {
            return Some(commands::TAKING);
        }
        let p = self.patch_now().ok()?;
        self.patch.refusal(p, k)
    }
    /// The address of a setting of the patch on show, which is the track's own
    /// or one among its note effects.
    pub(super) fn patch_address(&self, node: u16, param: u8) -> Option<(Owner, Param)> {
        let kind = self.patch_now().ok()?.node(node)?.kind;
        let address = match self.patch_home() {
            Home::Track => Param::Node { node, kind, param },
            Home::Notes(k) => auto::note_node(self.lane()?, k, node, param)?,
        };
        Some((Owner::Track(self.now.track), self.on_track(address)))
    }
    /// The parameter that a part of the page sets: a macro knob, or the setting
    /// under the pointer.
    pub(super) fn patch_param(&self, part: Part) -> Option<(Owner, Param)> {
        let p = self.patch_now().ok().filter(|_| self.patch_ready())?;
        let c = &self.patch;
        let (node, param) = match part {
            Part::Macro(k) => (macros(p).nth(k)?.id, 0),
            Part::Canvas if c.popup.is_none() && !c.help => {
                let (x, y) = c.pointer?;
                c.setting_under(p, x, y)?
            }
            _ => return None,
        };
        self.patch_address(node, param)
    }
    /// The patch whose canvas is on show.
    pub(super) fn patch_shown(&self) -> Option<&Patch> {
        self.patch_now().ok().filter(|_| self.patch_ready())
    }
    /// The parameter of the setting that has the focus.
    pub(super) fn patch_focus(&self) -> Option<(Owner, Param)> {
        let p = self.patch_now().ok().filter(|_| self.patch_ready())?;
        match self.patch.setting_at(p) {
            (Some(node), Some(param)) => self.patch_address(node, param),
            _ => None,
        }
    }
    /// The patch with its settings where their curves have them, if any does.
    fn patch_heard(&self) -> Option<Patch> {
        let owner = Owner::Track(self.now.track);
        let curves = auto::curves(&self.now.session, owner).iter();
        let curves = curves.filter(|c| !c.points.is_empty()).map(|c| &c.param);
        // Clips of the launcher move settings that have no lane as well.
        let covered = self.live.all_covered(owner);
        let covered = covered.iter().map(|(p, _)| p);
        let (l, way) = (self.lane()?, self.way());
        let effect = match self.patch_home() {
            Home::Track => None,
            Home::Notes(k) => Some(*auto::note_ids(l).get(k)?),
        };
        let mut out: Option<Patch> = None;
        for heard in curves.chain(covered) {
            let Some(own) = heard.past(way) else {
                continue;
            };
            let (node, param) = match *own {
                Param::Node { node, param, .. } if effect.is_none() => (node, param),
                Param::NoteNode {
                    effect: id,
                    node,
                    param,
                    ..
                } if effect == Some(id) => (node, param),
                _ => continue,
            };
            let Some(v) = self.curve_now(owner, heard) else {
                continue;
            };
            let p = match &mut out {
                Some(p) => p,
                None => out.insert(self.patch_now().ok()?.clone()),
            };
            if let Some(n) = p.node_mut(node) {
                let spec = &n.kind.info().params[param as usize];
                n.params[param as usize] = spec.value(v);
            }
        }
        out
    }
    /// The module with the focus, if it listens to something else.
    pub(super) fn patch_listener(&self) -> Option<u16> {
        let own = self.patch_home() == Home::Track;
        let id = self.patch.focus.filter(|_| own)?;
        let n = self.patch_now().ok()?.node(id)?;
        (n.kind == Kind::Sidechain).then_some(id)
    }
    pub(in crate::studio) fn patch_now(&self) -> Result<&Patch> {
        let lane = self.lane().context("Select a track first")?;
        Ok(shown_of(lane, self.patch.home))
    }
    /// Height of the dock, which the canvas uses as far as it can.
    pub(super) fn dock_want(&self) -> f32 {
        if let Some(all) = self.windows.dock() {
            return all;
        }
        if self.start_shown() || self.stock_shown() {
            return f32::INFINITY;
        }
        match self.patch_ready() {
            true if self.patch.full => f32::INFINITY,
            true if self.panel.dock == 0. => f32::MAX,
            // Room for the row of modulators below the page.
            _ if self.panel.dock == 0. && self.sway_strip() => -modulation::STRIP,
            _ if self.panel.dock == 0.
                && (self.prefs.page || self.prefs.display.open)
                && self.tab == Tab::Tools(0) =>
            {
                -crate::workspace::SETTINGS
            }
            _ => self.panel.dock,
        }
    }
    /// Take over where the canvas was drawn last. True if it stays there.
    fn patch_area(&mut self) -> bool {
        let canvas = Action::Patch(Part::Canvas);
        let Some(h) = self.hits.iter().find(|h| h.action == canvas) else {
            return false;
        };
        let area = Area {
            x: h.x,
            y: h.y,
            w: h.w,
            h: h.h,
        };
        let stays = std::mem::replace(&mut self.patch.area, area) == area;
        if let Some(p) = self.patch.popup.as_mut().filter(|_| !stays) {
            p.fit(area);
        }
        stays
    }
    /// Before drawing: follow the selected track and collect what it plays.
    pub(super) fn patch_tick(&mut self) {
        let shown = self.patch_ready();
        let settled = self.patch_area();
        if let Some(p) = self.handplay.sounding(&self.play) {
            let own = shown && self.patch_home() == Home::Track;
            // Another window may show it while this one does not.
            if own || !self.windows.others().any(|o| o.patch().0) {
                p.tap().watch(own.then(|| self.way().seat(self.now.track)));
            }
        }
        let heard = self.patch_heard();
        let seat = self.way().seat(self.now.track);
        let t = self.now.session.tracks.get(self.now.track);
        let lane = t.and_then(|t| t.lane.within(self.way().path()));
        let Some(lane) = lane.filter(|_| shown) else {
            return;
        };
        let p = shown_of(lane, self.patch.home);
        let c = &mut self.patch;
        c.heard = heard;
        if c.seen.is_none_or(|s| s.0 != seat) {
            // Another track starts from a view of its whole patch.
            c.escape();
            (c.chosen, c.focus, c.at) = (vec![], None, At::Body);
            // The track may have a patch of its own among its effects.
            (c.home, c.mark) = (Home::Track, None);
            (c.wire, c.cable, c.panel) = (None, None, None);
            c.seen = Some((seat, SETTLE));
        }
        if let Some((track, left)) = c.seen.filter(|s| s.1 > 0) {
            // A new size shows one frame after it was asked for.
            let left = if settled { left - 1 } else { 1 };
            c.seen = Some((track, left));
            if left == 0 {
                c.fit(p);
            }
        }
        if c.drag.is_none() {
            c.tidy(p);
        }
        c.traces.resize(p.nodes.len(), None);
        c.levels.resize(p.nodes.len(), 0.);
        for (i, n) in p.nodes.iter().enumerate() {
            let trace = self.handplay.sounding(&self.play).and_then(|s| s.tap().read(i, n.id));
            let peak = trace.as_ref().map_or(0., |t| t.peak);
            c.levels[i] = (c.levels[i] * 0.86).max(peak);
            c.traces[i] = trace;
        }
        let count = p.nodes.iter().filter(|n| n.kind.pictured() > 0).count();
        c.pictures.resize(count.min(modular::PICTURES), None);
        for (k, old) in c.pictures.iter_mut().enumerate() {
            let new = self.handplay.sounding(&self.play).and_then(|s| s.tap().picture(k));
            // The last one stays when playback stops.
            *old = new.or(old.take());
        }
    }
    /// Cursor shape over the canvas, or while something on it is held.
    pub(super) fn patch_pointer(&self) -> Option<roll::Pointer> {
        use roll::Pointer::*;
        let over = self.hover == Some(Action::Patch(Part::Canvas));
        if !self.patch_ready() || self.patch.popup.is_some() {
            return None;
        }
        Some(match (self.patch.grab(), self.patch.hover) {
            (Some(Grab::Knob(..) | Grab::Steps(_) | Grab::Amount(_)), _) => Level,
            (Some(Grab::Point(..) | Grab::Pad(_) | Grab::Mark(_) | Grab::Size(_)), _) => Move,
            (Some(Grab::Move(_) | Grab::Pan(_)), _) => Move,
            (Some(Grab::Wire(_)), _) => Hand,
            (Some(_), _) => Arrow,
            _ if !over => return None,
            (_, Some(Spot::Knob(..) | Spot::Step(..) | Spot::Cable(_))) => Level,
            (_, Some(Spot::In(..) | Spot::Out(..))) => Hand,
            (_, Some(Spot::Point(..) | Spot::Pad(_) | Spot::Frame(_) | Spot::Corner(_))) => Move,
            _ => Arrow,
        })
    }
    /// Do what a gesture or key came to.
    fn patch_do(&mut self, out: Outcome) -> Result<()> {
        match out {
            Outcome::Nothing => {}
            Outcome::Say(text) => self.status = text.into(),
            Outcome::Turn(node, param, value) => {
                let to = self.patch_address(node, param).filter(|_| self.armed());
                let to = to.filter(|(o, p)| auto::fixed(&self.now.session, *o, p).is_none());
                if let Some((owner, address)) = to {
                    // The curve gets the movement, and the setting stays.
                    let kind = match address.inmost() {
                        Param::Node { kind, .. } | Param::NoteNode { kind, .. } => *kind,
                        _ => return Ok(()),
                    };
                    let v = kind.info().params[param as usize].norm(value);
                    self.take_hold(owner, address, v, Hold::Drag);
                    self.patch.written = true;
                } else if self.patch_home() != Home::Track {
                    // A note patch changes once the knob is let go.
                } else if let Some(p) = self.handplay.sounding(&self.play).filter(|p| !p.done()) {
                    // Heard at once. The edit follows when the knob is let go.
                    p.tweak(self.now.track, self.way(), node, param as usize, value)?;
                }
            }
            Outcome::Edit(label, next) => {
                ensure!(
                    !self.recording() && !self.midi_recording(),
                    "Stop recording first"
                );
                next.check()?;
                self.finish_write();
                if let Home::Notes(k) = self.patch_home() {
                    self.patch_notes(k, label, *next)?;
                    self.status = said!("{label} • Ctrl+Z to undo", label);
                    return Ok(());
                }
                let (track, way) = (self.now.track, self.way());
                let base = self.now.clone();
                let lane = self.now.session.tracks[track].lane.within_mut(way.path());
                lane.context("This layer is gone")?.modular = *next;
                self.commit(base);
                self.rebuild()?;
                self.status = said!("{label} • Ctrl+Z to undo", label);
            }
            Outcome::Load(path, beside) => {
                let new =
                    recall(&path).with_context(|| told!("Could not load {name_of}", name_of = name_of(&path)))?;
                let now = self.patch_now()?.clone();
                let out = self.patch.take(&now, new, beside)?;
                self.patch_do(out)?;
                self.status = said!("{name_of} loaded • Ctrl+Z to undo", name_of = name_of(&path));
            }
            Outcome::Store(path, replace) => {
                store(&path, self.patch_now()?, replace)?;
                self.status = said!("Saved as {name_of} • P lists your patches", name_of = name_of(&path));
                self.library_look(vec![path]);
            }
            Outcome::Listen(node) => {
                ensure!(
                    self.patch_home() == Home::Track,
                    "Only the track's own patch can listen to other tracks"
                );
                let who = session::listening::Who::Module(self.now.track, self.way(), node);
                self.source_ask(who)?;
            }
            Outcome::Connect(node, jack) => self.patch_connect(node, jack)?,
            Outcome::Tune(node, pick) => self.patch_tune(node, pick)?,
            Outcome::Waves(node, pick) => {
                let home = self.patch_home();
                let goal = Goal::Module(self.now.track, self.way(), home, node);
                match pick {
                    Pick::File => self.waves_browse(goal)?,
                    Pick::Clip(track, clip) => self.waves_cut(goal, track, clip)?,
                    Pick::Table(i) => {
                        let all = self.now.session.waves();
                        let own = all.get(i).context("The list changed")?;
                        let own = (*own).clone();
                        self.waves_put(goal, Some(own))?;
                    }
                    Pick::Supply(i) => self.waves_put(goal, supply::own(i).cloned())?,
                    _ => self.waves_put(goal, None)?,
                }
            }
            Outcome::Zones(node, track) => {
                let t = self.now.session.tracks.get(track);
                let t = t.context("Missing track")?;
                let read = |sample: u16, from: u64, to: u64| {
                    let m = t.bank.get(sample as usize).context("Missing sample")?;
                    let to = to.min(m.frames);
                    session::sequence::read_frames(&m.path, from, to.saturating_sub(from))
                };
                let many = Many::take(zones_of(t), RATE, read)?;
                let count = many.zones.len();
                let sample = Sample::many(many)?;
                let mut next = self.patch_now()?.clone();
                next.node_mut(node).context("Missing node")?.sample = Some(sample);
                self.patch_do(edit("Sampler taken", next))?;
                self.status = said!("{count} zones taken into the patch • Ctrl+Z to undo", count);
            }
            Outcome::Record(node, track, clip) => {
                let t = self
                    .now
                    .session
                    .tracks
                    .get(track)
                    .context("Missing track")?;
                let c = t.lane.clips.get(clip).context("Missing clip")?;
                let most = MAX_SECONDS as u64 * RATE as u64;
                let len = c.len.min(most);
                let pcm = match c.reel {
                    Some(_) => t.sample(clip)?.samples(0, len)?,
                    None => t.media_of(c).samples(c.offset, len)?,
                };
                let sample = Sample::new(&pcm, RATE)?;
                let seconds = sample.seconds();
                let mut next = self.patch_now()?.clone();
                next.node_mut(node).context("Missing node")?.sample = Some(sample);
                self.patch_do(edit("Recording taken", next))?;
                self.status = said!("{seconds:.2} s taken into the patch • Ctrl+Z to undo", seconds);
            }
        }
        Ok(())
    }
    /// Give a module a table and show it, or take its table away.
    pub(in crate::studio) fn patch_waves(
        &mut self,
        home: Home,
        node: u16,
        own: Option<Own>,
    ) -> Result<()> {
        if self.tab != Tab::Tools(11) {
            self.action(Action::Tab(Tab::Tools(11)))?;
        }
        self.patch.home = home;
        let mut next = self.patch_now()?.clone();
        let n = next.node_mut(node).context("This module is gone")?;
        n.waves = own;
        self.patch_do(edit("Wavetable changed", next))
    }
    /// Run an edit of the canvas model against the current patch.
    fn patch_with(&mut self, f: impl FnOnce(&mut Canvas, &Patch) -> Result<Outcome>) -> Result<()> {
        self.patch_area();
        let mut canvas = std::mem::take(&mut self.patch);
        self.patch.home = canvas.home;
        let out = match self.patch_now() {
            Ok(p) => f(&mut canvas, p),
            Err(e) => Err(e),
        };
        self.patch = canvas;
        self.patch_do(out?)
    }
    pub(super) fn patch_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        let mods = self.midi.roll.mods;
        self.patch.written = false;
        self.patch_with(|c, p| match part {
            Part::Canvas if c.help => {
                c.help = false;
                Ok(Outcome::Nothing)
            }
            Part::Canvas if c.popup.is_some() => {
                c.popup = None;
                Ok(Outcome::Nothing)
            }
            Part::Canvas => Ok(c.press(p, x, y, mods)),
            Part::Popup => match c.popup_press(x, y) {
                true => c.accept(p, mods.shift),
                false => Ok(Outcome::Nothing),
            },
            Part::Setting(k) => {
                c.panel = Some(k);
                Ok(c.set(p, k, 1))
            }
            Part::Macro(k) => Ok(c.press_macro(p, k, x, y)),
            Part::Do(k) => c.key(p, k, false),
        })?;
        if part == Part::Do(Key::Home) {
            self.patch_go()?;
        }
        self.patch_offer();
        self.patch_seed();
        Ok(())
    }
    /// While curves are being written, a knob is taken where its curve has it.
    fn patch_seed(&mut self) {
        let Some(Grab::Knob(node, param, _)) = self.patch.grab().filter(|_| self.armed()) else {
            return;
        };
        let (node, param) = (*node, *param);
        let now = self.patch_address(node, param);
        let now = now.and_then(|(owner, p)| Some((self.curve_now(owner, &p)?, p)));
        let kind = match now.as_ref().map(|(v, p)| (*v, p.inmost())) {
            Some((v, Param::Node { kind, .. } | Param::NoteNode { kind, .. })) => Some((v, *kind)),
            _ => None,
        };
        if let (Some((v, kind)), Some(d)) = (kind, &mut self.patch.drag) {
            d.grab = Grab::Knob(node, param, kind.info().params[param as usize].value(v));
        }
    }
    /// Where the pointer is, for a press that no motion led to.
    pub(super) fn patch_point(&mut self, x: f32, y: f32) {
        self.patch_area();
        self.patch.pointer = Some((x, y));
    }
    /// Fill a list of clips or tracks once the canvas asks for one.
    fn patch_offer(&mut self) {
        let ask = match &self.patch.popup {
            Some(p) if p.waits() => p.ask.clone(),
            _ => return,
        };
        let tracks = self.now.session.tracks.iter().enumerate();
        let none = |label: &str| Row {
            label: label.into(),
            side: String::new(),
            pick: Pick::Nothing,
        };
        let rows = if matches!(ask, Ask::Waves(_)) {
            let mut rows = vec![none("Built-in tables")];
            let row = |label: String, side: String, pick| Row { label, side, pick };
            rows.push(row(
                say("Load a file").into(),
                say("Cycles in a row").into(),
                Pick::File,
            ));
            for (i, w) in self.now.session.waves().into_iter().enumerate() {
                let side = told!("{cycles} cycles", cycles = w.cycles());
                rows.push(row(w.name.clone(), side, Pick::Table(i)));
            }
            for (track, clip, name) in self.waves_clips() {
                rows.push(row(name, say("Cut from audio").into(), Pick::Clip(track, clip)));
            }
            for (i, t) in supply::ALL.iter().enumerate() {
                rows.push(row(t.name.into(), say(t.family()).into(), Pick::Supply(i)));
            }
            rows
        } else if let Ask::Connect(id) = ask {
            self.connectors(id)
        } else if matches!(ask, Ask::Tune(_)) {
            self.calibrations()
        } else {
            let mut rows = vec![none("No recording")];
            let mut own = vec![];
            let sampler = matches!(ask, Ask::Record(id) if self
                .patch_now()
                .is_ok_and(|p| p.node(id).is_some_and(|n| n.kind == Kind::Sample)));
            for (i, t) in tracks.clone().filter(|_| sampler) {
                let count = zones_of(t).len();
                if count > 0 {
                    rows.push(Row {
                        label: told!("{name}, whole sampler", name = t.lane.name),
                        side: told!("{count} zones", count),
                        pick: Pick::Zones(i),
                    });
                }
            }
            for (i, t) in tracks {
                for (k, c) in t.lane.clips.iter().enumerate().take(64) {
                    let row = Row {
                        label: told!("{name}, clip {number}", name = t.lane.name, number = k + 1),
                        side: told!("{what:.1} s", what = c.len as f64 / RATE as f64),
                        pick: Pick::Clip(i, k),
                    };
                    // Clips of the selected track come last, as they often
                    // are played by the patch itself.
                    if i == self.now.track {
                        own.push(row);
                    } else {
                        rows.push(row);
                    }
                }
            }
            rows.extend(own);
            rows
        };
        self.patch.offer(rows);
    }
    pub(super) fn patch_motion(&mut self, x: f32, y: f32) -> Result<bool> {
        if !self.patch_ready() {
            return Ok(false);
        }
        let mods = self.midi.roll.mods;
        let held = self.patch.drag.is_some();
        self.patch_with(|c, p| {
            if c.popup.is_some() {
                c.pointer = Some((x, y));
                return Ok(Outcome::Nothing);
            }
            Ok(c.motion(p, x, y, mods))
        })?;
        Ok(held)
    }
    pub(super) fn patch_release(&mut self) -> Result<()> {
        if self.patch.drag.is_none() {
            return Ok(());
        }
        let at = self.patch.pointer.unwrap_or_default();
        if std::mem::take(&mut self.patch.written) {
            (self.patch.drag, self.patch.work) = (None, None);
            self.let_go();
            return Ok(());
        }
        let done = self.patch_with(|c, p| c.release(p, at.0, at.1));
        // Whatever failed, nothing may be left half done.
        (self.patch.drag, self.patch.work) = (None, None);
        done
    }
    pub(super) fn patch_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.patch_with(|c, p| match part {
            Part::Canvas if c.help || c.popup.is_some() => {
                c.escape();
                Ok(Outcome::Nothing)
            }
            Part::Canvas => Ok(c.secondary(p, x, y)),
            Part::Setting(k) => {
                c.panel = Some(k);
                Ok(c.set(p, k, -1))
            }
            Part::Macro(k) => {
                c.panel = Some(SETTINGS.len() + k);
                c.key(p, Key::Reset, false)
            }
            Part::Popup | Part::Do(_) => Ok(Outcome::Nothing),
        })
    }
    /// The middle button drags the canvas itself.
    pub fn patch_middle(&mut self, x: f32, y: f32) -> Result<()> {
        self.release()?;
        let over = self.hit(x, y).map(|h| h.action) == Some(Action::Patch(Part::Canvas));
        if over && self.patch.popup.is_none() {
            self.patch_with(|c, p| {
                c.begin(p, Grab::Pan(c.view), x, y);
                Ok(Outcome::Nothing)
            })?;
        }
        Ok(())
    }
    pub(super) fn patch_wheel(&mut self, part: Part, x: f32, y: f32, across: f32, up: f32) {
        let m = self.midi.roll.mods;
        let c = &mut self.patch;
        match part {
            Part::Popup => c.popup_wheel(x, up),
            _ if m.ctrl => c.zoom(1.15f32.powf(up), x, y),
            _ if m.shift => c.pan(-up * 60. + across * 60., 0.),
            _ => c.pan(across * 60., -up * 60.),
        }
    }
    /// One key of the canvas, or of a list that is open on it.
    pub fn patch_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if k == Key::Home {
            self.release()?;
            ensure!(
                !self.recording() && !self.midi_recording(),
                "Stop recording first"
            );
            return self.patch_go();
        }
        if k == Key::List {
            if self.patch_home() != Home::Track {
                // The rows are for the track's own patch.
                self.patch_show(Home::Track);
            }
            // What was under the pointer leaves with the old page.
            self.hover = None;
            if self.patch.list {
                self.patch.list = false;
                return Ok(());
            }
        }
        // Escape gives up a drag that release would finish.
        if k != Key::Escape {
            self.release()?;
        }
        ensure!(
            k.views() || !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.patch_with(|c, p| c.key(p, k, repeat))?;
        self.patch_offer();
        Ok(())
    }
    pub(super) fn patch_text(&mut self, text: &str) {
        self.patch.text(text);
    }
    /// Put a finished patch on the selected track.
    #[cfg(test)]
    pub fn patch_place(&mut self, p: Patch) -> Result<()> {
        self.patch_do(edit("Patch placed", p))
    }
    /// Hand changed patches to a running mix, one track at a time. Whatever
    /// else has changed is left to the others.
    pub(super) fn patch_sync(&mut self) -> Result<()> {
        let (Some(play), Some(base)) = (&self.play, &self.live.base) else {
            return Ok(());
        };
        let s = &self.now.session;
        if !play.carries(s) || base.tracks.len() != s.tracks.len() {
            return Ok(());
        }
        // Every chain of every track may have one.
        let mut changed: Vec<(usize, session::rig::Way)> = vec![];
        for (i, (a, b)) in base.tracks.iter().zip(&s.tracks).enumerate() {
            let (a, b) = (a.lane.walk(), b.lane.walk());
            if !a.iter().map(|x| x.0).eq(b.iter().map(|x| x.0)) {
                return Ok(());
            }
            let pairs = a.iter().zip(&b).filter(|(a, b)| a.2.modular != b.2.modular);
            changed.extend(pairs.map(|(a, _)| (i, a.0)));
        }
        if changed.is_empty() {
            return Ok(());
        }
        let mut next = base.clone();
        for &(i, way) in &changed {
            let from = s.tracks[i].lane.within(way.path());
            let to = next.tracks[i].lane.within_mut(way.path());
            if let Some((to, from)) = to.zip(from) {
                to.modular = from.modular.clone();
            }
        }
        if !launch::launcher_only(&next, s) {
            return Ok(());
        }
        let patch = |s: &Session, i: usize, way: session::rig::Way| {
            let l = s.tracks[i].lane.within(way.path());
            l.map(|l| l.modular.clone()).unwrap_or_default()
        };
        // One in a chain is only turned while it plays.
        let inside = |&(i, way): &(usize, session::rig::Way)| {
            let (a, b) = (patch(base, i, way), patch(&next, i, way));
            way.out().is_some() && !a.sounds_like(&b)
        };
        if changed.iter().any(inside) {
            return Ok(());
        }
        for &(i, way) in changed.iter().filter(|c| c.1.out().is_none()) {
            let (old, new) = (&base.tracks[i], &next.tracks[i]);
            let (a, b) = (patch(base, i, way), patch(&next, i, way));
            if a.sounds_like(&b) {
                continue;
            }
            if a.active() != b.active() {
                // Notes start or stop going to the patch.
                play.bank(i, old, new, &next)?;
            }
            play.patch(&next, i)?;
        }
        self.live.base = Some(next);
        Ok(())
    }
}
