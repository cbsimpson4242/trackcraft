// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes, clip slots and how each clip launches. A slot holds a clip of its
//! own track, so its audio or notes live in that track's media like any other
//! clip. Everything here is plain data and arithmetic: the engine, the editor
//! and the printed arrangement share it, so they agree on every frame.
use super::takes::rounds::{Plays, Rounds};
use self::road::Gauge;
use super::{
    mixed::Kind,
    notefx::{Part, Plan, Song, Turn},
    *,
};
use crate::audio::{
    automation::{self, dice, dice::Pass},
    Launch,
};
use std::{
    borrow::Cow,
};

pub mod manner;
pub mod road;
pub mod rounds;
pub mod step;
pub mod sweeps;
pub use manner::{Hand, Habits, Manner, Release, Start};
pub use sweeps::{Ending, Rail, Sweep};

/// Scenes a project shows until some are added or removed.
pub const SCENES: usize = 16;
pub const MAX_SCENES: usize = 512;
/// Frames over which one clip hands over to the next, at the rate of files.
/// Under three milliseconds.
pub const BLEND: u64 = 128;
/// Clips one captured performance may print.
const MAX_PRINTED: usize = 65_536;
const MAX_NAME: usize = 80;
/// Colours a clip or scene may choose. Zero follows the track.
pub const MAX_COLOR: u8 = 12;
/// Timeline frames in a sixteenth note, times the tempo.
const fn sixteenth(rate: Rate) -> u64 {
    rate.u64() * 15
}

/// Where a launch waits for. Bars follow the meter of the current section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quantum {
    Off,
    Sixteenth,
    Eighth,
    Quarter,
    Half,
    Bar,
    Bars2,
    Bars4,
    Bars8,
    /// From projects that counted beats, where a bar has another length.
    Beats4,
}
impl Quantum {
    pub const ALL: [Self; 9] = [
        Self::Off,
        Self::Sixteenth,
        Self::Eighth,
        Self::Quarter,
        Self::Half,
        Self::Bar,
        Self::Bars2,
        Self::Bars4,
        Self::Bars8,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Sixteenth => "1/16",
            Self::Eighth => "1/8",
            Self::Quarter => "1/4",
            Self::Half => "1/2",
            Self::Bar => "1 bar",
            Self::Bars2 => "2 bars",
            Self::Bars4 => "4 bars",
            Self::Bars8 => "8 bars",
            Self::Beats4 => "4 beats",
        }
    }
    /// Length in sixteenth notes. Zero launches at once.
    pub fn sixteenths(self, meter: u8) -> u64 {
        let bar = 4 * meter.max(1) as u64;
        match self {
            Self::Off => 0,
            Self::Sixteenth => 1,
            Self::Eighth => 2,
            Self::Quarter => 4,
            Self::Half => 8,
            Self::Bar => bar,
            Self::Bars2 => 2 * bar,
            Self::Bars4 => 4 * bar,
            Self::Bars8 => 8 * bar,
            Self::Beats4 => 16,
        }
    }
    /// Length in quarter notes under the meter of a section.
    pub fn quarters(self, s: &Section) -> f64 {
        match self {
            Self::Bar => s.measure(),
            Self::Bars2 => 2. * s.measure(),
            Self::Bars4 => 4. * s.measure(),
            Self::Bars8 => 8. * s.measure(),
            q => q.sixteenths(4) as f64 / 4.,
        }
    }
    /// The closest setting in beats, which earlier builds read.
    fn beats(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Sixteenth | Self::Eighth | Self::Quarter => 1,
            Self::Half => 2,
            _ => 4,
        }
    }
    /// The neighbouring choice, round in a circle.
    pub fn step(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|q| *q == self).unwrap_or(5) as i32;
        Self::ALL[(at + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// What pressing a slot does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Starts the clip, again if it already plays.
    #[default]
    Trigger,
    /// Plays while held.
    Gate,
    /// Starts it, and stops it when pressed again.
    Toggle,
}
impl Mode {
    pub const ALL: [Self; 3] = [Self::Trigger, Self::Gate, Self::Toggle];
}

/// What follows once a clip has played its number of times. Clips next to each
/// other form a block, and only the last two leave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum After {
    Next,
    Previous,
    First,
    Last,
    Random,
    /// Random, but never the same clip twice.
    Other,
    /// Next, and from the last clip back to the first.
    RoundRobin,
    Stop,
    Return,
    /// The same clip once more, from where a launch begins.
    Again,
}
impl After {
    pub const ALL: [Self; 10] = [
        Self::Next,
        Self::Previous,
        Self::First,
        Self::Last,
        Self::Random,
        Self::Other,
        Self::RoundRobin,
        Self::Stop,
        Self::Return,
        Self::Again,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Next => "Next in block",
            Self::Previous => "Previous in block",
            Self::First => "First of block",
            Self::Last => "Last of block",
            Self::Random => "Any of block",
            Self::Other => "Other of block",
            Self::RoundRobin => "Round the block",
            Self::Stop => "Stop",
            Self::Return => "Arrange",
            Self::Again => "Again",
        }
    }
}

