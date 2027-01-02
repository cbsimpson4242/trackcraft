// SPDX-License-Identifier: GPL-3.0-or-later
//! Time and pitch changes, rendered in native code.
//!
//! A clip is cut into parts at its warp markers and, where it matters, at its
//! onsets. Every part is a pure function of the source around it and its own
//! length: it begins and ends with the untouched source, so neighbours meet
//! without a seam, parts render on any thread in any order, and an edit only
//! renders the parts it changed. An attack at the start of a part therefore
//! lands on its frame exactly.
use super::*;
use crate::audio::automation::{self, Point};
use std::{
    f64::consts::{PI, TAU},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        OnceLock,
    },
};

pub(super) mod cells;
mod curved;
mod cyclic;
mod hits;
mod foresee;
pub(in crate::session) mod live;
mod periods;
mod pieces;
mod similar;
mod steps;
pub(super) mod tracker;
mod vocoder;
pub(crate) mod voice;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod quality;
use cells::Cell;
pub use curved::{curve_of, set_curve, valid_curves, Curved, Curves};
pub use cyclic::Loop;
pub use hits::{After, Cutting};
#[cfg(test)]
pub(crate) use live::{wait_for_notes, Hold};
pub(crate) use live::warm;
pub use live::{strained, yield_to_others, Haste};
use steps::Press;
pub(super) use steps::Score;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Waveform similarity. What projects used before modes existed, and still
    /// a good choice for one voice.
    #[default]
    Grain,
    /// Phase vocoder that leaves attacks alone. For mixed material.
    Stretch,
    /// Speed changes pitch, as on tape.
    Raw,
    /// Cut at onsets and move the slices without stretching them.
    Slice,
    /// Phase vocoders for each register that carry held notes across attacks.
    Mix,
    /// Periods of one voice, repeated or left out.
    Voice,
    /// Long copies, joined where the waveform is alike.
    Light,
    /// A short window that repeats as it moves on.
    Cycle,
    /// Slices with a tail of their own.
    Hits,
}
impl Mode {
    pub const ALL: [Self; 9] = [
        Self::Stretch,
        Self::Raw,
        Self::Slice,
        Self::Grain,
        Self::Mix,
        Self::Voice,
        Self::Light,
        Self::Cycle,
        Self::Hits,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Grain => "Grain",
            Self::Stretch => "Stretch",
            Self::Raw => "Raw",
            Self::Slice => "Slice",
            Self::Mix => "Mix",
            Self::Voice => "Voice",
            Self::Light => crate::lang::twice::arm::STRETCH_LIGHT,
            Self::Cycle => "Cycle",
            Self::Hits => "Hits",
        }
    }
    /// What it suits, in one line.
    pub fn about(self) -> &'static str {
        match self {
            Self::Stretch => "Most material. Keeps attacks",
            Self::Raw => "Speed changes the pitch, as on tape",
            Self::Slice => "Drums. Moves slices unstretched",
            Self::Grain => "One voice, as in earlier projects",
            Self::Mix => "Songs and chords. Slow to render",
            Self::Voice => "One voice or line. Formants stay",
            Self::Light => "Many clips at once. Quick to render",
            Self::Cycle => "An effect. Loops a short window",
            Self::Hits => "Drums. Slices with tails and gates",
        }
    }
    /// Pitch can follow a curve.
    pub fn bends(self) -> bool {
        !matches!(self, Self::Raw | Self::Grain)
    }
    /// Resonances can be moved by themselves.
    pub fn shapes(self) -> bool {
        matches!(self, Self::Stretch | Self::Mix | Self::Voice)
    }
    /// Pitch changes can leave resonances where they are, if asked.
    #[cfg(test)]
    pub fn holds_formants(self) -> bool {
        matches!(self, Self::Stretch | Self::Mix)
    }
    /// Came after the first four, which every version with events can read.
    fn added(self) -> bool {
        !matches!(self, Self::Stretch | Self::Raw | Self::Slice | Self::Grain)
    }
    /// Renders cells, which reach over several onsets.
    fn celled(self) -> bool {
        self.added()
    }
    pub fn step(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}
/// What fills the time after a slice that has become too short.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tail {
    #[default]
    Silent,
    /// Repeat the second half of the slice.
    Loop,
    /// Play the second half back and forth.
    PingPong,
}
impl Tail {
    pub const ALL: [Self; 3] = [Self::Silent, Self::Loop, Self::PingPong];
    pub fn name(self) -> &'static str {
        match self {
            Self::Silent => "Silence",
            Self::Loop => "Loop",
            Self::PingPong => "Back and forth",
        }
    }
    pub fn step(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}
fn is<T: PartialEq + Default>(x: &T) -> bool {
    *x == T::default()
}
/// Longest fade at the end of a slice, in milliseconds.
pub const FADE: u16 = 2000;
fn usual_fade() -> u16 {
    Style::default().fade
}
fn usual_sense() -> u8 {
    Style::default().sense
}

/// How a clip is stretched. The default is what earlier builds did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    #[serde(default, skip_serializing_if = "is")]
    pub mode: Mode,
    /// Pitch changes leave the resonances of a voice where they are.
    #[serde(default, skip_serializing_if = "is")]
    pub formants: bool,
    #[serde(default, skip_serializing_if = "is")]
    pub tail: Tail,
    /// Fade at the end of a slice, in milliseconds.
    #[serde(default = "usual_fade")]
    pub fade: u16,
    /// Onset sensitivity from 0 to 100.
    #[serde(default = "usual_sense")]
    pub sense: u8,
    /// The repeated window of Cycle.
    #[serde(default, skip_serializing_if = "is")]
    pub cycle: Loop,
    /// What Hits does with a slice.
    #[serde(default, skip_serializing_if = "is")]
    pub cutting: Cutting,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            mode: Mode::Grain,
            formants: false,
            tail: Tail::Silent,
            fade: 5,
            sense: 50,
            cycle: Loop::default(),
            cutting: Cutting::default(),
        }
    }
}
impl Style {
    pub(super) fn valid(&self) -> bool {
        self.fade <= FADE
            && self.sense <= 100
            && self.cycle.valid()
            && self.cutting.valid()
    }
    /// Says something that versions with the first four modes cannot read.
    pub(super) fn added(&self) -> bool {
        self.mode.added() || !is(&self.cycle) || !is(&self.cutting)
    }
    /// Leaves gaps in a sound that keeps its speed, too.
    pub(super) fn gates(&self) -> bool {
        self.mode == Mode::Hits && self.cutting.keep < 100
    }
    /// For clips that have not been warped before.
    pub fn fresh() -> Self {
        Self {
            mode: Mode::Stretch,
            ..Self::default()
        }
    }
}

