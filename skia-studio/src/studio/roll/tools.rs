// SPDX-License-Identifier: GPL-3.0-or-later
//! Note tools: what they change is worked out here, on the roll's own copy of
//! the notes. Each gives one `Edit`, so each is one step back. `desk.rs` lists
//! them with their names and keys, and `studio/notetools.rs` holds what reaches
//! beyond the notes of one sequence: the project's key, sound and other tracks.
//!
//! Tools work on the selected notes, or on all of them if none are.
use super::{
    deck::{is_hit, LANES},
    fold::Fold,
    meters::Meters,
    *,
};
use crate::audio::exact::Exact;
use crate::session::{
    expression::{Lane, Point, LIFE},
    key::{self, Pull, STAMPS, VOICINGS},
    notefx::{hash, RATES},
};
use crate::studio::{choices, notelook::NoteLook};
use std::{collections::BTreeMap, sync::Arc};

#[path = "desk.rs"]
pub mod desk;
#[path = "spray.rs"]
pub mod spray;
#[path = "../tools/notes.rs"]
pub mod strokes;
#[cfg(test)]
#[path = "tool_tests.rs"]
mod tests;

/// Starts this close together belong to one chord.
const CHORD: u32 = 24;
/// Starts this close on one key are one note played twice.
const TWICE: u32 = 30;
/// How fast a key comes up where nobody said. MIDI means the same.
pub const LIFT: u8 = 64;
/// Lengths that notes can be stretched by.
pub const RATIOS: [(u32, u32); 13] = [
    (1, 4),
    (1, 3),
    (1, 2),
    (2, 3),
    (3, 4),
    (4, 5),
    (5, 4),
    (4, 3),
    (3, 2),
    (5, 3),
    (2, 1),
    (3, 1),
    (4, 1),
];
/// Longest rate for grids and lengths, one bar.
const SLOWEST: usize = 16;

/// What the pointer does on the notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    /// Draw or select, as the roll's own button says.
    #[default]
    Plain,
    /// Mark time, and select the notes in it.
    Time,
    Knife,
    Glue,
    Eraser,
    Stretch,
    Stamp,
    /// Points of pitch on the notes, and waves along them.
    Pitch,
    Vibrato,
    /// Hear what a line is swept over. `studio/tools/listen.rs` does it.
    Audition,
    /// Scatter notes along the way of the pointer.
    Spray,
}

/// Everything on the page of note tools. A number beside it says which way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Open the page and give it the keys, or give them back to the notes.
    Open,
    Close,
    /// Move along the rows and pages, change the marked row, or use it.
    Row,
    Page,
    Turn,
    Use,

    Pick(Tool),
    Split,
    /// Join notes that touch, or with -1 all of each key.
    Join,
    Double,
    Ratio,
    Stretch,
    ChordKind,
    Voicing,
    Stamp,
    StrumTime,
    StrumCurve,
    Strum,

    Brush,
    Center,
    Amount,
    Spread,
    ReleaseLane,
    Release,
    ReleaseFine,
    ReleaseRamp,
    ReleaseClear,

    Grid,
    Strength,
    Swing,
    Window,
    Starts,
    Ends,
    Lengths,
    Preview,
    Quantize,
    Late,
    Loud,
    Seed,
    Humanize,
    Legato,
    Length,
    SetLength,
    Overlaps,
    Doubles,

    Choose,
    Change,
    Unchange,
    Root,
    Scale,
    Spell,
    Shade,
    Fold,
    InKey,
    Degree,
    Snap(Pull),
    Invert,
    Reverse,
    Mirror,
    Correct,

    Steps,
    StepLength,
    StepVelocity,
    Rest,
    Tie,
    Back,

    Hear,
    Sound,
    Scrub,
    Ghosts,
    GhostTracks,
    Drums,
    RowHear,
    RowMute,
    Tint,
    Legend,
    Behind,
    BehindTrack,

    PitchGrain,
    GlideLength,
    Glide,
    VibratoRate,
    VibratoDepth,
    Vibrato,

    InTime,
    SprayDensity,
    SprayScatter,
    SpraySpread,
    SprayLow,
    SprayHigh,
    SpraySeed,
}
impl Act {
    pub fn held(self) -> bool {
        matches!(self, Self::Release | Self::ReleaseFine | Self::Degree)
    }
    pub fn repeats(self) -> bool {
        use Act::*;
        matches!(self, Row | Turn | Scrub | StepLength | Back | Rest | Tie)
    }
    /// Changes no notes and nothing in the project.
    pub fn views(self) -> bool {
        use Act::*;
        matches!(
            self,
            Open | Close
                | Row
                | Page
                | Turn
                | Use
                | Pick(_)
                | Ratio
                | ChordKind
                | Voicing
                | StrumTime
                | StrumCurve
                | Brush
                | Center
                | Amount
                | ReleaseLane
                | Grid
                | Strength
                | Swing
                | Window
                | Starts
                | Ends
                | Lengths
                | Preview
                | Late
                | Loud
                | Seed
                | Length
                | Shade
                | Fold
                | InKey
                | Correct
                | StepLength
                | StepVelocity
                | Ghosts
                | GhostTracks
                | Drums
                | Tint
                | Legend
                | Behind
                | BehindTrack
                | PitchGrain
                | GlideLength
                | VibratoRate
                | VibratoDepth
                | InTime
                | SprayDensity
                | SprayScatter
                | SpraySpread
                | SprayLow
                | SprayHigh
                | SpraySeed
        )
    }
    /// Needs notes to work on.
    fn wants_notes(self) -> bool {
        use Act::*;
        matches!(
            self,
            Join | Double
                | Stretch
                | Strum
                | Spread
                | ReleaseRamp
                | ReleaseClear
                | Quantize
                | Humanize
                | Legato
                | SetLength
                | Overlaps
                | Doubles
                | Snap(_)
                | Invert
                | Reverse
                | Mirror
        )
    }
}

/// How notes go to the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quant {
    pub grid: u32,
    /// Percent of the way.
    pub strength: u32,
    /// How late every second line is, in percent of the grid. A third makes
    /// triplets, as with the swing of a track.
    pub swing: u32,
    /// Notes this close are left alone, in percent of the grid.
    pub window: u32,
    pub starts: bool,
    pub ends: bool,
    pub lengths: bool,
}
impl Quant {
    /// The nearest line, of two the later one. Every bar begins a grid of its
    /// own, as it does on the page.
    pub fn line(&self, meters: &Meters, tick: u32) -> u32 {
        let late = self.grid * self.swing / 100;
        let here = meters.floor(tick, self.grid);
        let before = meters.floor(here.saturating_sub(1), self.grid);
        let line = |l: u32| match meters.nth(l, self.grid) % 2 {
            1 => l + late,
            _ => l,
        };
        let all = [before, here, meters.after(tick, self.grid)];
        let far = |l: &u32| (l.abs_diff(tick), std::cmp::Reverse(*l));
        all.into_iter().map(line).min_by_key(far).unwrap_or(tick)
    }
    /// Where a time goes that has its line at `line`.
    fn pulled(&self, tick: u32, line: u32) -> u32 {
        let by = line as i64 - tick as i64;
        if by.unsigned_abs() * 100 <= (self.window * self.grid) as u64 && self.window > 0 {
            return tick;
        }
        let part = by * self.strength as i64;
        // Half a tick goes the way of the line.
        let part = (part + part.signum() * 50) / 100;
        (tick as i64 + part) as u32
    }
    /// The note where it belongs in a sequence of so many ticks.
    pub fn note(&self, meters: &Meters, n: &Note, ticks: u32) -> Note {
        let mut out = *n;
        let stop = n.tick + n.len;
        if self.starts {
            let mut line = self.line(meters, n.tick);
            while line >= ticks {
                line = self.line(meters, line.saturating_sub(self.grid));
            }
            out.tick = self.pulled(n.tick, line);
        }
        if self.ends {
            // The end goes to a line of its own, but never ahead of the start.
            let after = self.line(meters, n.tick) + self.grid;
            let line = self.line(meters, stop).max(after);
            let end = self.pulled(stop, line).max(out.tick + SHORTEST);
            out.len = end - out.tick;
        }
        if self.lengths {
            let line = (n.len + self.grid / 2) / self.grid * self.grid;
            out.len = self.pulled(n.len, line.max(self.grid));
        }
        out.len = out.len.min(ticks - out.tick).max(1);
        out
    }
}

