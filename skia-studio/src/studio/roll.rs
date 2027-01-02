// SPDX-License-Identifier: GPL-3.0-or-later
//! Piano roll editing model: view, selection, gestures, snapping and clipboard.
//!
//! The roll holds a copy of the selected track's notes. A gesture never changes
//! them. `shown` applies the running gesture to one note at a time, so a drag
//! costs the same however many notes it moves. Finishing a gesture or a command
//! yields one `Edit`, which `studio/midi.rs` renders and commits as one undo step.
use super::midi::notefx::Change;
use crate::session::{
    key::Key as ProjectKey, notefx::Lean, Note, BAR, MAX_BARS, MAX_NOTES, PPQ, STEP,
};
use crate::lang::{known, say, Context};
use anyhow::Result;

#[path = "roll/carry.rs"]
mod carry;
#[path = "roll/deck.rs"]
pub mod deck;
#[path = "roll/dice.rs"]
pub mod dice;
#[path = "roll/feel.rs"]
pub mod feel;
#[path = "roll/look.rs"]
pub mod look;
#[path = "roll/meters.rs"]
pub mod meters;
use deck::{is_hit, order, Deck};
pub use feel::Way;
#[path = "roll/fold.rs"]
pub mod fold;
#[path = "roll/spread.rs"]
pub mod spread;
#[path = "roll/press.rs"]
mod press;
#[path = "roll/tools.rs"]
pub mod tools;
use tools::{level_of, put_level, Act, Drag};

/// Status line on opening the Notes tab.
pub const INTRO: &str =
    "Drag to draw   •   Ctrl+drag to select   •   Right-click deletes   •   H lists every key";
/// Shortest note an edit may leave behind, one 128th note.
pub const SHORTEST: u32 = PPQ / 32;
/// Ticks moved by one fine keyboard step, one 384th note.
pub const FINE: i32 = 5;
/// Room kept after the last bar so its end stays visible, as a share of the view.
const MARGIN: f64 = 0.02;
const MIN_SPAN: f64 = STEP as f64;
/// Logical key heights.
const ROW: f32 = 13.;
const ROWS: (f32, f32) = (6., 30.);
/// Pointer travel, in logical pixels, that turns a click into a drag.
const SLACK: f32 = 3.;
/// Narrowest note drawn and grabbed.
const SLIVER: f32 = 3.;
/// Reach of the pointer around a velocity bar.
const REACH: f32 = 6.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}
impl Mods {
    /// Held at a press: add to the selection.
    fn add(self) -> bool {
        self.shift || self.ctrl
    }
    /// Held during a drag: ignore the grid.
    fn fine(self) -> bool {
        self.shift || self.alt
    }
}

/// Every keyboard and button command. Signed values give direction and count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Move the note cursor by grid steps and semitones.
    Cursor(i8, i8),
    /// The same, selecting the rectangle it sweeps.
    Extend(i8, i8),
    /// Cursor to the start or the last grid line.
    Edge(bool),
    /// Select the next or previous note, or add it to the selection.
    Pick(i8),
    Join(i8),
    /// Add a note at the cursor, or select the one already there.
    Insert,
    /// Add or remove the note at the cursor from the selection.
    Toggle,
    Nudge(i8),
    NudgeFine(i8),
    Transpose(i8),
    Length(i8),
    LengthFine(i8),
    Velocity(i8),
    /// Straight velocity line from the first selected note to the last.
    Ramp,
    Delete,
    All,
    /// Cancel a gesture, else clear the selection.
    Escape,
    Duplicate,
    Copy,
    Cut,
    Paste,
    /// Move starts and/or lengths to the grid.
    Quantize(bool, bool),
    /// Finer or coarser grid.
    Grid(i8),
    Tool,
    /// Hear the note cursor's key.
    Listen,
    /// Turn note preview on or off.
    Audition,
    /// Move the playhead to the note cursor.
    Locate,
    /// Zoom time or key height.
    Zoom(i8),
    Height(i8),
    /// Scroll by quarter views and by keys.
    Scroll(i8, i8),
    Fit,
    /// Show or hide the key list.
    Help,
    /// Change what decides whether and how selected notes play.
    Operate(Change),
    /// Open the operator page, or the note effects.
    Operators,
    Effects,
    /// Something in the expression lane.
    Feel(Way),
    /// Something of the note tools, forwards or back.
    Desk(Act, i8),
}
impl Key {
    /// Steps that build one gesture while their key is held.
    pub fn held(self) -> bool {
        use Key::*;
        matches!(
            self,
            Nudge(_) | NudgeFine(_) | Transpose(_) | Length(_) | LengthFine(_) | Velocity(_)
        ) || matches!(self, Feel(way) if way.held())
            || matches!(self, Desk(act, _) if act.held())
    }
    /// Safe to repeat while the key is held.
    pub fn repeats(self) -> bool {
        use Key::*;
        self.held()
            || matches!(
                self,
                Cursor(..)
                    | Extend(..)
                    | Pick(_)
                    | Join(_)
                    | Zoom(_)
                    | Height(_)
                    | Scroll(..)
                    | Feel(Way::Pick(_) | Way::Join(_) | Way::Range(1 | -1))
            )
            || matches!(self, Desk(act, _) if act.repeats())
    }
    /// Allowed while recording or launching scenes.
    pub fn views(self) -> bool {
        use Key::*;
        matches!(self, Zoom(_) | Height(_) | Scroll(..) | Fit | Help)
            || matches!(self, Feel(way) if way.views())
            || matches!(self, Desk(act, _) if act.views())
    }
}

/// Parts of the editor that take input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Grid,
    Velocity,
    /// How fast keys come up.
    Release,
    /// The expression lane.
    Feel,
    Keys,
    Ruler,
    TimeBar,
    PitchBar,
    /// A held key rather than the pointer.
    Keyboard,
    /// The page of note tools: where nothing else is, and the names of pages.
    Panel,
    Tools(u8),
    /// Mute of one row of drums.
    RowMute(u8),
    Do(Key),
}

/// Cursor shape the editor asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Arrow,
    Hand,
    Resize,
    Level,
    Move,
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Start,
    Body,
    End,
}

/// Rectangle in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Maps ticks and keys to one rectangle. Shared by drawing and hit-testing.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub area: Area,
    pub start: f64,
    pub span: f64,
    /// Upper edge as a row number. The first row shows `top - 1`.
    pub top: i32,
    pub row: f32,
    pub rows: fold::Rows,
    /// Notes are hits on drums, which only have a beginning.
    pub drums: bool,
}
impl Frame {
    pub fn x(&self, tick: f64) -> f32 {
        self.area.x + ((tick - self.start) / self.span * self.area.w as f64) as f32
    }
    pub fn tick(&self, x: f32) -> f64 {
        self.start + (x - self.area.x) as f64 / self.area.w.max(1.) as f64 * self.span
    }
    /// Upper edge of a key's row.
    pub fn y(&self, key: i32) -> f32 {
        self.area.y + (self.top - 1 - self.rows.row(key)) as f32 * self.row
    }
    /// Key under `y`. May lie outside 0..128.
    pub fn key(&self, y: f32) -> i32 {
        let row = self.top - 1 - ((y - self.area.y) / self.row).floor() as i32;
        self.rows.key(row)
    }
    /// Whether a note is a hit on a drum, which only has a beginning.
    pub fn is_hit(&self, n: &Note) -> bool {
        self.drums || is_hit(n)
    }
    /// Half the width of a hit on a drum.
    pub fn radius(&self) -> f32 {
        (self.row * 0.42).clamp(3., 8.)
    }
    /// Horizontal position and width of a note as drawn and grabbed.
    pub fn bar(&self, n: &Note) -> (f32, f32) {
        let x = self.x(n.tick as f64);
        if self.is_hit(n) {
            return (x - self.radius(), 2. * self.radius());
        }
        (x, (self.x((n.tick + n.len) as f64) - x).max(SLIVER))
    }
    /// Keys at least partly in view, lowest first.
    pub fn keys(&self) -> std::ops::Range<i32> {
        let low = self.top - (self.area.h / self.row).ceil() as i32;
        self.rows.key(low.max(0))..self.rows.key(self.top.min(self.rows.count()) - 1) + 1
    }
    /// Those of them that have a row.
    pub fn lines(&self) -> impl Iterator<Item = i32> {
        let (seen, rows) = (self.keys(), self.rows);
        seen.filter(move |k| rows.has(*k as u8))
    }
}
/// Height of a velocity bar inside its lane.
pub fn level(area: &Area, velocity: u8) -> f32 {
    velocity as f32 / 127. * (area.h - 4.)
}
fn velocity_at(area: &Area, y: f32) -> i32 {
    (((area.y + area.h - y) / (area.h - 4.).max(1.)) * 127.).round() as i32
}
fn loud(v: i32) -> u8 {
    v.clamp(1, 127) as u8
}

/// A finished change, ready to render and commit.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub notes: Vec<Note>,
    pub picked: Vec<bool>,
    pub bars: u32,
    pub cursor: (u32, u8),
    pub label: String,
}

enum Gesture {
    Draw {
        note: Note,
        /// Ticks covered by the first cell.
        cell: (u32, u32),
    },
    Move {
        at: usize,
        ticks: i64,
        keys: i32,
        /// So many notes of the key instead of semitones.
        steps: bool,
        /// Hits go over their lanes, and other notes stay on their keys.
        hits: bool,
    },
    Size {
        at: usize,
        zone: Zone,
        ticks: i64,
        floor: u32,
    },
    Band {
        to: (f64, i32),
        /// Keep the earlier selection, as decided at the press.
        add: bool,
    },
    /// Scale selected velocities by the ratio between two values.
    Scale {
        from: u8,
        to: i32,
    },
    /// Line drawn across the velocity lane.
    Line {
        from: (f64, i32),
        to: (f64, i32),
        /// Tick grabbed at the press, always part of the line.
        held: Option<u32>,
        /// Notes that may change. Selected notes shield others in their chord.
        open: Vec<bool>,
        /// Only one tick is covered, so the pointer sets it directly.
        flat: bool,
    },
    Nudge {
        ticks: i64,
        keys: i32,
        len: i64,
        floor: u32,
        velocity: i32,
        /// Notes of the key, before `keys`.
        steps: i32,
        /// How fast keys come up.
        lift: i32,
        hits: bool,
    },
    /// One of the note tools.
    Tool(Drag),
    Keys {
        key: u8,
    },
    /// Dragging a scroll bar. Holds the view at the press.
    Time(f64),
    Pitch(f32),
}

struct Held {
    gesture: Gesture,
    /// Press position in pixels, then in the roll's own units.
    at: (f32, f32),
    from: (f64, i32),
    moved: bool,
    /// Selection before the press, for cancelling and for additive bands.
    before: Vec<bool>,
    /// Selection change a click makes if no drag follows.
    click: Option<(usize, bool)>,
    /// Latest pointer position, reused while the view scrolls beneath it.
    last: (f32, f32),
    /// Levels are those of keys that come up.
    lift: bool,
}

pub struct Roll {
    notes: Vec<Note>,
    picked: Vec<bool>,
    ticks: u32,
    /// Revision and track the notes came from. None if there are no notes to edit.
    source: Option<(u64, usize)>,
    held: Option<Held>,
    /// The notes with values that the inspector is trying on them.
    cast: Option<spread::Cast>,
    /// Copied notes, and the clips that they lay in.
    clipboard: (Vec<Note>, Deck),
    deck: Deck,
    /// The clip whose note was chosen.
    wanted: Option<u16>,
    /// Note cursor as tick and key, and the corner an extended selection started from.
    pub cursor: (u32, u8),
    anchor: Option<(u32, u8)>,
    /// Where an empty clip opens.
    pub opens: u8,
    start: f64,
    span: f64,
    /// Key at the middle of the view, so resizing the panel keeps it in place.
    middle: f32,
    row: f32,
    rows: fold::Rows,
    /// The note tools and their settings.
    pub tools: tools::Tools,
    pub grid: u32,
    /// Bars and beats where the selected clip lies.
    pub meters: meters::Meters,
    pub snap: bool,
    /// Moves go by whole steps, so notes stay as far beside the grid as they are.
    pub relative: bool,
    pub hold: tools::strokes::Hold,
    /// Time that is marked in the arrangement, on ticks of this clip.
    pub range: Option<(f64, f64)>,
    /// The tempo where the selected clip begins, for what notes do in seconds.
    pub bpm: crate::session::Bpm,
    /// Defaults for new notes.
    pub len: u32,
    pub velocity: u8,
    /// Select instead of draw on empty grid.
    pub select: bool,
    pub help: bool,
    pub audition: bool,
    pub mods: Mods,
    /// Note and zone under the pointer.
    pub hover: Option<(usize, Zone)>,
    /// Tick and key under the pointer.
    pub point: Option<(u32, u8)>,
    /// Playhead, and the part of the sequence the selected clip plays, in ticks.
    pub playhead: Option<f64>,
    pub window: Option<(f64, f64)>,
    /// The part that repeats, in ticks.
    pub turn: Option<(f64, f64)>,
    /// Notes of other clips and later rounds, which cannot be touched here.
    pub around: Vec<tools::Ghost>,
    /// Room for them ahead of the first bar and behind the last one.
    pub sides: (f64, f64),
    /// Where clips lie, if all of them are shown.
    pub parts: Vec<(f64, f64)>,
    /// Groove the selected clip plays with, drawn as guide lines.
    pub groove: Option<Lean>,
    /// The expression lane.
    pub feel: feel::Feel,
    /// For so many pictures more, chosen notes that went out of view come back.
    pub(in crate::studio) seek: u8,
    /// Scroll with playback until the user scrolls elsewhere.
    pub follow: bool,
}
impl Default for Roll {
    fn default() -> Self {
        Self {
            notes: vec![],
            picked: vec![],
            ticks: BAR,
            source: None,
            held: None,
            cast: None,
            clipboard: Default::default(),
            deck: Default::default(),
            wanted: None,
            cursor: (0, 60),
            anchor: None,
            opens: 60,
            start: 0.,
            span: BAR as f64 / (1. - MARGIN),
            middle: 66.,
            row: ROW,
            rows: Default::default(),
            tools: Default::default(),
            grid: STEP,
            meters: Default::default(),
            snap: true,
            relative: false,
            hold: Default::default(),
            range: None,
            bpm: 120.into(),
            len: STEP,
            velocity: 96,
            select: false,
            help: false,
            // Tests must not open a sound card.
            audition: !cfg!(test),
            mods: Mods::default(),
            hover: None,
            point: None,
            playhead: None,
            window: None,
            turn: None,
            around: vec![],
            sides: (0., 0.),
            parts: vec![],
            groove: None,
            feel: Default::default(),
            seek: 0,
            follow: true,
        }
    }
}