/// One setting of a mode of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Knob {
    /// Tenths of a millisecond. The cycle no longer has a note.
    Length(u16),
    Note(Option<u8>),
    /// Percent of a cycle.
    Blend(u8),
    Follow(bool),
    After(After),
    /// Percent of a slice.
    Keep(u8),
}
impl Style {
    pub fn turn(&mut self, knob: Knob) {
        match knob {
            Knob::Length(x) => (self.cycle.length, self.cycle.note) = (x, None),
            Knob::Note(x) => self.cycle.note = x,
            Knob::Blend(x) => self.cycle.blend = x,
            Knob::Follow(x) => self.cycle.follow = x,
            Knob::After(x) => self.cutting.after = x,
            Knob::Keep(x) => self.cutting.keep = x,
        }
    }
}

impl Session {
    /// The mode that clips have before they are stretched for the first time.
    pub fn usual_mode(&self) -> Mode {
        self.stretching.unwrap_or(Style::fresh().mode)
    }
    pub(super) fn usual_style(&self) -> Style {
        Style {
            mode: self.usual_mode(),
            ..Style::fresh()
        }
    }
    /// The map of a clip as an edit of this project would find it.
    pub fn warp_of(&self, clip: &Clip) -> Result<elastic::Warp> {
        let own = elastic::Warp::of(clip)?;
        Ok(match clip.elastic {
            Some(_) => own,
            None => own.styled(self.usual_style()),
        })
    }
    /// Whether its stretching needs the newest form of a project file.
    pub(super) fn stretches_anew(&self) -> bool {
        let new = |w: &elastic::Warp| w.style().added() || !w.curves().is_empty();
        let added = |c: &Clip| c.elastic.as_ref().is_some_and(new);
        let mut lanes = self.tracks.iter().map(|t| &t.lane);
        self.stretching.is_some()
            || lanes.any(|l| l.all_clips().flat_map(|c| c.pieces()).any(added))
    }
}

/// Shared with the window: how far background work is, and a way to stop it.
#[derive(Default)]
pub struct Progress {
    /// Sound may be written after the edit is done.
    later: bool,
    stop: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}
impl Progress {
    /// For edits that somebody hears while the song plays: they are done when
    /// it is known how everything sounds, and the sound is written after that.
    pub fn later() -> Self {
        Self {
            later: true,
            ..Self::default()
        }
    }
    pub(super) fn waits(&self) -> bool {
        !self.later
    }
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.stop.load(Relaxed)
    }
    pub fn begin(&self, total: u64) {
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
    }
    /// Count finished work, and end here if it was cancelled.
    pub fn step(&self, n: u64) -> Result<()> {
        ensure!(!self.cancelled(), "Cancelled. Nothing changed");
        self.done.fetch_add(n, Relaxed);
        Ok(())
    }
    pub fn percent(&self) -> u64 {
        self.done.load(Relaxed) * 100 / self.total.load(Relaxed).max(1)
    }
}

/// Source frames as the clip sees them: silence outside its region, and back
/// to front when it is mirrored.
pub(super) struct Feed<'a> {
    source: Source<'a>,
    region: (i64, i64),
    mirror: Option<i64>,
}
enum Source<'a> {
    File(Box<Reader>),
    /// What an instrument plays, and whether its loop was left.
    Memory(&'a dyn voice::Ground, bool),
}
impl Source<'_> {
    fn read(&mut self, at: u64, out: &mut [f32]) -> Result<()> {
        match self {
            Self::File(reader) => reader.read(at, out),
            Self::Memory(ground, left) => {
                ground.read(*left, at as i64, out);
                Ok(())
            }
        }
    }
}
impl<'a> Feed<'a> {
    pub fn over(ground: &'a dyn voice::Ground, left: bool, region: (u64, u64)) -> Self {
        Self {
            source: Source::Memory(ground, left),
            region: (region.0 as i64, region.1 as i64),
            mirror: None,
        }
    }
}
impl Feed<'static> {
    pub fn new(media: &Media, region: (u64, u64), mirror: Option<u64>) -> Result<Self> {
        Ok(Self {
            source: Source::File(Box::new(media.reader()?)),
            region: (region.0 as i64, region.1 as i64),
            mirror: mirror.map(|m| m as i64),
        })
    }
}
impl Feed<'_> {
    pub fn read(&mut self, from: i64, out: &mut [f32]) -> Result<()> {
        let to = from + out.len() as i64 / 2;
        let (a, b) = (from.max(self.region.0), to.min(self.region.1));
        if a >= b {
            out.fill(0.);
            return Ok(());
        }
        let (i, j) = ((a - from) as usize * 2, (b - from) as usize * 2);
        out[..i].fill(0.);
        out[j..].fill(0.);
        let part = &mut out[i..j];
        match self.mirror {
            None => self.source.read(a as u64, part),
            Some(m) => {
                self.source.read((m - b) as u64, part)?;
                part.as_chunks_mut::<2>().0.reverse();
                Ok(())
            }
        }
    }
}

// ------------------------------------------------------------ interpolation

const ZEROS: f64 = 16.;
const PHASES: usize = 512;