/// Launch settings of one clip. Positions count from the clip's own start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Cue {
    pub name: String,
    pub color: u8,
    /// None follows the project's setting.
    pub quantum: Option<Quantum>,
    pub mode: Mode,
    pub looped: bool,
    pub loop_start: u64,
    /// Zero loops to the end of the clip.
    pub loop_len: u64,
    /// Where a launch begins to play.
    pub entry: u64,
    /// Takes over the position of the clip it replaces.
    pub legato: bool,
    /// None follows the track's older follow setting.
    pub next: Option<After>,
    pub plays: u16,
    /// Waits for this many bars and beats, and not for the plays, unless both
    /// are zero.
    #[serde(skip_serializing_if = "follow::zero")]
    pub bars: u16,
    #[serde(skip_serializing_if = "follow::none")]
    pub beats: u8,
    /// Happens in place of `next` as often as `chance` leaves over. None just
    /// goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second: Option<After>,
    /// How many times out of a hundred `next` happens.
    #[serde(skip_serializing_if = "follow::always")]
    pub chance: u8,
    /// Comes on the clip's launch grid. Without it, exactly when it is due, as
    /// it did in earlier projects.
    #[serde(skip_serializing_if = "sequence::is_false")]
    pub grid: bool,
    /// From where a launch starts, where `legato` does not say it already. None
    /// follows the project. See `starts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    /// What letting go does. None follows the project, or the mode `Gate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
    /// The second way to launch.
    #[serde(skip_serializing_if = "Hand::is_plain")]
    pub other: Hand,
    /// What the settings do that an automation clip has moved. It is kept with
    /// that clip and only stands here for whoever plays it.
    #[serde(skip)]
    pub end: Ending,
    /// Frames of the loop in the project, for the engine at another rate: they
    /// say whether it is a whole number of sixteenths. Else zero.
    #[serde(skip)]
    pub round: u64,
    /// The clip of the project that this one is for the engine at another rate.
    #[serde(skip)]
    pub kept: Option<Arc<Clip>>,
}
impl Cue {
    const PLAIN: Self = Self {
        name: String::new(),
        color: 0,
        quantum: None,
        mode: Mode::Trigger,
        looped: true,
        loop_start: 0,
        loop_len: 0,
        entry: 0,
        legato: false,
        next: None,
        plays: 1,
        bars: 0,
        beats: 0,
        second: None,
        chance: 100,
        grid: false,
        start: None,
        release: None,
        other: Hand {
            quantum: None,
            start: None,
            release: None,
        },
        end: Ending::Lane,
        round: 0,
        kept: None,
    };
    fn valid(&self) -> bool {
        self.name.chars().count() <= MAX_NAME
            && self.color <= MAX_COLOR
            && (1..=999).contains(&self.plays)
            && self.bars <= follow::MAX_BARS
            && self.beats <= follow::MAX_BEATS
            && self.chance <= 100
            && [self.loop_start, self.loop_len, self.entry]
                .iter()
                .all(|x| *x <= MAX_FRAMES)
    }
}
impl Default for Cue {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// Half of a crossfade, printed with a captured clip. The clip rises, or falls
/// when `out` is set, over `BLEND` frames from source frame `at`. Like fades,
/// it stays with the audio when the clip is moved, trimmed or split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub at: i64,
    pub out: bool,
    /// Of the frames of the clip, which are those of files in a project.
    #[serde(skip)]
    pub rate: Rate,
}
impl Edge {
    pub fn new(at: i64, out: bool) -> Self {
        let rate = Rate::FILE;
        Self { at, out, rate }
    }
    /// Equal power: the squares of both halves always add up to one.
    pub fn gain(self, frame: u64) -> f32 {
        let k = frame as i64 - self.at;
        let blend = self.rate.long(BLEND);
        let (rise, fall) = match k {
            ..0 => (0., 1.),
            k if k >= blend as i64 => (1., 0.),
            k => ((k as f32 + 0.5) / blend as f32 * std::f32::consts::FRAC_PI_2).xsin_cos(),
        };
        if self.out {
            fall
        } else {
            rise
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Scene {
    pub name: String,
    pub color: u8,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// What follows the scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<follow::Follow>,
}
/// Launcher settings of the whole project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Launcher {
    /// Every scene, once there is anything to say about them.
    pub scenes: Vec<Scene>,
    /// Read together with the older `quantum`, which is kept in step.
    pub quantum: Option<Quantum>,
    /// Bars a slot records. Zero records until the next launch.
    pub take_bars: u8,
    /// How often it goes round, and which round plays on.
    #[serde(skip_serializing_if = "Rounds::is_one")]
    pub rounds: Rounds,
    #[serde(skip_serializing_if = "Plays::is_last")]
    pub plays: Plays,
    /// What every random choice follows from, so that it comes out the same
    /// each time.
    #[serde(skip_serializing_if = "follow::unseeded")]
    pub seed: u64,
    /// From where clips start that do not say so themselves, what letting go
    /// does to them, and how they are launched the second way.
    #[serde(skip_serializing_if = "manner::beginning")]
    pub start: Start,
    #[serde(skip_serializing_if = "manner::nothing")]
    pub release: Release,
    #[serde(skip_serializing_if = "Hand::is_plain")]
    pub other: Hand,
}
impl Launcher {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        self.scenes.len() <= MAX_SCENES
            && self.take_bars <= 64
            && self.rounds.valid()
            && self.scenes.iter().all(|s| {
                s.name.chars().count() <= MAX_NAME
                    && s.color <= MAX_COLOR
                    && rest::fits(&s.comment)
                    && s.follow.is_none_or(|f| f.valid())
            })
    }
}

/// One stretch of audio a launched clip plays in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Position in the clip, and frames that follow on from it.
    pub pos: u64,
    pub run: u64,
    /// The part of the clip it lies in: the way to the loop, or the loop.
    pub bounds: (u64, u64),
    /// This is the first frame of another cycle.
    pub wrapped: bool,
    /// One repeated frame that keeps a cycle in time, or the very last one of
    /// a cycle that a launch came in on. No notes begin there.
    pub held: bool,
}
/// One play of a launched clip's notes: from the launch to the loop's end, and
/// then each time round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Round {
    /// Frames since it started. More than the clip has played, if that took
    /// over the position of another.
    pub since: u64,
    /// The part of the clip it plays.
    pub from: u64,
    pub to: u64,
    /// Plays before this one.
    pub cycle: u32,
}
/// How a launched clip moves through its audio. Loops whose length is a whole
/// number of sixteenths keep to the exact tempo: a cycle is one frame longer or
/// shorter where needed, so clips of any length stay together for hours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    looped: bool,
    len: u64,
    entry: u64,
    a: u64,
    b: u64,
    /// The exact cycle as a fraction of frames.
    lock: Option<(u64, u64)>,
    /// The same for all of it from where a launch begins, without a loop.
    whole: Option<(u64, u64)>,
}
impl Motion {
    /// `bpm` is the tempo where the clip was launched. Zero keeps no tempo.
    pub fn new(c: &Clip, bpm: impl Into<Bpm>, rate: Rate) -> Self {
        let cue = c.cue();
        let (a, b) = c.loop_range();
        let entry = cue
            .entry
            .min(if cue.looped { b } else { c.len }.saturating_sub(1));
        // Fractions that both have in common only make the numbers larger.
        let bpm = bpm.into().micros();
        let sixteenth = sixteenth(rate) * 1_000_000;
        let by = gcd(bpm, sixteenth).max(1);
        let (bpm, sixteenth) = (bpm / by, sixteenth / by);
        let close = |len: u64| {
            let cycle = len * bpm;
            let whole = (cycle + sixteenth / 2) / sixteenth * sixteenth;
            (whole > 0 && cycle.abs_diff(whole) < bpm).then_some((whole, bpm))
        };
        if let (true, Some(count)) = (cue.round > 0, sixteenths(cue.round, bpm * by)) {
            // The engine's frames are no measure: they were rounded twice.
            let whole = count * sixteenth;
            return Self {
                looped: cue.looped,
                len: c.len,
                entry,
                a,
                b: (a + whole.div_ceil(bpm)).min(c.len),
                lock: Some((whole, bpm)),
                whole: None,
            };
        }
        Self {
            looped: cue.looped,
            len: c.len,
            entry,
            a,
            b,
            lock: close(b - a).filter(|_| cue.round == 0),
            whole: close(c.len - entry).filter(|_| !cue.looped),
        }
    }
    /// Where a launch starts to play.
    pub fn entry(&self) -> u64 {
        self.entry
    }
    /// Whether its rounds keep to the tempo.
    pub fn locked(&self) -> bool {
        self.lock.is_some()
    }
    /// Where a launch starts that has played for so many frames already. Rounds
    /// that are over are counted into it, unless there is no loop: then it goes
    /// round from where a launch begins to the end.
    pub fn ahead(&self, gone: u64) -> u64 {
        if self.looped {
            return self.entry + gone;
        }
        let len = self.len - self.entry;
        // As the loop that it would be, one that keeps the tempo the same way.
        let round = Self {
            looped: true,
            a: self.entry,
            b: self.len,
            lock: self.whole,
            ..*self
        };
        let step = round.at(self.entry, gone);
        step.map_or(self.entry + gone % len, |s| s.pos)
    }
    /// Frames before cycle `k` starts.
    fn cycle(&self, k: u64) -> u64 {
        match self.lock {
            Some((whole, bpm)) => (k * whole + bpm / 2) / bpm,
            None => k * (self.b - self.a),
        }
    }
    /// What plays `age` frames after starting from `from`. None once a clip
    /// without a loop is over.
    pub fn at(&self, from: u64, age: u64) -> Option<Step> {
        let pos = from + age;
        let step = |pos, run, bounds| Step {
            pos,
            run,
            bounds,
            wrapped: false,
            held: false,
        };
        if !self.looped {
            return (pos < self.len).then(|| step(pos, self.len - pos, (0, self.len)));
        }
        if pos < self.a {
            return Some(step(pos, self.a - pos, (0, self.b)));
        }
        let t = pos - self.a;
        let k = self.lap(t);
        let (start, end) = (self.cycle(k), self.cycle(k + 1));
        let p = t - start;
        let bounds = if k == 0 {
            (0, self.b)
        } else {
            (self.a, self.b)
        };
        if self.a + p >= self.b {
            // The one frame a longer cycle adds repeats the last one.
            return Some(Step {
                held: true,
                ..step(self.b - 1, (end - t).min(1), bounds)
            });
        }
        Some(Step {
            held: age == 0 && self.a + p + 1 == self.b,
            wrapped: p == 0 && k > 0,
            ..step(self.a + p, (self.b - self.a - p).min(end - t), bounds)
        })
    }
    /// Frames from `from` until the clip has played `n` times.
    pub fn plays(&self, from: u64, n: u64) -> u64 {
        let n = n.max(1);
        if self.looped {
            (self.a + self.cycle(n)).saturating_sub(from).max(1)
        } else {
            (self.len + (n - 1) * (self.len - self.entry))
                .saturating_sub(from)
                .max(1)
        }
    }
    /// Which time round it is after `age` frames, counting from one.
    pub fn round(&self, from: u64, age: u64) -> u64 {
        if !self.looped {
            return (from + age).saturating_sub(self.entry) / (self.len - self.entry) + 1;
        }
        self.lap((from + age).saturating_sub(self.a)) + 1
    }
    /// Rounds that a launch counts as over which starts at `from`, as one in step
    /// with the song does. Any other starts in the first one.
    pub fn over(&self, from: u64) -> u64 {
        match self.looped {
            true => self.round(from, 0) - 1,
            false => 0,
        }
    }
    /// The play that sounds `age` frames after a launch that started at `from`
    /// in a play that began at `open`, with `cycle` plays before that one.
    pub fn turn(&self, (from, open, cycle): (u64, u64, u32), age: u64) -> Round {
        let pos = from + age;
        let first = |to| Round {
            since: pos.saturating_sub(open),
            from: open,
            to,
            cycle,
        };
        if !self.looped {
            return first(self.len);
        }
        // A cycle that is a frame short to keep the tempo ends early.
        let k = self.lap(pos.saturating_sub(self.a));
        let start = self.cycle(k);
        let to = self.b.min(self.a + self.cycle(k + 1) - start);
        if k == 0 {
            return first(to.max(open + 1));
        }
        Round {
            since: pos - self.a - start,
            from: self.a,
            to,
            cycle: cycle.saturating_add(k as u32),
        }
    }
    /// Where the play began that has reached `pos` after `cycle` others, as if
    /// this clip had been playing all along.
    pub fn open(&self, pos: u64, cycle: u32) -> u64 {
        if self.looped && cycle > 0 && pos >= self.a {
            self.a
        } else if self.entry <= pos {
            self.entry
        } else {
            0
        }
    }
    fn lap(&self, t: u64) -> u64 {
        match self.lock {
            Some((whole, bpm)) => (t * bpm + (bpm - 1) / 2) / whole,
            None => t / (self.b - self.a),
        }
    }
    /// A position taken over from another clip, folded into this one.
    pub fn adopt(&self, pos: u64) -> u64 {
        if self.looped && pos >= self.b {
            self.a + (pos - self.a) % (self.b - self.a)
        } else {
            pos % self.len
        }
    }
}

impl Clip {
    pub fn cue(&self) -> &Cue {
        static PLAIN: Cue = Cue::PLAIN;
        self.launch.as_deref().unwrap_or(&PLAIN)
    }
    /// Change launch settings. Plain ones take no room in the project.
    pub fn set_cue(&mut self, change: impl FnOnce(&mut Cue)) {
        let mut cue = self.cue().clone();
        change(&mut cue);
        self.launch = (cue != Cue::PLAIN).then(|| Box::new(cue));
    }
    /// Loop bounds that always lie inside the clip.
    pub fn loop_range(&self) -> (u64, u64) {
        let cue = self.cue();
        let a = cue.loop_start.min(self.len - 1);
        let rest = self.len - a;
        let len = if cue.loop_len == 0 {
            rest
        } else {
            cue.loop_len.min(rest)
        };
        (a, a + len)
    }
    pub(super) fn valid_launch(&self) -> bool {
        self.blend.len() <= 16
            && self
                .blend
                .iter()
                .all(|e| e.at.unsigned_abs() <= MAX_FRAMES + BLEND)
            && self.turn.is_none_or(|t| t.valid())
            && self.launch.as_ref().is_none_or(|c| c.valid())
    }
    /// Forget what only made sense where this clip was printed.
    pub(super) fn unprinted(mut self) -> Self {
        self.blend.clear();
        self.turn = None;
        self
    }
    /// Whether this is the end of a printed hand-over, over which something
    /// else plays already. Only its audio counts.
    pub fn trails(&self) -> bool {
        let falls = |e: &Edge| e.out && e.at <= self.offset as i64;
        self.blend.iter().any(falls)
    }
    /// Take over what a copy of `old` says about its material, which lies
    /// elsewhere now: `f` gives the place of each frame counted from the start
    /// of the clip.
    pub(super) fn follow(&mut self, old: &Self, f: impl Fn(u64) -> u64) {
        let place = |at: u64| f(at.clamp(old.offset, old.offset + old.len) - old.offset);
        self.curves = automation::remap(old, place);
        let points = &mut self.level.envelope;
        // Its value holds beyond the ends, so nothing is lost there.
        let range = old.offset..old.offset + old.len;
        let ends = [old.offset, old.offset + old.len.max(1) - 1];
        let mut kept: Vec<_> = points
            .iter()
            .filter(|p| range.contains(&p.0))
            .copied()
            .collect();
        if !points.is_empty() {
            kept.extend(ends.map(|at| (at, old.level.envelope_at(at))));
            kept.sort_by_key(|p| p.0);
            kept.dedup_by_key(|p| p.0);
        }
        *points = kept.into_iter().map(|(at, v)| (place(at), v)).collect();
        points.dedup_by_key(|p| p.0);
        self.brace = old
            .brace
            .map(|(a, b)| (place(a), place(b)))
            .filter(|b| b.0 < b.1);
        self.tail = old.tail.map(place);
    }
    /// The end of a printed hand-over is there for its audio only, and so is
    /// the odd frame that keeps a loop in time.
    pub fn sounds_notes(&self) -> bool {
        !self.audio && !self.blend.iter().any(|e| e.out)
    }
    /// This clip's part of one hand-over that began `age` frames before it.
    fn blended(mut self, age: u64, out: bool) -> Self {
        if age < BLEND {
            let at = self.offset as i64 - age as i64;
            self.blend.push(Edge::new(at, out));
        }
        self
    }
}