/// Order notes by time and key. A selected note replaces an unselected one that
/// starts at the same time on the same key. Notes that meet otherwise merge.
fn settle(mut all: Vec<(Note, bool)>) -> (Vec<Note>, Vec<bool>) {
    all.sort_unstable_by_key(|(n, on)| (order(n), !on, *n));
    all.dedup_by(|(b, second), (a, first)| {
        let same = order(a) == order(b);
        if same && first == second {
            a.len = a.len.max(b.len);
            a.velocity = a.velocity.max(b.velocity);
        }
        same
    });
    all.into_iter().unzip()
}
pub fn plural(n: usize) -> String {
    crate::lang::count(n, "note")
}

// ------------------------------------------------------------ contents and view

impl Roll {
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
    pub fn picked(&self, i: usize) -> bool {
        self.picked.get(i).copied().unwrap_or(false)
    }
    pub fn count(&self) -> usize {
        self.picked.iter().filter(|p| **p).count()
    }
    pub fn first(&self) -> Option<usize> {
        self.picked.iter().position(|p| *p)
    }
    pub fn ready(&self) -> bool {
        self.source.is_some()
    }
    pub fn source(&self) -> Option<(u64, usize)> {
        self.source
    }
    pub fn holding(&self) -> bool {
        self.held.is_some() || self.feel.holding()
    }
    pub fn unload(&mut self) {
        self.source = None;
        self.held = None;
        self.cast = None;
        self.feel.forget();
        self.notes.clear();
        self.picked.clear();
        self.hover = None;
        self.playhead = None;
        self.window = None;
        self.groove = None;
        self.turn = None;
        self.around.clear();
        self.sides = (0., 0.);
        self.parts.clear();
    }
    /// Take the notes of a new revision. On the same track, notes that appear
    /// become the selection, so undo leaves what it restored selected. If none
    /// appear, the selection stays. It also stays beside them if every note that
    /// went was part of it: those were edited together, and some had no change.
    pub fn load(&mut self, source: (u64, usize), notes: Vec<Note>, ticks: u32) {
        let same = self.source.is_some_and(|s| s.1 == source.1);
        self.held = None;
        self.cast = None;
        if !same || notes != self.notes {
            self.feel.forget();
        }
        self.hover = None;
        self.source = Some(source);
        self.ticks = ticks;
        if same {
            if notes != self.notes {
                let mut old = self.notes.iter().zip(&self.picked).peekable();
                let mut went = vec![];
                let kept: Vec<Option<bool>> = notes
                    .iter()
                    .map(|n| {
                        while let Some(o) = old.next_if(|o| order(o.0) < order(n)) {
                            went.push(*o.1);
                        }
                        old.next_if(|o| o.0 == n).map(|o| *o.1)
                    })
                    .collect();
                went.extend(old.map(|o| *o.1));
                let fresh = kept.contains(&None);
                let stay = !fresh || (!went.is_empty() && !went.contains(&false));
                self.picked = kept
                    .iter()
                    .map(|k| k.map_or(fresh, |on| on && stay))
                    .collect();
                self.notes = notes;
            }
            self.cursor.0 = self.cursor.0.min(self.last_line());
            self.clamp();
            self.refold();
        } else {
            self.picked = vec![false; notes.len()];
            self.notes = notes;
            self.anchor = None;
            self.refold();
            self.home();
        }
    }
    /// Take an edit that has been committed as `source`.
    pub fn accept(&mut self, source: (u64, usize), edit: Edit) {
        self.held = None;
        self.cast = None;
        self.hover = None;
        self.source = Some(source);
        self.notes = edit.notes;
        self.picked = edit.picked;
        self.ticks = edit.bars * BAR;
        self.cursor = edit.cursor;
        self.anchor = None;
        self.clamp();
        self.refold();
    }
    /// Show up to four bars around the middle of the notes.
    fn home(&mut self) {
        let mut keys: Vec<u8> = self.notes.iter().map(|n| n.key).collect();
        keys.sort_unstable();
        let key = keys.get(keys.len() / 2).copied();
        let near = |k| i32::from(self.rows.near(k));
        self.middle = self.rows.row(key.map_or_else(|| near(self.opens + 6), i32::from)) as f32;
        self.middle += if key.is_some() { 0.5 } else { 0. };
        self.cursor = (0, key.unwrap_or(self.rows.near(self.opens)));
        self.start = 0.;
        self.span = self.ticks.min(BAR * 4) as f64 / (1. - MARGIN);
    }
    fn longest(&self) -> f64 {
        self.ticks as f64 / (1. - MARGIN)
    }
    fn clamp(&mut self) {
        self.span = self.span.clamp(MIN_SPAN, self.longest());
        let end = self.ticks as f64 - self.span * (1. - MARGIN);
        let (before, behind) = self.sides;
        self.start = self.start.clamp(-before, end.max(0.) + behind);
    }
    /// So many ticks at the start have gone.
    pub fn shift(&mut self, by: u32) {
        self.start = (self.start - by as f64).max(0.);
    }
    /// Look at the part that the clip plays, if that is somewhere else.
    pub fn show_clip(&mut self) {
        let Some((from, to)) = self.window else {
            return;
        };
        if from >= self.start + self.span || to <= self.start {
            self.go_to(from);
        }
    }
    /// Begin the view at a tick, with the note cursor there.
    pub fn go_to(&mut self, tick: f64) {
        let tick = tick.max(0.);
        self.start = tick;
        self.cursor.0 = self
            .meters
            .floor(tick as u32, self.grid)
            .min(self.last_line());
        self.anchor = None;
        self.follow = false;
        self.clamp();
    }
    pub fn frame(&self, area: Area) -> Frame {
        let rows = area.h / self.row;
        let top = (self.middle + rows / 2.).round();
        let all = self.rows.count() as f32;
        Frame {
            area,
            start: self.start,
            span: self.span,
            top: top.clamp(rows.floor().min(all), all) as i32,
            row: self.row,
            rows: self.rows,
            drums: self.drumming(),
        }
    }
    /// Bring the wanted middle back to what a panel of this height can show.
    fn settle_rows(&mut self, area: Area) {
        let half = area.h / self.row / 2.;
        let all = self.rows.count() as f32;
        self.middle = if half >= all / 2. {
            all / 2.
        } else {
            self.middle.clamp(half, all - half)
        };
    }
    pub fn scroll(&mut self, area: Area, ticks: f64, keys: f32) {
        self.start += ticks;
        self.middle += keys;
        self.clamp();
        self.settle_rows(area);
    }
    pub fn span(&self) -> f64 {
        self.span
    }
    pub fn row_height(&self) -> f32 {
        self.row
    }
    /// Change the time scale around the point at `x`.
    pub fn zoom(&mut self, area: Area, factor: f64, x: f32) {
        let at = self.frame(area).tick(x);
        let share = (at - self.start) / self.span;
        self.span *= factor;
        self.span = self.span.clamp(MIN_SPAN, self.longest());
        self.start = at - share * self.span;
        self.clamp();
    }
    /// Change the key height around the row at `y`.
    pub fn stretch(&mut self, area: Area, by: f32, y: f32) {
        let f = self.frame(area);
        let key = f.top as f32 - (y - area.y) / f.row;
        self.row = (self.row + by).clamp(ROWS.0, ROWS.1);
        let half = area.h / self.row / 2.;
        self.middle = key + (y - area.y) / self.row - half;
        self.settle_rows(area);
    }
    /// Show the whole sequence, and every key it uses if the panel allows.
    pub fn fit(&mut self, area: Area) {
        self.start = 0.;
        self.span = self.longest();
        self.fit_rows(area);
    }
    /// Rows as high as fits all notes. Where drums and low notes are too far
    /// apart for that, the active clip is in view.
    pub fn fit_rows(&mut self, area: Area) {
        let ends = |of: Option<u16>| {
            let own = |n: &&Note| of.is_none_or(|l| n.ops.layer == l);
            let keys = || {
                self.notes
                    .iter()
                    .filter(own)
                    .map(|n| self.rows.row(n.key.into()))
            };
            keys().min().zip(keys().max())
        };
        let rows = |(low, high): (i32, i32)| (high - low) as f32 + 3.;
        let all = ends(None);
        let far = all.is_some_and(|a| area.h / rows(a) < ROWS.0);
        let own = far.then(|| ends(Some(self.deck.own))).flatten();
        if let Some((low, high)) = own.or(all) {
            self.row = (area.h / rows((low, high))).clamp(ROWS.0, ROW);
            self.middle = (low as f32 + high as f32 + 1.) / 2.;
        }
        self.settle_rows(area);
    }
    /// Fill the view with the selected notes.
    pub fn show_picked(&mut self, area: Area) {
        let picked = || self.notes.iter().zip(&self.picked).filter(|n| *n.1);
        let from = picked().map(|n| n.0.tick).min();
        let to = picked().map(|n| n.0.tick + n.0.len).max();
        let low = picked().map(|n| n.0.key).min();
        let high = picked().map(|n| n.0.key).max();
        let (Some((from, to)), Some((low, high))) = (from.zip(to), low.zip(high)) else {
            return;
        };
        let len = (to - from) as f64;
        self.span = (len * 1.1).clamp(MIN_SPAN, self.longest());
        self.start = from as f64 - (self.span - len) / 2.;
        let (low, high) = (self.rows.row(low.into()), self.rows.row(high.into()));
        self.row = (area.h / ((high - low) as f32 + 3.)).clamp(ROWS.0, ROWS.1);
        self.middle = (low as f32 + high as f32 + 1.) / 2.;
        self.follow = false;
        self.clamp();
        self.settle_rows(area);
    }
    /// First bar in view.
    pub fn bar(&self) -> u32 {
        let at = (self.start + self.span * 0.01).max(0.) as u32;
        self.meters.count(at.min(self.ticks - 1)).0 - 1
    }
    /// Bars of the song under the sequence, whatever its own are.
    pub fn bars(&self) -> u32 {
        self.meters.count(self.ticks - 1).0
    }
    /// Scroll to a bar and put the note cursor on it.
    pub fn show_bar(&mut self, bar: u32) {
        let bar = bar.min(self.bars() - 1);
        let at = self.meters.start(bar.into(), 0) as u32;
        let long = self.meters.sizes(at).0;
        self.span = self.span.min(long as f64 / (1. - MARGIN));
        self.start = at as f64;
        self.cursor.0 = at;
        self.anchor = None;
        self.follow = false;
        self.clamp();
    }
    /// Lowest key of the octave at the middle of the view.
    pub fn octave(&self) -> u8 {
        self.rows.key(self.middle as i32).clamp(0, 127) as u8 / 12 * 12
    }
    pub fn show_octave(&mut self, low: u8) {
        self.middle = (self.rows.row(low.min(120).into()) + self.rows.row(low.min(120) as i32 + 12))
            as f32
            / 2.;
        self.cursor.1 = self.rows.near((low + self.cursor.1 % 12).min(127));
    }
    fn reveal(&mut self, area: Area) {
        let row = self.rows.row(self.cursor.1.into());
        let (tick, key) = (self.cursor.0 as f64, row as f32);
        let step = (self.grid as f64).min(self.span / 2.);
        if tick < self.start {
            self.start = tick - step.min(self.span * 0.1);
        } else if tick + step > self.start + self.span {
            self.start = tick + step - self.span * 0.95;
        } else {
            self.reveal_key(area, key);
            return;
        }
        self.follow = false;
        self.clamp();
        self.reveal_key(area, key);
    }
    fn reveal_key(&mut self, area: Area, key: f32) {
        let f = self.frame(area);
        let rows = (area.h / self.row).floor();
        let (top, low) = (f.top as f32, f.top as f32 - rows);
        if key + 1. > top {
            self.middle += key + 1. - top;
        } else if key < low {
            self.middle -= low - key;
        }
        self.settle_rows(area);
    }
    /// Keep a moving playhead in view, a page at a time or in the middle.
    pub fn chase(&mut self, how: super::settings::Follow) {
        use super::settings::Follow;
        let Some(at) = self.playhead.filter(|_| self.follow && self.held.is_none()) else {
            return;
        };
        if how == Follow::Off {
            return;
        }
        if how == Follow::Smooth {
            self.start = at - self.span / 2.;
            self.clamp();
        } else if at < self.start || at >= self.start + self.span {
            self.start = at;
            self.clamp();
        }
    }
    /// Select one note, as the event tools on F4 do.
    pub fn choose(&mut self, i: usize) {
        if let Some(n) = self.notes.get(i) {
            self.cursor = (n.tick, n.key);
            self.middle = self.rows.row(n.key.into()) as f32 + 0.5;
            if (n.tick as f64) < self.start || n.tick as f64 >= self.start + self.span {
                self.start = self.meters.floor(n.tick, self.meters.sizes(n.tick).0) as f64;
                self.clamp();
            }
            self.only(i);
        }
    }
    pub fn only(&mut self, i: usize) {
        self.picked.fill(false);
        self.picked[i] = true;
        self.anchor = None;
        self.wanted = Some(self.notes[i].ops.layer);
    }
}