/// Blackman-windowed sinc interpolation with one row of taps per fraction of a
/// frame, blended between rows.
pub(super) struct Sinc {
    pub half: i64,
    taps: usize,
    table: Vec<f32>,
}
impl Sinc {
    /// `step` is the fastest rate it will read at. Above one, the cutoff falls
    /// so nothing folds back.
    pub fn new(step: f64) -> Self {
        let cutoff = (1. / step).min(1.);
        let half = (ZEROS / cutoff).ceil() as i64;
        let taps = half as usize * 2;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            for k in 0..taps as i64 {
                let x = ((k - half + 1) as f64 - phase as f64 / PHASES as f64).abs() * cutoff;
                let (p, w) = (PI * x, PI * x / ZEROS);
                let sinc = if x < 1e-9 { 1. } else { p.xsin() / p };
                let window = 0.42 + 0.5 * w.xcos() + 0.08 * (2. * w).xcos();
                table.push(if x < ZEROS {
                    (cutoff * sinc * window) as f32
                } else {
                    0.
                });
            }
        }
        Self { half, taps, table }
    }
    /// Value at `x` frames into `data`, which must hold `half` frames before
    /// and after it.
    pub fn at(&self, data: &[f32], x: f64) -> [f32; 2] {
        let i = x.floor();
        let start = (i as i64 - self.half + 1) as usize * 2;
        self.mix(&data[start..start + self.taps * 2], x - i)
    }
    /// Value between the two frames in the middle of `data`, which holds as
    /// many as there are taps.
    fn mix(&self, data: &[f32], place: f64) -> [f32; 2] {
        let phase = place * PHASES as f64;
        let row = phase as usize * self.taps;
        let blend = (phase - phase.floor()) as f32;
        let (a, b) = (
            &self.table[row..row + self.taps],
            &self.table[row + self.taps..row + self.taps * 2],
        );
        // The tap count is even, so pairs of stereo frames cover it.
        let mut sum = [0f32; 4];
        for ((f, a), b) in data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(a.as_chunks::<2>().0)
            .zip(b.as_chunks::<2>().0)
        {
            let w = [a[0] + (b[0] - a[0]) * blend, a[1] + (b[1] - a[1]) * blend];
            sum[0] += f[0] * w[0];
            sum[1] += f[1] * w[0];
            sum[2] += f[2] * w[1];
            sum[3] += f[3] * w[1];
        }
        [sum[0] + sum[2], sum[1] + sum[3]]
    }
}
// ---------------------------------------------------------------- transform

/// Radix-2 transform on separate real and imaginary parts.
pub(crate) struct Fft {
    n: usize,
    own: &'static Twiddles,
}
/// What a transform of one size goes by. Each is worked out once and then kept,
/// as a sampler alone makes dozens of transforms of the same few sizes.
struct Twiddles {
    swap: Vec<(u32, u32)>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}
impl Fft {
    pub fn new(n: usize) -> Self {
        static ALL: [OnceLock<Twiddles>; 32] = [const { OnceLock::new() }; 32];
        assert!(n.is_power_of_two() && n >= 4);
        let own = ALL[n.trailing_zeros() as usize].get_or_init(|| Twiddles::new(n));
        Self { n, own }
    }
}
impl Twiddles {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let swap = (0..n as u32)
            .map(|i| (i, i.reverse_bits() >> (32 - bits)))
            .filter(|(i, j)| i < j)
            .collect();
        // Twiddles of every stage, one stage after another.
        let (mut cos, mut sin) = (vec![], vec![]);
        let mut half = 1;
        while half < n {
            for i in 0..half {
                let a = -PI * i as f64 / half as f64;
                cos.push(a.xcos() as f32);
                sin.push(a.xsin() as f32);
            }
            half *= 2;
        }
        Self { swap, cos, sin }
    }
}
impl Fft {
    /// Forward and unscaled. Swap the parts for the inverse.
    ///
    /// Two stages are gone through at once, several numbers side by side. Every
    /// number still comes from the same operations in the same order as if the
    /// stages came one after the other, so the bits do not depend on that, nor
    /// on how many numbers a processor can take at once.
    pub fn run(&self, re: &mut [f32], im: &mut [f32]) {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor was just asked.
            return unsafe { self.run_wide(re, im) };
        }
        self.stages::<4>(re, im);
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn run_wide(&self, re: &mut [f32], im: &mut [f32]) {
        self.stages::<8>(re, im);
    }
    /// Takes `L` numbers at once where there are as many.
    #[inline(always)]
    fn stages<const L: usize>(&self, re: &mut [f32], im: &mut [f32]) {
        let (re, im) = (&mut re[..self.n], &mut im[..self.n]);
        for &(i, j) in &self.own.swap {
            re.swap(i as usize, j as usize);
            im.swap(i as usize, j as usize);
        }
        let mut half = 1;
        while half * 2 < self.n {
            let (first, second) = (self.turns(half), self.turns(half * 2));
            let all = re.chunks_exact_mut(4 * half);
            for (re, im) in all.zip(im.chunks_exact_mut(4 * half)) {
                match half {
                    1 => turn::<1>([re, im], first, second),
                    4 => turn::<4>([re, im], first, second),
                    _ => turn::<L>([re, im], first, second),
                }
            }
            half *= 4;
        }
        if half < self.n {
            let turns = self.turns(half);
            match half {
                1 => last::<1>([re, im], turns),
                4 => last::<4>([re, im], turns),
                _ => last::<L>([re, im], turns),
            }
        }
    }
    /// How far the numbers of a stage are turned, as cosines and sines.
    #[inline(always)]
    fn turns(&self, half: usize) -> Turns<'_> {
        let own = half - 1..2 * half - 1;
        (&self.own.cos[own.clone()], &self.own.sin[own])
    }
}
type Turns<'a> = (&'a [f32], &'a [f32]);
type Side<const L: usize> = [[f32; L]; 2];
/// The sum of two numbers, the second of which is turned, and the difference.
#[inline(always)]
fn meet<const L: usize>(
    (mut a, mut b): (Side<L>, Side<L>),
    c: &[f32; L],
    s: &[f32; L],
) -> (Side<L>, Side<L>) {
    for l in 0..L {
        let (r, i) = (
            b[0][l] * c[l] - b[1][l] * s[l],
            b[0][l] * s[l] + b[1][l] * c[l],
        );
        (b[0][l], b[1][l]) = (a[0][l] - r, a[1][l] - i);
        (a[0][l], a[1][l]) = (a[0][l] + r, a[1][l] + i);
    }
    (a, b)
}
/// One stage over two runs of numbers that lie one behind the other.
#[inline(always)]
fn last<const L: usize>([re, im]: [&mut [f32]; 2], (c, s): Turns) {
    let half = re.len() / 2;
    let ((ar, br), (ai, bi)) = (re.split_at_mut(half), im.split_at_mut(half));
    let all = ar.as_chunks_mut::<L>().0.iter_mut().zip(br.as_chunks_mut().0);
    let all = all.zip(ai.as_chunks_mut().0.iter_mut().zip(bi.as_chunks_mut().0));
    let turns = c.as_chunks().0.iter().zip(s.as_chunks().0);
    for (((ar, br), (ai, bi)), (c, s)) in all.zip(turns) {
        let (a, b) = meet(([*ar, *ai], [*br, *bi]), c, s);
        ([*ar, *ai], [*br, *bi]) = (a, b);
    }
}
/// Two stages over four runs of numbers that lie one behind the other, `L` of
/// each at once.
#[inline(always)]
fn turn<const L: usize>([re, im]: [&mut [f32]; 2], first: Turns, second: Turns) {
    let half = re.len() / 4;
    let (re, im) = (&mut re[..4 * half], &mut im[..4 * half]);
    let ((c, s), (c1, s1)) = ((&first.0[..half], &first.1[..half]), second);
    let ((c1, c2), (s1, s2)) = (c1[..2 * half].split_at(half), s1[..2 * half].split_at(half));
    fn lanes<const L: usize>(x: &[f32], i: usize) -> &[f32; L] {
        x[i..].first_chunk().expect("whole lanes")
    }
    let ((a, b), (e, f)) = (re.split_at_mut(2 * half), im.split_at_mut(2 * half));
    let ((r0, r1), (r2, r3)) = (a.split_at_mut(half), b.split_at_mut(half));
    let ((i0, i1), (i2, i3)) = (e.split_at_mut(half), f.split_at_mut(half));
    for i in (0..half).step_by(L) {
        let at = |r: &[f32], x: &[f32]| [*lanes::<L>(r, i), *lanes::<L>(x, i)];
        let turn = (lanes(c, i), lanes(s, i));
        let (a, b) = meet((at(r0, i0), at(r1, i1)), turn.0, turn.1);
        let (e, f) = meet((at(r2, i2), at(r3, i3)), turn.0, turn.1);
        let (a, e) = meet((a, e), lanes(c1, i), lanes(s1, i));
        let (b, f) = meet((b, f), lanes(c2, i), lanes(s2, i));
        let put = |r: &mut [f32], x: &mut [f32], v: Side<L>| {
            r[i..i + L].copy_from_slice(&v[0]);
            x[i..i + L].copy_from_slice(&v[1]);
        };
        put(r0, i0, a);
        put(r1, i1, b);
        put(r2, i2, e);
        put(r3, i3, f);
    }
}

