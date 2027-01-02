// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound of every module. Each reads its inputs for a run of frames and
//! writes its outputs, left and right apart. What a module puts out on a frame
//! depends on earlier frames only through its cell and delay line.
#![allow(clippy::needless_range_loop)] // One index runs over many signals.
use super::{
    dsp::{self, amp, blep, exp2, flush, fract, hermite, random, reach, tanh, warp},
    engine::{Buf, Frame, Io, Proc, GATE, N},
    *,
};
use crate::{
    audio::{even, exact::Exact},
    session::rate::Rate,
};
use std::{
    array::from_fn,
    f32::consts::{FRAC_PI_2, PI, TAU},
};

// The second part, by what the modules are for.
pub mod curve;
mod delays;
mod filters;
mod guides;
mod newer;
mod notes;
mod player;
pub mod rough;
mod shapers;
mod signals;
pub mod sixteen;
pub mod spoken;
mod sums;
mod voices;
mod waves;

pub const MIDDLE_C: f32 = 261.625_58;

/// Running state of one node in one voice. Each kind uses what it needs.
#[derive(Clone, Copy, Debug)]
pub(in crate::audio) struct Cell {
    pub phase: f64,
    /// Phase per frame, or filter coefficients, for the inputs in `key`.
    step: f32,
    coef: [f32; 3],
    pub key: Frame,
    svf: [Frame; 2],
    pub level: f32,
    hold: Frame,
    /// Lines of noise for each side.
    grain: [even::Grain; 2],
    pub gate: bool,
    attack: bool,
    /// Levels and slopes that must not drift over many seconds.
    d: [f64; 4],
    /// Filter state for each side, and coefficients for the values in `mark`.
    s: [[f32; 14]; 2],
    k: [f32; 16],
    mark: [f32; 3],
    n: [i32; 4],
}
impl Cell {
    pub const NEW: Self = Self {
        phase: 0.,
        step: 0.,
        coef: [0.; 3],
        key: [f32::NAN; 2],
        svf: [[0.; 2]; 2],
        level: 0.,
        hold: [0.; 2],
        grain: [even::Grain::NEW; 2],
        gate: false,
        attack: false,
        d: [0.; 4],
        s: [[0.; 14]; 2],
        k: [0.; 16],
        mark: [f32::NAN; 3],
        n: [0; 4],
    };
    /// What another kind goes on from: the phase of an oscillator, and the
    /// level of an envelope whose gate is as it was.
    pub fn successor(&self) -> Self {
        let level = self.d[0].max(self.level as f64).clamp(0., 1.);
        let mut out = Self::NEW;
        (out.phase, out.gate) = (self.phase, self.gate);
        (out.d[0], out.level) = (level, level as f32);
        // Held, or on its way down.
        (out.d[1], out.d[3]) = (1., level);
        (out.n[0], out.n[1]) = (if self.gate { FALL } else { LEAVE }, 1);
        out
    }
    /// Whether the gate opened on this frame.
    fn opened(&mut self, x: f32) -> bool {
        let open = x > GATE;
        let edge = open && !self.gate;
        self.gate = open;
        edge
    }
    /// An envelope that has not closed yet and belongs to the released note.
    pub fn releasing(&self, kind: Kind) -> bool {
        match kind {
            Kind::Envelope => !self.gate && self.level > 0.,
            Kind::Ad | Kind::Ar | Kind::Adsr | Kind::Ahdsr => self.attack && self.n[0] != IDLE,
            Kind::Pluck | Kind::PassGate => self.attack && self.level > 0.,
            Kind::DrawnEnv => self.attack && self.n[0] != IDLE,
            // Whatever it has begun it also ends.
            Kind::NoteOut => self.attack,
            Kind::GateDelay => self.attack && (self.n[2] > 0 || self.n[3] > 0),
            _ => false,
        }
    }
    /// Coefficients are only worked out again for new values.
    fn moved(&mut self, now: [f32; 3]) -> bool {
        let moved = self.mark != now;
        self.mark = now;
        moved
    }
    #[cfg(test)]
    pub fn denormal(&self) -> bool {
        let all = self.s.iter().flatten().chain(self.svf.iter().flatten());
        all.chain(&self.hold)
            .chain([&self.level])
            .any(|x| x.is_subnormal())
    }
}

pub(super) struct Echo {
    data: Box<[Frame]>,
    at: usize,
}
pub(super) struct Hall {
    lines: [Box<[f32]>; 8],
    at: [usize; 8],
    low: [f32; 8],
}
/// Delay lines for every voice, each a power of two long.
pub(super) struct Tape {
    data: Vec<Frame>,
    len: usize,
    /// Frames of each line that have been written.
    used: Vec<usize>,
}
impl Tape {
    fn line(&mut self, slot: usize, at: usize) -> &mut [Frame] {
        self.used[slot] = self.used[slot].max(at + 1);
        &mut self.data[slot * self.len..][..self.len]
    }
}
/// Numbers for every voice, as many as the kind needs.
pub(super) struct Numbers {
    data: Vec<f32>,
    len: usize,
    /// Slots that hold anything.
    used: Vec<bool>,
}
impl Numbers {
    fn of(&mut self, slot: usize) -> &mut [f32] {
        self.used[slot] = true;
        &mut self.data[slot * self.len..][..self.len]
    }
    fn clear(&mut self, slot: usize) {
        if std::mem::take(&mut self.used[slot]) {
            self.data[slot * self.len..][..self.len].fill(0.);
        }
    }
}
/// A line or recording that other nodes read, too.
pub(super) struct Reel {
    data: Vec<Frame>,
    /// Where the next frame goes, and how many there are.
    at: usize,
    used: usize,
    /// The frame that is written next, counted like `Now::since`.
    stamp: u64,
}
/// What depends on the rate alone.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fixed {
    pace: rough::Pace,
    /// See `filters::turns`.
    turns: filters::Turns,
    damped: even::Damped,
}
impl Fixed {
    pub const FILE: Self = Self {
        pace: rough::Pace::FILE,
        turns: filters::TURNS,
        damped: even::Damped::FILE,
    };
    /// For work at so many times a rate.
    pub fn new(rate: Rate, times: usize) -> Self {
        Self {
            pace: rough::Pace::at(rate),
            turns: filters::turns(rate, times),
            damped: even::Damped::new(rate, times as f64),
        }
    }
}
/// Make the waves that a kind of node reads, so that playing never has to.
pub(super) fn prepare(kind: Kind) {
    match kind {
        Kind::Triangle | Kind::Sub | Kind::Trio | Kind::PhaseTri => {
            dsp::triangle();
            dsp::saw();
        }
        Kind::Saw | Kind::Pulse | Kind::Swarm | Kind::PhaseSaw | Kind::PhasePulse => {
            dsp::saw();
        }
        // The table can be changed while it plays.
        Kind::Wavetable | Kind::PhaseTable | Kind::TableLfo => {
            for i in 0..kinds::TABLES.len() {
                dsp::table(i);
            }
        }
        Kind::RatioSnap => sums::prepare(),
        _ => {}
    }
}
/// Longest delay in frames, at the rate of files as all of these.
const DELAY: usize = 96000;
/// Mutually prime lengths, 30 to 58 ms.
const LINES: [usize; 8] = [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797];

pub(super) enum Space {
    None,
    Echo(Echo),
    Hall(Box<Hall>),
    Tape(Tape),
    Numbers(Numbers),
    Reel(Reel),
    /// Filters around work at four times the rate.
    Fast(Vec<[dsp::Rates; 2]>),
    /// What the unison of an oscillator needs.
    Choir(Choir),
    /// Waves made of a recording.
    Waves(std::sync::Arc<Vec<dsp::Bank>>),
    Tuner(Box<super::tuner::Tuner>),
}
/// Most lines of a unison.
pub const LINES_MOST: usize = 8;
/// Lines beside the first one, whose cell every node has, and the filters
/// of all of them.
pub(super) struct Choir {
    cells: Vec<[Cell; LINES_MOST - 1]>,
    fast: Vec<[[dsp::Rates; 2]; LINES_MOST]>,
}
/// Frames of a line and of a recording: some 21 seconds.
const REEL: usize = 1 << 20;
impl Space {
    fn tape(kind: Kind) -> usize {
        match kind {
            Kind::ShortDelay | Kind::Comb => 8192,
            Kind::Diffuser => 16384,
            Kind::LongDelay => 1 << 21,
            Kind::Chorus | Kind::Flanger => 8192,
            Kind::Average | Kind::FreqShift | Kind::PitchShift => 1 << 16,
            _ => 0,
        }
    }
    /// Numbers that do not fit into a cell.
    fn numbers(kind: Kind) -> usize {
        match kind {
            Kind::Quadrature => 2 * filters::QUARTER,
            Kind::Smear => 256,
            Kind::TableWrite => 4096,
            _ => 0,
        }
    }
    pub fn bytes(node: &Node, slots: usize, times: usize) -> usize {
        let kind = node.kind;
        let numbers = Self::numbers(kind) * slots * 4;
        let choir = if node.lines() > 1 {
            slots * size_of::<[(Cell, [dsp::Rates; 2]); LINES_MOST]>()
        } else {
            0
        };
        numbers
            + choir
            + times
                * match kind {
                    Kind::LineIn | Kind::Recorder => REEL * 8,
                    Kind::TableScan if node.sample.is_some() => 6 << 20,
                    Kind::Delay => DELAY * 8,
                    Kind::Tuner => 1 << 17,
                    Kind::Reverb => LINES.iter().sum::<usize>() * 4,
                    k => Self::tape(k) * slots * 8,
                }
    }
    pub fn new(node: &Node, slots: usize, times: usize, rate: Rate) -> Self {
        // Lines whose length is a power of two.
        let wide = times * rate.fold();
        match node.kind {
            kind if node.lines() > 1 => Self::Choir(Choir {
                cells: vec![[Cell::NEW; LINES_MOST - 1]; slots],
                fast: if kind == Kind::PhaseWarp {
                    let rates = || from_fn(|_| [dsp::Rates::new(), dsp::Rates::new()]);
                    (0..slots).map(|_| rates()).collect()
                } else {
                    vec![]
                },
            }),
            Kind::LineIn | Kind::Recorder => Self::Reel(Reel {
                data: vec![[0.; 2]; REEL * wide],
                at: 0,
                used: 0,
                stamp: 0,
            }),
            Kind::Duo
            | Kind::PhaseWarp
            | Kind::DrawnWave
            | Kind::WarmLadder
            | Kind::DrawnShape
            | Kind::Fizz
            | Kind::Grit
            | Kind::Ripple
            | Kind::Character => {
                let rates = || [dsp::Rates::new(), dsp::Rates::new()];
                Self::Fast((0..slots).map(|_| rates()).collect())
            }
            Kind::TableScan => match &node.sample {
                Some(s) => Self::Waves(waves::cut(s, 256 << node.params[4] as usize)),
                None => Self::None,
            },
            Kind::Tuner => Self::Tuner(Box::new(super::tuner::Tuner::new(rate))),
            Kind::Delay => Self::Echo(Echo {
                data: vec![[0.; 2]; rate.of(DELAY) * times + 2].into(),
                at: 0,
            }),
            Kind::Reverb => Self::Hall(Box::new(Hall {
                lines: LINES.map(|n| vec![0.; rate.of(n) * times].into()),
                at: [0; 8],
                low: [0.; 8],
            })),
            k => match Self::tape(k) * wide {
                0 => match Self::numbers(k) {
                    0 => Self::None,
                    len => Self::Numbers(Numbers {
                        data: vec![0.; len * slots],
                        len,
                        used: vec![false; slots],
                    }),
                },
                len => Self::Tape(Tape {
                    data: vec![[0.; 2]; len * slots],
                    len,
                    used: vec![0; slots],
                }),
            },
        }
    }
    pub fn reset(&mut self) {
        match self {
            Self::None => {}
            Self::Echo(e) => e.data.fill([0.; 2]),
            Self::Hall(h) => {
                h.lines.iter_mut().for_each(|l| l.fill(0.));
                h.low = [0.; 8];
            }
            Self::Tape(t) => (0..t.used.len()).for_each(|i| t.clear(i)),
            Self::Numbers(n) => (0..n.used.len()).for_each(|i| n.clear(i)),
            Self::Reel(r) => {
                r.data[..r.used].fill([0.; 2]);
                (r.at, r.used, r.stamp) = (0, 0, 0);
            }
            Self::Fast(f) => f.iter_mut().flatten().for_each(dsp::Rates::reset),
            Self::Choir(c) => (0..c.cells.len()).for_each(|i| c.clear(i)),
            Self::Waves(_) => {}
            Self::Tuner(t) => t.reset(),
        }
    }
    /// Silence the line of one voice.
    pub fn clear(&mut self, slot: usize) {
        match self {
            Self::Tape(t) => t.clear(slot),
            Self::Numbers(n) => n.clear(slot),
            Self::Fast(f) => f[slot].iter_mut().for_each(dsp::Rates::reset),
            Self::Choir(c) => c.clear(slot),
            _ => {}
        }
    }
    /// Take over what the first `slots` lines of another version hold.
    pub fn copy(&mut self, old: &Self, slots: usize) {
        match (self, old) {
            (Self::Echo(a), Self::Echo(b)) if a.data.len() == b.data.len() => {
                a.data.copy_from_slice(&b.data);
                a.at = b.at;
            }
            (Self::Hall(a), Self::Hall(b)) if a.lines[0].len() == b.lines[0].len() => {
                for (a, b) in a.lines.iter_mut().zip(&b.lines) {
                    a.copy_from_slice(b);
                }
                (a.at, a.low) = (b.at, b.low);
            }
            (Self::Tape(a), Self::Tape(b)) if a.len == b.len => {
                for slot in 0..slots {
                    let (from, used) = (slot * a.len, b.used[slot]);
                    let part = from..from + used;
                    a.data[part.clone()].copy_from_slice(&b.data[part]);
                    a.used[slot] = used;
                }
            }
            (Self::Numbers(a), Self::Numbers(b)) if a.len == b.len => {
                for slot in (0..slots).filter(|&s| b.used[s]) {
                    let part = slot * a.len..(slot + 1) * a.len;
                    a.data[part.clone()].copy_from_slice(&b.data[part]);
                    a.used[slot] = true;
                }
            }
            (Self::Reel(a), Self::Reel(b)) if a.data.len() == b.data.len() => {
                a.data[..b.used].copy_from_slice(&b.data[..b.used]);
                (a.at, a.used, a.stamp) = (b.at, b.used, b.stamp);
            }
            (Self::Tuner(a), Self::Tuner(b)) => a.copy(b),
            (Self::Fast(a), Self::Fast(b)) => {
                for (a, b) in a.iter_mut().zip(b).take(slots) {
                    a.clone_from(b);
                }
            }
            (Self::Choir(a), Self::Choir(b)) => {
                let slots = slots.min(a.cells.len()).min(b.cells.len());
                a.cells[..slots].copy_from_slice(&b.cells[..slots]);
                for (a, b) in a.fast.iter_mut().zip(&b.fast).take(slots) {
                    a.clone_from(b);
                }
            }
            _ => {}
        }
    }
}
impl Choir {
    fn clear(&mut self, slot: usize) {
        self.cells[slot] = [Cell::NEW; LINES_MOST - 1];
        if let Some(f) = self.fast.get_mut(slot) {
            f.iter_mut().flatten().for_each(dsp::Rates::reset);
        }
    }
}
impl Tape {
    fn clear(&mut self, slot: usize) {
        let used = std::mem::take(&mut self.used[slot]);
        self.data[slot * self.len..][..used].fill([0.; 2]);
    }
}
/// A line `back` frames before the place that is written next. One is the last
/// frame written; anything from two on can be read.
#[inline(always)]
fn recall(line: &[Frame], at: usize, back: f32, ch: usize) -> f32 {
    let whole = back as usize;
    let part = back - whole as f32;
    let get = |k: usize| line[(at + line.len() - k) & (line.len() - 1)][ch];
    if part == 0. {
        return get(whole);
    }
    hermite(
        get(whole - 1),
        get(whole),
        get(whole + 1),
        get(whole + 2),
        part,
    )
}