// ---------------------------------------------------------- snapping and hits

impl Roll {
    fn step(&self) -> u32 {
        self.grid.clamp(1, BAR)
    }
    /// Last grid line that can start a note.
    fn last_line(&self) -> u32 {
        self.meters.floor(self.ticks - 1, self.step())
    }
    /// Nearest grid line, or nearest tick without snapping.
    fn near(&self, tick: f64) -> i64 {
        if self.snap && !self.mods.fine() {
            self.held(tick, self.meters.near(tick, self.step()))
        } else {
            tick.round() as i64
        }
    }
    /// Where something at `from` goes that is dragged to a place.
    fn near_from(&self, from: u32, to: f64) -> i64 {
        if !self.relative || !self.snap || self.mods.fine() {
            return self.near(to);
        }
        let step = self.step() as f64;
        let steps = ((to - from as f64) / step).round();
        // Not ahead of the first tick, by whole steps.
        let steps = steps.max(-(from as f64 / step).floor());
        from as i64 + (steps * step) as i64
    }
    /// Topmost note under a point. Selected notes lie on top.
    pub fn touch(&self, f: &Frame, x: f32, y: f32) -> Option<(usize, Zone)> {
        let key = f.key(y);
        let hits = f.drums || !self.deck.lanes.is_empty();
        let last = f.tick(x + if hits { f.radius() } else { 1. });
        let end = self.notes.partition_point(|n| n.tick as f64 <= last);
        let under = |i: &usize| {
            let n = &self.notes[*i];
            n.key as i32 == key && {
                let (left, w) = f.bar(n);
                x >= left && x < left + w
            }
        };
        let hits = || (0..end).rev().filter(under);
        let own = |i: &usize| self.notes[*i].ops.layer == self.deck.own;
        let best = |i: &usize| (!self.picked[*i], !own(i));
        let i = hits().min_by_key(best)?;
        if f.is_hit(&self.notes[i]) {
            return Some((i, Zone::Body));
        }
        let (left, w) = f.bar(&self.notes[i]);
        // Narrow notes keep a body to grab, and lengthen from the right.
        let (start, stop) = if w < 14. {
            (0., if w < 5. { 0. } else { w / 3. })
        } else {
            ((w / 4.).min(8.), (w / 4.).min(8.))
        };
        let zone = if x < left + start {
            Zone::Start
        } else if x >= left + w - stop {
            Zone::End
        } else {
            Zone::Body
        };
        Some((i, zone))
    }
    /// Note whose velocity bar is nearest to `x`. Selected notes win in a chord.
    fn bar_at(&self, f: &Frame, x: f32) -> Option<usize> {
        let (from, to) = (f.tick(x - REACH), f.tick(x + REACH));
        let a = self.notes.partition_point(|n| (n.tick as f64) < from);
        let b = self.notes.partition_point(|n| n.tick as f64 <= to);
        let far = |i: &usize| {
            let away = (f.x(self.notes[*i].tick as f64) - x).abs();
            ((away * 16.) as i32, !self.picked[*i])
        };
        (a..b).min_by_key(far)
    }
    /// Note `i` with the running gesture applied.
    pub fn shown(&self, i: usize) -> Note {
        if let Some(n) = self.cast_note(i) {
            return n;
        }
        let mut n = self.notes[i];
        let Some(h) = &self.held else { return n };
        let on = self.picked[i];
        match &h.gesture {
            Gesture::Move {
                ticks,
                keys,
                steps,
                hits,
                ..
            } if on => {
                n.key = match steps {
                    true => self.raised(&n, *keys, 0, *hits),
                    false => self.raised(&n, 0, *keys, *hits),
                };
                n.tick = (n.tick as i64 + ticks) as u32;
            }
            Gesture::Size {
                zone, ticks, floor, ..
            } if on => {
                let floor = (*floor).min(n.len) as i64;
                let end = (n.tick + n.len) as i64;
                if *zone == Zone::Start {
                    let tick = (n.tick as i64 + ticks).clamp(0, end - floor);
                    n.tick = tick as u32;
                    n.len = (end - tick) as u32;
                } else {
                    let room = (self.ticks - n.tick) as i64;
                    n.len = (n.len as i64 + ticks).clamp(floor, room) as u32;
                }
            }
            Gesture::Nudge {
                ticks,
                keys,
                len,
                floor,
                velocity,
                steps,
                lift,
                hits,
            } if on => {
                n.key = self.raised(&n, *steps, *keys, *hits);
                n.tick = (n.tick as i64 + ticks) as u32;
                if *len != 0 {
                    let floor = (*floor).min(n.len) as i64;
                    let room = (self.ticks - n.tick) as i64;
                    n.len = (n.len as i64 + len).clamp(floor, room) as u32;
                }
                n.velocity = loud(n.velocity as i32 + velocity);
                if *lift != 0 {
                    let from = level_of(&n, true);
                    put_level(&mut n, true, from as i32 + lift);
                }
            }
            Gesture::Tool(drag) => drag.shape(self, i, &mut n),
            Gesture::Scale { from, to } if on => {
                let v = level_of(&n, h.lift) as f32 * *to as f32 / *from as f32;
                put_level(&mut n, h.lift, v.round() as i32);
            }
            Gesture::Line {
                from,
                to,
                held,
                open,
                flat,
            } if h.moved || held.is_some() => {
                let (a, b) = (from.0.min(to.0), from.0.max(to.0));
                let tick = n.tick as f64;
                if open[i] && (*held == Some(n.tick) || (a..=b).contains(&tick)) {
                    let share = if *flat || from.0 == to.0 {
                        1.
                    } else {
                        ((tick - from.0) / (to.0 - from.0)).clamp(0., 1.)
                    };
                    let v = from.1 as f64 + (to.1 - from.1) as f64 * share;
                    put_level(&mut n, h.lift, v.round() as i32);
                }
            }
            _ => {}
        }
        n
    }
    /// The note being drawn.
    pub fn ghost(&self) -> Option<Note> {
        match &self.held.as_ref()?.gesture {
            Gesture::Draw { note, .. } => Some(*note),
            _ => None,
        }
    }
    /// Whether the levels that are being changed are those of keys coming up.
    pub fn lifting(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.lift)
    }
    /// Velocity line being drawn, as its two ends in ticks and velocity.
    pub fn line(&self) -> Option<((f64, i32), (f64, i32))> {
        match &self.held.as_ref()?.gesture {
            Gesture::Line {
                from,
                to,
                flat: false,
                ..
            } => Some((*from, *to)),
            _ => None,
        }
    }
    /// Note the running gesture is about, or the one under the pointer.
    pub fn focus(&self) -> Option<Note> {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Draw { note, .. }) => Some(*note),
            Some(Gesture::Move { at, .. } | Gesture::Size { at, .. }) => Some(self.shown(*at)),
            Some(Gesture::Scale { .. } | Gesture::Line { .. } | Gesture::Tool(_)) => {
                let changed = |i: &usize| self.shown(*i) != self.notes[*i];
                (0..self.notes.len()).rfind(changed).map(|i| self.shown(i))
            }
            Some(Gesture::Nudge { .. }) => self.first().map(|i| self.shown(i)),
            Some(_) => None,
            None => self.hover.map(|h| self.notes[h.0]),
        }
    }
    /// Selection rectangle in ticks and keys, both ends included.
    pub fn band(&self) -> Option<((f64, f64), (i32, i32))> {
        let h = self.held.as_ref()?;
        let Gesture::Band { to, .. } = h.gesture else {
            return None;
        };
        let (a, b) = (h.from, to);
        (h.moved).then(|| ((a.0.min(b.0), a.0.max(b.0)), (a.1.min(b.1), a.1.max(b.1))))
    }
    /// Key that should sound for the running gesture.
    pub fn sounding(&self) -> Option<u8> {
        self.at_hand().map(|k| self.deck.real(k))
    }
    fn at_hand(&self) -> Option<u8> {
        match &self.held.as_ref()?.gesture {
            Gesture::Draw { note, .. } => Some(note.key),
            Gesture::Move { at, .. } => Some(self.shown(*at).key),
            Gesture::Keys { key } => Some(*key),
            Gesture::Tool(Drag::Stamp { notes, .. }) => notes.first().map(|n| n.key),
            Gesture::Tool(Drag::Spray { notes, .. }) => notes.last().map(|n| n.key),
            _ => None,
        }
    }
    pub fn pointer(&self, part: Part) -> Pointer {
        let resting = match part {
            Part::Grid => match self.hover {
                _ if self.tools.tool != tools::Tool::Plain && !self.mods.ctrl => Pointer::Draw,
                _ if self.mods.add() && self.hover.is_none() => Pointer::Arrow,
                Some((_, Zone::Body)) => Pointer::Move,
                Some(_) => Pointer::Resize,
                None if self.select => Pointer::Arrow,
                None => Pointer::Draw,
            },
            Part::Velocity | Part::Release => Pointer::Level,
            Part::Ruler | Part::Feel => Pointer::Draw,
            _ => Pointer::Hand,
        };
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Draw { .. } | Gesture::Tool(_)) => Pointer::Draw,
            Some(Gesture::Move { .. }) => Pointer::Move,
            Some(Gesture::Size { .. }) => Pointer::Resize,
            Some(Gesture::Scale { .. } | Gesture::Line { .. }) => Pointer::Level,
            Some(Gesture::Band { .. }) => Pointer::Arrow,
            Some(Gesture::Keys { .. } | Gesture::Time(_) | Gesture::Pitch(_)) => Pointer::Hand,
            Some(Gesture::Nudge { .. }) | None => resting,
        }
    }
    /// Follow the pointer while no button is down.
    pub fn look(&mut self, area: Area, x: f32, y: f32) {
        let f = self.frame(area);
        self.hover = self.touch(&f, x, y);
        let tick = f.tick(x).clamp(0., (self.ticks - 1) as f64) as u32;
        self.point = Some((tick, self.rows.within(f.key(y))));
    }
}

// ------------------------------------------------------------------- gestures