/// Bins 0 to n/2 of both channels: left re, left im, right re, right im.
#[derive(Clone, Default)]
struct Bins([Vec<f32>; 4]);
impl Bins {
    /// Room for so many bins.
    fn new(bins: usize) -> Self {
        Self(std::array::from_fn(|_| vec![0.; bins]))
    }
    fn size(&mut self, bins: usize) {
        self.0.iter_mut().for_each(|v| v.resize(bins, 0.));
    }
    fn copy(&mut self, from: &Self) {
        for (v, x) in self.0.iter_mut().zip(&from.0) {
            v.clear();
            v.extend_from_slice(x);
        }
    }
    fn power(&self, k: usize) -> f32 {
        self.0.iter().map(|v| v[k] * v[k]).sum()
    }
}

// ------------------------------------------------------------ phase vocoder

/// Most frames over which phases turn from continuing the left end to meeting
/// the right end. Over a second, the at most half cycle between them bends the
/// pitch of a held note by less than half a hertz.
const MEET: usize = 64;

struct Vocoder {
    rate: Rate,
    n: usize,
    fft: Fft,
    window: &'static [f32],
    re: Vec<f32>,
    im: Vec<f32>,
    power: Vec<f32>,
    peaks: Vec<u32>,
    /// For the resonances of a voice.
    log: Vec<f32>,
    smooth: Vec<f32>,
    /// How much of each period is left while that is smoothed.
    gate: Vec<f32>,
}
/// The source around one part. Index zero is frame `pad` before its start.
struct Cut<'a> {
    data: &'a [f32],
    pad: i64,
}
fn unit([a, b]: [f32; 2]) -> [f32; 2] {
    let r = (a * a + b * b).sqrt();
    if r > 1e-20 && r.is_finite() {
        [a / r, b / r]
    } else {
        [1., 0.]
    }
}
fn times(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}
/// The window of a look with so many frames, which all of that size share.
fn window(n: usize) -> &'static [f32] {
    static ALL: [OnceLock<Vec<f32>>; 32] = [const { OnceLock::new() }; 32];
    assert!(n.is_power_of_two());
    ALL[n.trailing_zeros() as usize].get_or_init(|| {
        (0..n)
            .map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).xcos()) as f32)
            .collect()
    })
}
impl Vocoder {
    fn new(n: usize, rate: Rate) -> Self {
        Self {
            rate,
            n,
            fft: Fft::new(n),
            window: window(n),
            re: vec![0.; n],
            im: vec![0.; n],
            power: vec![0.; n / 2 + 1],
            peaks: Vec::with_capacity(n / 4 + 2),
            log: vec![0.; n],
            smooth: vec![0.; n],
            gate: vec![0.; n / 2 + 1],
        }
    }
    /// Spectrum of the window centred `at` frames into the part.
    fn look(&mut self, cut: &Cut, at: i64) -> Bins {
        let n = self.n;
        let from = (cut.pad + at - n as i64 / 2) as usize * 2;
        let mut out = Bins::default();
        self.look_into(&cut.data[from..from + 2 * n], &mut out);
        out
    }
    /// Spectrum of as many frames as the window has.
    fn look_into(&mut self, data: &[f32], out: &mut Bins) {
        let n = self.n;
        for (((re, im), w), x) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(self.window)
            .zip(data.chunks_exact(2))
        {
            (*re, *im) = (x[0] * w, x[1] * w);
        }
        self.fft.run(&mut self.re, &mut self.im);
        out.size(n / 2 + 1);
        let bins = 0..n / 2 + 1;
        let (re, im) = (&self.re[..n], &self.im[..n]);
        let [lr, li, rr, ri] = out.0.each_mut().map(|v| &mut v[bins.clone()]);
        for k in bins {
            let j = (n - k) & (n - 1);
            let (a, b, c, d) = (re[k], im[k], re[j], im[j]);
            (lr[k], li[k]) = ((a + c) * 0.5, (b - d) * 0.5);
            (rr[k], ri[k]) = ((b + d) * 0.5, (c - a) * 0.5);
        }
    }
    /// Assign every bin to the strongest partial around it.
    fn regions_into(&mut self, x: &Bins, owner: &mut Vec<u32>) {
        let bins = self.n / 2 + 1;
        for (k, p) in self.power.iter_mut().enumerate() {
            *p = x.power(k);
        }
        let p = &self.power;
        self.peaks.clear();
        let mut k = 0;
        while k < bins {
            let near = k.saturating_sub(2)..(k + 3).min(bins);
            if near.clone().all(|j| p[j] < p[k] || j >= k && p[j] <= p[k]) && p[k] > 0. {
                self.peaks.push(k as u32);
                k += 2;
            }
            k += 1;
        }
        owner.clear();
        owner.resize(bins, 0);
        let mut from = 0;
        for (i, &peak) in self.peaks.iter().enumerate() {
            // Neighbours part at the quietest bin between them.
            let end = match self.peaks.get(i + 1) {
                Some(&next) => (peak..next)
                    .min_by(|a, b| p[*a as usize].total_cmp(&p[*b as usize]))
                    .map_or(peak as usize + 1, |k| k as usize + 1),
                None => bins,
            };
            owner[from..end].fill(peak);
            from = end;
        }
    }
    /// Rotation that makes `x` go on where `y` was one step earlier. `before`
    /// is the source one step before `x`.
    fn onward(y: &Bins, before: &Bins, k: usize) -> [f32; 2] {
        let mut z = [0.; 2];
        for k in k.saturating_sub(1)..(k + 2).min(y.0[0].len()) {
            for c in [0, 2] {
                let (a, b) = (
                    [y.0[c][k], y.0[c + 1][k]],
                    [before.0[c][k], -before.0[c + 1][k]],
                );
                let t = times(a, b);
                z = [z[0] + t[0], z[1] + t[1]];
            }
        }
        unit(z)
    }
    /// The same for `x` one step ahead of `y`, taking the partials to be as
    /// steady over that step as over the one before.
    fn back(y: &Bins, x: &Bins, before: &Bins, k: usize) -> [f32; 2] {
        let mut z = [0.; 2];
        for k in k.saturating_sub(1)..(k + 2).min(y.0[0].len()) {
            for c in [0, 2] {
                let x = [x.0[c][k], -x.0[c + 1][k]];
                let step = times(x, [before.0[c][k], before.0[c + 1][k]]);
                let t = times(times([y.0[c][k], y.0[c + 1][k]], x), unit(step));
                z = [z[0] + t[0], z[1] + t[1]];
            }
        }
        unit(z)
    }
    fn turned(x: &Bins, owner: &[u32], turn: impl Fn(usize) -> [f32; 2]) -> Bins {
        let mut out = x.clone();
        for (k, &p) in owner.iter().enumerate() {
            let t = turn(p as usize);
            for c in [0, 2] {
                let y = times([x.0[c][k], x.0[c + 1][k]], t);
                (out.0[c][k], out.0[c + 1][k]) = (y[0], y[1]);
            }
        }
        out
    }
    /// The same into bins of another look.
    fn turn(x: &Bins, owner: &[u32], turn: impl Fn(usize) -> [f32; 2], out: &mut Bins) {
        out.0.iter_mut().for_each(|v| v.resize(owner.len(), 0.));
        let [lr, li, rr, ri] = &mut out.0;
        let mut last = (u32::MAX, [1., 0.]);
        for (k, &p) in owner.iter().enumerate() {
            if p != last.0 {
                last = (p, turn(p as usize));
            }
            let (a, b) = (
                times([x.0[0][k], x.0[1][k]], last.1),
                times([x.0[2][k], x.0[3][k]], last.1),
            );
            (lr[k], li[k], rr[k], ri[k]) = (a[0], a[1], b[0], b[1]);
        }
    }
    /// Move the resonances so that reading the result `pitch` times faster
    /// puts them back where they were.
    fn hold_formants(&mut self, x: &mut Bins, pitch: f64) {
        self.resonances(x, pitch);
        for (k, g) in self.log[..=self.n / 2].iter().enumerate() {
            let gain = g.xexp();
            for v in &mut x.0 {
                v[k] *= gain;
            }
        }
    }
    /// The gain for that at every bin, as a natural logarithm.
    fn resonances(&mut self, x: &Bins, pitch: f64) -> &[f32] {
        const PASSES: usize = 5;
        let n = self.n;
        let half = n / 2;
        for k in 0..=half {
            let p = 0.5 * (x.power(k) + 1e-9).xln();
            self.log[k] = p;
            self.log[(n - k) & (n - 1)] = p;
        }
        // Low-quefrency smoothing, pushed up until it rests on the partials.
        // It must stay below the period of the voice, which shows as a peak
        // between 2.5 and 17 milliseconds. Without one, assume a high voice.
        let rate = self.rate.usize();
        let mut keep = rate / 500;
        self.smooth.copy_from_slice(&self.log);
        for pass in 0..PASSES {
            self.re.copy_from_slice(&self.smooth);
            self.im.fill(0.);
            self.fft.run(&mut self.re, &mut self.im);
            if pass == 0 {
                let range = rate / 400..(rate / 60).min(half);
                let period = &self.re[range.clone()];
                let mean = period.iter().map(|x| x.abs()).sum::<f32>() / period.len().max(1) as f32;
                let top = range.max_by(|a, b| self.re[*a].total_cmp(&self.re[*b]));
                if let Some(q) = top.filter(|q| self.re[*q] > mean * 6.) {
                    keep = q * 3 / 4;
                }
                keep = keep.min(half / 2);
                for (q, w) in self.gate.iter_mut().enumerate() {
                    *w = match q < keep {
                        true => (0.5 + 0.5 * (PI * q as f64 / keep as f64).xcos()) as f32,
                        false => 0.,
                    };
                }
            }
            for q in 0..=half {
                let w = self.gate[q] / n as f32;
                self.re[q] *= w;
                if q > 0 && q < half {
                    self.re[n - q] *= w;
                }
            }
            self.im.fill(0.);
            self.fft.run(&mut self.re, &mut self.im);
            for (s, (l, r)) in self.smooth.iter_mut().zip(self.log.iter().zip(&self.re)) {
                *s = l.max(*r);
            }
        }
        for k in 0..=half {
            let at = k as f64 * pitch;
            let i = (at as usize).min(half - 1);
            let f = (at - i as f64).min(1.) as f32;
            let there = self.re[i] + (self.re[i + 1] - self.re[i]) * f;
            self.log[k] = (there - self.re[k]).clamp(-7., 3.5);
        }
        &self.log[..=half]
    }
    /// Add the frame centred at `at` in `out`.
    fn put(&mut self, y: &Bins, at: usize, out: &mut [f32], sum: &mut [f32]) {
        let n = self.n;
        let [lr, li, rr, ri] = &y.0;
        for k in 0..=n / 2 {
            let j = (n - k) & (n - 1);
            // Left in the real part, right in the imaginary.
            if j == k {
                (self.re[k], self.im[k]) = (lr[k], rr[k]);
            } else {
                (self.re[j], self.im[j]) = (lr[k] + ri[k], rr[k] - li[k]);
                (self.re[k], self.im[k]) = (lr[k] - ri[k], li[k] + rr[k]);
            }
        }
        self.fft.run(&mut self.im, &mut self.re);
        let (from, scale) = (at - n / 2, 1. / n as f32);
        for i in 0..n {
            let w = self.window[i] * scale;
            out[(from + i) * 2] += self.re[i] * w;
            out[(from + i) * 2 + 1] += self.im[i] * w;
            sum[from + i] += self.window[i] * self.window[i];
        }
    }
    fn even(out: &mut [f32], sum: &[f32]) {
        for (x, s) in out.chunks_exact_mut(2).zip(sum) {
            let g = 1. / s.max(1e-3);
            x[0] *= g;
            x[1] *= g;
        }
    }