// ------------------------------------------------------------- arithmetic

/// Outputs as a function of the first input, or the first two or three.
#[inline(always)]
fn one(io: &Io, out: &mut [Buf], f: impl Fn(f32) -> f32) {
    for (x, y) in io.x[0].iter().zip(out).take(io.chans) {
        for (y, x) in y[io.a..io.b].iter_mut().zip(&x[io.a..io.b]) {
            *y = f(*x);
        }
    }
}
#[inline(always)]
fn two(io: &Io, out: &mut [Buf], f: impl Fn(f32, f32) -> f32) {
    for (ch, y) in out.iter_mut().enumerate().take(io.chans) {
        let (a, b) = (&io.x[0][ch][io.a..io.b], &io.x[1][ch][io.a..io.b]);
        for ((y, a), b) in y[io.a..io.b].iter_mut().zip(a).zip(b) {
            *y = f(*a, *b);
        }
    }
}
#[inline(always)]
fn three(io: &Io, out: &mut [Buf], f: impl Fn(f32, f32, f32) -> f32) {
    for (ch, y) in out.iter_mut().enumerate().take(io.chans) {
        let [a, b, c] = [0, 1, 2].map(|k| &io.x[k][ch][io.a..io.b]);
        for (((y, a), b), c) in y[io.a..io.b].iter_mut().zip(a).zip(b).zip(c) {
            *y = f(*a, *b, *c);
        }
    }
}
/// The same value on every frame of the first output.
fn flat(io: &Io, out: &mut [Buf], x: f32) {
    for y in out.iter_mut().take(io.chans) {
        y[io.a..io.b].fill(x);
    }
}
fn gate(on: bool) -> f32 {
    f32::from(u8::from(on))
}
/// The notes of a scale by its number in the settings. Bit 0 is the root.
fn scale(kind: usize) -> u16 {
    use crate::session::key::SCALES;
    // The last two are an octave and a fifth.
    const NOTES: [u16; 14] = {
        let mut out = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0b1000_0001];
        let mut i = 0;
        while i < kinds::PLACES.len() {
            out[i] = SCALES[kinds::PLACES[i]].steps;
            i += 1;
        }
        out
    };
    NOTES[kind.min(NOTES.len() - 1)]
}
/// The nearest of the marked notes of an octave, the lower one of two. Pitches
/// in octaves, the root in semitones.
fn nearest(pitch: f32, root: f32, notes: u16) -> f32 {
    let x = pitch * 12. - root;
    let near = x.round() as i32;
    let mut best = near as f32;
    let mut off = f32::MAX;
    for n in near - 7..=near + 7 {
        let miss = (n as f32 - x).abs();
        if notes & 1 << n.rem_euclid(12) != 0 && miss < off - 1e-4 {
            (best, off) = (n as f32, miss);
        }
    }
    (best + root) / 12.
}
#[cfg(test)]
pub(super) fn to_mask(kind: usize) -> u16 {
    scale(kind)
}
#[cfg(test)]
pub(super) fn to_scale(pitch: f32, root: f32, kind: usize) -> f32 {
    nearest(pitch, root, scale(kind))
}

// ------------------------------------------------------------ oscillators

#[derive(Clone, Copy)]
enum Tone<'a> {
    Sine,
    Bank(&'static dsp::Bank),
    /// The difference of two saws.
    Pulse(&'static dsp::Bank),
    Table(&'a dsp::Table, dsp::Blend),
}
/// A module at work: its settings, and what it keeps from one run to the next.
/// The nodes of a patch lend theirs, and so do the voices of an instrument that
/// is made of the same parts.
pub(super) struct Work<'a> {
    pub kind: Kind,
    pub p: &'a [f32],
    /// By voice.
    pub cells: &'a mut [Cell],
    pub space: &'a mut Space,
    /// Two for each voice.
    pub fast: &'a mut [dsp::Rates],
    /// The other lines of a unison, for the voice that is worked on.
    pub more: &'a mut [Cell],
    /// Outputs in use.
    pub used: u32,
    pub seed: u64,
    pub fixed: &'a Fixed,
    pub sample: Option<&'a Sample>,
    /// The wavetable of its own, if it has one.
    pub table: Option<&'a dsp::Table>,
    pub tonal: bool,
    /// Where an oscillator goes back to.
    pub home: f64,
}
impl Proc {
    /// Compute frames `io.a..io.b` for one voice.
    pub fn run(&mut self, io: &Io, out: &mut [Buf]) {
        if self.kind.second() && self.kind.family() == Family::Io && !self.kind.third() {
            return self.talk(io, out);
        }
        let mut none = Space::None;
        let (space, fast, more) = match &mut self.space {
            Space::Fast(f) => (&mut none, f.as_flattened_mut(), &mut [][..]),
            Space::Choir(c) => (
                &mut none,
                c.fast
                    .get_mut(io.slot)
                    .map_or(&mut [][..], |f| f.as_flattened_mut()),
                &mut c.cells[io.slot][..],
            ),
            space => (space, &mut [][..], &mut [][..]),
        };
        let mut work = Work {
            kind: self.kind,
            p: &self.p,
            cells: &mut self.cells,
            space,
            fast,
            more,
            used: self.used,
            seed: self.seed,
            fixed: &self.fixed,
            sample: self.sample.as_ref(),
            table: self.table.as_deref(),
            tonal: self.tonal,
            home: 0.,
        };
        work.run(io, out);
    }
}
/// Where one of `count` lines of a unison is, as a share of the detune, and on
/// which side. Neighbours in pitch go to opposite sides, and so do the lines
/// that are as far above the key as below it.
pub fn line(u: usize, count: usize) -> (f32, f32) {
    if count < 2 || u >= count {
        return (0., 0.);
    }
    let x = 2. * u as f32 / (count - 1) as f32 - 1.;
    let turn = |u: usize| if u.is_multiple_of(2) { -1. } else { 1. };
    let side = if u * 2 < count {
        turn(u)
    } else {
        -turn(count - 1 - u)
    };
    (x, side * x.abs())
}
impl Work<'_> {
    /// An oscillator as several lines, a little out of tune. They begin at
    /// places of their own, the same for every note.
    fn choir(&mut self, io: &Io, out: &mut [Buf], first: usize) {
        let count = self.p[first] as usize;
        let mut p = [0.; 16];
        let p = &mut p[..self.p.len()];
        p.copy_from_slice(self.p);
        p[first] = 1.;
        let r = io.a..io.b;
        let mut sum = [[0.; N]; 2];
        let level = 1. / (count as f32).sqrt();
        for u in 0..count {
            let (x, side) = line(u, count);
            // In hundredths of a semitone.
            p[1] = self.p[1] + x * self.p[first + 1] * 100.;
            let side = side * self.p[first + 2];
            let sides = [level * (1. - side).sqrt(), level * (1. + side).sqrt()];
            let cell = match u {
                0 => &mut self.cells[io.slot],
                _ => &mut self.more[u - 1],
            };
            if u > 0 && cell.key[0].is_nan() {
                cell.key[0] = 0.;
                cell.phase = (u as f64 * 0.618_033_988_75).fract();
            }
            let mut none = Space::None;
            let mut work = Work {
                kind: self.kind,
                p,
                cells: std::slice::from_mut(cell),
                space: &mut none,
                fast: self.fast.get_mut(u * 2..u * 2 + 2).unwrap_or(&mut []),
                more: &mut [],
                used: self.used,
                seed: (self.seed << 8 | io.slot as u64) << 8 | u as u64,
                fixed: self.fixed,
                sample: None,
                table: self.table,
                tonal: false,
                home: 0.,
            };
            let mut own = [[0.; N]; 2];
            work.run(&Io { slot: 0, ..*io }, &mut own);
            for ((sum, own), gain) in sum.iter_mut().zip(&own).zip(sides).take(io.chans) {
                for i in r.clone() {
                    sum[i] += own[i] * gain;
                }
            }
        }
        for (out, sum) in out.iter_mut().zip(&sum).take(io.chans) {
            out[r.clone()].copy_from_slice(&sum[r.clone()]);
        }
    }
}
/// Read a wave at phases `t`, each moving `step` per sample. `extra` is the
/// width or the position.
#[inline(always)]
fn read(io: &Io, tone: Tone, t: &Buf, step: &Buf, extra: impl Fn(usize) -> f32, y: &mut Buf) {
    let r = io.a..io.b;
    match tone {
        Tone::Sine => {
            for i in r {
                y[i] = dsp::sin(t[i]);
            }
        }
        Tone::Bank(b) => {
            let (mut last, mut wave) = (step[io.a], b.at(step[io.a]));
            for i in r {
                if step[i] != last {
                    (last, wave) = (step[i], b.at(step[i]));
                }
                y[i] = wave.read(t[i]);
            }
        }
        Tone::Pulse(b) => {
            let (mut last, mut wave) = (step[io.a], b.at(step[io.a]));
            for i in r {
                if step[i] != last {
                    (last, wave) = (step[i], b.at(step[i]));
                }
                let other = t[i] + 1. - extra(i).clamp(0.02, 0.98);
                let other = if other >= 1. { other - 1. } else { other };
                y[i] = wave.read(other) - wave.read(t[i]);
            }
        }
        Tone::Table(b, how) => {
            let (mut last, mut top) = (step[io.a], b.top(step[io.a]));
            for i in r {
                if step[i] != last {
                    (last, top) = (step[i], b.top(step[i]));
                }
                y[i] = b.blend(how, extra(i), t[i], top);
            }
        }
    }
}
impl Work<'_> {
    /// Oscillators that count their own phase. Settings begin with Tune, Fine
    /// and Level; inputs are Pitch, FM, Phase, Reset, Level and `extra`.
    fn oscillate(&mut self, io: &Io, out: &mut [Buf], tone: Tone, extra: f32) {
        let mut inc = [0.; N];
        steps(io, self.p[0], self.p[1], &mut inc);
        let mut t = [0.; N];
        self.turns(io, &mut t, &mut inc);
        let mut y = [0.; N];
        if io.on & 32 != 0 {
            let more = &io.x[5][0];
            read(io, tone, &t, &inc, |i| extra + more[i], &mut y);
        } else {
            read(io, tone, &t, &inc, |_| extra, &mut y);
        }
        level(io, out, &y, self.p[2], 4);
    }
    /// Count phases on by the steps in `inc`, with the inputs of an oscillator.
    /// `inc` becomes how far they really move.
    fn turns(&mut self, io: &Io, t: &mut Buf, inc: &mut Buf) {
        let c = &mut self.cells[io.slot];
        let r = io.a..io.b;
        let resets = io.on & 8 != 0;
        let bends = io.on & 6 != 0;
        for i in r.clone() {
            if resets && c.opened(io.x[3][0][i]) {
                c.phase = self.home;
            }
            if bends {
                inc[i] *= 1. + io.x[1][0][i];
                t[i] = fract((c.phase + io.x[2][0][i] as f64) as f32);
                // What the waves see is how far the phase really moves.
                let step = (t[i] - c.hold[0]).abs();
                c.hold[0] = t[i];
                let step = step.min((1. - step).abs());
                advance(&mut c.phase, inc[i]);
                inc[i] = inc[i].abs().max(if c.attack { step } else { 0. });
                c.attack = true;
            } else {
                // Rounding may bring a phase up to one.
                let now = c.phase as f32;
                t[i] = if now >= 1. { 0. } else { now };
                c.phase += inc[i] as f64;
                if c.phase >= 1. {
                    c.phase -= 1.;
                }
            }
        }
    }
    /// Oscillators that are led by a phase signal: Phase, Level and `extra`.
    fn follow(&mut self, io: &Io, out: &mut [Buf], tone: Tone, extra: f32) {
        let c = &mut self.cells[io.slot];
        let (mut t, mut inc, mut y) = ([0.; N], [0.; N], [0.; N]);
        for i in io.a..io.b {
            t[i] = fract(io.x[0][0][i]);
            let step = t[i] - c.hold[0];
            // The shorter way round.
            inc[i] = if !c.attack {
                0.01
            } else {
                step.abs().min((1. - step.abs()).abs())
            };
            (c.hold[0], c.attack) = (t[i], true);
        }
        if io.on & 4 != 0 {
            let more = &io.x[2][0];
            read(io, tone, &t, &inc, |i| extra + more[i], &mut y);
        } else {
            read(io, tone, &t, &inc, |_| extra, &mut y);
        }
        level(io, out, &y, self.p[0], 1);
    }
}
/// Phase per frame for the pitch at the first input.
#[inline(always)]
fn steps(io: &Io, tune: f32, fine: f32, out: &mut Buf) {
    let tune = tune / 12. + fine / 1200.;
    let base = MIDDLE_C / io.rate;
    let first = io.x[0][0][io.a];
    if io.x[0][0][io.a..io.b].iter().all(|x| *x == first) {
        return out[io.a..io.b].fill((base * exp2(first + tune)).min(0.45));
    }
    for (y, x) in out[io.a..io.b].iter_mut().zip(&io.x[0][0][io.a..io.b]) {
        *y = (base * exp2(x + tune)).min(0.45);
    }
}
#[inline(always)]
fn advance(phase: &mut f64, step: f32) {
    *phase += step as f64;
    if *phase >= 1. {
        *phase -= 1.;
    } else if *phase < 0. {
        *phase += 1.;
    }
    if !(0. ..1.).contains(phase) {
        *phase = phase.rem_euclid(1.);
    }
}
/// Multiply by the Level setting and input.
#[inline(always)]
fn level(io: &Io, out: &mut [Buf], y: &Buf, gain: f32, input: usize) {
    for (ch, out) in out.iter_mut().enumerate().take(io.chans) {
        let x = &io.x[input][ch][io.a..io.b];
        for ((o, y), x) in out[io.a..io.b].iter_mut().zip(&y[io.a..io.b]).zip(x) {
            *o = y * gain * x;
        }
    }
}