impl Roll {
    /// Begin a gesture. `area` is the rectangle of the part under the pointer,
    /// and `grid` that of the note grid, which owns the time axis.
    pub fn press(&mut self, part: Part, area: Area, grid: Area, x: f32, y: f32) {
        self.held = None;
        if part == Part::Feel {
            return self.feel_press(area, grid, x, y);
        }
        if part == Part::Grid && self.pen_in_hand() && !self.mods.ctrl {
            return self.over_press(grid, x, y);
        }
        let f = self.frame(grid);
        let before = self.picked.clone();
        let at = (f.tick(x), f.key(y));
        let mut click = None;
        let gesture = match part {
            Part::Grid if self.tools.tool != tools::Tool::Plain && !self.mods.ctrl => {
                match self.tool_press(&f, x, y) {
                    Some(drag) => Gesture::Tool(drag),
                    None => return,
                }
            }
            Part::Velocity | Part::Release if self.tools.brush => {
                let v = velocity_at(&area, y);
                Gesture::Tool(self.brush_press(&f, x, v, part == Part::Release))
            }
            Part::Grid => match self.touch(&f, x, y) {
                Some((i, zone)) => {
                    if self.mods.add() {
                        // A click on a selected note removes it. A drag keeps it.
                        click = self.picked[i].then_some((i, true));
                        self.picked[i] = true;
                    } else if self.picked[i] {
                        click = Some((i, false));
                    } else {
                        self.only(i);
                    }
                    let n = self.notes[i];
                    self.cursor = (n.tick, n.key);
                    self.anchor = None;
                    self.wanted = Some(n.ops.layer);
                    match zone {
                        Zone::Body => Gesture::Move {
                            at: i,
                            ticks: 0,
                            keys: 0,
                            steps: self.guide(n.tick).is_some() && !is_hit(&n),
                            hits: is_hit(&n),
                        },
                        zone => Gesture::Size {
                            at: i,
                            zone,
                            ticks: 0,
                            floor: SHORTEST,
                        },
                    }
                }
                None if self.select || self.mods.add() => {
                    let add = self.mods.add();
                    if !add {
                        self.picked.fill(false);
                        self.place(at);
                    }
                    Gesture::Band { to: at, add }
                }
                None => {
                    if at.0 < 0. || at.0 >= self.ticks as f64 || !self.rows.holds(at.1) {
                        return;
                    }
                    self.picked.fill(false);
                    self.anchor = None;
                    let step = self.step();
                    let tick = if self.snap && !self.mods.fine() {
                        self.meters.floor(at.0 as u32, step)
                    } else {
                        at.0 as u32
                    };
                    let key = self.fitting(at.1 as u8, tick);
                    let Ok(ops) = self.blank(key) else { return };
                    self.wanted = Some(ops.layer);
                    self.cursor = (tick, key);
                    let last = self.ticks - tick;
                    Gesture::Draw {
                        note: Note {
                            tick,
                            key,
                            len: self.len.min(last),
                            velocity: self.velocity,
                            expression: Default::default(),
                            ops,
                        },
                        cell: (tick, (tick + step).min(self.ticks)),
                    }
                }
            },
            Part::Velocity | Part::Release => {
                let v = velocity_at(&area, y);
                let hit = self.bar_at(&f, x);
                let many = self.count() > 1;
                if many && !self.mods.add() && hit.is_some_and(|i| self.picked[i]) {
                    let from = level_of(&self.notes[hit.unwrap()], part == Part::Release);
                    Gesture::Scale {
                        from,
                        to: from as i32,
                    }
                } else {
                    let open = self.unshielded();
                    Gesture::Line {
                        from: (at.0, v),
                        to: (at.0, v),
                        held: hit.filter(|i| open[*i]).map(|i| self.notes[i].tick),
                        open,
                        flat: true,
                    }
                }
            }
            Part::Keys => {
                let key = self.rows.within(at.1);
                // A drum is heard on its own track.
                self.wanted = self.blank(key).ok().map(|o| o.layer);
                Gesture::Keys { key }
            }
            Part::TimeBar => {
                // A press beside the thumb brings it to the pointer.
                let (l, r) = self.time_thumb();
                let share = (x - area.x) as f64 / area.w.max(1.) as f64;
                if !(l..=r).contains(&share) {
                    self.start = share * self.longest() - self.span / 2.;
                    self.clamp();
                }
                self.follow = false;
                Gesture::Time(self.start)
            }
            Part::PitchBar => {
                self.settle_rows(area);
                let (t, b) = self.pitch_thumb(area);
                let share = (y - area.y) / area.h.max(1.);
                if !(t..=b).contains(&share) {
                    self.middle = (1. - share) * self.rows.count() as f32;
                    self.settle_rows(area);
                }
                Gesture::Pitch(self.middle)
            }
            Part::Ruler | Part::Keyboard | Part::Feel | Part::Do(_) => return,
            Part::Panel | Part::Tools(_) | Part::RowMute(_) => return,
        };
        self.held = Some(Held {
            gesture,
            at: (x, y),
            from: at,
            moved: false,
            before,
            click,
            last: (x, y),
            lift: part == Part::Release,
        });
    }
    fn place(&mut self, at: (f64, i32)) {
        let tick = at.0.clamp(0., (self.ticks - 1) as f64) as u32;
        self.cursor = (self.meters.floor(tick, self.step()), self.rows.within(at.1));
        self.anchor = None;
    }
    /// Notes a velocity line may change: the selected ones if there are
    /// several, or else all but unselected notes that share their start with
    /// the selected one. A note that was just drawn is selected too.
    fn unshielded(&self) -> Vec<bool> {
        if self.count() > 1 {
            return self.picked.clone();
        }
        let mut open = vec![true; self.notes.len()];
        let mut a = 0;
        while a < self.notes.len() {
            let tick = self.notes[a].tick;
            let b = a + self.notes[a..].partition_point(|n| n.tick == tick);
            if self.picked[a..b].contains(&true) {
                open[a..b].copy_from_slice(&self.picked[a..b]);
            }
            a = b;
        }
        open
    }
    /// Room for the selection as (earlier, later, lower, higher).
    fn room(&self, hits: bool) -> Option<(i64, i64, i32, i32)> {
        let mut out: Option<(i64, i64, i32, i32)> = None;
        for (n, _) in self.notes.iter().zip(&self.picked).filter(|p| *p.1) {
            let (a, b) = (n.tick as i64, (self.ticks - n.tick - n.len) as i64);
            let (l, h) = self.headroom(n, hits);
            let o = out.unwrap_or((a, b, l, h));
            out = Some((o.0.min(a), o.1.min(b), o.2.min(l), o.3.min(h)));
        }
        out
    }
    pub fn motion(&mut self, area: Area, grid: Area, x: f32, y: f32) {
        if self.feel.holding() {
            return self.feel_motion(area, grid, x, y);
        }
        let f = self.frame(grid);
        let Some(mut h) = self.held.take() else {
            return;
        };
        h.last = (x, y);
        let (dx, dy) = (x - h.at.0, y - h.at.1);
        h.moved |= dx.abs() >= SLACK || dy.abs() >= SLACK;
        if !h.moved && !matches!(h.gesture, Gesture::Keys { .. }) {
            self.held = Some(h);
            return;
        }
        let (tick, key) = (f.tick(x), f.key(y));
        let snaps = self.snap && !self.mods.fine();
        match &mut h.gesture {
            Gesture::Draw { note, cell } => {
                let at = tick.clamp(0., self.ticks as f64 - 1.);
                let (a, b) = if snaps {
                    let (at, step) = (at as u32, self.step());
                    (self.meters.floor(at, step), self.meters.after(at, step))
                } else {
                    (at as u32, at as u32 + 1)
                };
                // Without snapping, the pressed point is one end of the note.
                let (first, last) = if snaps {
                    (cell.0, cell.1)
                } else {
                    (cell.0, cell.0 + SHORTEST)
                };
                note.tick = a.min(first);
                note.len = b.max(last).min(self.ticks) - note.tick;
            }
            Gesture::Move {
                at,
                ticks,
                keys,
                steps,
                hits,
            } => {
                let n = self.notes[*at];
                // A mostly vertical drag leaves off-grid notes in time.
                let still = snaps && (x - f.x(h.from.0)).abs() < SLACK + 1.;
                let want = if still {
                    0
                } else {
                    self.near_from(n.tick, n.tick as f64 + tick - h.from.0) - n.tick as i64
                };
                if let Some((back, on, low, high)) = self.room(*hits) {
                    *ticks = want.clamp(-back, on);
                    *keys = match self.key_at(n.tick).filter(|_| *steps) {
                        Some(k) => {
                            let by = k.index(key) - k.index(h.from.1);
                            self.steps_within(by, 0)
                        }
                        None => (key - h.from.1).clamp(-low, high),
                    };
                }
            }
            Gesture::Size {
                at,
                zone,
                ticks,
                floor,
            } => {
                let n = self.notes[*at];
                let edge = n.tick + if *zone == Zone::End { n.len } else { 0 };
                *ticks = self.near_from(edge, edge as f64 + tick - h.from.0) - edge as i64;
                *floor = if snaps { self.step() } else { SHORTEST };
            }
            Gesture::Band { to, add } => {
                *to = (tick, key);
                let (a, b) = (h.from.0.min(tick), h.from.0.max(tick));
                let (low, high) = (h.from.1.min(key), h.from.1.max(key));
                for (i, n) in self.notes.iter().enumerate() {
                    let inside = (low..=high).contains(&(n.key as i32))
                        && (n.tick as f64) < b
                        && (n.tick + n.len) as f64 > a;
                    self.picked[i] = inside || (*add && h.before[i]);
                }
            }
            Gesture::Scale { from, to } => {
                let per = (area.h - 4.).max(1.) / 127.;
                *to = (*from as i32 - (dy / per).round() as i32).clamp(1, 127);
            }
            Gesture::Line {
                from,
                to,
                held,
                open,
                flat,
            } => {
                *to = (tick, velocity_at(&area, y));
                let (a, b) = (from.0.min(tick), from.0.max(tick));
                let i = self.notes.partition_point(|n| (n.tick as f64) < a);
                let mut only = *held;
                *flat = self.notes[i..]
                    .iter()
                    .zip(&open[i..])
                    .take_while(|(n, _)| n.tick as f64 <= b)
                    .filter(|p| *p.1)
                    .all(|(n, _)| *only.get_or_insert(n.tick) == n.tick);
            }
            Gesture::Keys { key: now } => *now = self.rows.within(key),
            Gesture::Time(from) => {
                self.start = *from + dx as f64 / area.w.max(1.) as f64 * self.longest();
                self.clamp();
            }
            Gesture::Pitch(from) => {
                self.middle = *from - dy / area.h.max(1.) * self.rows.count() as f32;
                self.settle_rows(area);
            }
            Gesture::Tool(drag) => self.tool_motion(drag, &f, &area, h.from, (x, y)),
            Gesture::Nudge { .. } => {}
        }
        self.held = Some(h);
    }
    /// Scroll while a drag waits beyond the edge of the grid. Returns whether
    /// more scrolling is due.
    pub fn drift(&mut self, area: Area, grid: Area, seconds: f32) -> bool {
        let Some(h) = &self.held else { return false };
        let (wide, tall) = match h.gesture {
            Gesture::Draw { .. } | Gesture::Size { .. } | Gesture::Line { .. } => (true, false),
            Gesture::Move { .. } | Gesture::Band { .. } => (true, true),
            Gesture::Tool(_) => (true, false),
            _ => return false,
        };
        let (x, y) = h.last;
        let over = |v: f32, a: f32, b: f32| (v - b).clamp(0., 60.) - (a - v).clamp(0., 60.);
        let dx = over(x, grid.x, grid.x + grid.w) * f32::from(wide);
        let dy = over(y, grid.y, grid.y + grid.h) * f32::from(tall);
        if !h.moved || (dx == 0. && dy == 0.) {
            return false;
        }
        let ticks = (dx * seconds * 24. / grid.w.max(1.)) as f64 * self.span;
        self.scroll(grid, ticks, -dy * seconds * 6. / self.row);
        self.follow = false;
        self.motion(area, grid, x, y);
        true
    }
    /// Repeat the last motion after a modifier changed.
    pub fn again(&mut self, area: Area, grid: Area) {
        if let Some((x, y)) = self.held.as_ref().filter(|h| h.moved).map(|h| h.last) {
            self.motion(area, grid, x, y);
        }
    }
    /// Drop the running gesture and restore the selection. False if there was none.
    pub fn cancel(&mut self) -> bool {
        if self.feel_cancel() {
            return true;
        }
        let Some(h) = self.held.take() else {
            return false;
        };
        self.picked = h.before;
        true
    }
    /// End the gesture. Returns a change only if any note differs.
    pub fn release(&mut self) -> Option<Edit> {
        if self.feel.holding() {
            return self.feel_release();
        }
        let h = self.held.as_ref()?;
        let shift = |edit: Edit, roll: &Self, i: usize| {
            let n = roll.shown(i);
            Edit {
                cursor: (n.tick, n.key),
                ..edit
            }
        };
        let edit = match &h.gesture {
            Gesture::Draw { note, .. } => {
                let mut all: Vec<_> = self.notes.iter().map(|n| (*n, false)).collect();
                all.push((*note, true));
                let cursor = (note.tick, note.key);
                Some(Edit {
                    cursor,
                    ..self.edit(all, "Note added")
                })
            }
            _ if !h.moved && h.click.is_some() => None,
            Gesture::Move { at, .. } => Some(shift(self.bake("Moved"), self, *at)),
            Gesture::Size { at, .. } => Some(shift(self.bake("Resized"), self, *at)),
            Gesture::Scale { .. } | Gesture::Line { .. } => Some(self.bake(match h.lift {
                true => "Release velocity set for",
                false => "Velocity set for",
            })),
            Gesture::Tool(drag) => self.tool_edit(drag, h.moved),
            Gesture::Nudge { .. } => {
                // The cursor stays on the note it was on.
                let on = self.at(self.cursor).filter(|i| self.picked[*i]);
                let edit = self.bake("Changed");
                Some(match on {
                    Some(i) => shift(edit, self, i),
                    None => edit,
                })
            }
            _ => None,
        };
        let h = self.held.take().unwrap();
        if let (Some((i, off)), false) = (h.click, h.moved) {
            if off {
                self.picked[i] = false;
            } else {
                self.only(i);
            }
        }
        edit.filter(|e| e.notes != self.notes)
    }
    /// All notes with the running gesture applied.
    fn bake(&self, verb: &str) -> Edit {
        let all: Vec<_> = (0..self.notes.len())
            .map(|i| (self.shown(i), self.picked[i]))
            .collect();
        let changed = all.iter().zip(&self.notes).filter(|(a, b)| a.0 != **b);
        let label = told!("{verb} {plural}", verb = known(verb), plural = plural(changed.count()));
        self.edit(all, &label)
    }
    fn edit(&self, mut all: Vec<(Note, bool)>, label: &str) -> Edit {
        self.number(&mut all);
        let end = all.iter().map(|(n, _)| n.tick + n.len).max().unwrap_or(0);
        let (notes, picked) = settle(all);
        Edit {
            notes,
            picked,
            bars: end.max(self.ticks).div_ceil(BAR),
            cursor: self.cursor,
            label: label.into(),
        }
    }
    /// Visible share of the sequence, for the scroll bar.
    pub fn time_thumb(&self) -> (f64, f64) {
        let all = self.longest();
        (self.start / all, (self.start + self.span) / all)
    }
    /// Visible share of all 128 keys, from the top.
    pub fn pitch_thumb(&self, area: Area) -> (f32, f32) {
        let f = self.frame(area);
        let all = self.rows.count() as f32;
        let top = 1. - f.top as f32 / all;
        (top, (top + area.h / self.row / all).min(1.))
    }
}