/// How many sixteenths a loop of so many frames of a project lasts, if it is a
/// whole number of them.
fn sixteenths(frames: u64, bpm: u64) -> Option<u64> {
    let one = sixteenth(Rate::FILE) * 1_000_000;
    let all = frames * bpm;
    let count = (all + one / 2) / one;
    (count > 0 && all.abs_diff(count * one) < bpm).then_some(count)
}
fn gcd(a: u64, b: u64) -> u64 {
    match b {
        0 => a,
        b => gcd(b, a % b),
    }
}
/// Grid point strictly after `at`, counting sixteenths from a section start.
/// Exact for tempos whose beats are not whole frames.
pub fn grid_after(at: u64, bpm: impl Into<Bpm>, sixteenths: u64, rate: Rate) -> u64 {
    if sixteenths == 0 {
        return at;
    }
    let bpm = bpm.into().micros() as u128;
    let step = (sixteenth(rate) * sixteenths) as u128 * 1_000_000;
    (((((at as u128 * bpm + (bpm - 1) / 2) / step) + 1) * step + bpm / 2) / bpm) as u64
}
/// Part of the timeline that playback repeats. What lies before it is played
/// once on the way in, and performance frames count on over every wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lap {
    pub from: u64,
    pub to: u64,
}
impl Lap {
    #[allow(clippy::len_without_is_empty)]
    pub fn len(self) -> u64 {
        self.to - self.from
    }
    /// Timeline frame of a performance frame.
    pub fn timeline(self, frame: u64) -> u64 {
        if frame < self.to {
            frame
        } else {
            self.from + (frame - self.from) % self.len()
        }
    }
    /// The frame where playback goes back next, after a performance frame.
    pub fn wrap(self, frame: u64) -> u64 {
        frame - self.timeline(frame) + self.to
    }
}
/// The next launch point after `at`. Every section starts a grid of its own.
pub fn boundary(map: &[Section], at: u64, q: Quantum) -> u64 {
    let i = map.partition_point(|s| s.frame <= at) - 1;
    let s = map[i];
    if q == Quantum::Off {
        return at;
    }
    // One tempo from a whole frame on is counted in whole numbers.
    if s.plain() && map.get(i + 1).is_none_or(|n| n.lead == 0.) {
        let next = grid_after(at - s.frame, s.bpm, q.sixteenths(s.meter), s.rate);
        return (s.frame + next).min(s.end.max(at));
    }
    tempo::next_line(map, at, |s| q.quarters(s))
}

/// A copy of `old` up to frame `keep`, continued by what `fill` writes. `keep`
/// is the end of `old` or the start of a peak window.
pub(super) fn splice(
    old: &Media,
    keep: u64,
    fill: impl FnOnce(&mut dyn FnMut(f32) -> Result<()>) -> Result<()>,
) -> Result<Media> {
    let window = PEAK * 2;
    ensure!(
        keep == old.frames || keep < old.frames && keep.is_multiple_of(PEAK as u64),
        "Invalid splice"
    );
    let temp = NamedTempFile::new()?;
    let mut out = wave::Writer::new(temp.reopen()?, keep)?;
    old.copy(keep, &mut out)?;
    old.settle()?;
    let mut peaks = old.peaks[..(keep / PEAK as u64) as usize].to_vec();
    let mut at = keep as usize * 2;
    // The last window of a finished file already covers its shorter rest.
    let mut peak = if at.is_multiple_of(window) {
        0.
    } else {
        old.peaks.last().copied().unwrap_or(0.)
    };
    fill(&mut |x| {
        ensure!(x.is_finite(), "Non-finite sample in audio");
        out.write_sample(x)?;
        peak = peak.max(x.abs());
        at += 1;
        if at.is_multiple_of(window) {
            peaks.push(peak);
            peak = 0.;
        }
        Ok(())
    })?;
    if !at.is_multiple_of(window) {
        peaks.push(peak);
    }
    let frames = at as u64 / 2;
    ensure!(
        at.is_multiple_of(2) && (1..=MAX_MEDIA).contains(&frames),
        media::LONG
    );
    let (bytes, _) = out.finalize()?;
    let path = temp.path().to_owned();
    Ok(Media {
        path,
        rate: Rate::FILE,
        frames,
        bytes,
        peaks: peaks.into(),
        layout: media::Layout::from(old, keep),
        _scratch: Some(temp.into_temp_path()),
        loaded: Default::default(),
        turned: Default::default(),
    })
}

/// Whether `new` still starts with all of `old`, as it does after recordings.
fn continues(new: &Arc<Media>, old: &Arc<Media>) -> bool {
    let whole = (old.frames / PEAK as u64) as usize;
    Arc::ptr_eq(new, old)
        || new.frames >= old.frames && {
            // Renders behind one file share its places. Copies only look alike.
            new.origin() == old.origin() && new.places(0, old.frames) == old.places(0, old.frames)
                || whole > 0 && new.peaks[..whole] == old.peaks[..whole]
        }
}

impl Track {
    /// Whether this track has notes. It may have clips of audio beside them.
    pub fn takes_notes(&self) -> bool {
        self.lane.takes_notes()
    }
    /// Whether this track still holds all the audio another state of it had.
    pub fn continues(&self, old: &Track) -> bool {
        // Clips of audio move to a tape once there are notes beside them.
        let sound = match (old.sounds(), self.sounds()) {
            (Some(old), Some(new)) => continues(new, old),
            (old, _) => old.is_none(),
        };
        sound && (!old.takes_notes() || self.takes_notes() && continues(&self.media, &old.media))
    }
    /// Record `bars` of notes behind this track's own, and return the clip
    /// that plays the first `len` frames of them.
    pub fn append_notes(&mut self, notes: Vec<Note>, len: u64) -> Result<Clip> {
        if self.lane.phrased() {
            return self.new_clip(notes, len);
        }
        let bar = Sequence::new(self.sequence()?.bpm, 1).frames();
        let bars = len.saturating_sub(1) / bar + 1;
        let offset = self.extend(u32::try_from(bars)?, notes)?;
        // Rounding may leave the last bar a frame short of a tempo grid.
        let len = len.min(self.source_frames() - offset);
        Ok(Clip {
            offset,
            len,
            ..Clip::default()
        })
    }
    /// This track with `len` frames of a recording behind its own audio.
    /// Existing clips keep their place. `skip` is where the part starts in the
    /// file. Frames the file does not have are silent.
    #[cfg(test)]
    pub fn append_take(&self, path: &Path, skip: i64, len: u64) -> Result<Self> {
        if self.takes_notes() {
            let mut next = self.clone();
            next.on_audio(|t| {
                *t = t.append_take(path, skip, len)?;
                Ok(())
            })?;
            return Ok(next);
        }
        let found = wave::open(path).context("Unexpected take format")?;
        let lead = (-skip).clamp(0, len as i64) as u64;
        let first = skip.max(0) as u64;
        let count = found
            .frames
            .saturating_sub(first)
            .min(len - lead);
        let mut wav = media::Reader::plain(found);
        let media = splice(&self.media, self.media.frames, |write| {
            (0..lead * 2).try_for_each(|_| write(0.))?;
            let mut block = vec![0f32; 1 << 13];
            for at in (0..count).step_by(block.len() / 2) {
                let n = (count - at).min(block.len() as u64 / 2) as usize;
                let block = &mut block[..n * 2];
                wav.read(first + at, block)?;
                block.iter().try_for_each(|x| write(*x))?;
            }
            (0..(len - lead - count) * 2).try_for_each(|_| write(0.))
        })?;
        Ok(self.with_appended(media))
    }
    fn with_appended(&self, media: Media) -> Self {
        let mut next = self.clone();
        next.media = Arc::new(media);
        next.lane.has_appended_audio = true;
        next
    }
    /// Bring a clip of `from` onto this track, with its audio or its notes.
    pub(super) fn graft(&mut self, from: &Track, c: &Clip) -> Result<Clip> {
        self.graft_with(from, c, (0, &mut clips::Carry::default()))
    }
    /// The same for one of several clips that come along together.
    pub(super) fn graft_with(
        &mut self,
        from: &Track,
        c: &Clip,
        carry: (usize, &mut clips::Carry),
    ) -> Result<Clip> {
        if from.takes_notes() && self.takes_notes() && (from.lane.phrased() || self.lane.phrased())
        {
            return self.graft_phrase(from, c, carry);
        }
        let loose;
        let c = match from.sequence() {
            // Other notes lie at one tempo, until the clip has its place.
            Ok(seq) if c.flow.is_some() && !Arc::ptr_eq(&self.media, &from.media) => {
                loose = c.loose(seq.bpm, from.lane.swing);
                &loose
            }
            _ => c,
        };
        if c.reel.is_some() {
            return self.graft_events(from, c, carry);
        }
        if let Some(clip) = self.graft_takes(from, c)? {
            return Ok(clip);
        }
        let mut clip = c.clone().unprinted();
        if Arc::ptr_eq(&self.media, &from.media) {
            return Ok(clip);
        }
        match (from.sequence(), self.sequence()) {
            (Ok(old), Ok(new)) => {
                let swing = from.lane.swing;
                let start = old.tick_at(c.offset, swing).round() as u32;
                let end = old.tick_at(c.offset + c.len, swing).round() as u32;
                let part = old.part(start, end);
                if old.bpm == new.bpm && new.part(start, end) == part && swing == self.lane.swing {
                    // An unchanged copy on its own track, or the same pattern.
                    if c.offset + c.len <= new.frames() {
                        return Ok(clip);
                    }
                }
                let base = self.extend(((end - start).div_ceil(BAR)).max(1), part)?;
                if old.bpm != new.bpm {
                    // The same music at the tempo of this track's notes.
                    let scale = |x: u64| (x as f64 * old.bpm.f64() / new.bpm.f64()).round() as u64;
                    clip.len = scale(c.len).max(1);
                    clip.set_cue(|c| {
                        c.loop_start = scale(c.loop_start);
                        c.loop_len = scale(c.loop_len);
                        c.entry = scale(c.entry);
                    });
                }
                clip.offset = base;
                clip.len = clip.len.min(self.source_frames() - base);
                (clip.fade_in, clip.fade_out, clip.elastic) = (None, None, None);
                let bpm = (old.bpm.f64(), new.bpm.f64());
                clip.follow(c, |at| base + (at as f64 * bpm.0 / bpm.1).round() as u64);
                Ok(clip)
            }
            (_, Ok(_)) => bail!(
                "The notes of {} do not take in a clip of audio",
                self.lane.name
            ),
            _ if continues(&self.media, &from.media)
                && transfer::equal(&self.media, &from.media, c.offset, c.len) =>
            {
                Ok(clip)
            }
            _ => {
                let base = self.media.frames;
                let next = self.append_take_of(from, c)?;
                *self = next;
                clip.offset = base;
                clip.elastic = None;
                let moved = |(a, b): (u64, u64)| {
                    let within = |x: u64| base + x.clamp(c.offset, c.offset + c.len) - c.offset;
                    (a < b).then(|| (within(a), within(b)))
                };
                // A fade that lies outside the clip does not come along.
                let real = |f: Option<(u64, u64)>| f.and_then(moved).filter(|(a, b)| a < b);
                (clip.fade_in, clip.fade_out) = (real(c.fade_in), real(c.fade_out));
                clip.follow(c, |at| base + at);
                Ok(clip)
            }
        }
    }
    fn append_take_of(&self, from: &Track, c: &Clip) -> Result<Self> {
        let mut reader = from.media.reader()?;
        let mut block = vec![0f32; 1 << 15];
        let media = splice(&self.media, self.media.frames, |write| {
            for at in (0..c.len).step_by(block.len() / 2) {
                let n = (c.len - at).min(block.len() as u64 / 2) as usize * 2;
                reader.read(c.offset + at, &mut block[..n])?;
                block[..n].iter().try_for_each(|x| write(*x))?;
            }
            Ok(())
        })?;
        let mut out = self.with_appended(media);
        let range = (c.offset, c.offset + c.len);
        let media = Arc::get_mut(&mut out.media).context("This audio is in use")?;
        media.bring(&from.media, range, self.media.frames);
        Ok(out)
    }
}

