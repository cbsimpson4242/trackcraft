// SPDX-License-Identifier: GPL-3.0-or-later
//! Time and pitch changes, rendered in native code.
//!
//! A clip is cut into parts at its warp markers and, where it matters, at its
//! onsets. Every part is a pure function of the source around it and its own
//! length: it begins and ends with the untouched source, so neighbours meet
//! without a seam, parts render on any thread in any order, and an edit only
//! renders the parts it changed. An attack at the start of a part therefore
//! lands on its frame exactly.
#![allow(dead_code)] // Classic offers only part of this.
use super::*;
use crate::audio::automation::{self, Point};
use std::{
    f64::consts::{PI, TAU},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

pub(super) mod cells;
mod cyclic;
mod hits;
mod periods;
mod pieces;
mod similar;
pub(super) mod tracker;
mod vocoder;
#[cfg(test)]
mod quality;
use cells::Cell;
pub use cyclic::Loop;
pub use hits::{After, Cutting};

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
            Self::Light => "Light",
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
        self.fade <= 2000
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
        let added = |c: &Clip| c.elastic.as_ref().is_some_and(|w| w.style().added());
        let mut lanes = self.tracks.iter().map(|t| &t.lane);
        self.stretching.is_some()
            || lanes.any(|l| l.all_clips().flat_map(|c| c.pieces()).any(added))
    }
}

/// Shared with the window: how far background work is, and a way to stop it.
#[derive(Default)]
pub struct Progress {
    stop: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}
impl Progress {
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
pub(super) struct Feed {
    reader: Reader,
    region: (i64, i64),
    mirror: Option<i64>,
}
impl Feed {
    pub fn new(media: &Media, region: (u64, u64), mirror: Option<u64>) -> Result<Self> {
        Ok(Self {
            reader: media.reader()?,
            region: (region.0 as i64, region.1 as i64),
            mirror: mirror.map(|m| m as i64),
        })
    }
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
            None => self.reader.read(a as u64, part),
            Some(m) => {
                self.reader.read((m - b) as u64, part)?;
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
        let from = i as i64 - self.half + 1;
        let phase = (x - i) * PHASES as f64;
        let row = phase as usize * self.taps;
        let blend = (phase - phase.floor()) as f32;
        let (a, b) = (
            &self.table[row..row + self.taps],
            &self.table[row + self.taps..row + self.taps * 2],
        );
        let start = from as usize * 2;
        // The tap count is even, so pairs of stereo frames cover it.
        let mut sum = [0f32; 4];
        for ((f, a), b) in data[start..start + self.taps * 2]
            .chunks_exact(4)
            .zip(a.chunks_exact(2))
            .zip(b.chunks_exact(2))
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
/// Kernels by semitone of cutoff, so changing pitch does not rebuild them.
#[derive(Default)]
struct Sincs(Vec<Option<Sinc>>);
impl Sincs {
    fn get(&mut self, step: f64) -> &Sinc {
        let i = (step.max(1.).xlog2() * 12. - 1e-6).ceil().max(0.) as usize;
        if self.0.len() <= i {
            self.0.resize_with(i + 1, || None);
        }
        self.0[i].get_or_insert_with(|| Sinc::new(2f64.xpowf(i as f64 / 12.)))
    }
}

// ---------------------------------------------------------------- transform

/// Radix-2 transform on separate real and imaginary parts.
pub(crate) struct Fft {
    n: usize,
    swap: Vec<(u32, u32)>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}
impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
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
        Self { n, swap, cos, sin }
    }
    /// Forward and unscaled. Swap the parts for the inverse.
    pub fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let (re, im) = (&mut re[..self.n], &mut im[..self.n]);
        for &(i, j) in &self.swap {
            re.swap(i as usize, j as usize);
            im.swap(i as usize, j as usize);
        }
        let mut half = 1;
        while half < self.n {
            let (c, s) = (
                &self.cos[half - 1..2 * half - 1],
                &self.sin[half - 1..2 * half - 1],
            );
            for (re, im) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let (ar, br) = re.split_at_mut(half);
                let (ai, bi) = im.split_at_mut(half);
                for ((((ar, br), ai), bi), (c, s)) in
                    ar.iter_mut().zip(br).zip(ai).zip(bi).zip(c.iter().zip(s))
                {
                    let (r, i) = (*br * c - *bi * s, *br * s + *bi * c);
                    (*br, *bi) = (*ar - r, *ai - i);
                    (*ar, *ai) = (*ar + r, *ai + i);
                }
            }
            half *= 2;
        }
    }
}