    /// The source from `from` to `to` around frame `at` with its resonances
    /// moved for `pitch`. Both parts that meet at `at` make the same frames.
    fn still(&mut self, cut: &Cut, at: i64, from: i64, to: i64, pitch: f64) -> Vec<f32> {
        let n = self.n as i64;
        let hop = n / 4;
        let (a, b) = ((from - n / 2).div_euclid(hop), (to + n / 2).div_ceil_(hop));
        let origin = a * hop - n / 2;
        let frames = ((b - a) * hop + n) as usize;
        let (mut out, mut sum) = (vec![0.; frames * 2], vec![0.; frames]);
        for i in a..=b {
            let mut x = self.look(cut, at + i * hop);
            self.hold_formants(&mut x, pitch);
            self.put(&x, (i * hop - origin) as usize, &mut out, &mut sum);
        }
        Self::even(&mut out, &sum);
        let skip = (from - origin) as usize * 2;
        out[skip..skip + (to - from) as usize * 2].to_vec()
    }
}
trait CeilDiv {
    fn div_ceil_(self, by: Self) -> Self;
}
impl CeilDiv for i64 {
    fn div_ceil_(self, by: i64) -> i64 {
        (self + by - 1).div_euclid(by)
    }
}

// ------------------------------------------------------------------- parts
// Numbers of frames here are for the rate of files. At others they are made to
// take as long, or as many times longer as windows are.