impl Session {
    /// What looped playback repeats.
    pub fn lap(&self) -> Lap {
        let (from, to) = self.cycle_range();
        Lap { from, to }
    }
    pub fn launch_quantum(&self) -> Quantum {
        // Classic changes only the setting in beats, and then that one counts.
        if let Some(q) = self.launcher.quantum.filter(|q| q.beats() == self.quantum) {
            return q;
        }
        match self.quantum {
            0 => Quantum::Off,
            1 => Quantum::Quarter,
            2 => Quantum::Half,
            _ if self.common_time() => Quantum::Bar,
            _ => Quantum::Beats4,
        }
    }
    pub fn set_launch_quantum(&mut self, q: Quantum) {
        self.launcher.quantum = Some(q);
        self.quantum = q.beats();
    }
    pub fn scene_count(&self) -> usize {
        let banks = self.tracks.iter().filter_map(|t| t.lane.slots.as_ref());
        let named = match self.launcher.scenes.len() {
            0 => SCENES,
            n => n,
        };
        let swept = self.rails().map(|r| self.sweeps(r).len());
        banks.map(Vec::len).chain(swept).max().unwrap_or(0).max(named)
    }
    pub fn scene(&self, i: usize) -> Scene {
        self.launcher.scenes.get(i).cloned().unwrap_or_default()
    }
    /// The scene list with an entry for every scene.
    pub fn scenes_mut(&mut self) -> &mut Vec<Scene> {
        let count = self.scene_count();
        self.launcher.scenes.resize(count, Scene::default());
        &mut self.launcher.scenes
    }
    /// A track's slots, one per scene. Until the first change they follow its
    /// arrangement clips.
    pub(super) fn bank(&mut self, track: usize) -> Result<&mut Vec<Option<Clip>>> {
        let count = self.scene_count();
        let lane = &mut self.tracks.get_mut(track).context("Choose a track")?.lane;
        if lane.slots.is_none() {
            lane.slots = Some(lane.stand_ins(count));
        }
        let bank = lane.slots.as_mut().context("Missing slots")?;
        bank.resize(count, None);
        Ok(bank)
    }
    /// Every bank at full length, for changes to whole scenes.
    fn freeze(&mut self) -> impl Iterator<Item = &mut Vec<Option<Clip>>> {
        for i in 0..self.tracks.len() {
            let _ = self.bank(i);
        }
        self.tracks.iter_mut().filter_map(|t| t.lane.slots.as_mut())
    }
    pub fn put_slot(&mut self, track: usize, slot: usize, clip: Option<Clip>) -> Result<()> {
        let count = self.scene_count();
        ensure!(slot < count, "Choose a slot from 1 to {count}");
        if clip.is_some() && self.sweep(Rail::Track(track), slot).is_some() {
            self.put_sweep(Rail::Track(track), slot, None)?;
        }
        self.bank(track)?[slot] = clip.map(Clip::unprinted);
        Ok(())
    }
    /// Change one filled slot in place.
    pub fn edit_slot(
        &mut self,
        track: usize,
        slot: usize,
        change: impl FnOnce(&mut Clip),
    ) -> Result<()> {
        let bank = self.bank(track)?;
        let clip = bank.get_mut(slot).and_then(Option::as_mut);
        let clip = clip.context("This slot is empty")?;
        change(clip);
        ensure!(clip.len > 0 && clip.valid_launch(), "Invalid clip settings");
        Ok(())
    }
    /// Put a clip that belongs to `from` into a slot of any track.
    pub fn paste_slot(&mut self, from: &Track, c: &Clip, track: usize, slot: usize) -> Result<()> {
        self.bring_slot(from, c, track, slot, false)
    }
    /// The same for a clip that goes away where it was. It stays `linked`.
    pub fn bring_slot(
        &mut self,
        from: &Track,
        c: &Clip,
        track: usize,
        slot: usize,
        linked: bool,
    ) -> Result<()> {
        let count = self.scene_count();
        ensure!(slot < count, "Choose a slot from 1 to {count}");
        let clip = self.graft(track, from, c)?;
        let clip = if linked { clip } else { clip.unlinked() };
        self.put_slot(track, slot, Some(clip))?;
        self.tracks[track].settle_kinds();
        Ok(())
    }
    /// Add notes to a track that keeps its length, as after an overdub.
    #[cfg(test)]
    pub fn add_notes(&mut self, track: usize, notes: &[Note]) -> Result<()> {
        let t = self.tracks.get(track).context("Choose a track")?;
        let (voice, swing) = (t.lane.voice, t.lane.swing);
        let mut seq = t.sequence()?;
        seq.notes.extend_from_slice(notes);
        ensure!(seq.notes.len() <= MAX_NOTES, "This sequence is full");
        seq.tidy();
        self.resequence(track, seq, voice, swing)
    }
    pub fn insert_scene(&mut self, at: usize) -> Result<()> {
        let count = self.scene_count();
        ensure!(at <= count, "Choose a scene");
        ensure!(count < MAX_SCENES, "A project holds {MAX_SCENES} scenes");
        self.scenes_mut();
        if at < count {
            for bank in self.freeze() {
                bank.insert(at, None);
            }
            self.sweeps_scene_added(at);
        }
        self.launcher.scenes.insert(at, Scene::default());
        Ok(())
    }
    pub fn duplicate_scene(&mut self, at: usize) -> Result<()> {
        ensure!(at < self.scene_count(), "Choose a scene");
        self.insert_scene(at + 1)?;
        self.launcher.scenes[at + 1] = self.launcher.scenes[at].clone();
        for bank in self.freeze() {
            bank[at + 1] = bank[at].clone().map(Clip::unlinked);
        }
        self.sweeps_scene_copied(at);
        Ok(())
    }
    pub fn remove_scene(&mut self, at: usize) -> Result<()> {
        let count = self.scene_count();
        ensure!(at < count, "Choose a scene");
        ensure!(count > 1, "Keep at least one scene");
        self.scenes_mut();
        for bank in self.freeze() {
            bank.remove(at);
        }
        self.sweeps_scene_gone(at);
        self.launcher.scenes.remove(at);
        Ok(())
    }
    pub fn move_scene(&mut self, from: usize, to: usize) -> Result<()> {
        let count = self.scene_count();
        ensure!(from < count && to < count, "Choose a scene");
        let scenes = self.scenes_mut();
        let scene = scenes.remove(from);
        scenes.insert(to, scene);
        for bank in self.freeze() {
            let slot = bank.remove(from);
            bank.insert(to, slot);
        }
        self.sweeps_scene_moved(from, to);
        Ok(())
    }
    /// Write one pass of a slot into the arrangement, over what is there.
    /// Returns where it ends.
    pub fn arrange_slot(&mut self, track: usize, slot: usize, at: u64) -> Result<u64> {
        let (bpm, rate) = (self.bpm_at(at), self.rate);
        let scenes = self.scene_count();
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        let c = t.lane.launched(slot).context("This slot is empty")?;
        let c = c.into_owned();
        let keys = t.keys(&c);
        if keys && t.lane.phrased() || !keys && c.launch.is_some() && c.whole_loop() {
            return self.arrange_clip(track, &c, at);
        }
        let motion = Motion::new(&c, bpm, rate);
        let len = if c.cue().looped {
            let (a, b) = c.loop_range();
            // The way into the loop, and one whole cycle. Notes must not begin
            // another one, however short.
            a.saturating_sub(motion.entry()) + if keys { motion.cycle(1) } else { b - a }
        } else {
            c.len - motion.entry()
        };
        ensure!(at + len <= MAX_FRAMES, "Timeline limit reached");
        t.cut_covered((at, at + len));
        let old = &t.lane.clips;
        let around = |c: &Clip| [c.slice(0, at), c.slice(at + len, MAX_FRAMES)];
        let mut clips: Vec<Clip> = old.iter().flat_map(around).flatten().collect();
        if t.lane.slots.is_none() {
            t.lane.slots = Some(t.lane.stand_ins(scenes));
        }
        let from = (motion.entry(), motion.entry(), 0);
        pieces(&c, &motion, from, at, 0, len, keys, None, |p, _| {
            clips.push(p.unprinted());
            Ok(())
        })?;
        clips.sort_by_key(|c| c.start);
        t.lane.clips = clips;
        Ok(at + len)
    }
}