// -------------------------------------------------------------- envelopes

const IDLE: i32 = 0;
const RISE: i32 = 1;
const HOLD: i32 = 2;
const FALL: i32 = 3;
const STAY: i32 = 4;
const LEAVE: i32 = 5;
/// The settings of an envelope, times in frames.
struct Form {
    rise: f32,
    hold: f32,
    fall: f32,
    /// Where it waits for the gate to close, unless it plays through.
    stay: Option<f32>,
    leave: f32,
    curves: [f32; 2],
    again: bool,
    /// See `newer::bends`.
    model: f32,
}
impl Cell {
    /// Begin a stretch of so many frames. The curve is an exponential that
    /// bends early for positive values and late for negative ones.
    fn go(&mut self, stage: i32, to: f32, frames: f32, curve: f32) {
        let n = frames.round().max(1.);
        let (from, to) = (self.d[0], to as f64);
        let bend = curve as f64 * 6.;
        if bend.abs() < 0.01 {
            (self.d[1], self.d[2]) = (1., (to - from) / n as f64);
        } else {
            let turn = (-bend / n as f64).xexp();
            let goal = from + (to - from) / (1. - (-bend).xexp());
            (self.d[1], self.d[2]) = (turn, goal * (1. - turn));
        }
        self.d[3] = to;
        (self.n[0], self.n[1]) = (stage, n as i32);
    }
    fn rise(&mut self, f: &Form) {
        let (frames, curve) = newer::charge(f.model, self.d[0], f.rise, f.curves[0]);
        self.go(RISE, 1., frames, curve);
    }
    fn next(&mut self, f: &Form) {
        match self.n[0] {
            RISE if f.hold > 0. => {
                self.go(HOLD, 1., f.hold, 0.);
            }
            RISE | HOLD => self.go(FALL, f.stay.unwrap_or(0.), f.fall, f.curves[1]),
            FALL if f.stay.is_some() => self.n[0] = STAY,
            FALL if f.again && self.gate => self.rise(f),
            _ => self.n[0] = IDLE,
        }
    }
}
impl Work<'_> {
    fn envelope(&mut self, io: &Io, out: &mut [Buf], f: Form) {
        let c = &mut self.cells[io.slot];
        let r = io.a..io.b;
        let still = match c.n[0] {
            IDLE => true,
            STAY => c.d[0] == f.stay.unwrap_or(0.) as f64,
            _ => false,
        };
        if still && io.x[0][0][r.clone()].iter().all(|x| (*x > GATE) == c.gate) {
            let end = gate(c.n[2] == 1 && c.n[0] == IDLE);
            out[0][r.clone()].fill(c.d[0] as f32);
            return out[2][r].fill(end);
        }
        let gates = &io.x[0][0];
        let mut i = io.a;
        while i < io.b {
            let open = gates[i] > GATE;
            if open && !c.gate {
                c.rise(&f);
                // It belongs to a note whose key is down.
                c.attack = io.lane.open;
                c.n[2] = 1;
            } else if !open && c.gate && f.stay.is_some() && c.n[0] != IDLE {
                c.go(LEAVE, 0., f.leave, f.curves[1]);
            }
            c.gate = open;
            // Until the gate or the stretch ends, one frame is like the next.
            let same = gates[i..io.b].iter().position(|x| (*x > GATE) != open);
            let mut to = same.map_or(io.b, |n| i + n);
            let from = i;
            let idle = c.n[0] == IDLE;
            match c.n[0] {
                IDLE => {
                    c.d[0] = 0.;
                    out[0][i..to].fill(0.);
                }
                STAY => {
                    // Usually there already, unless the setting moves.
                    let goal = f.stay.unwrap_or(0.) as f64;
                    let near = match c.d[0] == goal {
                        true => 0.004,
                        false => io.now.rate.eased(0.004),
                    };
                    for y in &mut out[0][i..to] {
                        c.d[0] += (goal - c.d[0]) * near;
                        if (goal - c.d[0]).abs() < 1e-6 {
                            c.d[0] = goal;
                        }
                        *y = c.d[0] as f32;
                    }
                }
                _ => {
                    to = to.min(i + c.n[1].max(1) as usize);
                    let [mut level, turn, add, _] = c.d;
                    for y in &mut out[0][i..to] {
                        level = level * turn + add;
                        *y = level as f32;
                    }
                    c.d[0] = level;
                    c.n[1] -= (to - i) as i32;
                    if c.n[1] <= 0 {
                        c.d[0] = c.d[3];
                        out[0][to - 1] = c.d[3] as f32;
                        c.next(&f);
                    }
                }
            }
            i = to;
            out[2][from..to].fill(0.);
            if c.n[2] == 1 && c.n[0] == IDLE {
                // It has just closed, or was closed all along.
                let first = if idle { from } else { to - 1 };
                out[2][first..to].fill(1.);
            }
        }
    }
}

// ---------------------------------------------------------------- filters