// ------------------------------------------------------------------- commands

impl Roll {
    /// Notes starting exactly at a position. Several clips may have one there.
    fn all_at(&self, at: (u32, u8)) -> std::ops::Range<usize> {
        let from = self.notes.partition_point(|n| (n.tick, n.key) < at);
        let same = self.notes[from..].iter();
        from..from + same.take_while(|n| (n.tick, n.key) == at).count()
    }
    /// One of them: a selected one, or else that of the active clip.
    fn at(&self, at: (u32, u8)) -> Option<usize> {
        let own = |i: &usize| self.notes[*i].ops.layer != self.deck.own;
        self.all_at(at).min_by_key(|i| (!self.picked[*i], own(i)))
    }
    /// Note at the cursor, or the latest one still sounding there.
    pub(super) fn beneath(&self) -> Option<usize> {
        let (tick, key) = self.cursor;
        self.at(self.cursor).or_else(|| {
            let end = self.notes.partition_point(|n| n.tick <= tick);
            (0..end).rev().find(|i| {
                self.notes[*i].key == key && self.notes[*i].tick + self.notes[*i].len > tick
            })
        })
    }
    /// Edits act on the selection, or on the note at the cursor.
    fn aim(&mut self) -> Result<()> {
        if self.first().is_none() {
            let i = self
                .beneath()
                .context("Select a note first   •   Tab selects the next one")?;
            self.only(i);
        }
        Ok(())
    }
    fn walk(&mut self, dt: i8, dk: i8) {
        let step = self.step();
        let t = self.cursor.0;
        // From between lines, the first step lands on the next line.
        let t = match dt {
            0 => t,
            d if d > 0 => (0..d).fold(t, |t, _| self.meters.after(t, step)),
            d => (d..0).fold(t, |t, _| self.meters.floor(t.saturating_sub(1), step)),
        };
        self.cursor.0 = t.min(self.last_line());
        self.cursor.1 = self.walked(dk);
    }
    fn seek(&mut self, d: i8, add: bool) -> Option<usize> {
        let at = |i: usize| (self.notes[i].tick, self.notes[i].key);
        let here = self.all_at(self.cursor);
        let i = match (d > 0, here.clone().rfind(|i| self.picked[*i])) {
            _ if here.is_empty() && d > 0 => here.start,
            _ if here.is_empty() => here.start.checked_sub(1)?,
            (true, last) => last.map_or(here.start, |i| i + 1),
            (false, None) => here.end - 1,
            (false, _) => here
                .clone()
                .find(|i| self.picked[*i])
                .and_then(|i| i.checked_sub(1))?,
        };
        if i >= self.notes.len() {
            return None;
        }
        self.cursor = at(i);
        if add {
            self.picked[i] = true;
            self.anchor = None;
            self.wanted = Some(self.notes[i].ops.layer);
        } else {
            self.only(i);
        }
        Some(i)
    }
    /// Copies of the selection, moved so the earliest starts at zero.
    fn lifted(&self) -> Vec<Note> {
        let first = self.first().map_or(0, |i| self.notes[i].tick);
        self.notes
            .iter()
            .zip(&self.picked)
            .filter(|p| *p.1)
            .map(|(n, _)| Note {
                tick: n.tick - first,
                ..*n
            })
            .collect()
    }
    fn paste(&self, block: &[Note], at: u32, verb: &str) -> Result<Edit> {
        if block.iter().any(|n| n.ops.layer == 0) {
            self.open()?;
        }
        let end = block.iter().map(|n| n.tick + n.len).max().unwrap_or(0);
        ensure!(
            at + end <= MAX_BARS * BAR,
            "The copy would pass the longest sequence of {MAX_BARS} bars",
            MAX_BARS);
        ensure!(
            self.notes.len() + block.len() <= self.most(),
            "This sequence is full"
        );
        let mut all: Vec<_> = self.notes.iter().map(|n| (*n, false)).collect();
        all.extend(block.iter().map(|n| {
            let tick = n.tick + at;
            (Note { tick, ..*n }, true)
        }));
        let mut edit = self.edit(all, &told!("{verb} {plural}", verb = known(verb), plural = plural(block.len())));
        if edit.bars * BAR > self.ticks {
            edit.label += &told!("   •   Sequence is now {bars} bars long", bars = edit.bars);
        }
        edit.cursor = (at, block.first().map_or(self.cursor.1, |n| n.key));
        Ok(edit)
    }
    fn without(&self) -> Edit {
        let keep = |(n, on): (&Note, &bool)| (!on).then_some((*n, false));
        let all = self.notes.iter().zip(&self.picked).filter_map(keep);
        self.edit(all.collect(), &told!("Deleted {plural}", plural = plural(self.count())))
    }
    /// Delete one note and leave the selection of the others alone.
    pub fn erase(&self, i: usize) -> Edit {
        let all = (0..self.notes.len()).filter(|k| *k != i);
        let all = all.map(|k| (self.notes[k], self.picked[k])).collect();
        self.edit(all, "Deleted 1 note")
    }
    fn nudge(&mut self, ticks: i64, keys: i32, len: i64, floor: u32, velocity: i32) -> Result<()> {
        let before = self.picked.clone();
        self.aim()?;
        let hits = self.only_hits();
        let (back, on, low, high) = self.room(hits).context("Select a note first")?;
        let h = self.held.get_or_insert(Held {
            gesture: Gesture::Nudge {
                ticks: 0,
                keys: 0,
                len: 0,
                floor,
                velocity: 0,
                steps: 0,
                lift: 0,
                hits,
            },
            at: (0., 0.),
            from: (0., 0),
            moved: true,
            before,
            click: None,
            last: (0., 0.),
            lift: false,
        });
        if let Gesture::Nudge {
            ticks: t,
            keys: k,
            len: l,
            floor: f,
            velocity: v,
            ..
        } = &mut h.gesture
        {
            *t = (*t + ticks).clamp(-back, on);
            // Octaves stop short of the limit rather than change the interval.
            if (-low..=high).contains(&(*k + keys)) {
                *k += keys;
            }
            *l = (*l + len).clamp(-(self.ticks as i64), self.ticks as i64);
            if len != 0 {
                *f = floor;
            }
            *v = (*v + velocity).clamp(-126, 126);
        }
        Ok(())
    }
    /// Give every selected note what the first one gets.
    fn operate(&self, change: Change) -> Result<Edit> {
        let first = self.first().context("Select a note first")?;
        let mut ops = self.notes[first].ops;
        change.apply(&mut ops)?;
        let all = self.notes.iter().zip(&self.picked).map(|(n, on)| {
            let mut n = *n;
            if *on {
                match change {
                    // The other operators of each note stay its own.
                    Change::Mute => n.ops.mute = ops.mute,
                    Change::Chance(_) => n.ops.chance = ops.chance,
                    Change::When(_) => n.ops.occurrence = ops.occurrence,
                    Change::Loop(_) | Change::Turn(_) => {
                        (n.ops.cycles, n.ops.mask) = (ops.cycles, ops.mask)
                    }
                    Change::Repeats(_) => n.ops.repeats = ops.repeats,
                    Change::Timing(_) => n.ops.curve = ops.curve,
                    Change::Loudness(_) => n.ops.ramp = ops.ramp,
                    Change::Clear => {
                        let layer = n.ops.layer;
                        n.ops = ops;
                        n.ops.layer = layer;
                    }
                }
            }
            (n, *on)
        });
        let what = match ops.summary() {
            s if s.is_empty() => say("Always plays").into(),
            s => s,
        };
        let label = told!("{plural}   •   {what}", plural = plural(self.count()), what);
        Ok(self.edit(all.collect(), &label))
    }
    /// Run a command. Held steps build a gesture that `release` finishes.
    pub fn key(&mut self, k: Key, area: Area) -> Result<Option<Edit>> {
        let step = self.step() as i64;
        match k {
            Key::Feel(way) => return self.feel_key(way),
            Key::Desk(act, d) => return self.tool_key(act, d, area),
            Key::Cursor(dt, dk) => {
                self.anchor = None;
                self.walk(dt, dk);
                self.reveal(area);
            }
            Key::Extend(dt, dk) => {
                let from = *self.anchor.get_or_insert(self.cursor);
                self.walk(dt, dk);
                let to = self.cursor;
                let (a, b) = (from.0.min(to.0), from.0.max(to.0) + self.step());
                let (low, high) = (from.1.min(to.1), from.1.max(to.1));
                for (n, on) in self.notes.iter().zip(&mut self.picked) {
                    *on = (low..=high).contains(&n.key) && n.tick < b && n.tick + n.len > a;
                }
                self.reveal(area);
            }
            Key::Edge(end) => {
                self.anchor = None;
                self.cursor.0 = if end { self.last_line() } else { 0 };
                self.reveal(area);
            }
            Key::Pick(d) | Key::Join(d) => {
                ensure!(!self.notes.is_empty(), "No notes yet   •   Enter adds one");
                self.seek(d, matches!(k, Key::Join(_))).context(if d > 0 {
                    "This is the last note"
                } else {
                    "This is the first note"
                })?;
                self.reveal(area);
            }
            Key::Insert => {
                if let Some(i) = self.beneath() {
                    self.only(i);
                    return Ok(None);
                }
                let (tick, key) = self.cursor;
                let key = self.fitting(key, tick);
                let ops = self.blank(key)?;
                self.wanted = Some(ops.layer);
                let note = Note {
                    tick: 0,
                    key,
                    len: self.len.min(self.ticks - tick),
                    velocity: self.velocity,
                    expression: Default::default(),
                    ops,
                };
                self.reveal(area);
                let edit = self.paste(&[note], tick, "Added")?;
                return Ok(Some(edit));
            }
            Key::Toggle => {
                let i = self.beneath().context("No note at the cursor")?;
                self.picked[i] = !self.picked[i];
                self.anchor = None;
            }
            Key::Nudge(d) => self.nudge(d as i64 * step, 0, 0, 0, 0)?,
            Key::NudgeFine(d) => self.nudge(d as i64 * FINE as i64, 0, 0, 0, 0)?,
            Key::Transpose(d) if d.abs() == 1 && self.stepping() && !self.only_hits() => {
                self.climb(d as i32)?
            }
            Key::Transpose(d) => self.nudge(0, d as i32, 0, 0, 0)?,
            Key::Length(d) => self.nudge(0, 0, d as i64 * step, step as u32, 0)?,
            Key::LengthFine(d) => self.nudge(0, 0, d as i64 * FINE as i64, SHORTEST, 0)?,
            Key::Velocity(d) => self.nudge(0, 0, 0, 0, d as i32)?,
            Key::Ramp => {
                let first = self.first().context("Select the notes to ramp")?;
                let last = self.picked.iter().rposition(|p| *p).unwrap_or(first);
                let (a, b) = (self.notes[first], self.notes[last]);
                ensure!(a.tick < b.tick, "Select notes at two or more positions");
                let all = self.notes.iter().zip(&self.picked).map(|(n, on)| {
                    let share = (n.tick.max(a.tick) - a.tick) as f32 / (b.tick - a.tick) as f32;
                    let v = a.velocity as f32 + (b.velocity as f32 - a.velocity as f32) * share;
                    let velocity = if *on {
                        loud(v.round() as i32)
                    } else {
                        n.velocity
                    };
                    (Note { velocity, ..*n }, *on)
                });
                let label = told!("Velocity ramp {velocity} to {velocity2}", velocity = a.velocity, velocity2 = b.velocity);
                return Ok(Some(self.edit(all.collect(), &label)));
            }
            Key::Delete => {
                self.aim()?;
                return Ok(Some(self.without()));
            }
            Key::All => {
                self.picked.fill(true);
                self.anchor = None;
            }
            Key::Escape => {
                if self.help {
                    self.help = false;
                } else if !self.cancel() {
                    self.picked.fill(false);
                    self.anchor = None;
                }
            }
            Key::Duplicate => {
                self.aim()?;
                let block = self.lifted();
                let from = self.first().map_or(0, |i| self.notes[i].tick);
                let end = block.iter().map(|n| n.tick + n.len).max().unwrap_or(0);
                // A whole pattern repeats from the next bar, a phrase from the
                // first grid step after it.
                let at = if block.len() == self.notes.len() {
                    let bar = self.meters.sizes(from).0;
                    let into = from - self.meters.floor(from, bar);
                    from + (into + end).div_ceil(bar) * bar
                } else {
                    from + end.div_ceil(self.step()) * self.step()
                };
                let edit = self.paste(&block, at, "Duplicated")?;
                self.cursor = edit.cursor;
                self.reveal(area);
                return Ok(Some(edit));
            }
            Key::Copy | Key::Cut => {
                self.aim()?;
                self.clipboard = (self.lifted(), self.deck.clone());
                if k == Key::Cut {
                    let label = told!("Cut {plural}", plural = plural(self.count()));
                    return Ok(Some(Edit {
                        label,
                        ..self.without()
                    }));
                }
            }
            Key::Paste => {
                ensure!(!self.clipboard.0.is_empty(), "Copy notes first");
                return self
                    .paste(&self.copied(), self.cursor.0, "Pasted")
                    .map(Some);
            }
            Key::Quantize(starts, lengths) => {
                ensure!(!self.notes.is_empty(), "No notes to quantize");
                let every = self.first().is_none();
                let step = self.step();
                let line = |t: u32| (t + step / 2) / step * step;
                let all: Vec<_> = self
                    .notes
                    .iter()
                    .zip(&self.picked)
                    .map(|(n, on)| {
                        let mut n = *n;
                        if *on || every {
                            if starts {
                                let at = self.meters.near(n.tick.into(), step) as u32;
                                n.tick = at.min(self.last_line());
                            }
                            if lengths {
                                n.len = line(n.len).max(step);
                            }
                            n.len = n.len.min(self.ticks - n.tick);
                        }
                        (n, *on)
                    })
                    .collect();
                let what = match (starts, lengths) {
                    (true, true) => "Starts and lengths",
                    (true, _) => "Starts",
                    _ => "Lengths",
                };
                let whose = if every { "of all notes " } else { "" };
                return Ok(Some(self.edit(all, &told!("{what} {whose}quantized", what, whose))));
            }
            // Out of the hand of another tool it gives back the one of the two
            // that was there before.
            Key::Tool if self.tools.tool != tools::Tool::Plain => {
                self.tools.tool = tools::Tool::Plain;
            }
            Key::Tool => self.select = !self.select,
            Key::Help => self.help = !self.help,
            Key::Zoom(d) => {
                let f = self.frame(area);
                let x = f.x(self.cursor.0 as f64);
                let inside = (area.x..=area.x + area.w).contains(&x);
                let x = if inside { x } else { area.x + area.w / 2. };
                self.zoom(area, 1.5f64.powi(-d as i32), x);
                self.follow = false;
            }
            Key::Height(d) => self.stretch(area, 2. * d as f32, area.y + area.h / 2.),
            Key::Scroll(dx, dy) => {
                self.scroll(area, self.span * dx as f64 / 4., dy as f32);
                self.follow &= dx == 0;
            }
            Key::Fit => self.fit(area),
            Key::Operate(change) => {
                self.aim()?;
                return self.operate(change).map(Some);
            }
            Key::Grid(_)
            | Key::Listen
            | Key::Audition
            | Key::Locate
            | Key::Operators
            | Key::Effects => {}
        }
        Ok(None)
    }
    /// Copied notes go along to another project.
    pub(super) fn take_copied(&mut self, from: &mut Self) {
        self.clipboard = std::mem::take(&mut from.clipboard);
    }
    pub fn clipboard(&self) -> usize {
        self.clipboard.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Area = Area {
        x: 64.,
        y: 100.,
        w: 960.,
        h: 156.,
    };
    const LANE: Area = Area {
        x: 64.,
        y: 260.,
        w: 960.,
        h: 131.,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ctrl: false,
        alt: false,
    };
    const CTRL: Mods = Mods {
        shift: false,
        ctrl: true,
        alt: false,
    };
    const ALT: Mods = Mods {
        shift: false,
        ctrl: false,
        alt: true,
    };

    fn note(tick: u32, key: u8, len: u32, velocity: u8) -> Note {
        Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        }
    }
    /// Two bars with a chord, an off-grid note and a long note.
    fn sample() -> Roll {
        let mut r = Roll::default();
        let notes = vec![
            note(0, 60, 120, 100),
            note(0, 64, 120, 80),
            note(487, 62, 100, 60),
            note(960, 65, 480, 40),
            note(1920, 60, 240, 20),
        ];
        r.load((1, 0), notes, BAR * 2);
        assert_eq!(r.count(), 0);
        r
    }
    fn check(r: &Roll) {
        let order = |w: &[Note]| (w[0].tick, w[0].key) < (w[1].tick, w[1].key);
        assert!(r.notes.windows(2).all(order), "notes out of order");
        assert_eq!(r.notes.len(), r.picked.len());
        for n in &r.notes {
            assert!(n.len > 0 && n.tick + n.len <= r.ticks && n.key < 128);
            assert!((1..128).contains(&n.velocity));
        }
    }
    /// Commit an edit the way the studio does. Returns whether there was one.
    fn commit(r: &mut Roll, edit: Option<Edit>) -> bool {
        let Some(e) = edit else { return false };
        let changed = e.notes != r.notes;
        let id = r.source.unwrap().0 + 1;
        r.accept((id, 0), e);
        check(r);
        changed
    }
    fn tap(r: &mut Roll, k: Key) -> bool {
        let edit = r.key(k, GRID).unwrap();
        assert!(!(edit.is_some() && r.holding()));
        let edit = edit.or_else(|| r.release());
        commit(r, edit)
    }
    /// Pixel in the middle of a tick and a key's row.
    fn spot(r: &Roll, tick: f64, key: i32) -> (f32, f32) {
        let f = r.frame(GRID);
        (f.x(tick), f.y(key) + f.row / 2.)
    }
    fn down(r: &mut Roll, tick: f64, key: i32) {
        let (x, y) = spot(r, tick, key);
        r.press(Part::Grid, GRID, GRID, x, y);
    }
    fn to(r: &mut Roll, tick: f64, key: i32) {
        let (x, y) = spot(r, tick, key);
        r.motion(GRID, GRID, x, y);
    }
    fn up(r: &mut Roll) -> bool {
        let edit = r.release();
        commit(r, edit)
    }
    fn drag(r: &mut Roll, from: (f64, i32), dest: (f64, i32)) -> bool {
        down(r, from.0, from.1);
        // Several steps, as real pointers send.
        for i in 1..=4 {
            let t = i as f64 / 4.;
            let key = from.1 + ((dest.1 - from.1) as f64 * t).round() as i32;
            to(r, from.0 + (dest.0 - from.0) * t, key);
        }
        up(r)
    }
    fn chosen(r: &Roll) -> Vec<(u32, u8)> {
        let all = r.notes.iter().zip(&r.picked);
        all.filter(|p| *p.1).map(|(n, _)| (n.tick, n.key)).collect()
    }
    fn find(r: &Roll, tick: u32, key: u8) -> Note {
        r.notes[r.at((tick, key)).expect("note")]
    }