/// Arrangement clips that play `len` frames of a launched clip from `age` on.
/// On a track of notes, `keys`, each play is one clip and comes with its place.
#[allow(clippy::too_many_arguments)]
fn pieces(
    c: &Clip,
    motion: &Motion,
    from: (u64, u64, u32),
    start: u64,
    age: u64,
    len: u64,
    keys: bool,
    ground: Option<(&Ground, Bpm)>,
    mut add: impl FnMut(Clip, Option<Place>) -> Result<()>,
) -> Result<()> {
    let mut done = 0;
    while done < len {
        let Some(step) = motion.at(from.0, age + done) else {
            return Ok(());
        };
        let mut run = step.run;
        if keys && !step.held {
            // The way into a loop and its first cycle are played in one go.
            while let Some(next) = motion.at(from.0, age + done + run) {
                if next.wrapped || next.held {
                    break;
                }
                run += next.run;
            }
        }
        let run = run.min(len - done);
        let mut clip = Clip {
            start: start + done,
            offset: c.offset + step.pos,
            len: run,
            launch: None,
            turn: None,
            ..c.clone()
        };
        let mut place = None;
        if keys && step.held {
            // Heard in full, but none of its notes are struck again.
            clip.blend.push(Edge::new(clip.offset as i64 + 1, true));
        } else if keys {
            place = Some(Place::of_round(
                c,
                motion.turn(from, age + done),
                clip.start,
            ));
        }
        if let Some((ground, bpm)) = ground.filter(|_| c.acting()) {
            let at = Place::of_round(c, motion.turn(from, age + done), clip.start);
            clip = ground.settle(clip, at, bpm);
        }
        add(clip, place)?;
        done += run;
    }
    Ok(())
}
/// Where a performance is printed, for events whose operators ask about it.
struct Ground<'a> {
    s: &'a Session,
    sections: Vec<Section>,
    /// The loop that the timeline ran in.
    lap: Option<Lap>,
    /// How the engine counted.
    gauge: Gauge,
}
impl Ground<'_> {
    /// Clips of the arrangement, each in the pass that was heard.
    fn turned<'c>(&self, clips: &'c [Clip]) -> Cow<'c, [Clip]> {
        let mut out = self.s.turned(clips);
        if self.lap.is_some() && out.iter().any(Clip::acting) {
            for c in out.to_mut().iter_mut().filter(|c| c.acting()) {
                let start = c.start as i64 - c.offset as i64;
                if let Some(t) = &mut c.turn {
                    let own = Song::new(start + t.from as i64, self.lap);
                    t.song = t.song.or(Some(own));
                }
            }
        }
        out
    }
    /// Part of a launched clip as it was heard: it keeps its pass, or its events
    /// as they were, where their beats would now follow another tempo.
    fn settle(&self, mut c: Clip, at: Place, bpm: Bpm) -> Clip {
        let song = Song::new(at.start, self.lap);
        let events = c.events().unwrap_or(&[]);
        if !self.s.one_tempo() && events.iter().any(|e| e.acts().attacks(f64::MAX) > 1) {
            let pass = events::Pass {
                play: self.s.play,
                sections: &self.sections,
                from: at.turn.from,
                cycle: at.turn.cycle,
                round: 0,
                at: at.start,
                song,
                bpm: Some(bpm),
            };
            if let Some(plain) = c.spelled(&pass, events::MAX_EVENTS) {
                return plain;
            }
        }
        c.turn = Some(Turn {
            to: at.turn.to.max(c.offset + c.len),
            song: self.lap.map(|_| song),
            ..at.turn
        });
        c
    }
}

/// The play that a stretch of a performance was part of, as it was heard.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// Performance frame where it started.
    start: i64,
    turn: Turn,
    straight: bool,
}
impl Place {
    fn of(p: &Part) -> Self {
        Self {
            start: p.start,
            turn: p.turn,
            straight: p.straight,
        }
    }
    /// The round of a launched clip that sounds at performance frame `at`.
    fn of_round(c: &Clip, round: Round, at: u64) -> Self {
        Self {
            start: at as i64 - round.since as i64,
            turn: Turn {
                from: c.offset + round.from,
                to: c.offset + round.to,
                cycle: round.cycle,
                song: None,
                hush: None,
                pass: 0,
            },
            straight: c.straight,
        }
    }
    /// The same in a launch that began there, or in that lap.
    fn on(mut self, pass: Pass) -> Self {
        self.turn.pass = Pass::of(self.turn.pass).and(pass).key();
        self
    }
    fn same_play(&self, other: &Self) -> bool {
        self.start.abs_diff(other.start) <= 1
            && self.turn.to.abs_diff(other.turn.to) <= 1
            && (self.turn.from, self.turn.cycle, self.straight, self.turn.pass)
                == (other.turn.from, other.turn.cycle, other.straight, other.turn.pass)
    }
    /// Everything of it is silent from performance frame `at` on.
    fn hush(&mut self, at: u64) {
        let after = (at as i64 - self.start).max(0) as u64;
        self.turn.hush = Some(self.turn.hush.map_or(after, |h| h.min(after)));
    }
}
/// Where the notes of printed clips belong, for a track whose notes play live.
struct Score {
    /// How long a play can be heard after its end.
    reach: u64,
    /// The loop the timeline ran in, if some notes ask where in the song they
    /// are. Later laps must not count as later bars.
    lap: Option<Lap>,
    /// Whether ranges of its notes are thrown anew on every pass.
    random: bool,
    /// One for each clip.
    heard: Vec<Option<Place>>,
    /// Clips before this one were already cut off by a loop wrap.
    settled: usize,
}
impl Score {
    fn new(s: &Session, track: usize, lap: Option<Lap>) -> Result<Option<Self>> {
        let t = &s.tracks[track];
        let Some(plan) = Plan::of(s, t, s.sections().into()) else {
            return Ok(None);
        };
        let (ring, recalls) = match automation::ring(s, track)? {
            // Whatever moves may make it recall more than it does now.
            Some(ring) => (
                ring,
                t.lane.sequence.as_ref().is_some_and(|s| s.patch.is_some()),
            ),
            None => t.sequence()?.ring(t.lane.voice, &t.bank)?,
        };
        Ok(Some(Self {
            // A loop wrap also ends what an instrument remembers of the notes
            // before it, however long they have been silent.
            reach: if recalls {
                2 * MAX_FRAMES
            } else {
                plan.tail() + ring
            },
            lap: lap.filter(|_| plan.fills()),
            random: plan.random(),
            heard: vec![],
            settled: 0,
        }))
    }
    /// A pass matters to nobody without ranges.
    fn own(&self, mut place: Place) -> Place {
        if !self.random {
            place.turn.pass = 0;
        }
        place
    }
    fn add(&mut self, place: Option<Place>) {
        let mut place = place.map(|p| self.own(p));
        if let (Some(p), Some(lap)) = (&mut place, self.lap) {
            let end = p.start + (p.turn.to - p.turn.from) as i64;
            if end > lap.to as i64 {
                p.turn.song.get_or_insert(Song::new(p.start, Some(lap)));
            }
        }
        self.heard.push(place);
    }
    /// Another clip took over the position of the play that sounds at `at`. If
    /// it is the same play, it goes on.
    fn replaced(&mut self, at: u64, by: &Place) {
        let ends = |p: &Place| p.start + (p.turn.to - p.turn.from) as i64;
        let Some(last) = self.heard.iter().rev().flatten().next().copied() else {
            return;
        };
        let by = &self.own(*by);
        if ends(&last) > at as i64 + 1 && !last.same_play(by) {
            let all = self.heard.iter_mut().rev().flatten();
            all.take_while(|p| p.same_play(&last))
                .for_each(|p| p.hush(at));
        }
    }
    /// The arrangement started over at `at`, and nothing rang on past that.
    fn wrapped(&mut self, clips: &[Clip], at: u64) {
        while let Some(c) = clips.get(self.settled).filter(|c| c.start < at) {
            if let Some(p) = &mut self.heard[self.settled] {
                if c.end() + self.reach > at {
                    p.hush(at);
                }
            }
            self.settled += 1;
        }
    }
}
/// Mark the clips whose notes would not play as they were heard, now that they
/// lie in the arrangement. Most need no mark.
fn mark(clips: &mut [Clip], heard: &[Option<Place>]) {
    // One mark changes how the clips after it count.
    for round in 0..5 {
        let (parts, places) = Plan::places(clips);
        let mut done = true;
        for (i, (place, part)) in heard.iter().zip(places).enumerate() {
            let Some(place) = place else { continue };
            let now = part.map(|p| Place::of(&parts[p]));
            let turn = Some(place.turn);
            if clips[i].turn != turn && (round == 4 || now != Some(*place)) {
                clips[i].turn = turn;
                done = false;
            }
        }
        if done {
            break;
        }
    }
}