/// Warped cutoffs for a setting in hertz, moved by octaves.
#[inline(always)]
fn cutoffs(io: &Io, hz: f32, by: &Buf) -> Buf {
    let mut g = [0.; N];
    let scale = 1. / io.rate;
    for (g, x) in g[io.a..io.b].iter_mut().zip(&by[io.a..io.b]) {
        *g = warp((hz * exp2(*x)).clamp(16., 20000.) * scale);
    }
    g
}
/// One frame of a trapezoidal state-variable filter (Simper), stable while its
/// cutoff moves. Returns band and low; `a` is 1/(1+g(g+k)), then times g once
/// and twice.
#[inline(always)]
fn svf(s: &mut [f32], x: f32, a: &[f32]) -> (f32, f32) {
    let v3 = x - s[1];
    let v1 = a[0] * s[0] + a[1] * v3;
    let v2 = s[1] + a[1] * s[0] + a[2] * v3;
    s[0] = flush(2. * v1 - s[0]);
    s[1] = flush(2. * v2 - s[1]);
    (v1, v2)
}
#[inline(always)]
fn simper(g: f32, k: f32) -> [f32; 3] {
    let a = 1. / (1. + g * (g + k));
    [a, g * a, g * g * a]
}
impl Work<'_> {
    fn multi(&mut self, io: &Io, out: &mut [Buf]) {
        let (c, p, used) = (&mut self.cells[io.slot], &self.p, self.used);
        let steep = p[2] > 0.;
        // Two stages of a Butterworth filter, narrowed by resonance.
        let damp = |r: f32| {
            let open = 1. - 0.99 * r.clamp(0., 1.);
            if steep {
                [1.848 * open, 0.765 * open]
            } else {
                [1.414 * open; 2]
            }
        };
        let moves = io.on & 6 != 0;
        if !moves && c.moved([p[0], p[1], p[2]]) {
            let g = warp(p[0] / io.rate);
            let k = damp(p[1]);
            c.k[..3].copy_from_slice(&simper(g, k[0]));
            c.k[3..6].copy_from_slice(&simper(g, k[1]));
            (c.k[6], c.k[7]) = (k[0], k[1]);
        }
        let moved = if moves {
            c.mark[0] = f32::NAN;
            cutoffs(io, p[0], &io.x[1][0])
        } else {
            [0.; N]
        };
        for i in io.a..io.b {
            if moves {
                let g = moved[i];
                let k = damp(p[1] + io.x[2][0][i]);
                c.k[..3].copy_from_slice(&simper(g, k[0]));
                if steep {
                    c.k[3..6].copy_from_slice(&simper(g, k[1]));
                }
                (c.k[6], c.k[7]) = (k[0], k[1]);
            }
            let [a0, a1, a2] = [c.k[0], c.k[1], c.k[2]];
            let (k0, k1) = (c.k[6], c.k[7]);
            for ch in 0..io.chans {
                let x = io.x[0][ch][i];
                let s = &mut c.s[ch];
                // The same arithmetic as `svf`.
                let v3 = x - s[1];
                let v1 = a0 * s[0] + a1 * v3;
                let v2 = s[1] + a1 * s[0] + a2 * v3;
                s[0] = flush(2. * v1 - s[0]);
                s[1] = flush(2. * v2 - s[1]);
                let band = k0 * v1;
                let (mut low, mut mid, mut high, notch) = (v2, band, x - band - v2, x - band);
                if steep {
                    let two = &c.k[3..6];
                    if used & 1 != 0 {
                        low = svf(&mut s[2..4], low, two).1;
                    }
                    if used & 2 != 0 {
                        mid = k1 * svf(&mut s[4..6], mid, two).0;
                    }
                    if used & 4 != 0 {
                        let (b, l) = svf(&mut s[6..8], high, two);
                        high -= k1 * b + l;
                    }
                }
                out[ch][i] = low;
                out[2 + ch][i] = mid;
                out[4 + ch][i] = high;
                out[6 + ch][i] = notch;
            }
        }
    }
    fn ladder(&mut self, io: &Io, out: &mut [Buf]) {
        let (c, p) = (&mut self.cells[io.slot], &self.p);
        // Gain of one stage and of the loop, for each frame.
        let (mut a, mut turn, mut boost) = ([0.; N], [0.; N], [0.; N]);
        let r = io.a..io.b;
        if io.on & 6 != 0 {
            c.mark[0] = f32::NAN;
            let g = cutoffs(io, p[0], &io.x[1][0]);
            for i in r.clone() {
                let k = dsp::LADDER_LOOP * (p[1] + io.x[2][0][i]).clamp(0., 1.);
                a[i] = g[i] / (1. + g[i]);
                turn[i] = 1. / (1. + k * a[i] * a[i] * a[i] * a[i]);
                boost[i] = k;
            }
        } else {
            if c.moved([p[0], p[1], 0.]) {
                let (g, k) = (warp(p[0] / io.rate), dsp::LADDER_LOOP * p[1]);
                c.k[0] = g / (1. + g);
                c.k[1] = 1. / (1. + k * c.k[0].powi(4));
                c.k[2] = k;
            }
            a[r.clone()].fill(c.k[0]);
            turn[r.clone()].fill(c.k[1]);
            boost[r.clone()].fill(c.k[2]);
        }
        let mode = p[3] as u8;
        for ch in 0..io.chans {
            let mut s = [0, 1, 2, 3].map(|n| c.s[ch][n]);
            for i in r.clone() {
                let (a, k) = (a[i], boost[i]);
                // Part of the bass that resonance takes away is given back.
                let x = io.x[0][ch][i] * p[2] * (1. + 0.4 * k);
                out[ch][i] = dsp::ladder_out(mode, dsp::ladder(&mut s, x, a, k, turn[i]));
            }
            c.s[ch][..4].copy_from_slice(&s.map(flush));
        }
    }
    fn comb(&mut self, io: &Io, out: &mut [Buf]) {
        let (c, p) = (&mut self.cells[io.slot], &self.p);
        let Space::Tape(tape) = &mut *self.space else {
            return;
        };
        let most = (tape.len - 4) as f32;
        let mut at = c.n[0] as usize;
        let damp = self.fixed.damped.dull(1. - 0.95 * p[3]);
        let lowest = io.now.rate.step(1e-4);
        let tune = p[0] / 12. + p[1] / 1200.;
        let len = tape.len;
        let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
        for i in io.a..io.b {
            let pitch = io.x[1][0][i] + tune;
            if c.moved([pitch, p[3], 0.]) {
                let f = (MIDDLE_C * exp2(pitch) / io.rate).clamp(lowest, 0.45);
                c.k[0] = (1. / f - damp.late(f)).clamp(2., most);
            }
            let back = (p[2] + io.x[2][0][i]).clamp(-0.9995, 0.9995);
            for ch in 0..io.chans {
                let x = io.x[0][ch][i];
                let y = recall(line, at, c.k[0], ch);
                let wet = (x + back * damp.next(&mut c.hold[ch], y)).clamp(-64., 64.);
                line[at][ch] = flush(wet);
                out[ch][i] = x + (wet - x) * p[4];
            }
            at = (at + 1) & (len - 1);
        }
        c.n[0] = at as i32;
    }
    fn vowel(&mut self, io: &Io, out: &mut [Buf]) {
        let wiring = self.p[4] as u8;
        let (c, p) = (&mut self.cells[io.slot], &self.p);
        let mouth = spoken::Mouth::new(p);
        if std::mem::replace(&mut c.n[0], mouth.code) != mouth.code {
            c.mark[0] = f32::NAN;
        }
        for i in io.a..io.b {
            let vowel = mouth.place(p, io.x[1][0][i]);
            let shift = p[1] / 12. + io.x[2][0][i];
            if c.moved([vowel, shift, p[2] + 8. * p[3] + 64. * p[4]]) {
                mouth.tune(p, vowel, shift, io.rate, &mut c.k);
            }
            for ch in 0..io.chans {
                let x = io.x[0][ch][i];
                if wiring == 1 {
                    let mut y = x * 0.25;
                    for f in 0..4 {
                        let a = &c.k[f * 4..f * 4 + 4];
                        y += svf(&mut c.s[ch][f * 2..f * 2 + 2], y, a).0 * a[3];
                    }
                    out[ch][i] = y;
                    continue;
                }
                let mut y = 0.;
                for f in 0..4 {
                    let a = &c.k[f * 4..f * 4 + 4];
                    y += svf(&mut c.s[ch][f * 2..f * 2 + 2], x, a).0 * a[3];
                }
                out[ch][i] = y * 1.6;
            }
        }
    }
}

/// Drive a signal through a curve. Silence stays where it is.
#[inline(always)]
fn shape(io: &Io, out: &mut [Buf], p: &[f32], c: &mut Cell, curve: impl Fn(f32) -> f32) {
    let r = io.a..io.b;
    if io.on & 6 == 0 {
        if c.mark[0] != p[1] {
            (c.mark[0], c.k[0]) = (p[1], amp(p[1]));
        }
        let (gain, bias, rest) = (c.k[0], p[2], curve(p[2]));
        return one(io, out, |x| {
            let y = curve(x * gain + bias) - rest;
            x + (y * p[3] - x) * p[4]
        });
    }
    c.mark[0] = f32::NAN;
    for (ch, out) in out.iter_mut().enumerate().take(io.chans) {
        for i in r.clone() {
            let db = (p[1] + io.x[1][0][i] * 48.).clamp(0., 60.);
            // 20 dB are a factor of ten.
            let gain = exp2(db * (std::f32::consts::LOG2_10 / 20.));
            let bias = p[2] + io.x[2][0][i];
            let x = io.x[0][ch][i];
            let y = curve(x * gain + bias) - curve(bias);
            out[i] = x + (y * p[3] - x) * p[4];
        }
    }
}

// -------------------------------------------------------------- sequences

impl Work<'_> {
    /// Step, how far into it, and a number that changes with every step.
    #[inline(always)]
    fn place(&self, io: &Io, i: usize) -> (usize, f32, i64) {
        let len = self.p[0];
        if io.on & 1 != 0 {
            let x = fract(io.x[0][0][i]) * len;
            let n = (x as usize).min(len as usize - 1);
            return (n, x - n as f32, n as i64);
        }
        let x = io.now.beat(i) / self.p[1] as f64;
        let n = dsp::floor64(x);
        let step = (n as i64).rem_euclid(len as i64);
        (step as usize, (x - n) as f32, n as i64)
    }
    fn sequence(&mut self, io: &Io, out: &mut [Buf]) {
        let len = self.p[0] as usize;
        let r = io.a..io.b;
        match self.kind {
            Kind::Steps | Kind::Array => {
                for i in r {
                    let (n, t, _) = self.place(io, i);
                    let steps = &self.p[STEP_HEAD..];
                    let part = match self.kind {
                        Kind::Steps => {
                            let soft = self.p[2];
                            let t = if soft > 0. {
                                ((t - 1. + soft) / soft).clamp(0., 1.)
                            } else {
                                0.
                            };
                            t * t * (3. - 2. * t)
                        }
                        _ => match self.p[2] as u8 {
                            0 => 0.,
                            1 => t,
                            _ => t * t * (3. - 2. * t),
                        },
                    };
                    let (a, b) = (steps[n], steps[(n + 1) % len]);
                    out[0][i] = a + (b - a) * part;
                }
            }
            Kind::PitchSteps => {
                let least = io.now.rate.of(6) as f32;
                for i in r {
                    let (n, _, _) = self.place(io, i);
                    let to = self.p[STEP_HEAD + n] / 12.;
                    let c = &mut self.cells[io.slot];
                    c.level = if c.attack && self.p[2] > least {
                        flush(c.level + (to - c.level) * reach(self.p[2]))
                    } else {
                        to
                    };
                    c.attack = true;
                    out[0][i] = c.level;
                }
            }
            Kind::GateSteps => {
                for i in r {
                    let (n, t, _) = self.place(io, i);
                    out[0][i] = gate(match self.p[STEP_HEAD + n] as u8 {
                        0 => false,
                        1 => t < self.p[2],
                        _ => true,
                    });
                    out[2][i] = t;
                }
            }
            _ => {
                let seed = self.seed << 8 | io.slot as u64;
                for i in r {
                    let (n, t, count) = self.place(io, i);
                    let c = &mut self.cells[io.slot];
                    if !c.attack || c.d[0] != count as f64 {
                        (c.attack, c.d[0]) = (true, count as f64);
                        // By song position, or by the frame where a phase is
                        // all there is.
                        let at = if io.on & 1 != 0 {
                            io.now.draw(i)
                        } else {
                            count as u64
                        };
                        let x = (random(seed, at) + 1.) / 2.;
                        c.level = gate(x < self.p[STEP_HEAD + n]);
                    }
                    let open = gate(t < self.p[2]);
                    out[0][i] = open * c.level;
                    out[2][i] = open * (1. - c.level);
                }
            }
        }
    }
}

// ------------------------------------------------------------------- all