    #[test]
    fn drawing_covers_the_cells_crossed_and_a_click_uses_the_default_length() {
        let mut r = sample();
        assert!(drag(&mut r, (250., 67), (700., 67)));
        assert_eq!(find(&r, 240, 67), note(240, 67, 480, 96));
        assert_eq!(chosen(&r), [(240, 67)]);
        // To the left, the pressed cell stays the end of the note.
        assert!(drag(&mut r, (1450., 58), (1210., 58)));
        assert_eq!(find(&r, 1200, 58).len, 360);
        r.len = 240;
        down(&mut r, 2500., 70 - 8);
        assert!(up(&mut r));
        assert_eq!(find(&r, 2400, 62).len, 240);
        // Past the end the note stops with the sequence.
        assert!(drag(&mut r, (3700., 61), (5000., 61)));
        assert_eq!(find(&r, 3600, 61).len, 240);
    }
    #[test]
    fn fine_drawing_and_moving_ignore_the_grid() {
        let mut r = sample();
        r.mods = ALT;
        assert!(drag(&mut r, (250., 67), (707., 67)));
        let n = r.notes[r.first().unwrap()];
        assert!((249..=251).contains(&n.tick) && (456..=459).contains(&n.len));
        r.mods = Mods::default();
        r.snap = false;
        down(&mut r, 1000., 65);
        to(&mut r, 1033., 65);
        assert!(up(&mut r));
        assert!((992..=994).contains(&r.notes[r.first().unwrap()].tick));
        // A modifier pressed during a drag takes effect at once.
        let mut r = sample();
        down(&mut r, 1000., 65);
        to(&mut r, 1090., 65);
        assert_eq!(r.shown(3).tick, 1080);
        r.mods = SHIFT;
        r.again(GRID, GRID);
        assert!((1049..=1051).contains(&r.shown(3).tick));
    }
    #[test]
    fn clicks_select_extend_and_narrow() {
        let mut r = sample();
        let click = |r: &mut Roll, tick: f64, key: i32, mods: Mods| {
            r.mods = mods;
            down(r, tick, key);
            assert!(!up(r), "a click must not edit");
            r.mods = Mods::default();
        };
        click(&mut r, 60., 60, Mods::default());
        assert_eq!(chosen(&r), [(0, 60)]);
        click(&mut r, 60., 64, SHIFT);
        click(&mut r, 1200., 65, CTRL);
        assert_eq!(chosen(&r), [(0, 60), (0, 64), (960, 65)]);
        // Again on a selected note takes it out. A plain click keeps only one.
        click(&mut r, 60., 64, CTRL);
        assert_eq!(chosen(&r), [(0, 60), (960, 65)]);
        click(&mut r, 1200., 65, Mods::default());
        assert_eq!(chosen(&r), [(960, 65)]);
        // The select tool clears on empty grid instead of drawing.
        r.select = true;
        click(&mut r, 1700., 70 - 9, Mods::default());
        assert_eq!(chosen(&r), []);
        assert_eq!(r.cursor, (1680, 61));
    }
    #[test]
    fn a_band_selects_what_it_touches_and_can_add() {
        let mut r = sample();
        r.mods = CTRL;
        assert!(!drag(&mut r, (300., 66), (1000., 61)));
        assert_eq!(chosen(&r), [(487, 62), (960, 65)]);
        assert!(!drag(&mut r, (2300., 59), (2000., 61)));
        assert_eq!(chosen(&r), [(487, 62), (960, 65), (1920, 60)]);
        r.mods = Mods::default();
        r.select = true;
        assert!(!drag(&mut r, (300., 66), (450., 59)));
        assert_eq!(chosen(&r), []);
        down(&mut r, 300., 66);
        to(&mut r, 1000., 61);
        assert_eq!(r.band().unwrap().1, (61, 66));
        assert_eq!(r.count(), 2);
        assert!(r.cancel());
        assert_eq!((r.count(), r.band()), (0, None));
    }
    #[test]
    fn moving_snaps_the_grabbed_note_and_keeps_the_group_together() {
        let mut r = sample();
        tap(&mut r, Key::All);
        assert!(drag(&mut r, (1200., 65), (1450., 67)));
        assert_eq!(
            chosen(&r),
            [(240, 62), (240, 66), (727, 64), (1200, 67), (2160, 62)]
        );
        // The group stops at the start and at the last key without distortion.
        assert!(drag(&mut r, (1300., 67), (-9000., 67)));
        assert_eq!(chosen(&r)[0], (0, 62));
        assert_eq!(chosen(&r)[3], (960, 67));
        // Grabbing an off-grid note puts that note on the grid.
        tap(&mut r, Key::Escape);
        assert!(drag(&mut r, (520., 64), (620., 64)));
        assert_eq!(chosen(&r), [(600, 64)]);
    }
    #[test]
    fn vertical_drags_keep_time_and_small_wobbles_keep_everything() {
        let mut r = sample();
        assert!(drag(&mut r, (520., 62), (525., 66)));
        assert_eq!(chosen(&r), [(487, 66)]);
        let (x, y) = spot(&r, 520., 66);
        r.press(Part::Grid, GRID, GRID, x, y);
        r.motion(GRID, GRID, x + 2., y - 2.);
        assert!(!up(&mut r));
        // Out and back is no edit either.
        down(&mut r, 1200., 65);
        to(&mut r, 1900., 70);
        to(&mut r, 1200., 65);
        assert!(!up(&mut r));
    }
    #[test]
    fn edges_resize_every_selected_note() {
        let mut r = sample();
        tap(&mut r, Key::All);
        // The right edge of the long note, one sixteenth further.
        assert!(drag(&mut r, (1436., 65), (1560., 65)));
        let lens: Vec<_> = r.notes.iter().map(|n| n.len).collect();
        assert_eq!(lens, [240, 240, 220, 600, 360]);
        // The left edge keeps each end, and never passes it.
        assert!(drag(&mut r, (964., 65), (1204., 65)));
        assert_eq!(find(&r, 1200, 65).len, 360);
        assert_eq!(find(&r, 120, 60).len, 120);
        assert_eq!(find(&r, 2160, 60).len, 120);
        // Shrinking stops at one step with snapping, and finer without.
        assert!(drag(&mut r, (1556., 65), (0., 65)));
        assert_eq!(find(&r, 1200, 65).len, 120);
        r.mods = ALT;
        assert!(drag(&mut r, (1318., 65), (0., 65)));
        assert_eq!(find(&r, 1200, 65).len, SHORTEST);
        // Growing stops at the end of the sequence.
        r.mods = Mods::default();
        r.zoom(GRID, 0.25, spot(&r, 2160., 60).0);
        assert!(drag(&mut r, (2173.5, 60), (9000., 60)));
        assert!(r.notes.iter().all(|n| n.tick + n.len == BAR * 2));
    }
    #[test]
    fn a_dragged_note_replaces_only_a_note_with_the_same_start_and_key() {
        let mut r = sample();
        r.notes[3].expression.slide = 25;
        assert!(drag(&mut r, (1200., 65), (1200. - 960., 64)));
        assert_eq!(r.notes.len(), 4);
        let n = find(&r, 0, 64);
        assert_eq!((n.len, n.velocity, n.expression.slide), (480, 40, 25));
        assert_eq!(find(&r, 0, 60).velocity, 100);
        assert_eq!(chosen(&r), [(0, 64)]);
    }
    #[test]
    fn velocity_drags_set_scale_and_ramp() {
        let mut r = sample();
        let at = |r: &Roll, tick: f64, v: u8| {
            let f = r.frame(GRID);
            (f.x(tick), LANE.y + LANE.h - level(&LANE, v))
        };
        let go = |r: &mut Roll, a: (f64, u8), b: (f64, u8)| {
            let ((x, y), (p, q)) = (at(r, a.0, a.1), at(r, b.0, b.1));
            r.press(Part::Velocity, LANE, GRID, x, y);
            for i in 1..=3 {
                let t = i as f32 / 3.;
                r.motion(LANE, GRID, x + (p - x) * t, y + (q - y) * t);
            }
            up(r)
        };
        // One bar follows the pointer, even when it strays sideways a little.
        assert!(go(&mut r, (960., 40), (990., 77)));
        assert_eq!(find(&r, 960, 65).velocity, 77);
        // Across several bars the values lie on a line.
        assert!(go(&mut r, (0., 20), (1920., 120)));
        let v: Vec<_> = r.notes.iter().map(|n| n.velocity).collect();
        assert_eq!(v, [20, 20, 45, 70, 120]);
        // Only the selected note of a chord changes.
        r.only(1);
        assert!(go(&mut r, (0., 20), (0., 101)));
        assert_eq!((r.notes[0].velocity, r.notes[1].velocity), (20, 101));
        // Selected notes keep their proportions.
        r.picked = vec![true, false, true, true, false];
        assert!(go(&mut r, (487., 45), (487., 90)));
        let v: Vec<_> = r.notes.iter().map(|n| n.velocity).collect();
        assert_eq!(v, [40, 101, 90, 127, 120]);
        // A click sets the value under the pointer.
        r.picked.fill(false);
        let (x, y) = at(&r, 1920., 64);
        r.press(Part::Velocity, LANE, GRID, x + 2., y);
        assert!(up(&mut r));
        assert_eq!(r.notes[4].velocity, 64);
        // With Shift, a ramp stays within the selection.
        r.picked = vec![true, false, false, true, false];
        r.mods = SHIFT;
        assert!(go(&mut r, (0., 10), (1920., 110)));
        let v: Vec<_> = r.notes.iter().map(|n| n.velocity).collect();
        assert_eq!(v, [10, 101, 90, 60, 64]);
    }
    /// What the help says: with several notes selected, only those follow.
    #[test]
    fn a_line_begun_beside_the_selection_leaves_the_others_alone() {
        for brush in [false, true] {
            let mut r = sample();
            r.tools.brush = brush;
            r.picked = vec![true, false, false, true, false];
            let f = r.frame(GRID);
            let y = |v| LANE.y + LANE.h - level(&LANE, v);
            r.press(Part::Velocity, LANE, GRID, f.x(1920.), y(110));
            for i in 1..=8 {
                let tick = 1920. * (1. - i as f64 / 8.);
                r.motion(LANE, GRID, f.x(tick), y(110));
            }
            assert!(up(&mut r), "{brush}");
            let v: Vec<_> = r.notes.iter().map(|n| n.velocity).collect();
            assert_eq!(v, [110, 80, 60, 110, 20], "{brush}");
            // One note alone, as after drawing it, is no fence.
            r.only(0);
            r.press(Part::Velocity, LANE, GRID, f.x(1920.), y(90));
            assert!(up(&mut r), "{brush}");
            assert_eq!(r.notes[4].velocity, 90, "{brush}");
        }
    }
    #[test]
    fn escape_restores_notes_and_selection() {
        let mut r = sample();
        r.only(4);
        let before = r.notes.clone();
        for (tick, key) in [(1200., 65), (1436., 65), (300., 70 - 3)] {
            down(&mut r, tick, key);
            to(&mut r, tick + 400., key - 2);
            assert!(r.key(Key::Escape, GRID).unwrap().is_none());
            assert!(!r.holding() && r.release().is_none());
            assert_eq!((&r.notes, chosen(&r)), (&before, vec![(1920, 60)]));
        }
        r.key(Key::Transpose(1), GRID).unwrap();
        r.key(Key::Escape, GRID).unwrap();
        assert!(!r.holding());
        assert_eq!(r.count(), 1);
        r.key(Key::Escape, GRID).unwrap();
        assert_eq!((r.count(), &r.notes), (0, &before));
    }