/// Bins 0 to n/2 of both channels: left re, left im, right re, right im.
#[derive(Clone, Default)]
struct Bins([Vec<f32>; 4]);
impl Bins {
    fn power(&self, k: usize) -> f32 {
        self.0.iter().map(|v| v[k] * v[k]).sum()
    }
}

// ------------------------------------------------------------ phase vocoder

/// Most frames over which phases turn from continuing the left end to meeting
/// the right end. Over a second, the at most half cycle between them bends the
/// pitch of a held note by less than half a hertz.
const MEET: usize = 64;

/// One analysis frame kept until its phases are settled.
struct Late {
    x: Bins,
    /// The source one step before `x`, where the next step is as long.
    before: Bins,
    owner: Vec<u32>,
    turn: Vec<[f32; 2]>,
    at: i64,
}

struct Vocoder {
    rate: Rate,
    n: usize,
    fft: Fft,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    power: Vec<f32>,
    peaks: Vec<u32>,
    /// For the resonances of a voice.
    log: Vec<f32>,
    smooth: Vec<f32>,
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
impl Vocoder {
    fn new(n: usize, rate: Rate) -> Self {
        Self {
            rate,
            n,
            fft: Fft::new(n),
            window: (0..n)
                .map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).xcos()) as f32)
                .collect(),
            re: vec![0.; n],
            im: vec![0.; n],
            power: vec![0.; n / 2 + 1],
            peaks: vec![],
            log: vec![0.; n],
            smooth: vec![0.; n],
        }
    }
    /// Spectrum of the window centred `at` frames into the part.
    fn look(&mut self, cut: &Cut, at: i64) -> Bins {
        let n = self.n;
        let from = (cut.pad + at - n as i64 / 2) as usize * 2;
        for (((re, im), w), x) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(&self.window)
            .zip(cut.data[from..from + 2 * n].chunks_exact(2))
        {
            (*re, *im) = (x[0] * w, x[1] * w);
        }
        self.fft.run(&mut self.re, &mut self.im);
        let bins = n / 2 + 1;
        let mut out = Bins(std::array::from_fn(|_| Vec::with_capacity(bins)));
        for k in 0..bins {
            let j = (n - k) & (n - 1);
            let (a, b, c, d) = (self.re[k], self.im[k], self.re[j], self.im[j]);
            for (v, x) in out.0.iter_mut().zip([a + c, b - d, b + d, c - a]) {
                v.push(x * 0.5);
            }
        }
        out
    }
    /// Assign every bin to the strongest partial around it.
    fn regions(&mut self, x: &Bins) -> Vec<u32> {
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
        let mut owner = vec![0; bins];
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
        owner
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
            }
            for q in 0..=half {
                let w = if q < keep {
                    0.5 + 0.5 * (PI * q as f64 / keep as f64).xcos()
                } else {
                    0.
                };
                let w = w as f32 / n as f32;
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

    /// `len` frames of stretched audio, and half a window before and after.
    /// `source` maps them to frames in the part, whose length is `span`.
    /// Both ends carry the phases of the source there. `slip` is how far the
    /// true end lies before frame `len`, less than a frame.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        cut: &Cut,
        span: i64,
        len: i64,
        slip: f64,
        head: i64,
        source: impl Fn(f64) -> f64,
        pitch: impl Fn(f64) -> f64,
        formants: bool,
    ) -> Vec<f32> {
        let n = self.n as i64;
        let hop = n / 4;
        let count = len.div_ceil_(hop).max(1);
        let step = len.div_ceil_(count);
        let frames = (len + n) as usize;
        let mut out = vec![0.; frames * 2];
        let mut sum = vec![0.; frames];
        let near = source(head as f64);
        let rest = (span - head) as f64 / (span as f64 - near).max(1.);
        let last = (span - n / 2).max(head);
        let place = |u: i64| {
            if u <= head {
                u
            } else {
                let x = head as f64 + (source(u as f64) - near) * rest;
                (x.round() as i64).clamp(head, last)
            }
        };
        let meet = (MEET as i64).min(count - 1);
        let mut late: Vec<Late> = vec![];
        let mut y = Bins::default();
        // The last spectrum taken, to use again when it is one step before.
        let mut previous = (i64::MIN, Bins::default());
        for m in 0..count {
            let u = m * step;
            let a = place(u);
            let mut x = self.look(cut, a);
            let owner = self.regions(&x);
            let mut turn = vec![[1., 0.]; owner.len()];
            let mut before = Bins::default();
            if m > 0 {
                before = if previous.0 == a - step {
                    std::mem::take(&mut previous.1)
                } else {
                    self.look(cut, a - step)
                };
                for &p in &self.peaks {
                    turn[p as usize] = Self::onward(&y, &before, p as usize);
                }
            }
            previous = (a, x.clone());
            y = Self::turned(&x, &owner, |p| turn[p]);
            if m >= count - meet {
                late.push(Late {
                    x,
                    before,
                    owner,
                    turn,
                    at: u,
                });
            } else if formants {
                self.hold_formants(&mut x, pitch(u as f64));
                x = Self::turned(&x, &owner, |p| turn[p]);
                self.put(&x, (u + n / 2) as usize, &mut out, &mut sum);
            } else {
                self.put(&y, (u + n / 2) as usize, &mut out, &mut sum);
            }
        }
        // The right end, in its own phases.
        let mut end = self.look(cut, span);
        for k in 0..=self.n / 2 {
            let a = TAU * k as f64 / n as f64 * slip;
            let t = [a.xcos() as f32, a.xsin() as f32];
            for c in [0, 2] {
                let v = times([end.0[c][k], end.0[c + 1][k]], t);
                (end.0[c][k], end.0[c + 1][k]) = (v[0], v[1]);
            }
        }
        // Follow the partials back from it, then share the difference in phase
        // between the frames on the way. Levels stay as they are throughout.
        let mut wanted = vec![];
        let mut y = end.clone();
        for (i, l) in late.iter().enumerate().rev() {
            let next = if i + 1 == late.len() {
                len - l.at
            } else {
                step
            };
            let other;
            let before = if next == step {
                &l.before
            } else {
                other = self.look(cut, place(l.at) - next);
                &other
            };
            let mut turn = vec![[1., 0.]; l.owner.len()];
            let mut last = u32::MAX;
            for &p in &l.owner {
                if p != last {
                    turn[p as usize] = Self::back(&y, &l.x, before, p as usize);
                    last = p;
                }
            }
            y = Self::turned(&l.x, &l.owner, |p| turn[p]);
            wanted.push(turn);
        }
        wanted.reverse();
        let mut apart = vec![0f32; self.n / 2 + 1];
        for (i, (l, turn)) in late.into_iter().zip(wanted).enumerate() {
            let share = ease((i + 1) as f64, 0., (meet + 1) as f64);
            let mut next = apart.clone();
            for (k, &p) in l.owner.iter().enumerate() {
                let p = p as usize;
                let (a, b) = (turn[p], l.turn[p]);
                let d = times(a, [b[0], -b[1]]);
                let mut d = d[1].xatan2(d[0]);
                if i > 0 {
                    // Stay on the same side as the frame before.
                    let turns = (apart[p] - d) / std::f32::consts::TAU;
                    d += turns.round() * std::f32::consts::TAU;
                }
                next[k] = d;
            }
            apart = next;
            let mut x = l.x;
            if formants {
                self.hold_formants(&mut x, pitch(l.at as f64));
            }
            let y = Self::turned(&x, &l.owner, |p| {
                let (s, c) = (apart[p] * share).xsin_cos();
                times(l.turn[p], [c, s])
            });
            self.put(&y, (l.at + n / 2) as usize, &mut out, &mut sum);
        }
        if formants {
            self.hold_formants(&mut end, pitch(len as f64));
        }
        self.put(&end, (len + n / 2) as usize, &mut out, &mut sum);
        Self::even(&mut out, &sum);
        out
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
            && !self.style.gates()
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
            (ends, inside, r.formant, lines)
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
            let onsets: Vec<u64> = heard(self.style.sense).iter().map(|o| o.0).collect();
            return self.parts(anchors, &onsets);
        }
        let (strong, any) = (heard(self.style.sense), heard(100));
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