/// Longest part, in source or on the timeline. Bounds memory and work lost to
/// a small edit.
const LONGEST: u64 = 1 << 18;
/// Shortest part an onset may start.
const SHORTEST: u64 = 1200;
/// How far around a part its audio depends on the source.
const REACH: u64 = 1 << 14;
/// Lead-in that is laid over the end of the slice before.
const LEAD: i64 = 24;
/// Frames made at a time.
const CHUNK: usize = 4096;

/// One stretch between two pins: from and to in source, and on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub s: (u64, u64),
    pub t: (u64, u64),
}
impl Part {
    pub fn len(&self) -> u64 {
        self.t.1 - self.t.0
    }
    fn span(&self) -> u64 {
        self.s.1 - self.s.0
    }
}

/// Everything but the parts that decides how a clip sounds.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Recipe {
    /// The rate of the source and of what is made.
    pub rate: Rate,
    /// Source frames the clip may use, seen through `mirror`.
    pub region: (u64, u64),
    pub mirror: Option<u64>,
    pub style: Style,
    pub cents: i32,
    /// (source frame, cents) added to `cents`.
    pub bend: Vec<(u64, i32)>,
    /// How far resonances are moved, in cents.
    pub formant: i32,
    /// Curves of pitch and of resonances over source frames, added to those.
    pub glide: Vec<Point>,
    pub throat: Vec<Point>,
    /// Curves of the settings that this mode has, over source frames.
    pub curves: Curves,
    /// For the modes that render cells, after `settle`.
    pub cells: Vec<Cell>,
    /// For Voice: the periods of what the clip plays.
    pub voice: Option<Arc<tracker::Voice>>,
}
/// Cents either way at the ends of a pitch curve and of one of resonances.
pub const GLIDE: f64 = 2400.;
pub const THROAT: f64 = 1200.;
fn cents_of(curve: &[Point], s: f64, range: f64) -> f64 {
    let v = automation::value(curve, s.max(0.) as u64);
    v.map_or(0., |v| (v as f64 * 2. - 1.) * range)
}
/// The points that say what a curve does between two source frames.
fn about(curve: &[Point], (a, b): (u64, u64)) -> &[Point] {
    let first = curve.partition_point(|p| p.at <= a).max(1) - 1;
    let last = (curve.partition_point(|p| p.at <= b) + 1).min(curve.len());
    &curve[first.min(last)..last]
}
fn rests(curve: &[Point], span: (u64, u64)) -> bool {
    about(curve, span).iter().all(|p| p.value == 0.5)
}
impl Recipe {
    /// Resonances are moved somewhere in this part.
    fn shaped(&self, part: &Part) -> bool {
        self.style.mode.shapes() && (self.formant != 0 || !rests(&self.throat, part.s))
    }
    /// By what they are moved around a source frame.
    fn shape_at(&self, s: f64) -> f64 {
        let cents = self.formant as f64 + cents_of(&self.throat, s, THROAT);
        2f64.xpowf(cents.clamp(-2400., 2400.) / 1200.)
    }
    fn cents_at(&self, s: f64) -> f64 {
        let b = &self.bend;
        let bend = match b.partition_point(|p| p.0 as f64 <= s) {
            _ if b.is_empty() => 0.,
            0 => b[0].1 as f64,
            i if i == b.len() => b[i - 1].1 as f64,
            i => {
                let (p, q) = (b[i - 1], b[i]);
                let f = (s - p.0 as f64) / (q.0 - p.0) as f64;
                p.1 as f64 + f * (q.1 - p.1) as f64
            }
        };
        let glide = cents_of(&self.glide, s, GLIDE);
        (self.cents as f64 + bend + glide).clamp(-3600., 3600.)
    }
    /// Speed changes pitch in this mode, so the pitch setting rests.
    fn varispeed(&self) -> bool {
        self.style.mode == Mode::Raw
    }
    fn tuned(&self, part: &Part) -> bool {
        !self.varispeed()
            && (self.cents != 0
                || !rests(&self.glide, part.s)
                || !self.bend.is_empty()
                    && (self.cents_at(part.s.0 as f64) != 0.
                        || self.cents_at(part.s.1 as f64) != 0.
                        || self
                            .bend
                            .iter()
                            .any(|b| (part.s.0..part.s.1).contains(&b.0) && b.1 != 0)))
    }
    /// The part plays its source as it is.
    pub fn plain(&self, part: &Part) -> bool {
        self.mirror.is_none()
            && part.span() == part.len()
            && !self.tuned(part)
            && !self.shaped(part)
            && self.cell(part).is_none_or(Cell::even)
            && !self.gates(part)
    }
    fn cell(&self, part: &Part) -> Option<&Cell> {
        let i = self
            .cells
            .binary_search_by_key(&part.s.0, |c| c.pins[0].s)
            .ok()?;
        Some(&self.cells[i])
    }
    /// Whether `part` sounds the same as `other` did under `old`.
    pub fn same(&self, part: &Part, old: &Self, other: &Part) -> bool {
        let reach = REACH * self.rate.fold() as u64;
        let near = |r: &Self, p: &Part| {
            (
                r.region.0.max(p.s.0.saturating_sub(reach)),
                r.region.1.min(p.s.1 + reach),
            )
        };
        let bends = |r: &Self, p: &Part| {
            let inside: Vec<_> = r
                .bend
                .iter()
                .filter(|b| (p.s.0..=p.s.1).contains(&b.0))
                .copied()
                .collect();
            let ends = (r.cents_at(p.s.0 as f64), r.cents_at(p.s.1 as f64));
            let lines = (about(&r.glide, p.s).to_vec(), about(&r.throat, p.s).to_vec());
            (ends, inside, r.formant, lines, r.curves_about(p.s))
        };
        self.style == old.style
            && self.mirror == old.mirror
            && part.s == other.s
            && part.len() == other.len()
            && near(self, part) == near(old, other)
            && bends(self, part) == bends(old, other)
            && match (self.cell(part), old.cell(other)) {
                (Some(a), Some(b)) => a.like(b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
    /// The parts for `anchors`. `heard` tells onsets at a sensitivity with
    /// their strength, as this clip sees them.
    pub fn settle(
        &mut self,
        anchors: &[(u64, u64)],
        paced: &[u64],
        heard: impl Fn(u8) -> Vec<(u64, f32)>,
    ) -> Vec<Part> {
        if !self.style.mode.celled() {
            let onsets: Vec<u64> = self.strong(&heard).iter().map(|o| o.0).collect();
            return self.parts(anchors, &onsets);
        }
        let (strong, any) = (self.strong(&heard), heard(100));
        let heard = cells::Heard {
            strong: &strong,
            any: &any,
            paced,
            near: self.rate.long(SHORTEST),
        };
        let sliced = matches!(self.style.mode, Mode::Cycle | Mode::Hits);
        let pins = cells::pins(anchors, &heard, sliced);
        self.cells = match sliced {
            true => cells::slices(&pins),
            false => cells::cells(&pins, &strong, &self.taste()),
        };
        self.cells.iter().map(Cell::part).collect()
    }
    fn taste(&self) -> cells::Taste {
        let mix = self.style.mode == Mode::Mix;
        cells::Taste {
            // The others can only begin anew where something starts.
            anywhere: mix,
            at_markers: mix,
            least: match self.style.mode {
                Mode::Voice => periods::least(self.rate.hz()),
                Mode::Light => similar::sizes(self.rate.hz()).least,
                _ => vocoder::sizes(self.rate).least,
            },
        }
    }

    /// Cut the map at its anchors and at the onsets between them. `onsets` are
    /// source frames as this clip sees them.
    pub fn parts(&self, anchors: &[(u64, u64)], onsets: &[u64]) -> Vec<Part> {
        let mut out = vec![];
        if self.style.mode == Mode::Grain {
            let (a, b) = (anchors[0], anchors[anchors.len() - 1]);
            out.push(Part {
                s: (a.0, b.0),
                t: (a.1, b.1),
            });
            return out;
        }
        let mut next = 0;
        for w in anchors.windows(2) {
            let (a, b) = (w[0], w[1]);
            let speed = (b.1 - a.1) as f64 / (b.0 - a.0) as f64;
            let mut pins = vec![a];
            let whole = Part {
                s: (a.0, b.0),
                t: (a.1, b.1),
            };
            next += onsets[next..].partition_point(|o| *o <= a.0);
            let slice = self.style.mode == Mode::Slice;
            if self.style.mode != Mode::Raw && (slice || !self.plain(&whole)) {
                let least = self.rate.long(SHORTEST);
                let clear =
                    |p: (u64, u64), q: (u64, u64)| p.0 + least <= q.0 && p.1 + least <= q.1;
                while let Some(&s) = onsets.get(next).filter(|s| **s < b.0) {
                    next += 1;
                    let pin = (s, a.1 + ((s - a.0) as f64 * speed).round() as u64);
                    if clear(pins[pins.len() - 1], pin) && clear(pin, b) {
                        pins.push(pin);
                    }
                }
            }
            pins.push(b);
            for p in pins.windows(2) {
                let (a, b) = (p[0], p[1]);
                let long = (b.0 - a.0).max(b.1 - a.1);
                let n = if slice || self.plain(&whole) {
                    1
                } else {
                    long.div_ceil(LONGEST)
                };
                let at = |i: u64| (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n);
                for i in 0..n {
                    let (p, q) = (at(i), at(i + 1));
                    out.push(Part {
                        s: (p.0, q.0),
                        t: (p.1, q.1),
                    });
                }
            }
        }
        out
    }
}

/// How far the pitched signal has come after some output frames.
struct Clock {
    /// Every `GRAIN` frames.
    table: Vec<f64>,
    len: u64,
    steady: Option<f64>,
}
const GRAIN: usize = 64;
impl Clock {
    fn new(recipe: &Recipe, part: &Part) -> Self {
        let ratio = |s: f64| 2f64.xpowf(recipe.cents_at(s) / 1200.);
        let len = part.len();
        let (a, b) = (part.s.0 as f64, part.s.1 as f64);
        let varies = recipe
            .bend
            .windows(2)
            .any(|w| w[0].1 != w[1].1 && (w[0].0 as f64) < b && w[1].0 as f64 > a)
            || about(&recipe.glide, part.s)
                .windows(2)
                .any(|w| w[0].value != w[1].value);
        if !varies {
            return Self {
                table: vec![],
                len,
                steady: Some(ratio(a)),
            };
        }
        let at = |t: f64| ratio(a + (b - a) * t / len as f64);
        let mut table = vec![0.];
        let mut last = at(0.);
        let mut sum = 0.;
        for i in 1..=len as usize / GRAIN + 1 {
            let next = at((i * GRAIN) as f64);
            sum += 0.5 * (last + next) * GRAIN as f64;
            table.push(sum);
            last = next;
        }
        Self {
            table,
            len,
            steady: None,
        }
    }
    fn at(&self, t: f64) -> f64 {
        if let Some(r) = self.steady {
            return t * r;
        }
        let i = ((t / GRAIN as f64) as usize).min(self.table.len() - 2);
        let f = t / GRAIN as f64 - i as f64;
        self.table[i] + f * (self.table[i + 1] - self.table[i])
    }
    fn end(&self) -> f64 {
        self.at(self.len as f64)
    }
    /// Output frame at a place in the pitched signal.
    fn when(&self, u: f64) -> f64 {
        if let Some(r) = self.steady {
            return u / r;
        }
        let i = self
            .table
            .partition_point(|x| *x <= u)
            .clamp(1, self.table.len() - 1);
        let (a, b) = (self.table[i - 1], self.table[i]);
        ((i - 1) as f64 + (u - a) / (b - a)) * GRAIN as f64
    }
    fn fastest(&self) -> f64 {
        self.steady.unwrap_or_else(|| {
            self.table
                .windows(2)
                .map(|w| (w[1] - w[0]) / GRAIN as f64)
                .fold(0., f64::max)
        })
    }
}

/// Rises smoothly from 0 at `a` to 1 at `b`.
fn ease(x: f64, a: f64, b: f64) -> f32 {
    let x = ((x - a) / (b - a).max(1e-9)).clamp(0., 1.);
    (0.5 - 0.5 * (PI * x).xcos()) as f32
}
fn blend(a: [f32; 2], b: [f32; 2], w: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
}

/// Renders parts on one thread, for what is worked out beforehand.
pub(super) struct Renderer {
    feed: Feed<'static>,
    press: Press,
    mix: Option<Box<vocoder::Mix>>,
}
impl Renderer {
    pub fn new(feed: Feed<'static>, score: &Score) -> Self {
        Self {
            feed,
            press: Press::new(score),
            mix: None,
        }
    }
    /// Make all of part `i` and hand it on in order.
    pub fn render(
        &mut self,
        score: &Score,
        i: usize,
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        if let Some(cell) = score.mixed(i) {
            let emit = |x: &[f32]| {
                progress.step(x.len() as u64 / 2)?;
                emit(x)
            };
            return self.mix(&score.recipe, cell, progress, emit);
        }
        if let Some(own) = score.between(i) {
            let mut press = Press::new(&own);
            for i in 0..own.parts.len() {
                press.part((&own, i), &mut self.feed, progress, &mut emit)?;
            }
            return Ok(());
        }
        self.press.part((score, i), &mut self.feed, progress, emit)
    }
}

// ------------------------------------------------------------------- grain

// Waveform-similarity overlap-add. Windows are HOP apart in an intermediate
// signal that is `pitch` times too long, which is then resampled to length. Both
// numbers are for 44.1 and 48 kHz.
const HOP: i64 = 1024;
const SEARCH: i64 = 512;

/// Correlation against the energy of `b`. Independent lanes let it vectorize.
fn similarity(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut energy) = ([0f32; 8], [0f32; 8]);
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            dot[k] += x[k] * y[k];
            energy[k] += y[k] * y[k];
        }
    }
    dot.iter().sum::<f32>() / (energy.iter().sum::<f32>() + 1e-9).sqrt()
}
/// Piecewise linear. The end segments continue past the ends.
pub(super) fn at(points: &[(f64, f64)], x: f64) -> f64 {
    let i = points
        .partition_point(|p| p.0 <= x)
        .clamp(1, points.len() - 1);
    let (a, b) = (points[i - 1], points[i]);
    a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
}