    #[test]
    fn hits_match_the_drawing_at_every_zoom() {
        let mut r = sample();
        let count = r.notes.len();
        for (span, row) in [(400., 28.), (1200., 13.), (3900., 7.), (3918., 6.)] {
            for i in 0..count {
                let n = r.notes[i];
                r.span = span;
                r.row = row;
                r.start = (n.tick as f64 - 20.).max(0.);
                r.middle = n.key as f32 + 0.5;
                r.clamp();
                r.settle_rows(GRID);
                let f = r.frame(GRID);
                let (x, w) = f.bar(&n);
                let y = f.y(n.key as i32);
                let hit = |x: f32, y: f32| r.touch(&f, x, y);
                assert_eq!(hit(x + w / 2., y + 0.2), Some((i, Zone::Body)));
                assert_eq!(hit(x + w / 2., y + row - 0.2), Some((i, Zone::Body)));
                assert_ne!(hit(x + w / 2., y + row + 0.2).map(|h| h.0), Some(i));
                assert_eq!(hit(x - 0.5, y + 1.), None);
                assert_eq!(hit(x + w + 0.5, y + 1.), None);
                if w >= 14. {
                    assert_eq!(hit(x + 1., y + 1.), Some((i, Zone::Start)));
                    assert_eq!(hit(x + w - 1., y + 1.), Some((i, Zone::End)));
                }
                // Positions survive the trip to pixels and back.
                assert!((f.tick(f.x(777.)) - 777.).abs() < 0.01 * span);
                assert_eq!(f.key(f.y(61) + 0.1), 61);
            }
        }
    }
    #[test]
    fn selected_notes_are_on_top_and_neighbours_keep_their_edges() {
        let mut r = Roll::default();
        let notes = vec![
            note(0, 60, 960, 90),
            note(480, 60, 240, 90),
            note(960, 60, 240, 90),
        ];
        r.load((1, 0), notes, BAR);
        let (x, y) = spot(&r, 600., 60);
        let f = r.frame(GRID);
        assert_eq!(r.touch(&f, x, y).unwrap().0, 1);
        r.only(0);
        assert_eq!(r.touch(&f, x, y), Some((0, Zone::Body)));
        let joint = f.x(960.);
        assert_eq!(r.touch(&f, joint - 1., y), Some((0, Zone::End)));
        assert_eq!(r.touch(&f, joint + 1., y), Some((2, Zone::Start)));
        r.look(GRID, joint + 1., y);
        assert_eq!(r.pointer(Part::Grid), Pointer::Resize);
        r.look(GRID, x, y);
        assert_eq!(r.pointer(Part::Grid), Pointer::Move);
        r.look(GRID, x, y - 13.);
        assert_eq!(r.pointer(Part::Grid), Pointer::Draw);
        assert_eq!(r.pointer(Part::Velocity), Pointer::Level);
    }