/// Renders parts on one thread.
pub(super) struct Renderer {
    feed: Feed,
    sincs: Sincs,
    vocoders: [Option<Box<Vocoder>>; 4],
    mix: Option<Box<vocoder::Mix>>,
}
impl Renderer {
    pub fn new(feed: Feed) -> Self {
        Self {
            feed,
            sincs: Default::default(),
            vocoders: Default::default(),
            mix: None,
        }
    }
    /// Make all of `part` and hand it on in order.
    pub fn render(
        &mut self,
        recipe: &Recipe,
        part: &Part,
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let mut emit = |x: &[f32]| {
            progress.step(x.len() as u64 / 2)?;
            emit(x)
        };
        let changed = recipe.tuned(part)
            || recipe.shaped(part)
            || recipe.style.gates()
            || !recipe.cell(part).is_none_or(Cell::even);
        if part.span() == part.len() && !changed && recipe.style.mode != Mode::Grain {
            let mut block = vec![0.; CHUNK * 2];
            for t in (0..part.len()).step_by(CHUNK) {
                let n = (part.len() - t).min(CHUNK as u64) as usize;
                self.feed.read((part.s.0 + t) as i64, &mut block[..n * 2])?;
                emit(&block[..n * 2])?;
            }
            return Ok(());
        }
        match recipe.style.mode {
            Mode::Grain => bail!("Grain renders whole clips"),
            Mode::Raw => self.raw(part, emit),
            Mode::Slice => self.slice(recipe, part, emit),
            Mode::Stretch => self.stretch(recipe, part, emit),
            Mode::Mix => {
                let cell = recipe.cell(part).context("Missing cell")?;
                let least = vocoder::sizes(recipe.rate).least;
                if part.span().min(part.len()) >= least {
                    return self.mix(recipe, cell, progress, emit);
                }
                // Too short for long windows.
                for w in cell.pins.windows(2) {
                    let piece = Part {
                        s: (w[0].s, w[1].s),
                        t: (w[0].t, w[1].t),
                    };
                    self.stretch(recipe, &piece, &mut emit)?;
                }
                Ok(())
            }
            Mode::Voice => {
                let cell = recipe.cell(part).context("Missing cell")?;
                let voice = recipe.voice.as_ref().context("Missing periods")?;
                self.voice(recipe, cell, voice, progress, emit)
            }
            Mode::Light => self.light(recipe, recipe.cell(part).context("Missing cell")?, emit),
            Mode::Cycle => self.cycle(recipe, recipe.cell(part).context("Missing cell")?, emit),
            Mode::Hits => self.hits(recipe, part, emit),
        }
    }