/// What one track plays between two transitions.
#[derive(Clone)]
enum Heard {
    Arrangement,
    Silence,
    /// The last ones are the tempo it keeps, where it was launched first, and
    /// the frame that its curves throw their dice by.
    Clip(Box<Clip>, Motion, (u64, u64, u32), Bpm, (u64, u64)),
}
impl Heard {
    fn of(e: &Launch, lane: &Lane) -> Result<Self> {
        let Some(slot) = e.slot else {
            return Ok(if e.stop {
                Self::Silence
            } else {
                Self::Arrangement
            });
        };
        let clip = match &e.clip {
            Some(c) => c.as_ref(),
            None => &lane.launched(slot).context("Missing launch clip")?,
        };
        let motion = Motion::new(clip, e.bpm, e.rate);
        let from = (e.from, e.open, e.cycle);
        let first = (e.first, e.thrown());
        Ok(Self::Clip(Box::new(clip.clone()), motion, from, e.bpm, first))
    }
    /// Clips that play frames `a..b`. `since` is when this began to sound.
    /// `places` tell for each original clip which play of its notes it is.
    #[allow(clippy::too_many_arguments)]
    fn print(
        &self,
        (original, places): (&[Clip], &[Option<Place>]),
        ground: &Ground,
        since: u64,
        (a, b): (u64, u64),
        keys: bool,
        mut add: impl FnMut(Clip, Option<Place>) -> Result<()>,
    ) -> Result<()> {
        match self {
            Self::Arrangement => {
                for (i, c) in original.iter().enumerate() {
                    if let Some(c) = c.slice(a, b) {
                        add(c, places.get(i).copied().flatten())?;
                    }
                }
                Ok(())
            }
            Self::Silence => Ok(()),
            Self::Clip(c, motion, from, bpm, (first, thrown)) => {
                let mut add = |part: Clip, place: Option<Place>| {
                    // Copies of the clip in the slot, which goes on without them.
                    let mut part = part.unlinked();
                    if c.notes.is_some() {
                        part.called_like(c);
                    }
                    // Its dice fall as they did in that round of that launch.
                    let round = motion.turn((from.0, from.0, 0), part.start - since);
                    let pass = ground.gauge.launched(*thrown).and(Pass::turn(round.cycle as u64));
                    dice::curves_on(&mut part.curves, pass);
                    add(part, place.map(|p| p.on(ground.gauge.launched(*first))))
                };
                let keys = keys && !c.audio;
                pieces(c, motion, *from, a, a - since, b - a, keys, Some((ground, *bpm)), &mut add)
            }
        }
    }
}