    #[test]
    fn cursor_and_selection_keys() {
        let mut r = sample();
        r.cursor = (0, 60);
        r.anchor = None;
        // Tab walks notes in order of time and key, starting under the cursor.
        for want in [(0, 60), (0, 64), (487, 62), (960, 65), (1920, 60)] {
            tap(&mut r, Key::Pick(1));
            assert_eq!((chosen(&r), r.cursor), (vec![want], want));
        }
        assert!(r.key(Key::Pick(1), GRID).is_err());
        tap(&mut r, Key::Join(-1));
        tap(&mut r, Key::Join(-1));
        assert_eq!(chosen(&r), [(487, 62), (960, 65), (1920, 60)]);
        tap(&mut r, Key::Pick(-1));
        assert_eq!(chosen(&r), [(0, 64)]);
        // Arrows go to grid lines from any position.
        r.cursor = (487, 62);
        tap(&mut r, Key::Cursor(1, 0));
        assert_eq!(r.cursor, (600, 62));
        r.cursor = (487, 62);
        tap(&mut r, Key::Cursor(-1, 1));
        assert_eq!(r.cursor, (480, 63));
        tap(&mut r, Key::Cursor(-9, -128));
        assert_eq!(r.cursor, (0, 0));
        tap(&mut r, Key::Edge(true));
        assert_eq!(r.cursor.0, BAR * 2 - STEP);
        tap(&mut r, Key::Cursor(1, 0));
        assert_eq!(r.cursor.0, BAR * 2 - STEP);
        tap(&mut r, Key::Edge(false));
        assert_eq!(r.cursor.0, 0);
        // Shift with arrows sweeps an area, and shrinks it again.
        r.cursor = (480, 65);
        for _ in 0..4 {
            tap(&mut r, Key::Extend(1, -1));
        }
        assert_eq!(chosen(&r), [(487, 62), (960, 65)]);
        tap(&mut r, Key::Extend(-3, 0));
        assert_eq!(chosen(&r), [(487, 62)]);
        tap(&mut r, Key::All);
        assert_eq!(r.count(), 5);
        tap(&mut r, Key::Escape);
        assert_eq!(r.count(), 0);
        r.cursor = (1200, 65);
        tap(&mut r, Key::Toggle);
        assert_eq!(chosen(&r), [(960, 65)]);
        tap(&mut r, Key::Toggle);
        assert_eq!(r.count(), 0);
        r.cursor = (1200, 3);
        assert!(r.key(Key::Toggle, GRID).is_err());
    }
    #[test]
    fn insert_adds_or_selects_and_delete_takes_the_note_at_the_cursor() {
        let mut r = sample();
        r.cursor = (240, 70);
        assert!(tap(&mut r, Key::Insert));
        assert_eq!(find(&r, 240, 70), note(240, 70, 120, 96));
        assert_eq!(chosen(&r), [(240, 70)]);
        assert!(!tap(&mut r, Key::Insert));
        r.cursor = (1080, 65);
        assert!(!tap(&mut r, Key::Insert));
        assert_eq!(chosen(&r), [(960, 65)]);
        tap(&mut r, Key::Escape);
        assert!(tap(&mut r, Key::Delete));
        assert_eq!(r.notes.len(), 5);
        assert!(r.key(Key::Delete, GRID).is_err());
        tap(&mut r, Key::All);
        assert!(tap(&mut r, Key::Delete));
        assert!(r.notes.is_empty());
        assert!(r.key(Key::Pick(1), GRID).is_err());
        assert!(r.key(Key::Quantize(true, true), GRID).is_err());
        // A right click removes one note and keeps the rest selected.
        let mut r = sample();
        tap(&mut r, Key::All);
        let edit = r.erase(2);
        assert!(commit(&mut r, Some(edit)));
        assert_eq!((r.notes.len(), r.count()), (4, 4));
    }
    #[test]
    fn step_keys_move_transpose_stretch_and_set_velocity() {
        let mut r = sample();
        r.only(3);
        r.cursor = (960, 65);
        assert!(tap(&mut r, Key::Nudge(1)));
        assert_eq!((chosen(&r)[0], r.cursor), ((1080, 65), (1080, 65)));
        assert!(tap(&mut r, Key::NudgeFine(-1)));
        assert_eq!(chosen(&r), [(1075, 65)]);
        assert!(tap(&mut r, Key::Transpose(12)));
        assert!(tap(&mut r, Key::Transpose(-1)));
        assert_eq!((chosen(&r)[0], r.cursor.1), ((1075, 76), 76));
        assert!(tap(&mut r, Key::Length(-1)));
        assert_eq!(find(&r, 1075, 76).len, 360);
        assert!(tap(&mut r, Key::LengthFine(1)));
        assert_eq!(find(&r, 1075, 76).len, 365);
        for _ in 0..5 {
            tap(&mut r, Key::Length(-1));
        }
        assert_eq!(find(&r, 1075, 76).len, 120);
        assert!(!tap(&mut r, Key::Length(-1)), "one step is the shortest");
        assert!(tap(&mut r, Key::Velocity(8)));
        assert!(tap(&mut r, Key::Velocity(-1)));
        assert_eq!(find(&r, 1075, 76).velocity, 47);
        // Limits hold for the whole selection.
        tap(&mut r, Key::All);
        assert!(!tap(&mut r, Key::Nudge(-1)));
        for _ in 0..5 {
            tap(&mut r, Key::Transpose(12));
        }
        assert_eq!(r.notes.iter().map(|n| n.key).max(), Some(124));
        assert!(!tap(&mut r, Key::Transpose(12)));
        for _ in 0..20 {
            tap(&mut r, Key::Velocity(8));
        }
        assert!(r.notes.iter().all(|n| n.velocity == 127));
    }
    #[test]
    fn a_held_key_is_one_gesture_and_can_be_cancelled() {
        let mut r = sample();
        r.only(2);
        r.cursor = (487, 62);
        for _ in 0..7 {
            assert!(r.key(Key::Nudge(1), GRID).unwrap().is_none());
        }
        r.key(Key::Transpose(3), GRID).unwrap();
        assert_eq!((r.notes[2].tick, r.shown(2).tick), (487, 1327));
        assert!(up(&mut r));
        assert_eq!(chosen(&r), [(1327, 65)]);
        // Winding against the limit does not have to be unwound.
        for _ in 0..50 {
            r.key(Key::Nudge(1), GRID).unwrap();
        }
        r.key(Key::Nudge(-1), GRID).unwrap();
        assert!(up(&mut r));
        assert_eq!(chosen(&r), [(BAR * 2 - 100 - 120, 65)]);
    }
    #[test]
    fn ramp_key_draws_a_line_between_the_first_and_last_velocity() {
        let mut r = sample();
        r.picked = vec![true, false, true, true, true];
        assert!(tap(&mut r, Key::Ramp));
        let v: Vec<_> = r.notes.iter().map(|n| n.velocity).collect();
        assert_eq!(v, [100, 80, 80, 60, 20]);
        r.picked = vec![true, true, false, false, false];
        assert!(r.key(Key::Ramp, GRID).is_err());
    }
    #[test]
    fn clipboard_pastes_at_the_cursor_and_extends_the_sequence() {
        let mut r = sample();
        assert!(r.key(Key::Paste, GRID).is_err());
        r.notes[2].expression.pan = 40;
        r.picked = vec![false, true, true, false, false];
        assert!(!tap(&mut r, Key::Copy));
        r.cursor = (1200, 30);
        assert!(tap(&mut r, Key::Paste));
        assert_eq!(chosen(&r), [(1200, 64), (1687, 62)]);
        assert_eq!(find(&r, 1687, 62).expression.pan, 40);
        // Cut removes and pastes back unchanged. Copies replace the same spot.
        let before = r.notes.clone();
        assert!(tap(&mut r, Key::Cut));
        assert_eq!(r.notes.len(), 5);
        assert!(tap(&mut r, Key::Paste));
        assert_eq!(r.notes, before);
        // Past the end, the sequence grows by whole bars.
        r.cursor = (BAR * 2 - STEP, 60);
        let edit = r.key(Key::Paste, GRID).unwrap();
        assert!(edit.as_ref().unwrap().label.contains("3 bars"));
        assert!(commit(&mut r, edit));
        assert_eq!(r.ticks, BAR * 3);
        // The clipboard survives a change of track.
        r.load((9, 1), vec![], BAR);
        assert!(tap(&mut r, Key::Paste));
        assert_eq!(chosen(&r), [(0, 64), (487, 62)]);
        r.ticks = MAX_BARS * BAR;
        r.cursor.0 = r.last_line();
        assert!(r.key(Key::Paste, GRID).is_err());
    }
    #[test]
    fn duplicates_follow_the_phrase_or_the_whole_bar() {
        let mut r = sample();
        r.picked = vec![false, false, true, true, false];
        assert!(tap(&mut r, Key::Duplicate));
        // The phrase lasts 953 ticks, so the copy starts 960 later.
        assert_eq!(chosen(&r), [(1447, 62), (1920, 65)]);
        assert!(tap(&mut r, Key::Duplicate));
        assert_eq!(chosen(&r), [(2407, 62), (2880, 65)]);
        let mut r = sample();
        tap(&mut r, Key::All);
        assert!(tap(&mut r, Key::Duplicate));
        assert_eq!(r.ticks, BAR * 4);
        assert_eq!(chosen(&r)[0], (BAR * 2, 60));
        assert_eq!((r.notes.len(), r.count()), (10, 5));
    }
    #[test]
    fn quantize_starts_and_lengths() {
        let mut r = sample();
        r.only(2);
        assert!(tap(&mut r, Key::Quantize(true, false)));
        assert_eq!(find(&r, 480, 62).len, 100);
        assert!(tap(&mut r, Key::Quantize(false, true)));
        assert_eq!(find(&r, 480, 62).len, 120);
        assert!(!tap(&mut r, Key::Quantize(true, true)));
        // Without a selection every note follows, triplets included.
        tap(&mut r, Key::Escape);
        r.grid = 160;
        r.notes[4].tick = 2070;
        assert!(tap(&mut r, Key::Quantize(true, true)));
        assert_eq!((find(&r, 2080, 60).len, find(&r, 0, 60).len), (320, 160));
        assert_eq!(r.count(), 0);
        // Near the end the last line is used. Notes that meet become one.
        r.load(
            (5, 1),
            vec![
                note(1870, 50, 50, 30),
                note(1900, 50, 20, 70),
                note(1919, 51, 1, 9),
            ],
            BAR,
        );
        r.grid = 480;
        assert!(tap(&mut r, Key::Quantize(true, false)));
        assert_eq!(r.notes, [note(1440, 50, 50, 70), note(1440, 51, 1, 9)]);
    }
    #[test]
    fn a_new_revision_keeps_or_restores_the_selection() {
        let mut r = sample();
        let first = r.notes.clone();
        r.picked = vec![false, true, true, false, false];
        assert!(drag(&mut r, (520., 62), (640., 59)));
        assert_eq!(chosen(&r), [(113, 61), (600, 59)]);
        // Undo brings back the old notes and selects them.
        r.load((77, 0), first.clone(), BAR * 2);
        assert_eq!(chosen(&r), [(0, 64), (487, 62)]);
        // A selection made in between does not join them. Losing a note keeps
        // the rest of the selection.
        r.load((75, 0), first[1..].to_vec(), BAR * 2);
        assert_eq!(chosen(&r), [(0, 64), (487, 62)]);
        r.load((76, 0), first.clone(), BAR * 2);
        assert_eq!(chosen(&r), [(0, 60)]);
        r.picked = vec![false, true, true, false, false];
        // Other revisions with the same notes change nothing.
        r.load((78, 0), first.clone(), BAR * 2);
        assert_eq!(r.count(), 2);
        // Another track starts fresh, and a track without notes takes no input.
        r.load((78, 1), first, BAR * 2);
        assert_eq!(r.count(), 0);
        r.unload();
        assert!(!r.ready() && r.notes().is_empty());
    }

    #[test]
    fn view_scrolls_zooms_and_stays_in_range() {
        let mut r = sample();
        r.load((1, 3), vec![note(0, 60, 120, 90)], BAR * 64);
        let f = r.frame(GRID);
        assert_eq!((f.start, r.bar()), (0., 0));
        assert!(f.keys().contains(&60));
        // Zooming keeps the time and the key under the pointer.
        r.scroll(GRID, 9000., 0.);
        let (x, y) = (GRID.x + 300., GRID.y + 40.);
        let tick = r.frame(GRID).tick(x);
        r.zoom(GRID, 0.4, x);
        assert!((r.frame(GRID).tick(x) - tick).abs() < 1.);
        let key = r.frame(GRID).key(y);
        r.stretch(GRID, 6., y);
        assert!((r.frame(GRID).key(y) - key).abs() <= 1);
        for (ticks, keys) in [(1e9, 500.), (-1e9, -500.)] {
            r.scroll(GRID, ticks, keys);
            let f = r.frame(GRID);
            assert!(f.start >= 0. && f.tick(GRID.x + GRID.w) <= BAR as f64 * 66.);
            assert!(f.top <= 128 && f.keys().start >= 0);
            assert!(f.keys().len() as f32 >= (GRID.h / f.row).floor());
        }
        // The lowest and highest keys can both be reached.
        assert_eq!(r.frame(GRID).keys().start, 0);
        r.scroll(GRID, 0., 500.);
        assert_eq!(r.frame(GRID).top, 128);
        r.zoom(GRID, 1e6, x);
        assert!(r.start == 0. && r.span <= BAR as f64 * 66.);
        r.zoom(GRID, 1e-9, x);
        assert_eq!(r.span, MIN_SPAN);
        r.show_bar(30);
        assert_eq!((r.bar(), r.cursor.0), (30, BAR * 30));
        // The cursor pulls the view along, and playback turns pages.
        for _ in 0..40 {
            tap(&mut r, Key::Cursor(1, 1));
            let f = r.frame(GRID);
            let (x, y) = (f.x(r.cursor.0 as f64), f.y(r.cursor.1 as i32));
            assert!((GRID.x..GRID.x + GRID.w).contains(&x));
            assert!(y >= GRID.y - 0.01 && y + f.row <= GRID.y + GRID.h + 0.01);
        }
        r.follow = true;
        r.playhead = Some(BAR as f64 * 50.);
        r.chase(Default::default());
        assert_eq!(r.bar(), 50);
        r.follow = false;
        r.playhead = Some(0.);
        r.chase(Default::default());
        assert_eq!(r.bar(), 50);
        tap(&mut r, Key::Fit);
        assert_eq!(r.start, 0.);
        assert!(r.frame(GRID).x(BAR as f64 * 64.) < GRID.x + GRID.w);
    }
    #[test]
    fn scroll_bars_and_edge_scrolling() {
        let mut r = Roll::default();
        r.load((1, 0), vec![note(0, 60, 480, 90)], BAR * 64);
        let bar = Area { h: 9., ..GRID };
        let (_, end) = r.time_thumb();
        let x = GRID.x + end as f32 * GRID.w / 2.;
        r.press(Part::TimeBar, bar, GRID, x, 104.);
        r.motion(bar, GRID, x + 480., 104.);
        assert!((30..=33).contains(&r.bar()));
        assert!(!up(&mut r));
        let bar = Area { w: 9., ..GRID };
        r.press(Part::PitchBar, bar, GRID, 68., GRID.y + 1.);
        assert_eq!(r.frame(GRID).top, 128);
        r.motion(bar, GRID, 68., GRID.y + 500.);
        assert_eq!(r.frame(GRID).keys().start, 0);
        assert!(!up(&mut r));
        // A drag held beyond the right edge scrolls and keeps moving the note.
        r.load((2, 1), vec![note(0, 60, 480, 90)], BAR * 64);
        let (x, y) = spot(&r, 200., 60);
        r.press(Part::Grid, GRID, GRID, x, y);
        assert!(!r.drift(GRID, GRID, 0.016));
        r.motion(GRID, GRID, GRID.x + GRID.w + 40., y);
        let near = r.shown(0).tick;
        for _ in 0..30 {
            assert!(r.drift(GRID, GRID, 0.016));
        }
        assert!(r.shown(0).tick > near + BAR);
        assert_eq!(r.shown(0).key, 60);
        assert!(up(&mut r));
    }
    #[test]
    fn preview_follows_the_key_being_edited() {
        let mut r = sample();
        assert_eq!(r.sounding(), None);
        down(&mut r, 1200., 65);
        assert_eq!(r.sounding(), Some(65));
        to(&mut r, 1200., 68);
        assert_eq!(r.sounding(), Some(68));
        r.cancel();
        assert_eq!(r.sounding(), None);
        let (x, y) = spot(&r, 0., 63);
        r.press(Part::Keys, GRID, GRID, x, y);
        assert_eq!(r.sounding(), Some(63));
        r.motion(GRID, GRID, x, y - 13.);
        assert_eq!(r.sounding(), Some(64));
        assert!(!up(&mut r));
    }
    #[test]
    fn dragging_thousands_of_notes_leaves_them_untouched_until_release() {
        let mut r = Roll::default();
        let notes: Vec<_> = (0..MAX_NOTES as u32)
            .map(|i| note(i * 60, 30 + (i * 7 % 60) as u8, 90, 1 + (i % 127) as u8))
            .collect();
        r.load((1, 0), notes, 600 * BAR);
        tap(&mut r, Key::All);
        let (data, n) = (r.notes.as_ptr(), r.notes[8]);
        down(&mut r, n.tick as f64 + 40., n.key as i32);
        let start = crate::audio::pace::Watch::start();
        let mut sum = 0u64;
        for i in 0..200 {
            to(
                &mut r,
                n.tick as f64 + 40. + i as f64 * 9.,
                n.key as i32 + i % 5,
            );
            sum += (0..r.notes.len())
                .map(|i| r.shown(i).tick as u64)
                .sum::<u64>();
        }
        // The same storage, no copies, and far below a frame per step.
        assert_eq!(r.notes.as_ptr(), data);
        assert!(sum > 0 && start.elapsed().as_millis() < 200 * 16);
        assert!(up(&mut r));
        assert_eq!((r.notes.len(), r.count()), (MAX_NOTES, MAX_NOTES));
        // One more note is refused.
        r.cursor = (30, 0);
        assert!(r.key(Key::Insert, GRID).is_err());
    }
}