/// A note of another track, on the ticks of this one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub track: usize,
    pub key: u8,
    pub tick: f64,
    pub len: f64,
}

/// One thing that step input did, to take it back.
#[derive(Clone, Debug, PartialEq)]
enum Walked {
    Notes { at: u32, keys: Vec<u8>, len: u32 },
    Rest { at: u32 },
    Tie { at: u32, by: u32 },
}
/// Notes written one step at a time from any keyboard.
#[derive(Clone, Debug)]
pub struct Steps {
    pub on: bool,
    /// Place in `RATES`.
    pub length: usize,
    /// Velocity of every note, or zero for the one it was played with.
    pub velocity: u8,
    /// Past the end of the sequence, which grows with the next note: where the
    /// note cursor waits, and the tick that is meant.
    beyond: Option<(u32, u32)>,
    /// Keys that are down, and those of the chord so far.
    down: Vec<u8>,
    pub chord: Vec<(u8, u8)>,
    /// Steps that were added to the chord while it is held.
    ties: u32,
    trail: Vec<Walked>,
}

pub struct Tools {
    // What the studio finds out about the track and the project.
    /// Keys of the project by the tick they begin at.
    pub keys: Vec<(u32, Option<ProjectKey>)>,
    /// The key at the playhead, which the page changes.
    pub here: Option<ProjectKey>,
    /// Drums by key, with their names.
    pub pads: Vec<(u8, String)>,
    pub ghosts: Arc<Vec<Ghost>>,
    /// Keys that are held on a keyboard.
    pub live: Vec<u8>,

    // The page.
    pub open: bool,
    /// The arrows and letters belong to the page and not to the notes.
    pub focus: bool,
    pub page: usize,
    pub row: usize,
    /// First row in view.
    pub top: usize,

    pub tool: Tool,
    /// The knife cuts at every grid line, and the eraser takes only a part.
    pub second: bool,
    pub brush: bool,
    pub ratio: usize,
    pub chord: usize,
    pub voicing: usize,
    /// Ticks from the first note of a strummed chord to its last.
    pub strum: u32,
    /// From early to late, -100 to 100.
    pub curve: i32,
    /// Velocity that others move to or from, or zero for their average.
    pub center: u8,
    pub amount: u32,
    pub release: bool,

    /// Place in `RATES`, or one more for the grid of the roll.
    pub grid: usize,
    pub strength: u32,
    pub swing: u32,
    pub window: u32,
    pub starts: bool,
    pub ends: bool,
    pub lengths: bool,
    pub preview: bool,
    /// Bounds of what is humanized, in ticks and velocity.
    pub late: u32,
    pub loud: u32,
    pub seed: u32,
    pub length: usize,

    pub shade: bool,
    pub fold: Fold,
    pub in_key: bool,
    /// Where notes outside the key go as they are played.
    pub correct: Option<Pull>,
    pub steps: Steps,
    /// Faint notes of these tracks lie behind.
    pub ghosted: bool,
    pub others: Vec<usize>,
    pub drums: bool,
    pub look: NoteLook,
    pub pen: feel::Pen,
    /// The audition tool plays on instead of letting all under it sound.
    pub in_time: bool,
    pub spray: spray::Spray,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            keys: vec![],
            here: None,
            pads: vec![],
            ghosts: Default::default(),
            live: vec![],
            open: false,
            focus: false,
            page: 0,
            row: 0,
            top: 0,
            tool: Tool::Plain,
            second: false,
            brush: false,
            ratio: 8,
            chord: 0,
            voicing: 0,
            strum: 60,
            curve: 0,
            center: 0,
            amount: 25,
            release: false,
            grid: SLOWEST + 1,
            strength: 100,
            swing: 0,
            window: 0,
            starts: true,
            ends: false,
            lengths: false,
            preview: true,
            late: 10,
            loud: 8,
            seed: 1,
            length: 5,
            shade: true,
            fold: Fold::Off,
            in_key: false,
            correct: None,
            steps: Steps {
                on: false,
                length: 5,
                velocity: 0,
                beyond: None,
                down: vec![],
                chord: vec![],
                ties: 0,
                trail: vec![],
            },
            ghosted: false,
            others: vec![],
            drums: true,
            look: NoteLook::default(),
            pen: Default::default(),
            in_time: false,
            spray: Default::default(),
        }
    }
}
impl Tools {
    pub fn quant(&self, grid: u32) -> Quant {
        Quant {
            grid: RATES
                .get(self.grid)
                .filter(|_| self.grid <= SLOWEST)
                .map_or(grid, |r| r.0),
            strength: self.strength,
            swing: self.swing,
            window: self.window,
            starts: self.starts,
            ends: self.ends,
            lengths: self.lengths,
        }
    }
    /// Keep the settings when another project comes on show.
    pub fn take_over(&mut self, from: &Self) {
        *self = Self {
            keys: std::mem::take(&mut self.keys),
            here: self.here,
            pads: std::mem::take(&mut self.pads),
            ghosts: self.ghosts.clone(),
            live: vec![],
            page: from.page,
            row: from.row,
            top: from.top,
            tool: from.tool,
            brush: from.brush,
            fold: from.fold,
            correct: from.correct,
            ghosted: self.ghosted,
            others: std::mem::take(&mut self.others),
            open: from.open,
            focus: from.focus,
            look: from.look.clone(),
            steps: Steps {
                length: from.steps.length,
                velocity: from.steps.velocity,
                ..Self::default().steps
            },
            ..*from
        };
    }
}

/// Velocity of a note, or how fast its key comes up.
pub fn level_of(n: &Note, lift: bool) -> u8 {
    match lift {
        true => n.expression.lift.unwrap_or(LIFT),
        false => n.velocity,
    }
}
pub fn put_level(n: &mut Note, lift: bool, v: i32) {
    match lift {
        true => n.expression.lift = Some(loud(v)),
        false => n.velocity = loud(v),
    }
}
/// Two notes from one, with their parts of what it does over its life. How
/// its key comes up belongs to the second.
fn cut(n: &Note, at: u32, bpm: crate::session::Bpm) -> [Note; 2] {
    let share = (at - n.tick) as f64 / n.len as f64;
    let mut a = Note {
        len: at - n.tick,
        expression: n.expression.part(0., share),
        ..*n
    };
    a.expression.lift = None;
    let b = Note {
        tick: at,
        len: n.tick + n.len - at,
        expression: n.expression.part(share, 1.).since(at - n.tick, bpm),
        ..*n
    };
    [a, b]
}
/// One note from two. It begins like the first and goes on like the second.
fn joined(a: &Note, b: &Note) -> Note {
    let end = (a.tick + a.len).max(b.tick + b.len);
    let len = end - a.tick;
    let mut out = Note { len, ..*a };
    out.expression.lift = b.expression.lift;
    let place = |n: &Note, t: u16| {
        let tick = n.tick as f64 + t as f64 / LIFE as f64 * n.len as f64;
        ((tick - a.tick as f64) / len as f64 * LIFE as f64).round() as u16
    };
    for lane in Lane::ALL {
        let (one, two) = (a.expression.points(lane), b.expression.points(lane));
        if one == two && one.len() <= 1 {
            continue;
        }
        let whole = |points: Vec<Point>| match points.is_empty() {
            true => vec![(0, lane.rest())],
            false => points,
        };
        let (one, two) = (whole(one), whole(two));
        let turn = place(b, 0);
        let mut all: Vec<Point> = one.iter().map(|p| (place(a, p.0), p.1)).collect();
        all.retain(|p| p.0 < turn);
        let last = one.last().map_or(0, |p| p.1);
        let meets = two[0].1 == last;
        // Two cuts of one line meet in one point.
        if !meets {
            all.push((turn.saturating_sub(1), last));
        }
        all.extend(two.iter().map(|p| (place(b, p.0), p.1)));
        out.expression.draw(lane, all);
    }
    out
}