    fn raw(&mut self, part: &Part, mut emit: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
        let speed = part.span() as f64 / part.len() as f64;
        let sinc = self.sincs.get(speed);
        let mut data = vec![];
        let mut out = vec![];
        for t in (0..part.len()).step_by(CHUNK) {
            let n = (part.len() - t).min(CHUNK as u64);
            let (a, b) = (t as f64 * speed, (t + n) as f64 * speed);
            let from = a as i64 - sinc.half;
            data.resize((b as i64 + sinc.half + 2 - from) as usize * 2, 0.);
            self.feed.read(part.s.0 as i64 + from, &mut data)?;
            out.clear();
            for i in 0..n {
                let x = (t + i) as f64 * speed - from as f64;
                out.extend(sinc.at(&data, x));
            }
            emit(&out)?;
        }
        Ok(())
    }

    fn slice(
        &mut self,
        recipe: &Recipe,
        part: &Part,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let clock = Clock::new(recipe, part);
        let sinc = self.sincs.get(clock.fastest());
        let (len, span) = (part.len() as i64, part.span() as f64);
        // Where the slice runs out, and where its sound must have ended.
        let out_at = if clock.end() <= span {
            len as f64
        } else {
            clock.when(span)
        };
        let loops = recipe.style.tail != Tail::Silent;
        let close = if loops { len as f64 } else { out_at };
        let fade = recipe.style.fade as f64 * recipe.rate.f64() / 1000.;
        let fade = fade.clamp(recipe.rate.of(48) as f64, close);
        let ahead = recipe.rate.of(LEAD as usize) as i64;
        let whole = clock.end() == span;
        // The repeated part, and the overlap that joins its ends.
        let back = span * 0.5;
        let cross = (back * 0.25).min(recipe.rate.of(480) as f64);
        // Source position, and a second one with its share while looping.
        let place = |t: i64| -> (f64, Option<(f64, f32)>) {
            let u = clock.at(t as f64);
            if u < span - cross || !loops {
                return (u.min(span), None);
            }
            if recipe.style.tail == Tail::PingPong {
                let lap = span - 1. - back;
                let x = (u - back) % (2. * lap);
                return (back + if x <= lap { x } else { 2. * lap - x }, None);
            }
            // Each lap starts `cross` before the last one ends.
            let lap = back - cross;
            let x = (u - (span - cross)) % lap;
            if x < cross {
                (span - cross + x, Some((back + x, ease(x, 0., cross))))
            } else {
                (back + x, None)
            }
        };
        let (mut data, mut more, mut lead) = (vec![], vec![], vec![0.; ahead as usize * 2]);
        self.feed.read(part.s.1 as i64 - ahead, &mut lead)?;
        let mut out = vec![];
        for t in (0..len).step_by(CHUNK) {
            let n = (len - t).min(CHUNK as i64);
            let spots: Vec<_> = (t..t + n).map(place).collect();
            let mut load = |data: &mut Vec<f32>, all: &mut dyn Iterator<Item = f64>| {
                let (a, b) = all.fold((f64::MAX, 0f64), |(a, b), x| (a.min(x), b.max(x)));
                let from = if a == f64::MAX { 0 } else { a as i64 } - sinc.half;
                data.resize((b as i64 + sinc.half + 2 - from).max(0) as usize * 2, 0.);
                self.feed
                    .read(part.s.0 as i64 + from, data)
                    .map(|_| from as f64)
            };
            let from = load(&mut data, &mut spots.iter().map(|s| s.0))?;
            let other = load(
                &mut more,
                &mut spots.iter().filter_map(|s| s.1.map(|x| x.0)),
            )?;
            out.clear();
            for (i, (x, second)) in spots.iter().enumerate() {
                let t = t + i as i64;
                let mut y = sinc.at(&data, x - from);
                if let Some((x, w)) = second {
                    y = blend(y, sinc.at(&more, x - other), *w);
                }
                if !whole {
                    let w = 1. - ease(t as f64, close - fade, close - 1.);
                    y = [y[0] * w, y[1] * w];
                }
                // Lead into the next slice, which starts at full level.
                let to = len - t;
                if to <= ahead && !whole {
                    let i = (ahead - to) as usize * 2;
                    let w = ease((ahead - to) as f64, 0., ahead as f64);
                    y = [y[0] + lead[i] * w, y[1] + lead[i + 1] * w];
                }
                out.extend(y);
            }
            emit(&out)?;
        }
        Ok(())
    }