impl Work<'_> {
    /// Compute frames `io.a..io.b` for one voice.
    pub fn run(&mut self, io: &Io, out: &mut [Buf]) {
        if self.kind.legacy() {
            return self.first(io, out);
        }
        if let Some(first) = self.kind.choir().filter(|&i| self.p[i] > 1.) {
            return self.choir(io, out, first);
        }
        if self.kind.third() {
            return self.third(io, out);
        }
        if self.kind.second() {
            return self.second(io, out);
        }
        let r = io.a..io.b;
        let x = io.x;
        match self.kind {
            Kind::Sine => return self.oscillate(io, out, Tone::Sine, 0.),
            Kind::Triangle => return self.oscillate(io, out, Tone::Bank(dsp::triangle()), 0.),
            Kind::Saw => return self.oscillate(io, out, Tone::Bank(dsp::saw()), 0.),
            Kind::Pulse => {
                let wide = self.p[4];
                return self.oscillate(io, out, Tone::Pulse(dsp::saw()), wide);
            }
            Kind::Wavetable => {
                let (n, at) = (self.p[4] as usize, self.p[5]);
                let (way, from) = (self.p[10], self.p[11]);
                if way > 0. || from > 0. {
                    let first = io.x[0][0][io.a] + self.p[0] / 12. + self.p[1] / 1200.;
                    let step = (MIDDLE_C / io.rate * exp2(first)).min(0.45);
                    let seed = self.seed << 8 | io.slot as u64;
                    newer::launch(&mut self.cells[io.slot], io, way, from, seed, step);
                    self.home = from as f64;
                }
                let (own, how) = (self.table, dsp::Blend::of(self.p[9]));
                let table = own.unwrap_or_else(|| dsp::table(n));
                return self.oscillate(io, out, Tone::Table(table, how), at);
            }
            Kind::PhaseSine => return self.follow(io, out, Tone::Sine, 0.),
            Kind::PhaseSaw => return self.follow(io, out, Tone::Bank(dsp::saw()), 0.),
            Kind::PhasePulse => {
                let wide = self.p[1];
                return self.follow(io, out, Tone::Pulse(dsp::saw()), wide);
            }
            Kind::PhaseTable => {
                let (n, at) = (self.p[1] as usize, self.p[2]);
                let (own, how) = (self.table, dsp::Blend::of(self.p[3]));
                let table = own.unwrap_or_else(|| dsp::table(n));
                return self.follow(io, out, Tone::Table(table, how), at);
            }
            Kind::Ad | Kind::Ar | Kind::Adsr | Kind::Ahdsr => {
                let p = &self.p;
                // Where the model is, with the bias behind it.
                let at = p.len() - 2;
                let mut form = match self.kind {
                    Kind::Ad => Form {
                        rise: p[0],
                        hold: 0.,
                        fall: p[1],
                        stay: None,
                        leave: 0.,
                        curves: [p[2]; 2],
                        again: p[3] > 0.,
                        model: p[at],
                    },
                    Kind::Ar => Form {
                        rise: p[0],
                        hold: 0.,
                        fall: 1.,
                        stay: Some(1.),
                        leave: p[1],
                        curves: [p[2]; 2],
                        again: false,
                        model: p[at],
                    },
                    Kind::Adsr => Form {
                        rise: p[0],
                        hold: 0.,
                        fall: p[1],
                        stay: Some(p[2]),
                        leave: p[3],
                        curves: [p[4]; 2],
                        again: false,
                        model: p[at],
                    },
                    _ => Form {
                        rise: p[0],
                        hold: p[1],
                        fall: p[2],
                        stay: Some(p[3]),
                        leave: p[4],
                        curves: [p[5], p[6]],
                        again: false,
                        model: p[at],
                    },
                };
                form.curves = newer::bends(form.model, form.curves);
                let bias = p[at + 1];
                self.envelope(io, out, form);
                if self.used & 4 != 0 && out.len() > 4 {
                    for i in r {
                        out[4][i] = out[0][i] + bias;
                    }
                }
                return;
            }
            Kind::Svf => return self.multi(io, out),
            Kind::Ladder => return self.ladder(io, out),
            Kind::Comb => return self.comb(io, out),
            Kind::Vowel => return self.vowel(io, out),
            Kind::Steps | Kind::GateSteps | Kind::PitchSteps | Kind::ChanceSteps | Kind::Array => {
                return self.sequence(io, out)
            }
            _ => {}
        }
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        let seed = self.seed << 8 | io.slot as u64;
        match self.kind {
            // --------------------------------------------- oscillators
            Kind::Swarm => {
                let count = p[4] as usize;
                if !c.attack {
                    // Every voice starts somewhere else.
                    c.attack = true;
                    for (k, t) in c.s[0].iter_mut().enumerate() {
                        *t = (random(seed, k as u64) + 1.) * 0.499;
                    }
                }
                let mut inc = [0.; N];
                steps(io, p[0], p[1], &mut inc);
                let saw = dsp::saw();
                let gain = p[2] / (count as f32).sqrt();
                let middle = (count - 1) as f32 / 2.;
                let mut y = [[0.; N]; 2];
                for k in 0..count {
                    let at = if count > 1 {
                        (k as f32 - middle) / middle
                    } else {
                        0.
                    };
                    // Neighbours sit on opposite sides.
                    let pan = at * p[6] * if k % 2 == 0 { 1. } else { -1. };
                    let sides = [(1. - pan).min(1.), (1. + pan).min(1.)];
                    let mut t = c.s[0][k];
                    let (mut last, mut wave) = (0., saw.at(0.));
                    let wide = at * 0.1;
                    let fixed = exp2(wide * p[5]);
                    for i in r.clone() {
                        let apart = if io.on & 2 != 0 {
                            exp2(wide * (p[5] + x[1][0][i]).clamp(0., 4.))
                        } else {
                            fixed
                        };
                        let step = (inc[i] * apart).min(0.45);
                        if step != last {
                            (last, wave) = (step, saw.at(step));
                        }
                        let v = wave.read(t);
                        y[0][i] += v * sides[0];
                        y[1][i] += v * sides[1];
                        t += step;
                        if t >= 1. {
                            t -= 1.;
                        }
                    }
                    c.s[0][k] = t;
                }
                for ch in 0..io.chans {
                    for i in r.clone() {
                        out[ch][i] = y[ch][i] * gain * x[2][ch][i];
                    }
                }
            }
            Kind::Sub => {
                let mut inc = [0.; N];
                steps(io, -12. * p[1], 0., &mut inc);
                if p[4] > 0. {
                    let mut y = [0.; N];
                    let (saw, wave) = (dsp::saw(), p[4] as u8);
                    for i in r {
                        let t = c.phase as f32;
                        let t = if t >= 1. { 0. } else { t };
                        y[i] = newer::lower(wave, t, inc[i], saw.at(inc[i]));
                        advance(&mut c.phase, inc[i]);
                    }
                    return level(io, out, &y, p[2], 1);
                }
                let bank = match p[0] as u8 {
                    0 => None,
                    1 => Some(dsp::triangle()),
                    _ => Some(dsp::saw()),
                };
                let mut y = [0.; N];
                for i in r {
                    let t = c.phase as f32;
                    let t = if t >= 1. { 0. } else { t };
                    y[i] = match bank {
                        None => dsp::sin(t),
                        Some(b) if p[0] == 1. => b.at(inc[i]).read(t),
                        Some(b) => {
                            let w = b.at(inc[i]);
                            w.read(fract(t + 0.5)) - w.read(t)
                        }
                    };
                    advance(&mut c.phase, inc[i]);
                }
                level(io, out, &y, p[2], 1);
            }
            Kind::Colour => {
                // At a higher rate the same colour takes other gains.
                let fold = io.now.rate.fold();
                // Above that of files it is made at that rate and drawn through,
                // as it would be another one in the treble.
                let times = io.now.long() as f32 / fold as f32;
                let gain = p[1]
                    * match p[0] as u8 {
                        0 => times.sqrt(),
                        1 => 0.22,
                        2 => 0.063 / times.sqrt(),
                        3 => 0.5 * times,
                        _ => 0.6 * times.xpowf(1.5),
                    };
                let leak = 1. - 0.002 / times;
                for ch in 0..io.chans {
                    let seed = seed << 1 | ch as u64;
                    let s = &mut c.s[ch];
                    let loud = gain * (fold as f32).sqrt();
                    let mut next = |at: u64| {
                        let w = random(seed, at);
                        // Paul Kellet's sum of one-poles: 3 dB an octave.
                        let mut pink = || {
                            s[0] = 0.99886 * s[0] + w * 0.0555179;
                            s[1] = 0.99332 * s[1] + w * 0.0750759;
                            s[2] = 0.969 * s[2] + w * 0.153852;
                            s[3] = 0.8665 * s[3] + w * 0.3104856;
                            s[4] = 0.55 * s[4] + w * 0.5329522;
                            s[5] = -0.7616 * s[5] - w * 0.016898;
                            let y = s[..6].iter().sum::<f32>() + s[6] + w * 0.5362;
                            s[6] = w * 0.115926;
                            y
                        };
                        match p[0] as u8 {
                            0 => w,
                            1 => pink(),
                            2 => {
                                s[7] = s[7] * leak + w;
                                s[7]
                            }
                            3 => {
                                let y = pink();
                                let d = y - s[8];
                                s[8] = y;
                                d
                            }
                            _ => {
                                let d = w - s[8];
                                s[8] = w;
                                d
                            }
                        }
                    };
                    for i in r.clone() {
                        let at = io.now.tick(i) / fold as u64;
                        let y = c.grain[ch].next_of(fold, |k| next(at.wrapping_add(k)));
                        out[ch][i] = y * loud * x[0][ch][i];
                    }
                }
            }
            Kind::Sample => {
                let Some(s) = self.sample else {
                    return out.iter_mut().for_each(|o| o[r.clone()].fill(0.));
                };
                if p[8..11].iter().any(|x| *x > 0.) || s.zones().is_some() {
                    return player::play(io, out, p, c, s);
                }
                let frames = s.frames() as f64;
                let root = if p[7] == 0. { (p[0] - 60.) / 12. } else { 0. };
                let tune = p[1] / 12. + p[2] / 1200. - root;
                let rate = s.rate as f32 / io.rate;
                let fall = io.now.rate.keep(0.95);
                let gain = s.scale() * p[6];
                let end = (p[4] as f64 * frames).max(1.);
                let from = |x: f32| (((p[3] + x).clamp(0., 1.) as f64) * frames).min(end - 1.);
                for i in r {
                    if c.opened(x[0][0][i]) {
                        // The last sound fades under the new one.
                        c.hold = [c.svf[0][0], c.svf[0][1]];
                        c.phase = from(x[2][0][i]);
                        (c.attack, c.n[0], c.n[1]) = (true, 1, 1);
                    }
                    let start = from(x[2][0][i]);
                    let whole = dsp::floor64(c.phase);
                    let (at, part) = (whole as i64, (c.phase - whole) as f32);
                    // The last 1.5 ms fade out where nothing follows.
                    let left = if p[5] == 0. {
                        ((end - c.phase) as f32 / 64.).clamp(0., 1.)
                    } else {
                        1.
                    };
                    for ch in 0..io.chans {
                        let y = if c.attack {
                            let [a, b, d, e] = [-1, 0, 1, 2].map(|k| s.at(at + k, ch));
                            hermite(a, b, d, e, part) * left * gain
                        } else {
                            0.
                        };
                        c.hold[ch] = flush(c.hold[ch] * fall);
                        let y = y + c.hold[ch];
                        c.svf[0][ch] = y;
                        out[ch][i] = y * x[3][ch][i];
                    }
                    if c.attack {
                        c.phase += (rate * exp2(x[1][0][i] + tune)) as f64 * c.n[0] as f64;
                        let size = end - start;
                        match p[5] as u8 {
                            0 => c.attack = c.phase < end,
                            1 if c.phase >= end => c.phase = start + (c.phase - end) % size,
                            2 if c.phase >= end => {
                                c.n[0] = -1;
                                c.phase = (2. * end - c.phase).clamp(start, end);
                            }
                            2 if c.phase < start => {
                                c.n[0] = 1;
                                c.phase = (2. * start - c.phase).clamp(start, end);
                            }
                            _ => {}
                        }
                    }
                    out[2][i] = gate(c.n[1] == 1 && !c.attack);
                }
            }

            // --------------------------------------------------- phase
            Kind::Phasor => {
                let mut inc = [0.; N];
                steps(io, p[0], p[1], &mut inc);
                for i in r {
                    if c.opened(x[2][0][i]) {
                        c.phase = 0.;
                    }
                    out[0][i] = fract(c.phase as f32);
                    advance(&mut c.phase, inc[i] * (1. + x[1][0][i]));
                }
            }
            Kind::Bend => two(io, out, |t, b| {
                let t = fract(t);
                let knee = 0.5 - 0.49 * (p[0] + b).clamp(-1., 1.);
                if t < knee {
                    0.5 * t / knee
                } else {
                    0.5 + 0.5 * (t - knee) / (1. - knee)
                }
            }),
            Kind::Pinch if p[0] == 0. && io.on & 2 == 0 => one(io, out, fract),
            Kind::Pinch => two(io, out, |t, b| {
                let t = fract(t);
                let power = exp2(2.5 * (p[0] + b).clamp(-1., 1.));
                let half = if t < 0.5 { 2. * t } else { 2. - 2. * t };
                let y = 0.5 * half.xpowf(power);
                if t < 0.5 {
                    y
                } else {
                    1. - y
                }
            }),
            Kind::Wrap => one(io, out, fract),
            Kind::Reverse => one(io, out, |t| fract(1. - fract(t))),
            Kind::PhaseScale => two(io, out, |t, s| fract(fract(t) * (p[0] + s).max(0.))),
            Kind::PhaseShift => two(io, out, |t, s| fract(fract(t) + p[0] + s)),
            Kind::PhaseReset => {
                for i in r {
                    let t = fract(x[0][0][i]);
                    if c.opened(x[1][0][i]) {
                        c.level = t;
                    }
                    out[0][i] = fract(t - c.level);
                }
            }
            Kind::Formant => {
                let moves = io.on & 2 != 0;
                for i in r {
                    let t = fract(x[0][0][i]);
                    let ratio = if moves { p[0] * exp2(x[1][0][i]) } else { p[0] };
                    let y = t * ratio.max(1.);
                    out[0][i] = if y >= 1. { 0. } else { y };
                    out[2][i] = 0.5 - 0.5 * dsp::sin(t + 0.25);
                }
            }

            // ----------------------------------------------- envelopes
            Kind::Pluck => {
                let (ring, damp) = (1. - dsp::exp(-6.908 / p[0].max(1.)), reach(p[1]));
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.level = x[1][0][i].clamp(0., 4.);
                        c.attack = io.lane.open;
                    } else {
                        c.level -= c.level * if c.gate { ring } else { damp };
                        if c.level < 1e-4 {
                            c.level = 0.;
                        }
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::Lag => {
                let k = reach(p[0]);
                for ch in 0..io.chans {
                    for i in r.clone() {
                        c.hold[ch] = flush(c.hold[ch] + (x[0][ch][i] - c.hold[ch]) * k);
                        out[ch][i] = c.hold[ch];
                    }
                }
            }
            Kind::Slope => {
                let (up, down) = (1. / p[0].max(1.), 1. / p[1].max(1.));
                for ch in 0..io.chans {
                    for i in r.clone() {
                        c.hold[ch] += (x[0][ch][i] - c.hold[ch]).clamp(-down, up);
                        out[ch][i] = c.hold[ch];
                    }
                }
            }

            // -------------------------------------------------- clocks
            Kind::Clock => {
                let times = io.now.times();
                let rate = if p[0] > 0. {
                    p[1] as f64 / io.now.rate.f64()
                } else {
                    io.now.tempo / p[2] as f64
                };
                for i in r {
                    let cycles = if io.on & 3 != 0 {
                        if c.opened(x[0][0][i]) {
                            c.phase = 0.;
                        }
                        let at = c.phase;
                        let bend = if io.on & 2 != 0 { exp2(x[1][0][i]) } else { 1. };
                        c.phase += (rate / times * bend as f64).min(0.5);
                        at
                    } else if p[0] > 0. {
                        io.now.at(i) * rate
                    } else {
                        io.now.beat(i) / p[2] as f64
                    };
                    // Sums of many small steps may end just short of a tick.
                    let cycles = cycles + 1e-9;
                    // Swing makes every other tick wait.
                    let half = cycles / 2.;
                    let pair = (half - dsp::floor64(half)) as f32 * 2.;
                    let late = 1. + p[4];
                    let t = if pair < late {
                        pair / late
                    } else {
                        (pair - late) / (2. - late)
                    };
                    out[0][i] = gate(t < p[3]);
                    out[2][i] = fract(t);
                }
            }
            Kind::Divide => {
                for i in r {
                    if x[1][0][i] > GATE {
                        c.n[0] = 0;
                    }
                    if c.opened(x[0][0][i]) {
                        c.attack = c.n[0] == 0;
                        c.n[0] = (c.n[0] + 1) % p[0] as i32;
                    }
                    out[0][i] = gate(c.gate && c.attack);
                }
            }
            Kind::Times => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        // The time between two pulses is known from here on.
                        (c.n[1], c.n[0]) = (c.n[0] * c.n[2], 0);
                        c.n[2] = 1;
                    }
                    let t = if c.n[1] > 0 {
                        c.n[0] as f32 / c.n[1] as f32 * p[0]
                    } else {
                        0.
                    };
                    let on = if c.n[1] > 0 {
                        t < p[0] && fract(t) < 0.5
                    } else {
                        c.gate
                    };
                    out[0][i] = gate(on);
                    out[2][i] = fract(t);
                    c.n[0] = c.n[0].saturating_add(1);
                }
            }
            Kind::BeatPhase | Kind::BarPhase => {
                for i in r {
                    let t = if self.kind == Kind::BeatPhase {
                        io.now.beat(i) / p[0] as f64
                    } else {
                        io.now.bars(i) / p[0] as f64
                    };
                    let t = (t + p[1] as f64).rem_euclid(1.) as f32;
                    out[0][i] = fract(t);
                    out[2][i] = gate(t < 0.5);
                }
            }
            Kind::Transport => {
                let start = (io.rate * 0.001) as u64;
                for i in r {
                    out[0][i] = 1.;
                    out[2][i] = io.now.beat(i).rem_euclid(256.) as f32;
                    out[4][i] = gate(io.now.since + (i as u64) < start);
                    out[6][i] = (io.now.tempo * io.now.rate.f64()) as f32;
                }
            }

            // -------------------------------------------------- random
            Kind::Dice => {
                for i in r {
                    let new = c.opened(x[0][0][i]);
                    if new || !c.attack {
                        // Before the first trigger it shows a value, too.
                        c.attack = true;
                        let v = (random(seed, io.now.draw(i)) + 1.) / 2.;
                        let v = if p[2] >= 2. {
                            (v * p[2]).floor().min(p[2] - 1.) / (p[2] - 1.)
                        } else {
                            v
                        };
                        c.level = p[0] + (p[1] - p[0]) * v;
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::Drift => {
                let rate = if p[0] > 0. {
                    io.now.tempo / p[2] as f64
                } else {
                    p[1] as f64 / io.now.rate.f64()
                };
                for i in r {
                    let cycles = if io.on & 1 != 0 {
                        let at = c.phase;
                        c.phase += (rate / io.now.times() * exp2(x[0][0][i]) as f64).min(0.5);
                        at
                    } else if p[0] > 0. {
                        io.now.beat(i) / p[2] as f64
                    } else {
                        io.now.at(i) * rate
                    };
                    let n = dsp::floor64(cycles);
                    if !c.attack || c.d[0] != n {
                        (c.attack, c.d[0]) = (true, n);
                        c.hold = [0, 1].map(|k| random(seed, (n as i64 + k) as u64));
                    }
                    let t = (cycles - n) as f32;
                    let t = if p[3] > 0. {
                        ((t - 1. + p[3]) / p[3]).clamp(0., 1.)
                    } else {
                        0.
                    };
                    let y = c.hold[0] + (c.hold[1] - c.hold[0]) * (t * t * (3. - 2. * t));
                    out[0][i] = if p[4] > 0. { (y + 1.) / 2. } else { y };
                }
            }
            Kind::Chance => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        let v = (random(seed, io.now.draw(i)) + 1.) / 2.;
                        c.attack = v < p[0] + x[1][0][i];
                    }
                    out[0][i] = gate(c.gate && c.attack);
                    out[2][i] = gate(c.gate && !c.attack);
                }
            }

            // ------------------------------------------------- filters
            Kind::AllPass => {
                let count = p[1] as usize;
                let moves = io.on & 2 != 0;
                if !moves && c.moved([p[0], 0., 0.]) {
                    let g = warp(p[0] / io.rate);
                    c.k[0] = (g - 1.) / (g + 1.);
                }
                let mut turn = [c.k[0]; N];
                if moves {
                    c.mark[0] = f32::NAN;
                    turn = cutoffs(io, p[0], &x[1][0]).map(|g| (g - 1.) / (g + 1.));
                }
                for i in r {
                    let a = turn[i];
                    for ch in 0..io.chans {
                        let s = &mut c.s[ch];
                        let dry = x[0][ch][i];
                        let mut y = dry + s[13] * p[2];
                        for s in &mut s[..count] {
                            let v = a * y + *s;
                            *s = flush(y - a * v);
                            y = v;
                        }
                        s[13] = flush(y.clamp(-64., 64.));
                        out[ch][i] = dry + (y - dry) * p[3];
                    }
                }
            }
            Kind::OnePole => {
                let moves = io.on & 2 != 0;
                if !moves && c.moved([p[0], 0., 0.]) {
                    let g = warp(p[0] / io.rate);
                    c.k[0] = g / (1. + g);
                }
                let mut part = [c.k[0]; N];
                if moves {
                    c.mark[0] = f32::NAN;
                    part = cutoffs(io, p[0], &x[1][0]).map(|g| g / (1. + g));
                }
                for i in r {
                    for ch in 0..io.chans {
                        let v = (x[0][ch][i] - c.hold[ch]) * part[i];
                        let low = v + c.hold[ch];
                        c.hold[ch] = flush(low + v);
                        out[ch][i] = low;
                        out[2 + ch][i] = x[0][ch][i] - low;
                    }
                }
            }
            Kind::DcBlock => {
                let keep = 1. - TAU * 8. / io.rate;
                for ch in 0..io.chans {
                    let s = &mut c.s[ch];
                    for i in r.clone() {
                        let v = x[0][ch][i];
                        s[1] = flush(v - s[0] + keep * s[1]);
                        s[0] = v;
                        out[ch][i] = s[1];
                    }
                }
            }

            // ------------------------------------------------- shapers
            Kind::Shape => match p[0] as u8 {
                0 => shape(io, out, p, c, tanh),
                1 => shape(io, out, p, c, |x| x / (1. + x.abs())),
                2 => shape(io, out, p, c, |x| {
                    let up = 1. - dsp::exp(-x);
                    let down = (dsp::exp(1.5 * x) - 1.) * (1. / 1.5);
                    if x > 0. {
                        up
                    } else {
                        down
                    }
                }),
                3 => shape(io, out, p, c, |x| (x * FRAC_PI_2).xatan() / FRAC_PI_2),
                _ => shape(io, out, p, c, |x| tanh(if x > 0. { x } else { x * 0.25 })),
            },
            Kind::Fold => {
                for i in r {
                    let folds = (p[0] + x[1][0][i]).max(0.);
                    let bias = p[1] + x[2][0][i];
                    // Straight between -1 and 1, turned back beyond.
                    let fold = |v: f32| 1. - 4. * (fract(v * 0.25 + 0.25) - 0.5).abs();
                    let rest = fold(bias);
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        let y = fold(dry * folds + bias) - rest;
                        out[ch][i] = dry + (y - dry) * p[2];
                    }
                }
            }
            Kind::Rectify => match p[0] as u8 {
                0 => one(io, out, f32::abs),
                1 => one(io, out, |x| x.max(0.)),
                _ => one(io, out, |x| x.min(0.)),
            },
            Kind::Crush => {
                let fixed = (exp2(p[0] - 1.), p[1] / io.rate);
                // At its end the setting leaves the sound alone.
                let most = self.kind.info().params[1].max;
                for i in r {
                    let (steps, rate) = if io.on & 6 == 0 {
                        fixed
                    } else {
                        (
                            exp2((p[0] + x[1][0][i]).clamp(1., 24.) - 1.),
                            fixed.1 * exp2(x[2][0][i]),
                        )
                    };
                    let full = p[1] >= most && io.on & 4 == 0;
                    c.step += rate;
                    let take = full || c.step >= 1. || !c.attack;
                    if take {
                        c.step = fract(c.step);
                        c.attack = true;
                    }
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        if take {
                            c.hold[ch] = dsp::floor(dry * steps + 0.5) / steps;
                        }
                        out[ch][i] = dry + (c.hold[ch] - dry) * p[2];
                    }
                }
            }
            Kind::Harmonics => one(io, out, |x| {
                // Chebyshev polynomials, moved so that silence stays silent.
                let x = x.clamp(-1., 1.);
                let (mut a, mut b) = (1., x);
                let mut y = p[0] * x;
                for (k, gain) in p[1..].iter().enumerate() {
                    (a, b) = (b, 2. * x * b - a);
                    let rest = [-1., 0., 1., 0.][k % 4];
                    y += gain * (b - rest);
                }
                y
            }),
            Kind::Clip => two(io, out, |x, up| {
                let top = (p[0] + up).max(0.001);
                let knee = top * (1. - p[1]);
                let a = x.abs();
                let y = if a <= knee {
                    a
                } else if p[1] == 0. {
                    top
                } else {
                    knee + (top - knee) * tanh((a - knee) / (top - knee))
                };
                y.copysign(x)
            }),

            // -------------------------------------------------- delays
            Kind::ShortDelay => {
                let Space::Tape(tape) = &mut *self.space else {
                    return;
                };
                let len = tape.len;
                let mut at = c.n[0] as usize;
                let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
                for i in r {
                    let back = (p[0] + x[1][0][i] * p[1]).clamp(2., (len - 4) as f32);
                    for ch in 0..io.chans {
                        let dry = x[0][ch][i];
                        let y = recall(line, at, back, ch);
                        line[at][ch] = flush((dry + y * p[2]).clamp(-64., 64.));
                        out[ch][i] = dry + (y - dry) * p[3];
                    }
                    at = (at + 1) & (len - 1);
                }
                c.n[0] = at as i32;
            }
            Kind::Diffuser => {
                let Space::Tape(tape) = &mut *self.space else {
                    return;
                };
                let len = tape.len;
                let mut at = c.n[0] as usize;
                let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
                let gain = p[1];
                for i in r {
                    let back = if io.on & 2 != 0 {
                        p[0] * exp2(x[1][0][i])
                    } else {
                        p[0]
                    };
                    let back = back.clamp(2., (len - 4) as f32);
                    for ch in 0..io.chans {
                        let y = recall(line, at, back, ch);
                        let v = flush((x[0][ch][i] + gain * y).clamp(-64., 64.));
                        line[at][ch] = v;
                        out[ch][i] = y - gain * v;
                    }
                    at = (at + 1) & (len - 1);
                }
                c.n[0] = at as i32;
            }
            Kind::LongDelay => {
                let Space::Tape(tape) = &mut *self.space else {
                    return;
                };
                let len = tape.len;
                let (times, long) = (io.now.times(), io.now.long());
                let mut at = c.n[0] as usize;
                let line = tape.line(io.slot, (at + io.b - io.a - 1).min(len - 1));
                let base = if p[0] > 0. {
                    p[2] as f64 / io.now.tempo * times
                } else {
                    p[1] as f64
                };
                let damp = self.fixed.damped.dull(1. - p[4] * 0.95);
                let bounce = p[5] > 0.;
                for i in r {
                    let bend = if io.on & 2 != 0 {
                        x[1][0][i].xexp2() as f64
                    } else {
                        1.
                    };
                    let goal = (base * bend).clamp(2., (len - 4) as f64);
                    // Time changes glide, as moving a tape head would.
                    c.d[0] = if c.d[0] == 0. {
                        goal
                    } else {
                        c.d[0] + (goal - c.d[0]) * (0.0005 / long)
                    };
                    if (c.d[0] - goal).abs() < 1e-3 {
                        c.d[0] = goal;
                    }
                    let whole = c.d[0] as usize;
                    let part = (c.d[0] - whole as f64) as f32;
                    let get = |k: usize| line[(at + len - k) & (len - 1)];
                    let (a, b) = (get(whole), get(whole + 1));
                    let (mut wet, mut back) = ([0.; 2], [0.; 2]);
                    for ch in 0..2 {
                        wet[ch] = a[ch] + (b[ch] - a[ch]) * part;
                        back[ch] = damp.next(&mut c.hold[ch], wet[ch]) * p[3];
                    }
                    let dry = [x[0][0][i], x[0][1][i]];
                    line[at] = if bounce {
                        [(dry[0] + dry[1]) * 0.5 + back[1], back[0]]
                    } else {
                        [dry[0] + back[0], dry[1] + back[1]]
                    }
                    .map(|y| flush(y.clamp(-8., 8.)));
                    for ch in 0..2 {
                        out[ch][i] = dry[ch] + (wet[ch] - dry[ch]) * p[6];
                    }
                    at = (at + 1) & (len - 1);
                }
                c.n[0] = at as i32;
            }
            Kind::Send | Kind::Return | Kind::Meter | Kind::Scope => one(io, out, |x| x),

            // -------------------------------------------------- mixing
            Kind::Mixer2 => two(io, out, |a, b| a * p[0] + b * p[1]),
            Kind::Mixer8 | Kind::Merge => {
                let count = self.kind.info().ins.len();
                for (ch, y) in out.iter_mut().enumerate().take(io.chans) {
                    y[r.clone()].fill(0.);
                    for k in (0..count).filter(|k| io.on & 1 << k != 0) {
                        let gain = p.get(k).copied().unwrap_or(1.);
                        for i in r.clone() {
                            y[i] += x[k][ch][i] * gain;
                        }
                    }
                }
            }
            Kind::Blend => {
                let even = p[1] > 0.;
                three(io, out, |a, b, t| {
                    let t = (p[0] + t).clamp(0., 1.);
                    if even {
                        a * dsp::sin(0.25 - t * 0.25) + b * dsp::sin(t * 0.25)
                    } else {
                        a + (b - a) * t
                    }
                })
            }
            Kind::Split => {
                out[0][r.clone()].copy_from_slice(&x[0][0][r.clone()]);
                out[2][r.clone()].copy_from_slice(&x[0][io.chans - 1][r]);
            }
            Kind::Join => {
                out[0][r.clone()].copy_from_slice(&x[0][0][r.clone()]);
                out[1][r.clone()].copy_from_slice(&x[1][1][r]);
            }
            Kind::MidSide => {
                for i in r {
                    let (a, b) = (x[0][0][i], x[0][io.chans - 1][i]);
                    (out[0][i], out[2][i]) = ((a + b) * 0.5, (a - b) * 0.5);
                }
            }
            Kind::FromMidSide => {
                for i in r {
                    let (m, s) = (x[0][0][i], x[1][0][i]);
                    (out[0][i], out[1][i]) = (m + s, m - s);
                }
            }
            Kind::Select => {
                for i in r {
                    let n = (p[0] + x[8][0][i] + 0.5).clamp(1., 8.) as usize - 1;
                    for ch in 0..io.chans {
                        out[ch][i] = x[n][ch][i];
                    }
                }
            }
            Kind::Route => {
                for i in r {
                    let n = (p[0] + x[1][0][i] + 0.5).clamp(1., 8.) as usize - 1;
                    for ch in 0..io.chans {
                        for k in 0..8 {
                            out[k * 2 + ch][i] = if k == n { x[0][ch][i] } else { 0. };
                        }
                    }
                }
            }
            Kind::Width => {
                for i in r {
                    let (a, b) = (x[0][0][i], x[0][io.chans - 1][i]);
                    let wide = (p[0] + x[1][0][i]).clamp(0., 4.);
                    let (m, s) = ((a + b) * 0.5, (a - b) * 0.5 * wide);
                    out[0][i] = m + s;
                    if io.chans > 1 {
                        out[1][i] = m - s;
                    }
                }
            }

            // --------------------------------------------------- level
            Kind::Gain => one(io, out, |x| x * p[0]),
            Kind::Attenuverter => two(io, out, |x, a| x * (p[0] + a)),
            Kind::Bias => two(io, out, |x, a| x + p[0] + a),
            Kind::Vca => {
                if p[1] > 0. {
                    two(io, out, |x, l| {
                        x * (exp2(10. * (p[0] + l).clamp(0., 1.)) - 1.) * (1. / 1023.)
                    })
                } else {
                    two(io, out, |x, l| x * (p[0] + l).clamp(0., 4.))
                }
            }
            Kind::Ring => two(io, out, |a, b| a * (1. - p[0] + p[0] * b)),
            Kind::TrackHold => {
                for ch in 0..io.chans {
                    for i in r.clone() {
                        if x[1][0][i] > GATE {
                            c.hold[ch] = x[0][ch][i];
                        }
                        out[ch][i] = c.hold[ch];
                    }
                }
            }
            Kind::Velocity => {
                let v = io.lane.velocity.xpowf(exp2(-2. * p[2]));
                flat(io, out, p[0] + (p[1] - p[0]) * v);
            }

            // --------------------------------------------------- pitch
            Kind::PitchIn => out[0][r.clone()].copy_from_slice(&io.lane.pitch[r]),
            Kind::Transpose => {
                let by = p[0] / 12. + p[1] / 1200.;
                two(io, out, |x, o| x + o + by)
            }
            Kind::Scale => {
                // Every note belongs to a project without a key.
                let (root, notes) = match (self.tonal, io.board.tonal) {
                    (false, _) => (p[0], scale(p[1] as usize)),
                    (true, Some(key)) => (key.root as f32, key.scale().steps),
                    (true, None) => (0., scale(0)),
                };
                for i in r {
                    let v = x[0][0][i];
                    if c.moved([v, root, notes as f32]) {
                        c.level = nearest(v, root, notes);
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::Ratio => {
                let by = (p[0] / p[1]).xlog2();
                one(io, out, |x| x + by)
            }
            Kind::Octave => two(io, out, |x, o| x + p[0] + o),
            Kind::Glide => {
                let k = reach(p[0]);
                for i in r {
                    let to = x[0][0][i];
                    if !c.attack {
                        // The first pitch is there at once.
                        (c.attack, c.level) = (true, to);
                        c.mark[0] = to;
                    }
                    if p[1] > 0. {
                        if c.mark[0] != to {
                            c.mark[0] = to;
                            c.step = (to - c.level).abs() / p[0].max(1.);
                        }
                        c.level += (to - c.level).clamp(-c.step, c.step);
                    } else {
                        c.level += (to - c.level) * k;
                        if (to - c.level).abs() < 1e-5 {
                            c.level = to;
                        }
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::KeyTrack => {
                let centre = (p[0] - 60.) / 12.;
                one(io, out, |x| (x - centre) * p[1])
            }
            Kind::VoiceInfo => {
                out[0][r.clone()].fill(io.lane.number);
                out[2][r.clone()].fill(io.lane.place);
                out[4][r.clone()].fill(io.lane.random);
                out[6][r.clone()].fill(io.lane.copy as f32);
                out[8][r].fill(io.lane.copies as f32);
            }

            // --------------------------------------------------- maths
            Kind::Constant => flat(io, out, p[0]),
            Kind::Add => two(io, out, |a, b| a + b),
            Kind::Subtract => two(io, out, |a, b| a - b),
            Kind::Multiply => two(io, out, |a, b| a * b),
            Kind::Quotient => two(io, out, |a, b| if b.abs() < 1e-9 { 0. } else { a / b }),
            Kind::Minimum => two(io, out, |a, b| if a < b { a } else { b }),
            Kind::Maximum => two(io, out, |a, b| if a > b { a } else { b }),
            Kind::Absolute => one(io, out, f32::abs),
            Kind::Negate => one(io, out, |x| -x),
            Kind::Power => two(io, out, |a, b| a.abs().xpowf(b.max(0.)).copysign(a)),
            Kind::Exponent => one(io, out, exp2),
            Kind::Logarithm => one(io, out, |x| x.abs().max(1e-7).xlog2()),
            Kind::SineOf => one(io, out, dsp::sin),
            Kind::TanhOf => one(io, out, tanh),
            Kind::Round => {
                let step = p[1];
                match p[0] as u8 {
                    0 => one(io, out, |x| dsp::floor(x / step + 0.5) * step),
                    1 => one(io, out, |x| dsp::floor(x / step) * step),
                    2 => one(io, out, |x| -dsp::floor(-x / step) * step),
                    _ => one(io, out, |x| (x / step).trunc() * step),
                }
            }
            Kind::Modulo => two(
                io,
                out,
                |a, b| {
                    if b.abs() < 1e-9 {
                        0.
                    } else {
                        a.rem_euclid(b)
                    }
                },
            ),
            Kind::Lerp => three(io, out, |a, b, t| a + (b - a) * (p[0] + t)),
            Kind::Relation => {
                let is = p[0] as u8;
                two(io, out, |a, b| {
                    let same = (a - b).abs() < 1e-3;
                    gate(match is {
                        0 => a > b,
                        1 => a >= b,
                        2 => a < b,
                        3 => a <= b,
                        4 => same,
                        _ => !same,
                    })
                })
            }
            Kind::Clamp => {
                let (low, high) = (p[0].min(p[1]), p[0].max(p[1]));
                one(io, out, |x| x.clamp(low, high))
            }
            Kind::MapRange => {
                let wide = p[1] - p[0];
                let slope = if wide.abs() < 1e-6 { 0. } else { 1. / wide };
                let limit = p[4] > 0.;
                one(io, out, |x| {
                    let t = (x - p[0]) * slope;
                    let t = if limit { t.clamp(0., 1.) } else { t };
                    p[2] + (p[3] - p[2]) * t
                })
            }

            // --------------------------------------------------- logic
            Kind::And => two(io, out, |a, b| gate(a > GATE && b > GATE)),
            Kind::Or => two(io, out, |a, b| gate(a > GATE || b > GATE)),
            Kind::Xor => two(io, out, |a, b| gate((a > GATE) != (b > GATE))),
            Kind::Not => one(io, out, |a| gate(a <= GATE)),
            Kind::Latch => {
                for i in r {
                    if x[1][0][i] > GATE {
                        c.attack = false;
                    } else if x[0][0][i] > GATE {
                        c.attack = true;
                    }
                    out[0][i] = gate(c.attack);
                }
            }
            Kind::FlipFlop => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.attack = !c.attack;
                    }
                    c.attack &= x[1][0][i] <= GATE;
                    out[0][i] = gate(c.attack);
                    out[2][i] = gate(!c.attack);
                }
            }
            Kind::Counter => {
                let len = p[0] as i32;
                for i in r {
                    if x[1][0][i] > GATE {
                        (c.n[0], c.n[1], c.n[2]) = (0, 0, 0);
                    }
                    if c.opened(x[0][0][i]) {
                        // The first trigger stands at zero.
                        c.n[2] = i32::from(c.n[1] > 0 && c.n[0] + 1 >= len);
                        c.n[0] = if c.n[1] == 0 { 0 } else { (c.n[0] + 1) % len };
                        c.n[1] = 1;
                    }
                    out[0][i] = c.n[0] as f32;
                    out[2][i] = c.n[0] as f32 / len as f32;
                    out[4][i] = gate(c.gate && c.n[2] > 0);
                }
            }
            Kind::Trigger | Kind::GateLength => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.n[0] = p[0].round().max(1.) as i32;
                    }
                    out[0][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::Schmitt => {
                let (high, low) = (p[0], p[1].min(p[0]));
                for i in r {
                    let v = x[0][0][i];
                    c.attack = v > high || c.attack && v > low;
                    out[0][i] = gate(c.attack);
                }
            }

            // ---------------------------------------------- in and out
            Kind::GateIn => {
                for i in r {
                    let g = io.lane.gate[i];
                    if c.opened(g) {
                        c.n[0] = (io.rate * 0.001) as i32;
                    }
                    out[0][i] = g;
                    out[2][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::Expression => {
                for (k, t) in io.lane.touch.iter().chain(&io.lane.lean).enumerate() {
                    out[k * 2][r.clone()].copy_from_slice(&t[r.clone()]);
                }
            }
            Kind::Release => {
                for i in r {
                    // A key struck again is not a release.
                    let open = io.lane.gate[i] > GATE || io.lane.open;
                    if c.gate && !open {
                        c.n[0] = (io.rate * 0.001) as i32;
                    }
                    c.gate = open;
                    out[0][i] = io.lane.release;
                    out[2][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::Sides => {
                for i in r {
                    out[0][i] = io.audio[0][i] * p[0];
                    out[2][i] = io.audio[1][i] * p[0];
                }
            }
            Kind::Sidechain => {
                for ch in 0..io.chans {
                    for i in r.clone() {
                        out[ch][i] = io.key.map_or(0., |k| k[ch][i]) * p[1];
                    }
                }
            }
            Kind::Macro => {
                let to = if p[1] > 0. { p[0] * 2. - 1. } else { p[0] };
                let k = reach(p[2]);
                for i in r {
                    c.level = if c.attack {
                        c.level + (to - c.level) * k
                    } else {
                        to
                    };
                    if (to - c.level).abs() < 1e-6 {
                        c.level = to;
                    }
                    c.attack = true;
                    out[0][i] = c.level;
                }
            }
            _ => {}
        }
    }

    /// Modules of the second part, each in the file of its family.
    fn second(&mut self, io: &Io, out: &mut [Buf]) {
        match self.kind.family() {
            Family::Oscillator => self.wave(io, out),
            Family::Phase | Family::Sequence | Family::Clock | Family::Envelope => {
                self.guide(io, out)
            }
            Family::Filter => self.tone(io, out),
            Family::Shaper => self.bend(io, out),
            Family::Delay => self.echo(io, out),
            Family::Mix | Family::Level | Family::Display => self.mix(io, out),
            Family::Pitch | Family::Math | Family::Logic | Family::Random => self.reckon(io, out),
            // Those need more than a voice has. See `Proc::run`.
            Family::Io => {}
        }
    }

    /// Modules of the first release. Their arithmetic is part of every song
    /// made with it, so none of it may change.
    fn first(&mut self, io: &Io, out: &mut [Buf]) {
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        let r = io.a..io.b;
        let x = io.x;
        let (times, long) = (io.now.times(), io.now.long());
        match self.kind {
            Kind::Input => {
                for ch in 0..2 {
                    for i in r.clone() {
                        out[ch][i] = io.audio[ch][i] * p[0];
                    }
                }
            }
            Kind::Note => {
                for i in r.clone() {
                    out[0][i] = io.lane.pitch[i] + p[0] / 12.;
                }
                out[2][r.clone()].copy_from_slice(&io.lane.gate[r.clone()]);
                out[4][r.clone()].fill(io.lane.velocity);
                out[6][r].fill(io.lane.random);
            }
            Kind::Oscillator => {
                for i in r {
                    let pitch = x[0][0][i] + x[1][0][i] + p[1] / 12. + p[2] / 1200.;
                    if c.key[0] != pitch {
                        c.key[0] = pitch;
                        c.step = (MIDDLE_C * pitch.xexp2()).min(io.rate * 0.45) / io.rate;
                    }
                    let step = c.step;
                    let wrap = |p: f64| (p.rem_euclid(1.) as f32).min(0.999_999_9);
                    let t = wrap(c.phase + x[2][0][i] as f64);
                    let y = match p[0] as u8 {
                        0 => (TAU * t).xsin(),
                        1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
                        2 => 2. * t - 1. - blep(t, step),
                        _ => {
                            let w = (p[3] + x[4][0][i]).clamp(0.05, 0.95);
                            let high = if t < w { 1. } else { -1. };
                            let edges = blep(t, step) - blep((t - w + 1.).fract(), step);
                            // Without the offset a narrow pulse would carry.
                            high + edges - (2. * w - 1.)
                        }
                    };
                    c.phase = (c.phase + step as f64).fract();
                    for ch in 0..io.chans {
                        out[ch][i] = y * p[4] * x[3][ch][i];
                    }
                }
            }
            Kind::Noise => {
                let dark = self.fixed.damped.dull(1. - p[1] * 0.98);
                let loud = long.sqrt() as f32;
                for ch in 0..2 {
                    let seed = self.seed << 8 | (io.slot as u64) << 1 | ch as u64;
                    let mut drawn = [0.; N];
                    io.now.noise(r.start, &mut drawn[r.clone()], seed);
                    for i in r.clone() {
                        let y = dark.next(&mut c.hold[ch], drawn[i] * loud);
                        out[ch][i] = y * p[0] * x[0][ch][i];
                    }
                }
            }
            Kind::Lfo => {
                let tempo = p[1] > 0.;
                let rate = if tempo {
                    io.now.tempo / p[3] as f64
                } else {
                    p[2] as f64 / io.now.rate.f64()
                };
                for i in r {
                    let cycles = if io.on & 3 != 0 {
                        if c.opened(x[0][0][i]) {
                            c.phase = 0.;
                        }
                        let at = c.phase;
                        let bend = if io.on & 2 != 0 {
                            x[1][0][i].xexp2() as f64
                        } else {
                            1.
                        };
                        c.phase += (rate * bend / times).min(0.5);
                        at
                    } else if tempo {
                        io.now.beat(i) / p[3] as f64
                    } else {
                        io.now.at(i) * rate
                    };
                    let cycles = cycles + p[4] as f64;
                    let t = cycles.rem_euclid(1.) as f32;
                    let y = match p[0] as u8 {
                        0 => (TAU * t).xsin(),
                        1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
                        2 => 2. * t - 1.,
                        3 if t < 0.5 => 1.,
                        3 => -1.,
                        _ => random(
                            self.seed << 8 | io.slot as u64,
                            cycles.floor() as i64 as u64,
                        ),
                    };
                    out[0][i] = if p[5] > 0. { (y + 1.) / 2. } else { y };
                }
            }
            Kind::Envelope => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.attack = true;
                    }
                    if !c.gate {
                        c.attack = false;
                        c.level -= c.level * p[3];
                        if c.level < 1e-4 {
                            c.level = 0.;
                        }
                    } else if c.attack {
                        c.level += p[0];
                        if c.level >= 1. {
                            c.level = 1.;
                            c.attack = false;
                        }
                    } else {
                        c.level = flush(c.level + (p[2] - c.level) * p[1]);
                    }
                    out[0][i] = c.level;
                }
            }
            Kind::Follower => {
                for i in r {
                    let peak = x[0][0][i].abs().max(x[0][io.chans - 1][i].abs());
                    let rate = if peak > c.level { p[0] } else { p[1] };
                    c.level = flush(c.level + (peak - c.level) * rate);
                    out[0][i] = c.level * p[2];
                }
            }
            Kind::Value => flat(io, out, p[0]),
            Kind::Filter => {
                for i in r {
                    let key = [x[1][0][i], x[2][0][i]];
                    // About a cent of movement is needed to work it out again.
                    // The first key is not a number, so it never counts as
                    // near.
                    let near = |i: usize| (key[i] - c.key[i]).abs() < 1e-3;
                    if !(near(0) && near(1)) {
                        c.key = key;
                        let hz = (p[1] * key[0].xexp2()).clamp(20., 20000.);
                        let g = (PI * hz / io.rate).xtan();
                        let k = 1. / (p[2] * key[1].xexp2()).clamp(0.5, 20.);
                        c.coef = simper(g, k);
                        c.step = k;
                    }
                    let (a, k) = (c.coef, c.step);
                    for ch in 0..io.chans {
                        let x = x[0][ch][i];
                        let (v1, v2) = svf(&mut c.svf[ch], x, &a);
                        let y = match p[0] as u8 {
                            0 => v2,
                            1 => k * v1,
                            2 => x - k * v1 - v2,
                            _ => x - k * v1,
                        };
                        out[ch][i] = x + (y - x) * p[3];
                    }
                }
            }
            Kind::Amp => two(io, out, |x, gain| x * gain * p[0]),
            Kind::Mixer => {
                for (ch, y) in out.iter_mut().enumerate().take(io.chans) {
                    for i in r.clone() {
                        y[i] = (0..4).map(|k| x[k][ch][i] * p[k]).sum();
                    }
                }
            }
            Kind::Pan => {
                for i in r {
                    let pan = (p[0] + x[1][0][i]).clamp(-1., 1.);
                    let (a, b) = (x[0][0][i], x[0][1][i]);
                    // Blends each side with mid, so full stereo is exact.
                    let mid = (a + b) * 0.5 * (1. - p[1]);
                    out[0][i] = (a * p[1] + mid) * (1. - pan).min(1.);
                    out[1][i] = (b * p[1] + mid) * (1. + pan).min(1.);
                }
            }
            Kind::Drive => {
                for i in r {
                    // A full input sweeps the whole range.
                    let db = p[1] + x[1][0][i] * 36.;
                    if c.key[0] != db {
                        c.key[0] = db;
                        c.step = amp(db.clamp(0., 48.));
                    }
                    for ch in 0..io.chans {
                        let x = x[0][ch][i];
                        let y = x * c.step;
                        let y = match p[0] as u8 {
                            0 => y.xtanh(),
                            1 => y.clamp(-1., 1.),
                            _ => (y * FRAC_PI_2).xsin(),
                        };
                        out[ch][i] = x + (y * p[2] - x) * p[3];
                    }
                }
            }
            Kind::Delay => {
                let Space::Echo(e) = &mut *self.space else {
                    return;
                };
                let base = if p[0] > 0. {
                    (p[2] as f64 / io.now.tempo * times) as f32
                } else {
                    p[1]
                };
                let n = e.data.len();
                let most = n - 2;
                let damp = self.fixed.damped.dull(1. - p[4] * 0.9);
                let glide = 0.001 / long as f32;
                for i in r {
                    let bend = if io.on & 2 != 0 {
                        x[1][0][i].xexp2()
                    } else {
                        1.
                    };
                    let goal = (base * bend).clamp(1., most as f32);
                    // Time changes glide, as moving a tape head would.
                    c.level = if c.level == 0. {
                        goal
                    } else {
                        c.level + (goal - c.level) * glide
                    };
                    let whole = (c.level as usize).clamp(1, most);
                    let part = c.level - whole as f32;
                    let a = e.data[(e.at + n - whole) % n];
                    let b = e.data[(e.at + n - whole - 1) % n];
                    for ch in 0..io.chans {
                        let x = x[0][ch][i];
                        let wet = a[ch] + (b[ch] - a[ch]) * part;
                        let back = damp.next(&mut c.hold[ch], wet);
                        // Bounded, as a patched loop may have any gain.
                        let y = (x + back * p[3]).clamp(-4., 4.);
                        e.data[e.at][ch] = if y.abs() < 1e-30 { 0. } else { y };
                        out[ch][i] = x + (wet - x) * p[5];
                    }
                    e.at = (e.at + 1) % n;
                }
            }
            Kind::Reverb => {
                let Space::Hall(h) = &mut *self.space else {
                    return;
                };
                let feedback = 0.7 + 0.28 * p[0];
                let damp = self.fixed.damped.dull(1. - p[1] * 0.8);
                for i in r {
                    let mut wet = [0.; 2];
                    let mut sum = 0.;
                    let mut taps = [0.; 8];
                    for (k, tap) in taps.iter_mut().enumerate() {
                        let y = h.lines[k][h.at[k]];
                        *tap = damp.next(&mut h.low[k], y);
                        sum += *tap;
                        wet[k % 2] += y * 0.5;
                    }
                    for k in 0..8 {
                        // A Householder reflection spreads echoes without gain.
                        let y = (taps[k] - sum * 0.25) * feedback;
                        let sign = if k % 4 < 2 { 0.5 } else { -0.5 };
                        h.lines[k][h.at[k]] = flush(x[0][k % 2][i] * sign + y);
                        h.at[k] += 1;
                        if h.at[k] == h.lines[k].len() {
                            h.at[k] = 0;
                        }
                    }
                    for ch in 0..2 {
                        out[ch][i] = x[0][ch][i] + (wet[ch] - x[0][ch][i]) * p[2];
                    }
                }
            }
            Kind::Math => match p[0] as u8 {
                0 => two(io, out, |a, b| a + b),
                1 => two(io, out, |a, b| a - b),
                2 => two(io, out, |a, b| a * b),
                3 => two(io, out, |a, b| a.min(b)),
                _ => two(io, out, |a, b| a.max(b)),
            },
            Kind::Slew => {
                for ch in 0..io.chans {
                    for i in r.clone() {
                        let (y, x) = (c.hold[ch], x[0][ch][i]);
                        c.hold[ch] = flush(y + (x - y) * if x > y { p[0] } else { p[1] });
                        out[ch][i] = c.hold[ch];
                    }
                }
            }
            Kind::Quantize => one(io, out, |x| (x * p[0]).round() / p[0]),
            Kind::Hold => {
                for i in r {
                    let new = c.opened(x[1][0][i]);
                    for ch in 0..io.chans {
                        if new {
                            c.hold[ch] = x[0][ch][i];
                        }
                        out[ch][i] = c.hold[ch];
                    }
                }
            }
            Kind::Compare => two(io, out, |a, b| if a > b { 1. } else { 0. }),
            Kind::Output if p[1] > 0. => one(io, out, |x| newer::clipped(p[1], x * p[0])),
            _ => one(io, out, |x| x * p[0]),
        }
    }
}