/// The key in a list of them at a tick.
pub(super) fn key_among(all: &[(u32, Option<ProjectKey>)], tick: u32) -> Option<ProjectKey> {
    let i = all.partition_point(|k| k.0 <= tick).max(1) - 1;
    all.get(i).and_then(|k| k.1)
}
/// Notes that take over from each other: those on one row of one clip.
fn voice(n: &Note) -> (u8, u16) {
    (n.key, n.ops.layer)
}
fn turned(v: i64, d: i8, by: i64, (low, high): (i64, i64)) -> i64 {
    (v + d as i64 * by).clamp(low, high)
}
fn round(at: usize, d: i8, count: usize) -> usize {
    (at as i64 + d as i64).rem_euclid(count as i64) as usize
}

/// A drag of one of the tools. Heights are rows from the bottom.
pub enum Drag {
    Knife {
        from: (f64, f32),
        to: (f64, f32),
    },
    /// Notes under the way of the pointer, and where it was last.
    Erase {
        gone: Vec<bool>,
        last: (f32, f32),
    },
    Glue {
        hit: Vec<bool>,
        last: (f32, f32),
    },
    /// Two corners: a cut at every grid line between them, or the part of the
    /// notes there that goes.
    Slice {
        from: (f64, f32),
        to: (f64, f32),
    },
    Rub {
        from: (f64, f32),
        to: (f64, f32),
    },
    /// Ticks from where time is marked to where.
    Time {
        from: f64,
        to: f64,
    },
    /// The selection from its start, by the ratio of two lengths.
    Stretch {
        start: u32,
        whole: u32,
        now: u32,
    },
    Stamp {
        notes: Vec<Note>,
        cell: (u32, u32),
    },
    Brush {
        levels: Vec<Option<u8>>,
        last: (f64, i32),
        open: Vec<bool>,
    },
    Spray {
        notes: Vec<Note>,
        way: spray::Way,
        salt: u64,
    },
}
impl Drag {
    /// A note as the running drag leaves it.
    pub(super) fn shape(&self, roll: &Roll, i: usize, n: &mut Note) {
        match self {
            Self::Stretch { start, whole, now } if roll.picked[i] => {
                *n = scaled(n, *start, (*now, *whole));
                n.tick = n.tick.min(roll.ticks - 1);
                n.len = n.len.min(roll.ticks - n.tick);
            }
            Self::Brush { levels, .. } => {
                if let Some(v) = levels[i] {
                    put_level(n, roll.lifting(), v.into());
                }
            }
            _ => {}
        }
    }
}
/// A note farther from `start` and longer by a ratio.
fn scaled(n: &Note, start: u32, (a, b): (u32, u32)) -> Note {
    let by = |v: u32| ((v as u64 * a as u64 * 2 + b as u64) / (b as u64 * 2)) as u32;
    let tick = start + by(n.tick - start);
    let end = start + by(n.tick + n.len - start);
    Note {
        tick,
        len: end.max(tick + 1) - tick,
        ..*n
    }
}

impl Roll {
    /// Height of the pointer in rows, counted from the lowest.
    fn height(f: &Frame, y: f32) -> f32 {
        f.top as f32 - (y - f.area.y) / f.row
    }
    pub(super) fn fitting(&self, key: u8, tick: u32) -> u8 {
        let guide = self.guide(tick).filter(|_| key < LANES);
        guide.map_or(key, |k| k.snap(key, Pull::Nearest))
    }
    /// The key of a note after so many steps through the project's key, and so
    /// many semitones.
    pub(super) fn carried(&self, n: &Note, steps: i32, keys: i32) -> u8 {
        let key = i32::from(n.key);
        let key = match self.key_at(n.tick).filter(|_| steps != 0) {
            Some(k) => k.step(key, steps),
            None => key + steps,
        };
        (key + keys).clamp(0, 127) as u8
    }
    /// As much of a move through the key as leaves every note in range.
    pub(super) fn steps_within(&self, want: i32, keys: i32) -> i32 {
        let fits = |steps: i32| {
            let all = self.notes.iter().zip(&self.picked).filter(|p| *p.1);
            let mut all = all.map(|p| p.0).filter(|n| !is_hit(n));
            all.all(|n| {
                let key = i32::from(n.key);
                let key = match self.key_at(n.tick).filter(|_| steps != 0) {
                    Some(k) => k.step(key, steps),
                    None => key + steps,
                };
                (0..128).contains(&(key + keys))
            })
        };
        let mut at = want;
        while at != 0 && !fits(at) {
            at -= at.signum();
        }
        at
    }
    /// Move the selection by a note of the key, as part of one gesture.
    pub(super) fn climb(&mut self, d: i32) -> Result<()> {
        self.nudge(0, 0, 0, 0, 0)?;
        let Some(Gesture::Nudge { steps, keys, .. }) = self.held.as_ref().map(|h| &h.gesture)
        else {
            return Ok(());
        };
        let (from, keys) = (*steps, *keys);
        let to = from + d;
        if self.steps_within(to, keys) == to {
            if let Some(Gesture::Nudge { steps, .. }) = self.held.as_mut().map(|h| &mut h.gesture) {
                *steps = to;
            }
        }
        Ok(())
    }
    /// The key of the note cursor after so many steps.
    pub(super) fn walked(&self, d: i8) -> u8 {
        let (key, d) = (self.cursor.1, d as i32);
        if d % 12 == 0 && key < LANES {
            let to = (key as i32 + d).clamp(0, 127) as u8;
            return if d == 0 { key } else { self.rows.near(to) };
        }
        match self
            .guide(self.cursor.0)
            .filter(|_| self.rows.count() == 128)
        {
            Some(k) => u8::try_from(k.step(key.into(), d))
                .ok()
                .filter(|k| *k < 128)
                .unwrap_or(key),
            None => self.rows.walk(key, d),
        }
    }
    /// Notes that a tool works on: the selected ones, or all.
    fn targets(&self) -> Vec<usize> {
        let every = self.first().is_none();
        let all = 0..self.notes.len();
        all.filter(|i| every || self.picked[*i]).collect()
    }
    /// First start and last end of some notes.
    fn extent(&self, of: &[usize]) -> (u32, u32) {
        let all = || of.iter().map(|i| &self.notes[*i]);
        (
            all().map(|n| n.tick).min().unwrap_or(0),
            all().map(|n| n.tick + n.len).max().unwrap_or(0),
        )
    }
    /// The notes with new ones in some places. Says how many changed, and how
    /// many met on the same start and key.
    pub(super) fn retouched(&self, new: Vec<(usize, Note)>, what: &str) -> Result<Edit> {
        let end = new.iter().map(|(_, n)| n.tick as u64 + n.len as u64).max();
        ensure!(
            end.unwrap_or(0) <= (MAX_BARS * BAR) as u64,
            "The notes would pass the longest sequence of {MAX_BARS} bars"
        );
        let mut all: Vec<_> = self
            .notes
            .iter()
            .copied()
            .zip(self.picked.clone())
            .collect();
        let mut changed = 0;
        for (i, n) in new {
            changed += usize::from(all[i].0 != n);
            all[i].0 = n;
        }
        let whose = if self.first().is_none() {
            " of all"
        } else {
            ""
        };
        let mut edit = self.edit(
            all,
            &format!("{what}   •   {}{whose} changed", plural(changed)),
        );
        let lost = self.notes.len() - edit.notes.len();
        if lost > 0 {
            edit.label += &format!(", {} met another", plural(lost));
        }
        if edit.bars * BAR > self.ticks {
            edit.label += &format!("   •   Sequence is now {} bars long", edit.bars);
        }
        Ok(edit)
    }
    fn each(&self, what: &str, change: impl Fn(&Note) -> Note) -> Result<Option<Edit>> {
        let new = self.targets().into_iter();
        let new = new.map(|i| (i, change(&self.notes[i]))).collect();
        self.retouched(new, what).map(Some)
    }
    /// Other notes in place of some, which become the selection.
    fn replaced(&self, gone: &[usize], new: Vec<Note>, label: String) -> Result<Edit> {
        let mut stays = vec![true; self.notes.len()];
        gone.iter().for_each(|i| stays[*i] = false);
        let kept = (0..self.notes.len()).filter(|i| stays[*i]);
        let mut all: Vec<_> = kept.map(|i| (self.notes[i], self.picked[i])).collect();
        ensure!(all.len() + new.len() <= MAX_NOTES, "This sequence is full");
        all.extend(new.into_iter().map(|n| (n, true)));
        Ok(self.edit(all, &label))
    }