impl Session {
    /// Print heard launches into the arrangement up to `end`.
    #[allow(dead_code)] // Only Classic, which writes no curves then.
    pub fn capture(&mut self, events: &[Launch], end: u64) -> Result<()> {
        self.capture_laps(events, end, false)
    }
    /// The same for a performance over a looping arrangement when `cycle` is
    /// set. Frames then count on across laps, and every lap is written out.
    #[allow(dead_code)] // Only Classic, which writes no curves then.
    pub fn capture_laps(&mut self, events: &[Launch], end: u64, cycle: bool) -> Result<()> {
        self.capture_written(events, end, cycle, &[])
    }
    /// The same with what was `written` to curves during the performance.
    pub fn capture_written(
        &mut self,
        events: &[Launch],
        end: u64,
        cycle: bool,
        written: &[automation::Written],
    ) -> Result<()> {
        ensure!(
            end <= MAX_FRAMES && events.windows(2).all(|w| w[0].frame <= w[1].frame),
            "Invalid performance range"
        );
        let mut next = self.clone();
        let lap = self.lap();
        let laps = if cycle && lap.to > lap.from && end > lap.to {
            1 + (end - lap.to).div_ceil(lap.len())
        } else {
            1
        };
        if laps > 1 {
            if self.tempo.is_default() {
                next.markers = self.lap_markers(lap, laps, end)?;
            } else {
                let (points, meters) = self.lap_curve(lap, laps, end);
                next.set_tempo_map(&points, &meters)?;
            }
            automation::unroll(&mut next, lap, laps, end, written)?;
        }
        let gauge = Gauge::new(self.chosen, cycle.then_some(lap));
        let ground = Ground {
            gauge,
            s: self,
            sections: self.sections(),
            lap: (laps > 1).then_some(lap),
        };
        let scenes = self.scene_count();
        let mut count = 0;
        for (i, t) in next.tracks.iter_mut().enumerate() {
            let lane = &self.tracks[i].lane;
            let keys = self.tracks[i].takes_notes();
            // As it is played: repeats one by one, and nothing that is covered.
            // Clips with events stay what they are, and parts of them are windows.
            let own = match (lane.has_events(), &self.tracks[i].tape) {
                (true, Some(_)) => {
                    let part = |kind| {
                        let mut t = self.tracks[i].clone();
                        t.lane.clips.retain(|c| lane.kind(c) == kind);
                        t
                    };
                    let mut all = part(Kind::Notes).laid_out(true).into_owned();
                    all.extend(ground.turned(&part(Kind::Audio).lane.clips).iter().cloned());
                    all.sort_by_key(|c| c.start);
                    Cow::Owned(all)
                }
                (true, None) => ground.turned(&lane.clips),
                (false, _) => self.tracks[i].laid_out(true),
            };
            let mut score = Score::new(self, i, (laps > 1).then_some(lap))?;
            // Which play of its notes each clip of the arrangement is.
            let places: Vec<Option<Place>> = if score.is_some() {
                let (parts, places) = Plan::places(&own);
                let place = |p: Option<usize>| p.map(|p| Place::of(&parts[p]));
                places.into_iter().map(place).collect()
            } else {
                vec![None; own.len()]
            };
            let (unrolled, moved): (Vec<Clip>, Vec<Option<Place>>);
            // What lies behind the performance stays.
            let later: Vec<_> = {
                let mut rest = Cow::Borrowed(&self.tracks[i]);
                if lane.phrased() {
                    rest.to_mut().cut_covered((0, end));
                }
                let place = |c: &Clip| {
                    let at = |x: &Clip| (x.start, x.offset, x.audio);
                    let same = |x: &Clip| at(x) == at(c);
                    places[own.iter().position(same)?]
                };
                let all = rest.lane.clips.iter().enumerate();
                let all = all.filter_map(|(k, c)| {
                    let place = match lane.phrased() {
                        true => place(c).filter(|_| c.repeat().is_none()),
                        false => places[k],
                    };
                    Some((c.slice(end, MAX_FRAMES)?, place))
                });
                all.collect()
            };
            let (original, places) = if laps > 1 {
                ensure!(
                    own.len() as u64 * laps <= MAX_PRINTED as u64,
                    "Performance too long to capture"
                );
                (unrolled, moved) = (0..laps)
                    .flat_map(|k| {
                        let all = own.iter().zip(&places);
                        all.filter_map(move |(c, place)| {
                            let begin = if k == 0 { 0 } else { lap.from };
                            let mut c = c.slice(begin, lap.to)?;
                            c.start += k * lap.len();
                            dice::curves_on(&mut c.curves, gauge.passed(k * lap.len()));
                            let place = place.map(|p| Place {
                                start: p.start + (k * lap.len()) as i64,
                                ..p.on(gauge.passed(k * lap.len()))
                            });
                            Some((c.slice(0, end)?, place))
                        })
                    })
                    .unzip();
                (&unrolled[..], &moved)
            } else {
                (&own[..], &places)
            };
            let source = (original, places.as_slice());
            let mut clips = Vec::new();
            let mut add = |part: Clip, place: Option<Place>, score: &mut Option<Score>| {
                count += 1;
                ensure!(count <= MAX_PRINTED, "Performance too dense to capture");
                clips.push(part);
                if let Some(score) = score {
                    score.add(place);
                }
                Ok(())
            };
            let mut state = Heard::Arrangement;
            // Since when it sounds, and the hand-over it still rises from.
            let (mut since, mut rise) = (0, None);
            let mut changed = false;
            // Loop points at which the arrangement itself was heard to wrap.
            let mut wraps = vec![];
            let last = Launch {
                track: i,
                frame: end,
                hard: true,
                ..Launch::default()
            };
            let mine = events.iter().filter(|e| e.track == i && e.frame < end);
            for e in mine.chain(std::iter::once(&last)) {
                let rising = |c: Clip, rise: Option<u64>| match rise {
                    Some(at) => {
                        let age = c.start - at;
                        c.blended(age, false)
                    }
                    None => c,
                };
                if laps > 1 && matches!(state, Heard::Arrangement) {
                    let all = (0..).map(|k| lap.wrap(since) + k * lap.len());
                    let all = all.take_while(|&at| at <= e.frame);
                    wraps.extend(all.filter(|&at| at < end));
                }
                state.print(source, &ground, since, (since, e.frame), keys, |c, place| {
                    add(rising(c, rise), place, &mut score)
                })?;
                if e.frame >= end {
                    break;
                }
                let after = Heard::of(e, lane)?;
                if matches!(
                    (&state, &after),
                    (Heard::Arrangement, Heard::Arrangement) | (Heard::Silence, Heard::Silence)
                ) {
                    since = e.frame;
                    continue;
                }
                changed |= !matches!(after, Heard::Arrangement);
                let before = std::mem::replace(&mut state, after);
                if let (Heard::Clip(c, motion, from, ..), Some(score), true) =
                    (&state, &mut score, e.joins && !matches!(&state, Heard::Clip(c, ..) if c.audio))
                {
                    let by = Place::of_round(c, motion.turn(*from, 0), e.frame);
                    let by = by.on(gauge.launched(e.first));
                    score.replaced(e.frame, &by);
                }
                let hard = e.hard || e.frame == 0;
                let old = std::mem::replace(&mut rise, (!hard).then_some(e.frame));
                if !hard {
                    let tail = (e.frame, (e.frame + BLEND).min(end));
                    before.print(source, &ground, since, tail, keys, |c, _| {
                        let age = c.start - e.frame;
                        add(rising(c, old).blended(age, true), None, &mut score)
                    })?;
                }
                since = e.frame;
            }
            if !changed && laps == 1 {
                continue;
            }
            if !changed {
                clips = original.to_vec();
                if let Some(score) = &mut score {
                    score.heard.clear();
                    places.iter().for_each(|p| score.add(*p));
                }
            }
            automation::handed(&mut clips, i, written);
            for (c, place) in later {
                clips.push(c);
                if let Some(score) = &mut score {
                    score.heard.push(place);
                }
            }
            // The slots stay as they are, also where they followed the clips.
            if t.lane.slots.is_none() {
                t.lane.slots = Some(lane.stand_ins(scenes));
            }
            if let Some(score) = &mut score {
                wraps.iter().for_each(|&at| score.wrapped(&clips, at));
                mark(&mut clips, &score.heard);
            }
            // A track that was silent throughout still needs one clip.
            if clips.is_empty() {
                let mut c = original.first().context("Missing clip")?.clone();
                c.silent = true;
                clips.push(c);
            }
            t.lane.clips = clips;
        }
        automation::cover::printed(&mut next, events, end, written)?;
        *self = next;
        Ok(())
    }
    /// Tempo sections for a loop written out, unless plain bars line up.
    fn lap_markers(&self, lap: Lap, laps: u64, end: u64) -> Result<Vec<Marker>> {
        let even = |at: u64| {
            let bar = |at| grid_after(at, self.bpm, 4 * self.meter as u64, self.rate);
            at == 0 || bar(at - 1).abs_diff(at) <= 1
        };
        if self.markers.is_empty() && even(lap.from) && even(lap.to) {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for k in 0..laps {
            let begin = if k == 0 { 0 } else { lap.from };
            let s = self.section(begin);
            let first = Marker {
                frame: begin,
                bpm: s.bpm,
                meter: s.meter,
            };
            let inside = self.markers.iter();
            let inside = inside.filter(|m| begin < m.frame && m.frame < lap.to);
            for m in std::iter::once(&first).chain(inside) {
                let frame = m.frame + k * lap.len();
                if frame > 0 && frame < end {
                    out.push(Marker { frame, ..*m });
                }
            }
        }
        if end < self.end() {
            let s = self.section(end);
            out.push(Marker {
                frame: end,
                bpm: s.bpm,
                meter: s.meter,
            });
            out.extend(self.markers.iter().filter(|m| m.frame > end));
        }
        ensure!(
            timing::valid(&out),
            "Too many tempo sections to write out this loop"
        );
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn audio(name: &str, frames: u64, x: impl Fn(u64) -> f32) -> Result<Track> {
        create(name.into(), |w| {
            for n in 0..frames {
                w.write_sample(x(n))?;
                w.write_sample(-x(n))?;
            }
            Ok(())
        })
    }
    fn left(t: &Track) -> Result<Vec<f32>> {
        let mut wav = WavReader::open(&t.media.path)?;
        assert_eq!(u64::from(wav.duration()), t.media.frames);
        let all = wav.samples::<f32>().step_by(2);
        Ok(all.collect::<hound::Result<_>>()?)
    }
    fn clip(offset: u64, len: u64) -> Clip {
        Clip {
            offset,
            len,
            ..Clip::default()
        }
    }
    fn note(tick: u32, key: u8, len: u32) -> Note {
        Note {
            tick,
            key,
            len,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        }
    }
    fn names(s: &Session) -> Vec<String> {
        (0..s.scene_count()).map(|i| s.scene(i).name).collect()
    }
    /// Which slot of a track holds the clip that starts at a source frame.
    fn places(s: &Session, track: usize) -> Vec<Option<u64>> {
        (0..s.scene_count())
            .map(|j| s.tracks[track].lane.slot(j).map(|c| c.offset))
            .collect()
    }

    #[test]
    fn motion_matches_a_frame_by_frame_walk() {
        for bpm in [0, 97, 120, 127, 299] {
            for (len, a, looped, entry) in [
                (90_709, 0, true, 0),
                (90_709, 22_677, true, 100),
                (1_000, 0, true, 999),
                (3_781, 17, true, 3_000),
                (5_000, 0, false, 1_250),
            ] {
                let mut c = clip(0, len);
                c.set_cue(|c| {
                    c.loop_start = a;
                    c.looped = looped;
                    c.entry = entry;
                });
                let m = Motion::new(&c, bpm, Rate::FILE);
                let from = m.entry();
                // Follow the reported runs, and count how far a cycle is off.
                let (mut age, mut expect, mut cycles) = (0, Some(from), 0u64);
                while age < 1_000_000 {
                    let step = m.at(from, age);
                    assert_eq!(step.map(|s| s.pos), expect, "{bpm} {len} {a} {age}");
                    let Some(step) = step else { break };
                    assert!(step.run > 0 && step.pos + step.run <= len);
                    // Any frame of the run agrees with its start.
                    let mid = m.at(from, age + step.run / 2).unwrap();
                    assert_eq!(mid.pos, step.pos + step.run / 2);
                    age += step.run;
                    let next = m.at(from, age);
                    expect = match next {
                        Some(n) if n.held => Some(len - 1),
                        Some(n) if n.wrapped => {
                            cycles += 1;
                            let whole = (len - a) as i64;
                            let ideal = (from.max(a) - from) as i64 + cycles as i64 * whole
                                - (from.max(a) - a) as i64;
                            let drift = age as i64 - ideal;
                            // Free loops keep their frames, others the tempo.
                            assert!(m.lock.is_some() || drift == 0);
                            if let Some((whole, bpm)) = m.lock {
                                let exact = cycles as f64 * whole as f64 / bpm as f64;
                                let begun = (from.max(a) - a) as f64 - (a.max(from) - from) as f64;
                                assert!((age as f64 + begun - exact).abs() <= 0.5);
                            }
                            assert_eq!(age, m.plays(from, cycles));
                            Some(a)
                        }
                        Some(_) => Some(step.pos + step.run),
                        None => {
                            assert!(!looped);
                            assert_eq!(age, m.plays(from, 1));
                            None
                        }
                    };
                }
            }
        }
    }

    #[test]
    fn hand_overs_keep_their_power_and_cues_stay_inside_their_clip() {
        for k in 0..BLEND + 40 {
            let gain = |out| Edge::new(0, out).gain(k);
            let power = gain(false).powi(2) + gain(true).powi(2);
            assert!((power - 1.).abs() < 1e-6);
        }
        let mut c = clip(0, 1_000);
        assert!(c.launch.is_none() && c.loop_range() == (0, 1_000));
        c.set_cue(|c| {
            c.loop_start = 900;
            c.loop_len = 500;
            c.entry = 5_000;
        });
        assert_eq!(c.loop_range(), (900, 1_000));
        assert_eq!(Motion::new(&c, 120, Rate::FILE).entry(), 999);
        assert_eq!(Motion::new(&c, 120, Rate::FILE).adopt(1_730), 930);
        // Back to plain settings leaves nothing behind in the project.
        c.set_cue(|c| *c = Cue::default());
        assert!(c.launch.is_none());
        for bad in [
            (|c: &mut Cue| c.plays = 0) as fn(&mut Cue),
            |c| c.color = MAX_COLOR + 1,
            |c| c.name = "x".repeat(MAX_NAME + 1),
            |c| c.entry = MAX_FRAMES + 1,
        ] {
            let mut c = clip(0, 1_000);
            c.set_cue(bad);
            assert!(!c.valid_launch());
        }
        // Steps through every setting come back round.
        let mut q = Quantum::Off;
        for _ in 0..Quantum::ALL.len() {
            q = q.step(1);
        }
        assert_eq!((q, q.step(-1)), (Quantum::Off, Quantum::Bars8));
    }

    #[test]
    fn scenes_are_added_moved_and_removed_with_their_slots() -> Result<()> {
        let mut s = Session::default();
        for i in 0..2 {
            let mut t = audio(&format!("T{i}"), 5_000, |n| n as f32 / 9_000.)?;
            t.lane.clips = (0..3).map(|k| clip(k * 1_000 + i, 500)).collect();
            s.tracks.push(t);
        }
        // An untouched project follows the arrangement and saves nothing new.
        assert_eq!((s.scene_count(), s.launcher.is_default()), (SCENES, true));
        assert_eq!(
            places(&s, 1)[..4],
            [Some(1), Some(1_001), Some(2_001), None]
        );
        s.insert_scene(1)?;
        assert_eq!(s.scene_count(), SCENES + 1);
        assert_eq!(
            places(&s, 1)[..5],
            [Some(1), None, Some(1_001), Some(2_001), None]
        );
        assert!(s.tracks.iter().all(|t| t.lane.slot_count() == SCENES + 1));
        s.scenes_mut()[2].name = "Verse".into();
        s.scenes_mut()[2].color = 3;
        s.duplicate_scene(2)?;
        assert_eq!(names(&s)[2..4], ["Verse", "Verse"]);
        assert_eq!(places(&s, 0)[2..5], [Some(1_000), Some(1_000), Some(2_000)]);
        s.move_scene(3, 0)?;
        assert_eq!(names(&s)[..4], ["Verse", "", "", "Verse"]);
        assert_eq!(places(&s, 0)[..3], [Some(1_000), Some(0), None]);
        s.move_scene(0, SCENES + 1)?;
        assert_eq!(places(&s, 0)[SCENES + 1], Some(1_000));
        s.remove_scene(SCENES + 1)?;
        s.remove_scene(1)?;
        assert_eq!(s.scene_count(), SCENES);
        assert_eq!(places(&s, 1)[..3], [Some(1), Some(1_001), Some(2_001)]);
        while s.scene_count() > 1 {
            s.remove_scene(0)?;
        }
        assert!(s.remove_scene(0).is_err() && s.move_scene(0, 1).is_err());
        assert!(s.put_slot(0, 1, None).is_err());
        // The arrangement never changed.
        assert_eq!(s.tracks[0].lane.clips.len(), 3);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("scenes.tcs");
        for _ in 0..69 {
            s.insert_scene(1)?;
        }
        s.scenes_mut()[69].name = "Outro".into();
        s.launcher.take_bars = 4;
        s.set_launch_quantum(Quantum::Bars2);
        s.put_slot(1, 69, Some(clip(7, 100)))?;
        s.edit_slot(1, 69, |c| {
            c.set_cue(|c| {
                c.next = Some(After::Other);
                c.mode = Mode::Gate;
                c.quantum = Some(Quantum::Off);
                c.plays = 9;
                c.name = "Hit".into();
            })
        })?;
        assert!(s.edit_slot(1, 68, |_| ()).is_err());
        s.save(&path, false)?;
        let open = Session::open(&path)?;
        assert_eq!(open.launcher, s.launcher);
        assert_eq!((open.scene_count(), open.quantum), (70, 4));
        assert_eq!(open.launch_quantum(), Quantum::Bars2);
        assert_eq!(open.tracks[1].lane, s.tracks[1].lane);
        // A change made by an older editor wins over the finer setting.
        let mut old = open;
        old.quantum = 1;
        assert_eq!(old.launch_quantum(), Quantum::Quarter);
        // Damaged settings are refused.
        old.launcher.take_bars = 200;
        let bad = dir.path().join("bad.tcs");
        old.save(&bad, false)?;
        assert!(Session::open(&bad).is_err());
        Ok(())
    }

    #[test]
    fn pasted_audio_brings_its_samples_and_fades_to_another_track() -> Result<()> {
        let mut s = Session::default();
        s.tracks.push(audio("From", 7_777, |n| n as f32 / 9_000.)?);
        s.tracks.push(audio("To", 3_333, |n| -(n as f32) / 9_000.)?);
        let from = s.tracks[0].clone();
        let mut c = clip(1_234, 2_000);
        c.fade_in = Some((1_234, 1_334));
        c.fade_out = Some((10, 20));
        c.set_cue(|c| c.loop_start = 500);
        s.paste_slot(&from, &c, 1, 4)?;
        let t = &s.tracks[1];
        let got = t.lane.slot(4).unwrap();
        assert_eq!((got.offset, got.len, got.cue()), (3_333, 2_000, c.cue()));
        assert_eq!((got.fade_in, got.fade_out), (Some((3_333, 3_433)), None));
        let (x, y) = (left(t)?, left(&from)?);
        assert_eq!(x[3_333..], y[1_234..3_234]);
        assert_eq!(x[..3_333], left(&s.tracks[1].clone())?[..3_333]);
        // Peaks of the joined file are those of a file read from the start.
        let again = inspect(&t.media.path, None)?;
        assert_eq!(
            (again.peaks, again.bytes),
            (t.media.peaks.clone(), t.media.bytes)
        );
        // On its own track, or one that only grew since, a copy adds nothing.
        let frames = s.tracks[1].media.frames;
        let snapshot = s.tracks[1].clone();
        let c = snapshot.lane.slot(4).unwrap().clone();
        s.paste_slot(&snapshot, &c, 1, 5)?;
        let far = s.tracks[0].clone();
        s.paste_slot(&far, &clip(0, 100), 1, 6)?;
        s.paste_slot(&snapshot, &c, 1, 7)?;
        assert_eq!(s.tracks[1].media.frames, frames + 100);
        assert_eq!(s.tracks[1].lane.slot(7), s.tracks[1].lane.slot(5));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pasted.tcs");
        s.save(&path, false)?;
        assert_eq!(left(&Session::open(&path)?.tracks[1])?, left(&s.tracks[1])?);
        // Onto a track with notes audio stays audio, beside them.
        s.tracks
            .push(synth(120, vec![(0, 60, 90)], Voice::Sine, 0)?);
        let keys = s.tracks[2].clone();
        s.paste_slot(&far, &clip(0, 100), 2, 3)?;
        let t = &s.tracks[2];
        let got = t.lane.slot(3).unwrap();
        assert!(got.audio && t.keys(&t.lane.clips[0]));
        let tape = left(&Track {
            media: t.media_of(got).clone(),
            ..t.clone()
        })?;
        assert_eq!(tape[got.offset as usize..][..100], left(&far)?[..100]);
        // Notes stay notes on a track of audio, whose own clips stay audio.
        let own = left(&s.tracks[0])?;
        s.paste_slot(&keys, &keys.lane.clips[0], 0, 1)?;
        let t = &s.tracks[0];
        assert!(t.keys(t.lane.slot(1).unwrap()) && t.lane.mute_keys());
        assert_eq!(t.sequence()?.notes.len(), 1);
        let tape = left(&Track {
            media: t.media_for(crate::session::mixed::Kind::Audio).clone(),
            ..t.clone()
        })?;
        assert_eq!(tape[..own.len()], own);
        Ok(())
    }

    #[test]
    fn added_bars_sound_like_a_full_render_and_leave_the_rest_alone() -> Result<()> {
        let source: Vec<f32> = (0..3_000).map(|i| (i % 77) as f32 / 200.).collect();
        for kind in [Instrument::Synth, Instrument::Drums, Instrument::Sampler] {
            let mut seq = Sequence::new(97, 2);
            seq.instrument = kind;
            seq.release = 300;
            let source: &[f32] = if kind == Instrument::Sampler {
                seq.sample = Some(Sample {
                    len: 1_500,
                    root: 60,
                });
                &source
            } else {
                &[]
            };
            // The last one rings on into what is added.
            seq.notes = vec![note(0, 40, 300), note(BAR * 2 - 100, 45, 100)];
            let mut t = sequence_track("Keys".into(), seq.clone(), Voice::Saw, 30, source)?;
            let lane = t.lane.clone();
            let base = t.extend(3, vec![note(0, 50, 400), note(BAR + 7, 52, 90)])?;
            assert_eq!(base, seq.frames());
            assert_eq!((&t.lane.clips, &t.lane.name), (&lane.clips, &lane.name));
            let seq = t.sequence()?;
            assert_eq!((seq.bars, seq.notes.len()), (5, 4));
            let full = sequence_track("Keys".into(), seq, Voice::Saw, 30, source)?;
            assert!(left(&t)? == left(&full)?, "{kind:?}");
            assert_eq!(t.media.peaks, full.media.peaks);
            assert_eq!(t.media.bytes, full.media.bytes);
        }
        // A classic pattern turns into a sequence on the way.
        let mut t = synth(127, vec![(0, 60, 90), (7, 62, 80)], Voice::Sine, 0)?;
        let len = t.media.frames;
        assert_eq!(t.extend(1, vec![note(0, 64, 480)])?, len);
        assert!(t.lane.notes.is_empty() && t.lane.sequence.is_some());
        assert_eq!(t.lane.clips[0].len, len);
        Ok(())
    }

    #[test]
    fn pasted_notes_follow_the_other_track_and_its_tempo() -> Result<()> {
        let mut a = Sequence::new(120, 2);
        a.notes = vec![
            note(100, 60, 200),
            note(BAR - 50, 61, 100),
            note(BAR, 62, 960),
        ];
        let mut b = Sequence::new(60, 1);
        b.notes = vec![note(0, 30, 10)];
        let mut s = Session::default();
        s.tracks
            .push(sequence_track("A".into(), a, Voice::Saw, 0, &[])?);
        s.tracks
            .push(sequence_track("B".into(), b, Voice::Square, 20, &[])?);
        let from = s.tracks[0].clone();
        // The second bar only, with the note that sounds into it.
        let mut c = clip(96_000, 96_000);
        c.set_cue(|c| c.loop_len = 24_000);
        s.paste_slot(&from, &c, 1, 0)?;
        let t = &s.tracks[1];
        let got = t.lane.slot(0).unwrap();
        assert_eq!((got.offset, got.len), (192_000, 192_000));
        assert_eq!(got.cue().loop_len, 48_000);
        let seq = t.sequence()?;
        assert_eq!(
            (seq.bars, &seq.notes[1..]),
            (2, &[note(BAR, 61, 50), note(BAR, 62, 960)][..])
        );
        // The same part on its own track needs no second copy.
        s.paste_slot(&from, &c, 0, 3)?;
        assert_eq!(s.tracks[0].sequence()?.bars, 2);
        assert_eq!(s.tracks[0].lane.slot(3), Some(&c));
        Ok(())
    }

    #[test]
    fn a_take_joins_its_track_with_silence_where_nothing_was_recorded() -> Result<()> {
        let t = audio("Voice", 2_500, |n| n as f32 / 9_000.)?;
        let take = audio("Take", 1_000, |n| 0.25 + n as f32 / 9_000.)?;
        let (old, new) = (left(&t)?, left(&take)?);
        for (skip, len) in [
            (100i64, 700u64),
            (-300, 900),
            (600, 900),
            (5_000, 50),
            (-90, 60),
        ] {
            let joined = t.append_take(&take.media.path, skip, len)?;
            let x = left(&joined)?;
            assert_eq!(x[..2_500], old);
            assert_eq!(x.len() as u64, 2_500 + len);
            for k in 0..len {
                let at = k as i64 + skip;
                let want = usize::try_from(at).ok().and_then(|i| new.get(i));
                assert_eq!(x[2_500 + k as usize], want.copied().unwrap_or(0.));
            }
            assert_eq!(joined.media.peaks, inspect(&joined.media.path, None)?.peaks);
        }
        Ok(())
    }

    #[test]
    fn a_slot_replaces_what_the_arrangement_has_at_the_cursor() -> Result<()> {
        let mut s = Session::default();
        let mut t = audio("Lead", 100_000, |_| 0.1)?;
        t.lane.clips = vec![Clip {
            start: 1_000,
            ..clip(0, 50_000)
        }];
        s.tracks.push(t);
        let mut c = clip(60_000, 12_000);
        c.set_cue(|c| {
            c.entry = 1_000;
            c.loop_start = 4_000;
            c.loop_len = 6_000;
            c.name = "Hook".into();
        });
        s.put_slot(0, 2, Some(c))?;
        // The way in and one cycle, 3000 and 6000 frames, in one clip that keeps
        // what it is called and how it is launched.
        assert_eq!(s.arrange_slot(0, 2, 20_000)?, 29_000);
        let parts: Vec<_> = s.tracks[0]
            .lane
            .clips
            .iter()
            .map(|c| (c.start, c.offset, c.len))
            .collect();
        assert_eq!(
            parts,
            [
                (1_000, 0, 19_000),
                (20_000, 61_000, 9_000),
                (29_000, 28_000, 22_000)
            ]
        );
        assert_eq!(s.tracks[0].lane.clips[1].name(), "Hook");
        assert!(s.arrange_slot(0, 5, 0).is_err());
        assert!(s.arrange_slot(0, 2, MAX_FRAMES - 10).is_err());
        Ok(())
    }
}