    fn stretch(
        &mut self,
        recipe: &Recipe,
        part: &Part,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let clock = Clock::new(recipe, part);
        let (span, end) = (part.span() as i64, clock.end());
        let small = (span as f64).min(end);
        // The longest window that still tells the two ends apart.
        let long = 4096 * recipe.rate.fold() as i64;
        let slot = (0..3)
            .position(|i| small >= (long >> i) as f64 * 1.5)
            .unwrap_or(3);
        let n = long >> slot;
        let v = self.vocoders[slot].get_or_insert_with(|| Box::new(Vocoder::new(n as usize, recipe.rate)));
        let sinc = self.sincs.get(clock.fastest());
        let pad = 3 * n + sinc.half;
        let mut data = vec![0.; (span + 2 * pad) as usize * 2];
        self.feed.read(part.s.0 as i64 - pad, &mut data)?;
        let cut = Cut { data: &data, pad };

        // After an attack the source plays on at its own speed for a moment.
        let head = ((n / 2) as f64).min(small / 3.) as i64;
        let len = end.round().max(1.) as i64;
        let ratio = |u: f64| {
            let t = clock.when(u.clamp(0., end));
            let s = part.s.0 as f64 + span as f64 * t / part.len() as f64;
            2f64.xpowf(recipe.cents_at(s) / 1200.)
        };
        let formants = recipe.style.formants && recipe.tuned(part) || recipe.shaped(part);
        // How far resonances have to move ahead of the change of pitch.
        let resonance = |u: f64| {
            let kept = if recipe.style.formants { ratio(u) } else { 1. };
            match recipe.shaped(part) {
                true => {
                    let t = clock.when(u.clamp(0., end));
                    let s = part.s.0 as f64 + span as f64 * t / part.len() as f64;
                    kept / recipe.shape_at(s)
                }
                false => kept,
            }
        };
        let middle = v.run(
            &cut,
            span,
            len,
            len as f64 - end,
            head,
            |u| span as f64 * clock.when(u) / part.len() as f64,
            resonance,
            formants,
        );
        let half = n / 2;
        // The ends themselves come straight from the source.
        let (h1, h2) = (head as f64 * 0.25, head as f64 * 0.5);
        let (e1, e2) = ((recipe.rate.of(32) as f64).min(h1), (n / 16) as f64);
        let e2 = e2.min(head as f64 * 0.5).max(e1 + 1.);
        let room = h2.max(e2).ceil() as i64 + sinc.half + 2;
        let (first, last);
        let (first, last) = if formants {
            first = v.still(&cut, 0, -sinc.half - 1, room, resonance(0.));
            last = v.still(&cut, span, -room, sinc.half + 2, resonance(end));
            (&first[..], &last[..])
        } else {
            let of = |a: i64, b: i64| &data[(pad + a) as usize * 2..(pad + b) as usize * 2];
            (
                of(-sinc.half - 1, room),
                of(span - room, span + sinc.half + 2),
            )
        };
        let exact = clock.steady == Some(1.);
        let read = |data: &[f32], x: f64| {
            if exact {
                let i = x as usize * 2;
                [data[i], data[i + 1]]
            } else {
                sinc.at(data, x)
            }
        };
        let mut out = Vec::with_capacity(CHUNK * 2);
        for t in 0..part.len() {
            let u = clock.at(t as f64);
            let (a, b) = (1. - ease(u, h1, h2), 1. - ease(end - u, e1, e2));
            let mut y = [0.; 2];
            if a < 1. && b < 1. {
                y = read(&middle, u + half as f64);
            }
            if b > 0. {
                y = blend(y, read(last, u - end + room as f64), b);
            }
            if a > 0. {
                y = blend(y, read(first, u + (sinc.half + 1) as f64), a);
            }
            out.extend(y);
            if out.len() == CHUNK * 2 {
                emit(&out)?;
                out.clear();
            }
        }
        if !out.is_empty() {
            emit(&out)?;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------- grain

// Waveform-similarity overlap-add. Windows are HOP apart in an intermediate
// signal that is `pitch` times too long, which is then resampled to length. Both
// numbers are for 44.1 and 48 kHz.
const HOP: i64 = 1024;
const SEARCH: i64 = 512;

/// A forward-moving window on the source.
struct Source<'a> {
    feed: &'a mut Feed,
    base: i64,
    data: Vec<f32>,
}
impl Source<'_> {
    fn load(&mut self, from: i64, to: i64) -> Result<()> {
        let end = self.base + self.data.len() as i64 / 2;
        if from < self.base || from > end {
            self.data.clear();
            self.base = from;
        } else if from - self.base > 1 << 16 {
            self.data.drain(..(from - self.base) as usize * 2);
            self.base = from;
        }
        let pos = self.base + self.data.len() as i64 / 2;
        if pos < to {
            let had = self.data.len();
            self.data.resize(had + (to - pos) as usize * 2, 0.);
            self.feed.read(pos, &mut self.data[had..])?;
        }
        Ok(())
    }
    /// Loaded frames `from..from + n`.
    fn get(&self, from: i64, n: i64) -> &[f32] {
        let i = (from - self.base) as usize * 2;
        &self.data[i..i + n as usize * 2]
    }
}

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
/// Every so many frames one.
fn thin(x: &[f32], step: usize) -> Vec<f32> {
    x.chunks_exact(2).step_by(step).flatten().copied().collect()
}

/// Piecewise linear. The end segments continue past the ends.
pub(super) fn at(points: &[(f64, f64)], x: f64) -> f64 {
    let i = points
        .partition_point(|p| p.0 <= x)
        .clamp(1, points.len() - 1);
    let (a, b) = (points[i - 1], points[i]);
    a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
}

struct Stretcher<'a> {
    /// `HOP`, `SEARCH`, and the frames per frame of a thinned copy.
    hop: i64,
    search: i64,
    step: i64,
    source: Source<'a>,
    /// (intermediate frame, source frame)
    map: Vec<(f64, f64)>,
    pins: Vec<(i64, i64)>,
    /// Centre of the current window: intermediate and source.
    centre: i64,
    from: i64,
    fade: Vec<f32>,
}
impl<'a> Stretcher<'a> {
    fn new(feed: &'a mut Feed, anchors: &[(u64, u64)], pitch: f64, rate: Rate) -> Self {
        let fold = rate.fold() as i64;
        let hop = HOP * fold;
        let map: Vec<_> = anchors
            .iter()
            .map(|a| (a.1 as f64 * pitch, a.0 as f64))
            .collect();
        let first = anchors[0].0 as i64;
        Self {
            hop,
            search: SEARCH * fold,
            step: 4 * fold,
            source: Source {
                feed,
                base: first,
                data: vec![],
            },
            pins: map
                .iter()
                .map(|p| (p.0.round() as i64, p.1 as i64))
                .collect(),
            map,
            centre: 0,
            from: first,
            fade: (0..hop)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / hop as f32).xcos())
                .collect(),
        }
    }
    /// Choose the source position of the window centred at `centre`.
    fn pick(&mut self, centre: i64) -> Result<i64> {
        let (hop, search, step) = (self.hop, self.search, self.step);
        // Both windows over an anchor use its exact position, so a transient
        // under the anchor lands on its frame without a ghost.
        let i = self.pins.partition_point(|p| p.0 < centre);
        if let Some(p) = self.pins[i.saturating_sub(1)..(i + 1).min(self.pins.len())]
            .iter()
            .min_by_key(|p| (p.0 - centre).abs())
            .filter(|p| (p.0 - centre).abs() < hop)
        {
            return Ok(p.1 + centre - p.0);
        }
        let (lo, hi) = self.source.feed.region;
        let (lo, hi) = (lo + hop, hi - hop);
        let natural = self.from + hop;
        let mut ideal = at(&self.map, centre as f64).round() as i64;
        if lo > hi {
            return Ok(ideal);
        }
        ideal = ideal.clamp(lo, hi);
        if (natural - ideal).abs() <= 1 {
            return Ok(natural);
        }
        let (a, b) = ((ideal - search).max(lo), (ideal + search).min(hi));
        self.source
            .load(natural.min(a) - hop, natural.max(b) + hop)?;
        let target = self.source.get(natural - hop, hop);
        // Coarse pass on every fourth position and frame, then a full one near it.
        let first = ideal - (ideal - a) / step * step;
        let (coarse, wide) = (
            thin(target, step as usize),
            thin(self.source.get(first - hop, b - first + hop), step as usize),
        );
        let rough = |at: i64| {
            let i = (at - first) as usize / step as usize * 2;
            similarity(&coarse, &wide[i..i + coarse.len()])
        };
        let score = |at: i64| similarity(target, self.source.get(at - hop, hop));
        let mut best = (rough(ideal), ideal);
        for at in (first..=b).step_by(step as usize) {
            let s = rough(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        let near = best.1;
        best.0 = score(near);
        for at in (near - step + 1).max(a)..=(near + step - 1).min(b) {
            let s = score(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        Ok(best.1)
    }
    /// Append the frames between this window's centre and the next.
    fn advance(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let hop = self.hop;
        let centre = self.centre + hop;
        let to = self.pick(centre)?;
        self.source
            .load(self.from.min(to - hop), (self.from + hop).max(to))?;
        let a = self.source.get(self.from, hop);
        let b = self.source.get(to - hop, hop);
        if self.from == to - hop {
            out.extend_from_slice(a);
        } else {
            for (i, (x, y)) in a.chunks_exact(2).zip(b.chunks_exact(2)).enumerate() {
                let w = self.fade[i];
                out.push(x[0] + (y[0] - x[0]) * w);
                out.push(x[1] + (y[1] - x[1]) * w);
            }
        }
        self.centre = centre;
        self.from = to;
        Ok(())
    }
}

impl Renderer {
    /// Render the whole map in one go, exactly as projects before modes did.
    pub fn grains(
        &mut self,
        anchors: &[(u64, u64)],
        (cents, rate): (i32, Rate),
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let mut emit = |x: &[f32]| {
            progress.step(x.len() as u64 / 2)?;
            emit(x)
        };
        let pitch = 2f64.xpowf(cents as f64 / 1200.);
        let frames = anchors[anchors.len() - 1].1;
        let mut s = Stretcher::new(&mut self.feed, anchors, pitch, rate);
        let mut mid: Vec<f32> = vec![];
        if cents == 0 {
            let mut left = frames as usize;
            while left > 0 {
                mid.clear();
                s.advance(&mut mid)?;
                let n = left.min(s.hop as usize);
                emit(&mid[..n * 2])?;
                left -= n;
            }
            return Ok(());
        }
        // Raising pitch also lowers the cutoff.
        let sinc = Sinc::new(pitch);
        // Silence before the first frame, so every output has a full set of taps.
        mid.resize(sinc.half as usize * 2, 0.);
        let mut base = -sinc.half;
        let mut out = Vec::with_capacity(CHUNK * 2);
        for n in 0..frames {
            let x = n as f64 * pitch;
            let i = x as i64;
            while base + mid.len() as i64 / 2 <= i + sinc.half {
                s.advance(&mut mid)?;
            }
            let from = i - sinc.half + 1;
            if from - base > 1 << 14 {
                mid.drain(..(from - base) as usize * 2);
                base = from;
            }
            out.extend(sinc.at(&mid, x - base as f64));
            if out.len() == CHUNK * 2 || n + 1 == frames {
                emit(&out)?;
                out.clear();
            }
        }
        Ok(())
    }
}