    // ------------------------------------------------------------ pointer

    pub(super) fn tool_press(&mut self, f: &Frame, x: f32, y: f32) -> Option<Drag> {
        let tick = f.tick(x);
        let under = self.touch(f, x, y).map(|h| h.0);
        let marks = |i: Option<usize>| {
            let mut all = vec![false; self.notes.len()];
            if let Some(i) = i {
                all[i] = true;
            }
            all
        };
        let last = (x, y);
        Some(match self.tools.tool {
            Tool::Plain | Tool::Pitch | Tool::Vibrato | Tool::Audition => return None,
            Tool::Spray => {
                self.open().ok()?;
                self.picked.fill(false);
                self.spray_begin(tick, Self::height(f, y))
            }
            Tool::Time => {
                self.cursor.0 = self.marks(tick, tick).0.min(self.last_line());
                Drag::Time {
                    from: tick,
                    to: tick,
                }
            }
            Tool::Knife | Tool::Eraser if self.tools.second => {
                let from = (tick, Self::height(f, y));
                match self.tools.tool {
                    Tool::Knife => Drag::Slice { from, to: from },
                    _ => Drag::Rub { from, to: from },
                }
            }
            Tool::Knife => {
                let from = (tick, Self::height(f, y));
                Drag::Knife { from, to: from }
            }
            Tool::Eraser => Drag::Erase {
                gone: marks(under),
                last,
            },
            Tool::Glue => Drag::Glue {
                hit: marks(under),
                last,
            },
            Tool::Stretch => {
                if let Some(i) = under.filter(|i| !self.picked[*i]) {
                    self.only(i);
                }
                self.first()?;
                let (start, end) = self.extent(&self.targets());
                let whole = end - start;
                Drag::Stretch {
                    start,
                    whole,
                    now: whole,
                }
            }
            Tool::Stamp => {
                let key = f.key(y);
                let inside = (0. ..self.ticks as f64).contains(&tick) && self.rows.holds(key);
                if !inside || self.blank(key as u8).is_err() {
                    return None;
                }
                let step = self.step();
                let at = match self.snap && !self.mods.fine() {
                    true => self.meters.floor(tick as u32, step),
                    false => tick as u32,
                };
                self.picked.fill(false);
                self.cursor = (at, key as u8);
                let cell = (at, self.meters.after(at, step).min(self.ticks));
                Drag::Stamp {
                    notes: self.stamped(at, key as u8, self.len.min(self.ticks - at)),
                    cell,
                }
            }
        })
    }
    pub(super) fn brush_press(&self, f: &Frame, x: f32, v: i32, lift: bool) -> Drag {
        let mut levels = vec![None; self.notes.len()];
        let open = self.unshielded();
        if let Some(i) = self.bar_at(f, x).filter(|i| open[*i]) {
            let tick = self.notes[i].tick;
            for (k, n) in self.notes.iter().enumerate() {
                if n.tick == tick && open[k] {
                    levels[k] = Some(loud(v));
                }
            }
        }
        let _ = lift;
        Drag::Brush {
            levels,
            last: (f.tick(x), v),
            open,
        }
    }
    pub(super) fn tool_motion(
        &mut self,
        drag: &mut Drag,
        f: &Frame,
        area: &Area,
        from: (f64, i32),
        (x, y): (f32, f32),
    ) {
        let tick = f.tick(x);
        if let Drag::Spray { .. } = drag {
            return self.spray_on(drag, tick, Self::height(f, y));
        }
        match drag {
            Drag::Spray { .. } => {}
            Drag::Knife { to, .. } | Drag::Slice { to, .. } | Drag::Rub { to, .. } => {
                *to = (tick, Self::height(f, y))
            }
            Drag::Time { from, to } => {
                *to = tick;
                let range = self.marks(*from, *to);
                self.pick_time(range);
            }
            Drag::Erase { gone: hit, last } | Drag::Glue { hit, last } => {
                // Whatever lies between two places of a fast pointer counts.
                let (dx, dy) = (x - last.0, y - last.1);
                let count = (dx.hypot(dy) / 3.).ceil().clamp(1., 400.);
                for k in 1..=count as i32 {
                    let t = k as f32 / count;
                    if let Some((i, _)) = self.touch(f, last.0 + dx * t, last.1 + dy * t) {
                        hit[i] = true;
                    }
                }
                *last = (x, y);
            }
            Drag::Stretch { start, whole, now } => {
                let first = *start as f64;
                let share = (tick - first) / (from.0 - first).max(1.);
                let end = self.near(first + *whole as f64 * share.max(0.));
                let least = if self.snap && !self.mods.fine() {
                    self.step().min(*whole)
                } else {
                    SHORTEST.min(*whole)
                };
                let room = (self.ticks - *start) as i64;
                *now = (end - *start as i64).clamp(least as i64, room.max(least as i64)) as u32;
            }
            Drag::Stamp { notes, cell } => {
                let at = tick.clamp(0., self.ticks as f64 - 1.);
                let end = match self.snap && !self.mods.fine() {
                    true => self.meters.after(at as u32, self.step()),
                    false => at as u32 + 1,
                };
                let end = end.max(cell.1).min(self.ticks);
                notes.iter_mut().for_each(|n| n.len = end - n.tick);
            }
            Drag::Brush { levels, last, open } => {
                let v = velocity_at(area, y);
                let (a, b) = (last.0.min(tick), last.0.max(tick));
                for (i, n) in self.notes.iter().enumerate() {
                    let t = n.tick as f64;
                    if !open[i] || t < a || t > b {
                        continue;
                    }
                    let share = match tick == last.0 {
                        true => 1.,
                        false => (t - last.0) / (tick - last.0),
                    };
                    let level = last.1 as f64 + (v - last.1) as f64 * share;
                    levels[i] = Some(loud(level.round() as i32));
                }
                // Up and down in place goes on changing the notes below.
                if let Some(i) = self.bar_at(f, x).filter(|i| open[*i]) {
                    let here = self.notes[i].tick;
                    for (k, n) in self.notes.iter().enumerate() {
                        if n.tick == here && open[k] {
                            levels[k] = Some(loud(v));
                        }
                    }
                }
                *last = (tick, v);
            }
        }
    }
    pub(super) fn tool_edit(&self, drag: &Drag, moved: bool) -> Option<Edit> {
        match drag {
            Drag::Knife { from, to } => {
                let cuts = self.crossings(*from, if moved { *to } else { *from });
                (!cuts.is_empty()).then(|| self.split(&cuts).ok())?
            }
            Drag::Slice { from, to } => {
                let cuts = self.slices(*from, if moved { *to } else { *from });
                (!cuts.is_empty()).then(|| self.sliced(&cuts).ok())?
            }
            Drag::Rub { from, to } => {
                let (all, range) = self.rubs(*from, if moved { *to } else { *from });
                self.rubbed(&all, range).ok()
            }
            Drag::Time { .. } => None,
            Drag::Erase { gone, .. } => {
                let kept = (0..self.notes.len()).filter(|i| !gone[*i]);
                let kept: Vec<_> = kept.map(|i| (self.notes[i], self.picked[i])).collect();
                let count = self.notes.len() - kept.len();
                (count > 0).then(|| self.edit(kept, &format!("Erased {}", plural(count))))
            }
            Drag::Glue { hit, .. } => {
                let mut all: Vec<usize> = (0..hit.len()).filter(|i| hit[*i]).collect();
                if let [one] = all[..] {
                    // A click joins a note with the next one of its key.
                    let n = self.notes[one];
                    let next = self.notes[one + 1..]
                        .iter()
                        .position(|m| voice(m) == voice(&n));
                    all.extend(next.map(|k| one + 1 + k));
                }
                self.join(&all, true).ok()
            }
            Drag::Stretch { whole, now, .. } => {
                let percent = *now as f64 / *whole as f64 * 100.;
                let mut edit = self.bake("Stretched");
                edit.label += &format!("   •   {}%", percent.round());
                Some(edit)
            }
            Drag::Stamp { notes, .. } => {
                let at = notes.first()?.tick;
                let block: Vec<Note> = notes.iter().map(|n| Note { tick: 0, ..*n }).collect();
                self.paste(&block, at, "Chord added:").ok()
            }
            Drag::Spray { notes, .. } => self.spray_done(notes),
            Drag::Brush { .. } => Some(self.bake(match self.lifting() {
                true => "Release velocity painted on",
                false => "Velocity painted on",
            })),
        }
    }
    /// Notes that the running drag is about to add.
    pub fn stamps(&self) -> &[Note] {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Tool(Drag::Stamp { notes, .. } | Drag::Spray { notes, .. })) => notes,
            _ => &[],
        }
    }
    /// The way of the knife, and the ticks where it cuts notes.
    #[allow(clippy::type_complexity)]
    pub fn blade(&self) -> Option<([(f64, f32); 2], Vec<(usize, u32)>)> {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Tool(Drag::Knife { from, to })) => {
                Some(([*from, *to], self.crossings(*from, *to)))
            }
            _ => None,
        }
    }
    /// Whether a note goes or is joined when the running drag ends.
    pub fn touched(&self, i: usize) -> Option<Tool> {
        match self.held.as_ref().map(|h| &h.gesture)? {
            Gesture::Tool(Drag::Erase { gone, .. }) => gone[i].then_some(Tool::Eraser),
            Gesture::Tool(Drag::Glue { hit, .. }) => hit[i].then_some(Tool::Glue),
            _ => None,
        }
    }

    // -------------------------------------------------------- what tools do

    /// Notes that a line between two places cuts, and where. A line that stays
    /// on one row cuts at its end.
    fn crossings(&self, from: (f64, f32), to: (f64, f32)) -> Vec<(usize, u32)> {
        let level = from.1.floor() == to.1.floor();
        let (low, high) = (from.1.min(to.1), from.1.max(to.1));
        let mut out = vec![];
        for (i, n) in self.notes.iter().enumerate() {
            let row = self.rows.row(n.key.into()) as f32;
            let at = if level {
                (row == to.1.floor()).then_some(to.0)
            } else {
                let middle = row + 0.5;
                let share = (middle - from.1) / (to.1 - from.1);
                let at = from.0 + (to.0 - from.0) * share as f64;
                (low..=high).contains(&middle).then_some(at)
            };
            let Some(at) = at.map(|at| self.near(at)) else {
                continue;
            };
            if (n.tick as i64) < at && at < (n.tick + n.len) as i64 {
                out.push((i, at as u32));
            }
        }
        out
    }
    fn split(&self, cuts: &[(usize, u32)]) -> Result<Edit> {
        let gone: Vec<usize> = cuts.iter().map(|c| c.0).collect();
        let new = cuts
            .iter()
            .flat_map(|c| cut(&self.notes[c.0], c.1, self.bpm))
            .collect();
        self.replaced(&gone, new, format!("Split {}", plural(cuts.len())))
    }
    /// One note from those of each key that touch, or from all of a key.
    fn join(&self, of: &[usize], gaps: bool) -> Result<Edit> {
        let mut open: Vec<(Note, Vec<usize>)> = vec![];
        let mut done: Vec<(Note, Vec<usize>)> = vec![];
        for &i in of {
            let n = self.notes[i];
            match open.iter_mut().find(|o| voice(&o.0) == voice(&n)) {
                Some((a, parts)) if gaps || n.tick <= a.tick + a.len => {
                    *a = joined(a, &n);
                    parts.push(i);
                }
                Some(o) => done.push(std::mem::replace(o, (n, vec![i]))),
                None => open.push((n, vec![i])),
            }
        }
        done.extend(open);
        done.retain(|d| d.1.len() > 1);
        ensure!(!done.is_empty(), "No notes of the same key touch here");
        let gone: Vec<usize> = done.iter().flat_map(|d| d.1.clone()).collect();
        let label = format!("Joined {} into {}", plural(gone.len()), done.len());
        self.replaced(&gone, done.into_iter().map(|d| d.0).collect(), label)
    }
    fn stretched(&self, by: (u32, u32), what: &str) -> Result<Option<Edit>> {
        let of = self.targets();
        // All of a sequence keeps its place from the first bar on.
        let start = match self.first() {
            Some(_) => self.extent(&of).0,
            None => 0,
        };
        self.each(what, |n| scaled(n, start, by))
    }
    /// A chord of the chosen kind on a key.
    fn stamped(&self, tick: u32, key: u8, len: u32) -> Vec<Note> {
        let kind = &STAMPS[self.tools.chord % STAMPS.len()];
        let keys = match key < LANES {
            true => kind.keys(key, self.key_at(tick), self.tools.voicing),
            // There are no chords of drums.
            false => vec![key],
        };
        let Ok(ops) = self.blank(key) else {
            return vec![];
        };
        let note = |key| Note {
            tick,
            key,
            len,
            velocity: self.velocity,
            expression: Default::default(),
            ops,
        };
        keys.into_iter().map(note).collect()
    }
    /// Delay the notes of every chord one after another. Their ends stay.
    fn strummed(&self, down: bool) -> Vec<(usize, Note)> {
        let (time, bend) = (self.tools.strum as f64, self.tools.curve as f64);
        let of = self.targets();
        let mut out = vec![];
        let of = self.by_clip(&of);
        let chords = of
            .iter()
            .flat_map(|of| of.chunk_by(|a, b| self.notes[*a].tick == self.notes[*b].tick));
        for chord in chords {
            let last = chord.len().max(2) as f64 - 1.;
            for (k, &i) in chord.iter().enumerate() {
                let k = if down { chord.len() - 1 - k } else { k } as f64;
                let share = (k / last).xpowf(2f64.xpowf(bend / 50.));
                let n = self.notes[i];
                let by = ((time * share).round() as u32).min(n.len.saturating_sub(SHORTEST));
                out.push((
                    i,
                    Note {
                        tick: n.tick + by,
                        len: n.len - by,
                        ..n
                    },
                ));
            }
        }
        out
    }
    /// Move velocities towards one value, or away from it.
    fn spread(&self, apart: bool) -> Result<Option<Edit>> {
        let of = self.targets();
        let sum: u32 = of.iter().map(|i| u32::from(self.notes[*i].velocity)).sum();
        let center = match self.tools.center {
            0 => sum as f64 / of.len().max(1) as f64,
            v => v as f64,
        };
        let by = self.tools.amount as f64 / 100. * if apart { 1. } else { -1. };
        let what = if apart { "Expanded" } else { "Compressed" };
        let what = format!("{what} around {}", center.round());
        self.each(&what, |n| {
            let v = center + (n.velocity as f64 - center) * (1. + by);
            Note {
                velocity: loud(v.round() as i32),
                ..*n
            }
        })
    }
    fn humanized(&self) -> Result<Option<Edit>> {
        let t = &self.tools;
        let (late, louder, seed) = (t.late as u64, t.loud as u64, t.seed as u64);
        self.each(&format!("Humanized with seed {seed}"), |n| {
            let h = hash(hash(seed, n.tick as u64), n.key as u64);
            // An even pick from as far below as above.
            let pick = |h: u64, by: u64| (((h >> 32) * (2 * by + 1)) >> 32) as i64 - by as i64;
            let last = (self.ticks - n.len) as i64;
            let tick = (n.tick as i64 + pick(hash(h, 1), late)).clamp(0, last);
            Note {
                tick: tick as u32,
                velocity: loud(n.velocity as i32 + pick(hash(h, 2), louder) as i32),
                ..*n
            }
        })
    }
    /// Let every note last until the next one begins.
    fn legato(&self) -> Result<Option<Edit>> {
        let of = self.targets();
        let starts: BTreeMap<u16, Vec<u32>> = self
            .by_clip(&of)
            .into_iter()
            .map(|of| {
                let starts = of.iter().map(|i| self.notes[*i].tick);
                (self.notes[of[0]].ops.layer, starts.collect())
            })
            .collect();
        self.each("Legato", |n| {
            let Some(starts) = starts.get(&n.ops.layer) else {
                return *n;
            };
            let next = starts.partition_point(|t| *t <= n.tick + CHORD);
            let len = starts.get(next).map_or(n.len, |t| t - n.tick);
            Note { len, ..*n }
        })
    }
    /// End notes where the next one of the same key begins.
    fn trimmed(&self) -> Result<Option<Edit>> {
        self.each("Overlaps removed", |n| {
            let from = self.notes.partition_point(|m| m.tick <= n.tick);
            let next = self.notes[from..].iter().find(|m| voice(m) == voice(n));
            let len = next.map_or(n.len, |m| n.len.min(m.tick - n.tick));
            Note { len, ..*n }
        })
    }
    /// Keep one of the notes that begin together on one key.
    fn single(&self) -> Result<Option<Edit>> {
        let mut kept: Vec<(Note, bool)> = vec![];
        let every = self.first().is_none();
        let mut lost = 0;
        for (i, n) in self.notes.iter().enumerate() {
            let twin = kept
                .iter_mut()
                .rev()
                .take_while(|k| k.0.tick + TWICE > n.tick);
            let twin = twin
                .filter(|_| every || self.picked[i])
                .find(|k| voice(&k.0) == voice(n));
            match twin {
                Some((a, _)) => {
                    let end = (a.tick + a.len).max(n.tick + n.len);
                    (a.len, a.velocity) = (end - a.tick, a.velocity.max(n.velocity));
                    lost += 1;
                }
                None => kept.push((*n, self.picked[i])),
            }
        }
        Ok(Some(self.edit(
            kept,
            &format!("Removed {} played twice", plural(lost)),
        )))
    }
    /// Turn notes around in time, in pitch or both.
    fn turned(&self, time: bool, pitch: bool) -> Result<Option<Edit>> {
        let of = self.targets();
        let (start, end) = self.extent(&of);
        let tuned = || of.iter().map(|i| &self.notes[*i]).filter(|n| !is_hit(n));
        let keys = || tuned().map(|n| i32::from(n.key));
        let (low, high) = (keys().min().unwrap_or(0), keys().max().unwrap_or(0));
        let what = match (time, pitch) {
            (true, true) => "Mirrored",
            (true, _) => "Reversed",
            _ => "Inverted",
        };
        self.each(what, |n| {
            let mut out = *n;
            if time {
                out.tick = start + end - n.tick - n.len;
            }
            if pitch && !is_hit(n) {
                let key = i32::from(n.key);
                let key = match self.guide(n.tick) {
                    Some(k) => k.nth(k.index(low) + k.index(high) - k.index(key)),
                    None => low + high - key,
                };
                out.key = key.clamp(0, 127) as u8;
            }
            out
        })
    }
    /// What the quantize page would do, for the notes it would change.
    pub fn preview(&self) -> Vec<Note> {
        let t = &self.tools;
        if !t.open || t.page != desk::QUANTIZE || !t.preview || self.holding() {
            return vec![];
        }
        let q = t.quant(self.step());
        let of = self.targets().into_iter().map(|i| &self.notes[i]);
        of.map(|n| (n, q.note(&self.meters, n, self.ticks)))
            .filter(|(a, b)| *a != b)
            .map(|p| p.1)
            .collect()
    }

    // ----------------------------------------------------------- step input

    /// The tick that the next step is written to.
    pub fn step_at(&self) -> u32 {
        let beyond = self.tools.steps.beyond;
        let beyond = beyond.filter(|b| b.0 == self.cursor.0);
        beyond.map_or(self.cursor.0, |b| b.1)
    }
    pub fn step_length(&self) -> u32 {
        RATES[self.tools.steps.length.min(SLOWEST)].0
    }
    fn step_to(&mut self, at: u32) {
        let inside = at.min(self.last_line());
        self.cursor.0 = if at < self.ticks { at } else { inside };
        self.anchor = None;
        self.tools.steps.beyond = (at >= self.ticks).then_some((inside, at));
    }
    /// A key went down. It belongs to the chord until all are up again.
    pub fn step_down(&mut self, key: u8, velocity: u8) {
        let s = &mut self.tools.steps;
        let velocity = if s.velocity > 0 { s.velocity } else { velocity };
        s.chord.retain(|c| c.0 != key);
        s.chord.push((key, velocity.clamp(1, 127)));
        if !s.down.contains(&key) {
            s.down.push(key);
        }
    }
    /// A key came up. Gives the chord once it was the last.
    pub fn step_up(&mut self, key: u8) -> Result<Option<Edit>> {
        let s = &mut self.tools.steps;
        s.down.retain(|k| *k != key);
        if !s.down.is_empty() || s.chord.is_empty() {
            return Ok(None);
        }
        let mut chord = std::mem::take(&mut s.chord);
        chord.sort_unstable();
        let len = self.step_length() * (1 + std::mem::take(&mut self.tools.steps.ties));
        let at = self.step_at();
        let block: Vec<Note> = chord
            .iter()
            .map(|&(key, velocity)| Note {
                tick: 0,
                key,
                len,
                velocity,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        self.trust(at);
        let edit = self.paste(&block, at, "Step written:")?;
        let keys = chord.iter().map(|c| c.0).collect();
        self.tools.steps.trail.push(Walked::Notes { at, keys, len });
        Ok(Some(edit))
    }
    /// Go on after a step that was written.
    pub fn step_on(&mut self) {
        let end = match self.tools.steps.trail.last() {
            Some(Walked::Notes { at, len, .. }) => at + len,
            Some(Walked::Tie { at, by }) => at + by,
            _ => return,
        };
        self.step_to(end);
    }
    /// Bring the note cursor into view.
    pub fn step_show(&mut self, area: Area) {
        self.reveal(area);
    }
    /// Forget what lies behind, unless the last step ended here.
    fn trust(&mut self, at: u32) {
        let end = |w: &Walked| match w {
            Walked::Notes { at, len, .. } => at + len,
            Walked::Rest { at } => *at,
            Walked::Tie { at, by } => at + by,
        };
        if self.tools.steps.trail.last().is_some_and(|w| end(w) != at) {
            self.tools.steps.trail.clear();
        }
    }
    /// Drop keys that are held, as when a keyboard goes away.
    pub fn step_drop(&mut self) {
        let s = &mut self.tools.steps;
        s.down.clear();
        s.chord.clear();
        s.ties = 0;
    }
    /// The notes the last step wrote, while they are still there.
    fn walked_notes(&self) -> Vec<usize> {
        let all = self.tools.steps.trail.iter().rev();
        let last = all.into_iter().find_map(|w| match w {
            Walked::Notes { at, keys, .. } => Some((*at, keys)),
            _ => None,
        });
        let Some((at, keys)) = last else {
            return vec![];
        };
        keys.iter()
            .filter_map(|k| self.at((at, self.row_of(*k))))
            .collect()
    }
    fn step_key(&mut self, act: Act) -> Result<Option<Edit>> {
        ensure!(self.tools.steps.on, "Turn step input on first");
        let (at, len) = (self.step_at(), self.step_length());
        self.trust(at);
        match act {
            Act::Rest => {
                ensure!(at + len < MAX_BARS * BAR, "The longest sequence ends here");
                self.tools.steps.trail.push(Walked::Rest { at: at + len });
                self.step_to(at + len);
            }
            Act::Tie if !self.tools.steps.chord.is_empty() => self.tools.steps.ties += 1,
            Act::Tie => {
                let of = self.walked_notes();
                let rested = matches!(self.tools.steps.trail.last(), Some(Walked::Rest { .. }));
                ensure!(!of.is_empty() && !rested, "Write a step before tying it");
                let new = of.iter().map(|&i| {
                    let n = self.notes[i];
                    let len = at + len - n.tick;
                    (i, Note { len, ..n })
                });
                let edit = self.retouched(new.collect(), "Step tied")?;
                self.tools.steps.trail.push(Walked::Tie { at, by: len });
                return Ok(Some(edit));
            }
            _ => match self.tools.steps.trail.last().cloned() {
                None => {
                    ensure!(at > 0, "This is the first step");
                    self.step_to(at.saturating_sub(len));
                }
                Some(Walked::Rest { at }) => {
                    self.tools.steps.trail.pop();
                    let before = self.tools.steps.trail.last().map(|w| match w {
                        Walked::Notes { at, len, .. } => at + len,
                        Walked::Rest { at } => *at,
                        Walked::Tie { at, by } => at + by,
                    });
                    self.step_to(before.unwrap_or(at.saturating_sub(len)));
                }
                Some(Walked::Tie { at, .. }) => {
                    let of = self.walked_notes();
                    self.tools.steps.trail.pop();
                    self.step_to(at);
                    let new = of.iter().map(|&i| {
                        let n = self.notes[i];
                        let len = (at - n.tick).max(1);
                        (i, Note { len, ..n })
                    });
                    let mut edit = self.retouched(new.collect(), "Tie taken back")?;
                    edit.cursor = self.cursor;
                    return Ok(Some(edit));
                }
                Some(Walked::Notes { at, .. }) => {
                    let of = self.walked_notes();
                    self.tools.steps.trail.pop();
                    self.step_to(at);
                    let kept = (0..self.notes.len()).filter(|i| !of.contains(i));
                    let kept = kept.map(|i| (self.notes[i], self.picked[i])).collect();
                    let label = format!("Took back {}", plural(of.len()));
                    return Ok(Some(self.edit(kept, &label)));
                }
            },
        }
        Ok(None)
    }

    // ---------------------------------------------------------------- keys

    /// Turn a setting one way.
    fn set(&mut self, act: Act, d: i8) -> Result<()> {
        let roll = self.desk_rate(SLOWEST + 1);
        let rate = |i: usize| match i <= SLOWEST {
            true => RATES[i].1.to_string(),
            false => roll.clone(),
        };
        let by = i32::from(d);
        let t = &mut self.tools;
        let number =
            |v: u32, by: i64, low: i64, high: i64| turned(v as i64, d, by, (low, high)) as u32;
        match act {
            Act::Pick(tool) => t.tool = if t.tool == tool { Tool::Plain } else { tool },
            Act::Brush => t.brush = !t.brush,
            Act::Ratio => {
                let name = |i: usize| format!("{}:{}", RATIOS[i].0, RATIOS[i].1);
                t.ratio = choices::pick(t.ratio, by, RATIOS.len(), name)?;
            }
            Act::ChordKind => {
                t.chord = choices::pick(t.chord, by, STAMPS.len(), |i| STAMPS[i].name)?;
            }
            Act::Voicing => {
                t.voicing = choices::pick(t.voicing, by, VOICINGS.len(), |i| VOICINGS[i])?;
            }
            Act::StrumTime => t.strum = number(t.strum, 10, 0, PPQ as i64),
            Act::StrumCurve => t.curve = turned(t.curve as i64, d, 10, (-100, 100)) as i32,
            Act::Center => t.center = number(t.center.into(), 8, 0, 127) as u8,
            Act::Amount => t.amount = number(t.amount, 5, 5, 100),
            Act::ReleaseLane => t.release = !t.release,
            Act::Grid => t.grid = choices::pick(t.grid, by, SLOWEST + 2, rate)?,
            Act::Strength => t.strength = number(t.strength, 5, 0, 100),
            Act::Swing => t.swing = number(t.swing, 5, 0, 75),
            Act::Window => t.window = number(t.window, 5, 0, 50),
            Act::Starts => t.starts = !t.starts,
            Act::Ends => (t.ends, t.lengths) = (!t.ends, false),
            Act::Lengths => (t.lengths, t.ends) = (!t.lengths, false),
            Act::Preview => t.preview = !t.preview,
            Act::Late => t.late = number(t.late, 2, 0, STEP as i64),
            Act::Loud => t.loud = number(t.loud, 1, 0, 64),
            Act::Seed => t.seed = number(t.seed, 1, 1, 999),
            Act::Length => t.length = choices::pick(t.length, by, SLOWEST + 1, rate)?,
            Act::Shade => t.shade = !t.shade,
            Act::Fold => {
                let all = Fold::ALL;
                let at = all.iter().position(|f| f.0 == t.fold).unwrap_or(0);
                t.fold = all[choices::pick(at, by, all.len(), |i| all[i].1)?].0;
            }
            Act::InKey => t.in_key = !t.in_key,
            Act::Correct => {
                let all = [Pull::Nearest, Pull::Up, Pull::Down];
                let name = |p: &Pull| match p {
                    Pull::Nearest => "Nearest",
                    Pull::Up => "Up",
                    Pull::Down => "Down",
                };
                t.correct = choices::maybe(&all, &t.correct, by, "Off", name)?;
            }
            Act::StepLength => {
                t.steps.length = choices::pick_to(t.steps.length, by, SLOWEST + 1, rate)?;
            }
            Act::StepVelocity => {
                t.steps.velocity = number(t.steps.velocity.into(), 8, 0, 127) as u8;
            }
            Act::Ghosts => t.ghosted = !t.ghosted,
            Act::Drums => t.drums = !t.drums,
            Act::PitchGrain => {
                t.pen.grain = choices::turn(&feel::Grain::ALL, &t.pen.grain, by, |g| g.name())?;
            }
            Act::GlideLength => t.pen.glide = number(t.pen.glide.into(), 5, 5, 100) as u8,
            Act::VibratoRate => t.pen.rate = number(t.pen.rate.into(), 5, 5, 200) as u16,
            Act::VibratoDepth => t.pen.depth = number(t.pen.depth.into(), 5, 5, 1200) as u16,
            Act::InTime => t.in_time = !t.in_time,
            Act::SprayDensity => {
                t.spray.density = number(t.spray.density.into(), 1, 1, 16) as u8;
            }
            Act::SprayScatter => {
                t.spray.scatter = number(t.spray.scatter.into(), 5, 0, 100) as u8;
            }
            Act::SpraySpread => t.spray.spread = number(t.spray.spread.into(), 1, 0, 24) as u8,
            Act::SprayLow => {
                t.spray.low = number(t.spray.low.into(), 5, 1, 127) as u8;
                t.spray.high = t.spray.high.max(t.spray.low);
            }
            Act::SprayHigh => {
                t.spray.high = number(t.spray.high.into(), 5, 1, 127) as u8;
                t.spray.low = t.spray.low.min(t.spray.high);
            }
            Act::SpraySeed => t.spray.seed = number(t.spray.seed.into(), 1, 1, 999) as u16,
            _ => {}
        }
        self.refold();
        Ok(())
    }
    pub(super) fn tool_key(&mut self, act: Act, d: i8, area: Area) -> Result<Option<Edit>> {
        ensure!(
            !act.wants_notes() || !self.notes.is_empty(),
            "There are no notes yet"
        );
        let what = match act {
            Act::Split => {
                self.aim()?;
                let at = self.cursor.0;
                let over = |i: &usize| {
                    let n = &self.notes[*i];
                    self.picked[*i] && n.tick < at && at < n.tick + n.len
                };
                let cuts: Vec<_> = (0..self.notes.len())
                    .filter(over)
                    .map(|i| (i, at))
                    .collect();
                ensure!(!cuts.is_empty(), "Move the note cursor inside a note");
                self.split(&cuts).map(Some)
            }
            Act::Join => self.join(&self.targets(), d < 0).map(Some),
            Act::Double if d > 0 => self.stretched((2, 1), "Twice as long"),
            Act::Double => self.stretched((1, 2), "Half as long"),
            Act::Stretch => {
                let (a, b) = RATIOS[self.tools.ratio % RATIOS.len()];
                let by = if d > 0 { (a, b) } else { (b, a) };
                self.stretched(by, &format!("Stretched by {}:{}", by.0, by.1))
            }
            Act::Stamp => {
                let (at, key) = self.cursor;
                let block = self.stamped(at, key, self.len);
                let block: Vec<Note> = block.iter().map(|n| Note { tick: 0, ..*n }).collect();
                let name = STAMPS[self.tools.chord % STAMPS.len()].name;
                let mut edit = self.paste(&block, at, &format!("{name}:"))?;
                edit.cursor = (at, key);
                self.reveal(area);
                Ok(Some(edit))
            }
            Act::Strum => {
                let way = if d > 0 {
                    "Strummed up"
                } else {
                    "Strummed down"
                };
                self.retouched(self.strummed(d < 0), way).map(Some)
            }
            Act::Spread => self.spread(d > 0),
            Act::Release => return self.release_by(8 * d as i32),
            Act::ReleaseFine => return self.release_by(d as i32),
            Act::ReleaseRamp => {
                let of = self.targets();
                let (first, last) = (self.notes[of[0]], self.notes[of[of.len() - 1]]);
                ensure!(
                    first.tick < last.tick,
                    "Select notes at two or more positions"
                );
                let (a, b) = (level_of(&first, true) as f32, level_of(&last, true) as f32);
                self.each(&format!("Release velocity ramp {a} to {b}"), |n| {
                    let share = (n.tick - first.tick) as f32 / (last.tick - first.tick) as f32;
                    let mut n = *n;
                    put_level(&mut n, true, (a + (b - a) * share).round() as i32);
                    n
                })
            }
            Act::ReleaseClear => self.each("Release velocity cleared", |n| {
                let mut n = *n;
                n.expression.lift = None;
                n
            }),
            Act::Quantize => {
                let q = self.tools.quant(self.step());
                ensure!(
                    q.starts || q.ends || q.lengths,
                    "Choose starts, ends or lengths first"
                );
                self.each("Quantized", |n| q.note(&self.meters, n, self.ticks))
            }
            Act::Humanize => self.humanized(),
            Act::Legato => self.legato(),
            Act::SetLength => {
                let (len, name) = RATES[self.tools.length.min(SLOWEST)];
                self.each(&format!("Length {name}"), |n| Note {
                    len: len.min(self.ticks - n.tick),
                    ..*n
                })
            }
            Act::Overlaps => self.trimmed(),
            Act::Doubles => self.single(),
            Act::Degree => {
                ensure!(self.keyed(), NO_KEY);
                self.climb(d as i32)?;
                Ok(None)
            }
            Act::Snap(pull) => {
                ensure!(self.keyed(), NO_KEY);
                self.each("Snapped to the key", |n| {
                    let here = self.key_at(n.tick).filter(|_| !is_hit(n));
                    let key = here.map_or(n.key, |k| k.snap(n.key, pull));
                    Note { key, ..*n }
                })
            }
            Act::Invert => self.turned(false, true),
            Act::Reverse => self.turned(true, false),
            Act::Mirror => self.turned(true, true),
            Act::RowMute => {
                let key = self.cursor.1;
                let mine = |n: &&Note| n.key == key;
                let count = self.notes.iter().filter(mine).count();
                ensure!(count > 0, "No notes on this row");
                let mute = !self.row_muted(key);
                let all = self.notes.iter().zip(&self.picked).map(|(n, on)| {
                    let mut n = *n;
                    if n.key == key {
                        n.ops.mute = mute;
                    }
                    (n, *on)
                });
                let what = if mute { "Muted" } else { "Unmuted" };
                let label = format!("{what} {} on this row", plural(count));
                Ok(Some(self.edit(all.collect(), &label)))
            }
            Act::Rest | Act::Tie | Act::Back => self.step_key(act),
            Act::Glide => {
                let all = self.glide()?;
                self.retouched(all, "Glide to the next note").map(Some)
            }
            Act::Vibrato => {
                let (all, whole) = self.vibrato(d < 0)?;
                let what = if d < 0 { "Straight pitch" } else { "Vibrato" };
                let mut edit = self.retouched(all, what)?;
                if !whole {
                    edit.label += "   •   As far as 512 points go";
                }
                Ok(Some(edit))
            }
            act => {
                self.set(act, d)?;
                Ok(None)
            }
        };
        what
    }
    pub fn row_muted(&self, key: u8) -> bool {
        let mut mine = self.notes.iter().filter(|n| n.key == key).peekable();
        mine.peek().is_some() && mine.all(|n| n.ops.mute)
    }
    /// Whether the project has a key anywhere in this sequence.
    pub fn keyed(&self) -> bool {
        self.tools.keys.iter().any(|k| k.1.is_some())
    }
    fn release_by(&mut self, by: i32) -> Result<Option<Edit>> {
        self.nudge(0, 0, 0, 0, 0)?;
        if let Some(Gesture::Nudge { lift, .. }) = self.held.as_mut().map(|h| &mut h.gesture) {
            *lift = (*lift + by).clamp(-126, 126);
        }
        Ok(None)
    }
    /// Why a tool cannot do anything now.
    pub fn desk_refusal(&self, act: Act, way: i8) -> Option<&'static str> {
        let (tick, key) = self.cursor;
        let under = |n: &Note| n.key == key && n.tick <= tick && tick < n.tick + n.len;
        let steps = &self.tools.steps;
        match act {
            act if act.wants_notes() && self.notes.is_empty() => Some("There are no notes yet"),
            Act::Snap(_) | Act::Degree if !self.keyed() => Some(NO_KEY),
            Act::Split => {
                let inside = |n: &Note| n.tick < tick && tick < n.tick + n.len;
                let all = self.notes.iter().zip(&self.picked);
                let on = match self.first() {
                    Some(_) => all.into_iter().any(|p| *p.1 && inside(p.0)),
                    None => self.beneath().is_some_and(|i| inside(&self.notes[i])),
                };
                (!on).then_some("Move the note cursor inside a note")
            }
            Act::Join => {
                // The last end on every key so far.
                let mut ends = BTreeMap::new();
                let meets = |i: usize| {
                    let n = &self.notes[i];
                    let end = n.tick + n.len;
                    let last = ends.insert(voice(n), end);
                    ends.entry(voice(n))
                        .and_modify(|e| *e = end.max(last.unwrap_or(0)));
                    last.is_some_and(|last| way < 0 || n.tick <= last)
                };
                let any = self.targets().into_iter().any(meets);
                (!any).then_some("No notes of the same key touch here")
            }
            Act::Degree | Act::Release | Act::ReleaseFine
                if self.count() == 0 && !self.notes.iter().any(under) =>
            {
                Some("Select notes first")
            }
            Act::ReleaseRamp => {
                let of = self.targets();
                let ticks = of.first().zip(of.last());
                let one = ticks.is_none_or(|(a, b)| self.notes[*a].tick == self.notes[*b].tick);
                one.then_some("Select notes at two or more positions")
            }
            Act::Quantize => {
                let t = &self.tools;
                let any = t.starts || t.ends || t.lengths;
                (!any).then_some("Choose starts, ends or lengths first")
            }
            Act::Glide => self.pen_refusal(true),
            Act::Vibrato => self.pen_refusal(false),
            Act::RowMute => {
                let none = !self.notes.iter().any(|n| n.key == key);
                none.then_some("No notes on this row")
            }
            Act::Rest | Act::Tie | Act::Back if !steps.on => Some("Turn step input on first"),
            Act::Tie => {
                let rested = matches!(steps.trail.last(), Some(Walked::Rest { .. }));
                let none = rested || self.walked_notes().is_empty();
                (steps.chord.is_empty() && none).then_some("Write a step before tying it")
            }
            Act::Back if steps.trail.is_empty() && self.step_at() == 0 => {
                Some("This is the first step")
            }
            _ => None,
        }
    }
    /// What the selected notes are called, or those that sound: held keys, or
    /// else what the playhead goes over.
    pub fn chord_name(&self, playing: bool) -> Option<String> {
        let t = &self.tools;
        let at = self.playhead.filter(|_| playing).map(|p| p as u32);
        let tick = at.unwrap_or(self.cursor.0);
        let keys: Vec<u8> = if !t.live.is_empty() {
            t.live.clone()
        } else if let Some(at) = at {
            let all = self.sounding_at(at);
            all.iter().filter(|n| !is_hit(n)).map(|n| n.key).collect()
        } else {
            let on = |i: &usize| self.picked[*i];
            let all = (0..self.notes.len()).filter(on);
            let all = all.map(|i| self.shown(i)).filter(|n| !is_hit(n));
            all.map(|n| n.key).collect()
        };
        key::chord(&keys, self.key_at(tick))
    }
    /// Notes that sound at a tick.
    pub fn sounding_at(&self, tick: u32) -> Vec<Note> {
        let on = |n: &&Note| n.tick <= tick && tick < n.tick + n.len && !n.ops.mute;
        self.notes.iter().filter(on).copied().collect()
    }
}
pub const NO_KEY: &str = "Choose a key for the project first";
