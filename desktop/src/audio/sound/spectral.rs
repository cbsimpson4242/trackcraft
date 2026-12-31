// SPDX-License-Identifier: GPL-3.0-or-later
//! Processors that work on short spectra: four ways to split a signal into
//! parts that add up to it again, a freeze and blur, and a pitch shifter.
//!
//! Every frame is windowed going in and coming out, frames overlap, and the
//! result is one window late. A mask acts on both channels at once. The last
//! part of a split is what the others leave of the input, so the sum is right
//! whatever the masks do.
use super::{
    fft::{hann, Fft},
    kit::{choice, on, Dice},
    *,
};
use crate::audio::exact::Exact;
use std::f32::consts::{PI, TAU};

const WINDOWS: &[&str] = &["1024", "2048", "4096", "8192"];
const fn window(default: usize) -> Spec {
    pick("Window", WINDOWS, default).fixed()
}
fn size(p: f32, rate: Rate) -> usize {
    (1024 << choice(p).min(3)) * rate.fold()
}
/// Parts of a split by frequency from the start, and the most it can have.
pub const PARTS: usize = 4;
pub const MOST: usize = 8;

pub(super) const FREQ: &[Spec] = &[
    MIX,
    log("Cross 1", 40., 2000., 200., Hz),
    log("Cross 2", 100., 8000., 1200., Hz),
    log("Cross 3", 400., 18000., 5000., Hz),
    log("Slope", 0.02, 2., 0.3, Number),
    window(1),
    pick("Bands", BANDS, 0).later(),
    lin("Place", 0., PARTS as f32, 0., Number).later(),
    lin("Move", -8., 8., 0., Number).later(),
    pick("Chains", CHAINS, 0).later(),
    log("Cross 4", 400., 20000., 7000., Hz).later(),
    log("Cross 5", 400., 20000., 9000., Hz).later(),
    log("Cross 6", 400., 20000., 11500., Hz).later(),
    log("Cross 7", 400., 20000., 15000., Hz).later(),
];
/// How many chains there are to share the bands.
const CHAINS: &[&str] = &["4", "5", "6", "7", "8"];
const HOW_MANY: usize = 9;
/// Where the borders above the third one are set.
pub const UPPER: usize = 10;
pub fn chains(p: &[f32]) -> usize {
    PARTS + choice(p[HOW_MANY]).min(MOST - PARTS)
}
/// How many bands take turns at the outputs.
const BANDS: &[&str] = &["4", "8", "12", "16", "24", "32"];
const COUNTS: [usize; 6] = [4, 8, 12, 16, 24, 32];
const DEALT: usize = 6;
/// Whether the parts besides the first and the rest are in use.
const THREE: &[&str] = &["Two", "Three"];
pub(super) const LOW_THRESHOLD: usize = 8;
pub(super) const HARMONIC: &[Spec] = &[
    MIX,
    log("Lowest", 40., 500., 70., Hz),
    log("Highest", 100., 3000., 900., Hz),
    lin("Width", 0.05, 0.5, 0.2, Percent),
    lin("Harmonics", 1., 64., 64., Number),
    lin("Sensitivity", 0., 1., 0.5, Percent),
    window(2),
    pick("Parts", THREE, 0).later(),
];
pub(super) const TRANSIENT: &[Spec] = &[
    MIX,
    lin("Balance", -1., 1., 0., Number),
    lin("Sharpness", 0., 1., 0.5, Percent),
    pick("Window", &["512", "1024", "2048"], 1).fixed(),
    // What `parted.rs` does with them stands there.
    lin("Look-ahead", 0., 50., 0., Ms).fixed().later(),
    lin("Hold", 0., 500., 0., Ms).later(),
    lin("Low sense", -1., 1., 0., Percent).later(),
    lin("Mid sense", -1., 1., 0., Percent).later(),
    lin("High sense", -1., 1., 0., Percent).later(),
];
pub(super) const LOUD: &[Spec] = &[
    MIX,
    lin("Threshold", -100., 0., -48., Db),
    lin("Softness", 0., 24., 6., Db),
    lin("Tilt", 0., 6., 3., Db),
    log("Rise", 1., 500., 5., Ms),
    log("Fall", 1., 2000., 80., Ms),
    window(1),
    pick("Parts", THREE, 0).later(),
    lin("Low thresh", -100., 0., -66., Db).later(),
];
pub(super) const FREEZE: &[Spec] = &[
    MIX,
    lin("Freeze", 0., 1., 0., Switch),
    lin("Blur", 0., 1., 0.4, Percent),
    lin("Smear", 0., 1., 0., Percent),
    lin("Scatter", 0., 1., 0.2, Percent),
    lin("Output", -24., 24., 0., Db),
    pick("Window", &["1024", "2048", "4096", "8192", "16384"], 2).fixed(),
];
pub(super) const PITCH: &[Spec] = &[
    MIX,
    lin("Pitch", -24., 24., 12., Semitones),
    lin("Cents", -100., 100., 0., Number),
    lin("Formants", 0., 1., 0., Percent),
    lin("Transients", 0., 1., 0.5, Percent),
    pick("Window", &["1024", "2048", "4096"], 1).fixed(),
];

pub(super) fn latency(kind: Kind, p: &[f32], rate: Rate) -> usize {
    let last = p[kind.first() - 1];
    let fold = rate.fold();
    match kind {
        // Half the median waits for frames to come.
        Kind::TransientSplit => {
            let n = (512 << choice(last).min(2)) * fold;
            n + (WAIT + parted::ahead(p, n / 4, rate)) * n / 4
        }
        Kind::Freeze => (1024 << choice(last).min(4)) * fold,
        Kind::PitchPlus => (1024 << choice(last).min(2)) * fold,
        _ => size(last, rate),
    }
}

/// Overlapping frames in and out for a stereo pair kept as one complex signal.
pub(super) struct Frames {
    n: usize,
    hop: usize,
    fft: Fft,
    /// Window for both directions, already scaled for the way back.
    window: Box<[f32]>,
    back: Box<[f32]>,
    input: [Box<[f32]>; 2],
    /// Overlapping results for each output.
    sums: Vec<[Box<[f32]>; 2]>,
    at: usize,
}
pub(super) fn zeros(n: usize) -> Box<[f32]> {
    vec![0.; n].into()
}
impl Frames {
    /// `overlap` frames cover every sample, transformed at `n * pad`.
    pub fn new(n: usize, overlap: usize, pad: usize, outputs: usize) -> Self {
        let hop = n / overlap;
        let whole = hann(n);
        let window: Box<[f32]> = if overlap == 4 {
            // Square roots, whose product is the window that overlaps flat.
            whole.iter().map(|w| w.sqrt()).collect()
        } else {
            whole.into()
        };
        let sum: f32 = window.iter().map(|w| w * w).sum::<f32>() / hop as f32;
        let scale = 1. / (sum * (n * pad) as f32);
        Self {
            n,
            hop,
            fft: Fft::new(n * pad),
            back: window.iter().map(|w| w * scale).collect(),
            window,
            input: [zeros(n), zeros(n)],
            sums: (0..outputs).map(|_| [zeros(n), zeros(n)]).collect(),
            at: 0,
        }
    }
    /// Take a frame of samples and give one of each output. True when enough
    /// have come for the next spectrum.
    pub fn step(&mut self, x: [f32; 2], out: &mut [[f32; 2]]) -> bool {
        let at = self.at;
        for ch in 0..2 {
            self.input[ch][self.n - self.hop + at] = x[ch];
        }
        for (out, sum) in out.iter_mut().zip(&self.sums) {
            *out = [sum[0][at], sum[1][at]];
        }
        self.at += 1;
        self.at == self.hop
    }
    /// The next spectrum, middle of the window at zero phase.
    pub fn analyse(&mut self, re: &mut [f32], im: &mut [f32]) {
        self.at = 0;
        let (n, size) = (self.n, re.len());
        re.fill(0.);
        im.fill(0.);
        for i in 0..n {
            let to = (i + size - n / 2) % size;
            re[to] = self.input[0][i] * self.window[i];
            im[to] = self.input[1][i] * self.window[i];
        }
        self.fft.run(re, im);
        for x in &mut self.input {
            x.copy_within(self.hop.., 0);
        }
        for sum in self.sums.iter_mut().flatten() {
            sum.copy_within(self.hop.., 0);
            sum[n - self.hop..].fill(0.);
        }
    }
    pub fn synthesize(&mut self, output: usize, re: &mut [f32], im: &mut [f32]) {
        self.fft.back(re, im);
        let (n, size) = (self.n, re.len());
        let [l, r] = &mut self.sums[output];
        for i in 0..n {
            let from = (i + size - n / 2) % size;
            l[i] += re[from] * self.back[i];
            r[i] += im[from] * self.back[i];
        }
    }
}

// ------------------------------------------------------------------- splits

/// Frames on either side of the one a transient mask is for.
const WAIT: usize = 4;
const SPAN: usize = WAIT * 2 + 1;
const NEAR: usize = 8;

pub(super) struct Splitter {
    rate: Rate,
    kind: Kind,
    frames: Frames,
    parts: usize,
    bins: usize,
    re: Box<[f32]>,
    im: Box<[f32]>,
    work: [Box<[f32]>; 2],
    /// Levels by bin, and the masks of all parts but the one that is the rest.
    level: Box<[f32]>,
    masks: Vec<Box<[f32]>>,
    /// Which part is the rest. The others have their masks in order.
    rest: usize,
    /// Everything over the lower threshold, before the upper one takes its own.
    over: Box<[f32]>,
    /// Height of each bin in octaves over one hertz.
    octaves: Box<[f32]>,
    /// How far the bands have moved, and how far they do on a frame.
    moved: f64,
    speed: f64,
    /// The input, as late as the parts.
    dry: Wait,
    /// Spectra and levels of the last frames, for the medians.
    past: Vec<[Box<[f32]>; 3]>,
    head: usize,
    ready: bool,
    tuned: [f32; 11],
    /// What the split of hits and tones does besides.
    pub hits: Option<Box<parted::Hits>>,
    /// Pitch found in the last frame, in bins, and how sure it is.
    pub pitch: [f32; 2],
}
impl Splitter {
    pub fn new(kind: Kind, p: &[f32], rate: Rate) -> Self {
        let n = if kind == Kind::TransientSplit {
            (512 << choice(p[3]).min(2)) * rate.fold()
        } else {
            size(p[kind.first() - 1], rate)
        };
        let parts = kind.parts().len();
        let bins = n / 2 + 1;
        // Parts that came later stand behind the rest, so that the first two
        // stay in their places.
        let rest = catalog::first_parts(kind) - 1;
        let some = |on: bool| zeros(if on { bins } else { 0 });
        let mut octaves = some(kind == Kind::FreqSplit);
        for (k, v) in octaves.iter_mut().enumerate() {
            *v = (k.max(1) as f32 * rate.f32() / n as f32).xlog2();
        }
        let hits = (kind == Kind::TransientSplit).then(|| Box::new(parted::Hits::new(n, p, rate)));
        // Those it judges by, and those that wait for hits after them.
        let past = hits.as_ref().map_or(0, |h| SPAN + h.waits());
        Self {
            rate,
            kind,
            frames: Frames::new(n, 4, 1, parts - 1),
            parts,
            bins,
            re: zeros(n),
            im: zeros(n),
            work: [zeros(n), zeros(n)],
            level: zeros(bins),
            masks: (0..parts - 1).map(|_| zeros(bins)).collect(),
            rest,
            over: some(kind == Kind::LoudSplit),
            octaves,
            moved: 0.,
            speed: 0.,
            dry: Wait::new(latency(kind, p, rate)),
            past: (0..past)
                .map(|_| [zeros(n), zeros(n), zeros(bins)])
                .collect(),
            head: 0,
            ready: false,
            tuned: [0.; 11],
            hits,
            pitch: [0.; 2],
        }
    }
    /// Bands that move keep their places in the song.
    pub fn tick(&mut self, p: &[f32], t: &fx::Tick) {
        if self.kind != Kind::FreqSplit {
            return;
        }
        let speed = p[DEALT + 2] as f64 * t.bpm / (60. * self.rate.f64());
        if speed == 0. {
            self.moved = 0.;
        } else if t.jumped || self.speed == 0. {
            self.moved = (t.frame as f64 + t.origin) * speed;
        }
        self.speed = speed;
    }
    /// Write the parts of `buf` to `out`. Their sum is the delayed input.
    pub fn run(&mut self, p: &[f32], buf: &[f32], out: &mut [Buf; MOST]) {
        for (i, f) in buf.chunks_exact(2).enumerate() {
            let mut y = [[0f32; 2]; MOST];
            let full = self.frames.step([f[0], f[1]], &mut y[..self.parts - 1]);
            let mut rest = [f[0], f[1]];
            self.dry.run(&mut rest);
            for part in &y[..self.parts - 1] {
                rest[0] -= part[0];
                rest[1] -= part[1];
            }
            // The rest goes in between what stands before and behind it.
            y.copy_within(self.rest..self.parts - 1, self.rest + 1);
            y[self.rest] = rest;
            for (out, y) in out.iter_mut().zip(y) {
                out[i * 2..i * 2 + 2].copy_from_slice(&y.map(flush));
            }
            if full {
                self.frame(p);
            }
        }
    }
    fn frame(&mut self, p: &[f32]) {
        self.frames.analyse(&mut self.re, &mut self.im);
        let n = self.frames.n;
        for k in 0..self.bins {
            let j = (n - k) % n;
            let sum = self.re[k].powi(2) + self.im[k].powi(2);
            let other = self.re[j].powi(2) + self.im[j].powi(2);
            // The power of both channels together.
            self.level[k] = ((sum + other) * 0.25).sqrt();
        }
        match self.kind {
            Kind::FreqSplit => self.by_frequency(p),
            Kind::HarmonicSplit => {
                self.by_pitch(p);
                self.by_turns(p);
            }
            Kind::TransientSplit => self.by_steadiness(p),
            _ => {
                self.by_level(p);
                self.by_second_level(p);
            }
        }
        self.ready = true;
        let used = match self.kind {
            Kind::FreqSplit => chains(p) - 1,
            kind if three(kind, p) => self.parts - 1,
            _ => self.rest,
        };
        for part in 0..used {
            let mask = &self.masks[part];
            // What went to the even harmonics is no longer in the first part.
            let given = self
                .masks
                .get(1)
                .filter(|_| self.kind == Kind::HarmonicSplit);
            let given = given.filter(|_| part == 0 && used > 1);
            let [re, im] = &mut self.work;
            for k in 0..n {
                let m = mask[k.min(n - k)] - given.map_or(0., |g| g[k.min(n - k)]);
                re[k] = self.re[k] * m;
                im[k] = self.im[k] * m;
            }
            self.frames.synthesize(part, re, im);
        }
    }
    fn by_frequency(&mut self, p: &[f32]) {
        let count = chains(p);
        self.moved = (self.moved + self.speed * self.frames.hop as f64).rem_euclid(count as f64);
        let place = self.moved as f32 + p[DEALT + 1];
        let mut now = [p[1], p[2], p[3], p[4], p[DEALT], place, count as f32, 0., 0., 0., 0.];
        now[7..].copy_from_slice(&p[UPPER..UPPER + 4]);
        if self.tuned == now {
            return;
        }
        self.tuned = now;
        // The last of the first four is what the others leave.
        let parts = (0..count).filter(|i| *i != self.rest);
        if let Some(deal) = Deal::new(p, place) {
            for (k, octave) in self.octaves.iter().enumerate() {
                let shares = deal.shares(*octave);
                for (mask, part) in self.masks.iter_mut().zip(parts.clone()) {
                    mask[k] = shares[part];
                }
            }
            return;
        }
        let f = crossings(p);
        let f = &f[..count - 1];
        let bin = self.rate.f32() / self.frames.n as f32;
        for k in 0..self.bins {
            for (mask, i) in self.masks.iter_mut().zip(parts.clone()) {
                mask[k] = share(k as f32 * bin, i, f, p[4]);
            }
        }
    }
    /// How loud a place between two bins is.
    fn seen(&self, at: f32) -> f32 {
        let k = at as usize;
        if k + 1 >= self.bins {
            return 0.;
        }
        let t = at - k as f32;
        self.level[k] + (self.level[k + 1] - self.level[k]) * t
    }
    fn by_pitch(&mut self, p: &[f32]) {
        let bin = self.rate.f32() / self.frames.n as f32;
        let (low, high) = (p[1] / bin, p[2].max(p[1] * 1.1) / bin);
        let steps = ((high / low).xlog2() * 72.).ceil().max(1.) as usize;
        let total: f32 = self.level.iter().map(|v| v * v).sum::<f32>().sqrt();
        // The candidate whose harmonics hold most, with little in between.
        let score = |f0: f32| {
            let mut sum = 0.;
            for h in 1..=12 {
                let at = f0 * h as f32;
                let weight = 1. / (h as f32).sqrt();
                sum += (self.seen(at) - self.seen(at - f0 * 0.5)) * weight;
            }
            sum
        };
        let mut best = (0f32, 0f32);
        for i in 0..=steps {
            let f0 = low * (high / low).xpowf(i as f32 / steps as f32);
            let s = score(f0);
            if s > best.0 {
                best = (s, f0);
            }
        }
        for step in [0.004f32, 0.001] {
            for k in -3..=3 {
                let f0 = best.1 * (1. + k as f32 * step);
                let s = score(f0);
                if s > best.0 {
                    best = (s, f0);
                }
            }
        }
        let sure = if total > 1e-6 * self.frames.n as f32 {
            best.0 / total
        } else {
            0.
        };
        self.pitch = [best.1 * bin, sure];
        let gate = ((sure - 0.9 * (1. - p[5])) * 8.).clamp(0., 1.);
        let f0 = best.1.max(1e-3);
        // Never narrower than the window's own spread around a partial.
        let half = (p[3] * f0).max(2.);
        let edge = 1.5;
        for (k, m) in self.masks[0].iter_mut().enumerate() {
            let at = k as f32;
            let h = (at / f0).round();
            let aim = if h < 1. || h > p[4].round() {
                0.
            } else {
                let off = (at - h * f0).abs();
                ((half + edge - off) / edge).clamp(0., 1.) * gate
            };
            // Two frames of ease, or a held note would flicker.
            *m = flush(*m + (aim - *m) * if self.ready { 0.6 } else { 1. });
        }
    }
    /// Give every second harmonic to the third part.
    fn by_turns(&mut self, p: &[f32]) {
        let [all, even] = &mut self.masks[..] else {
            return;
        };
        if !three(self.kind, p) {
            return;
        }
        let f0 = (self.pitch[0] * self.frames.n as f32 / self.rate.f32()).max(1e-3);
        for (k, (all, even)) in all.iter().zip(even).enumerate() {
            let second = ((k as f32 / f0).round() as u32).is_multiple_of(2);
            *even = if second { *all } else { 0. };
        }
    }
    /// The part between both thresholds.
    fn by_second_level(&mut self, p: &[f32]) {
        let [loud, middle] = &mut self.masks[..] else {
            return;
        };
        let (n, rate) = (self.frames.n as f32, self.rate.f32());
        let scale = 2. / (n * 2. / PI);
        let per = |ms: f32| 1. - (-(self.frames.hop as f32) / (ms * rate / 1000.)).xexp();
        let (rise, fall) = (per(p[4]), per(p[5]));
        let (from, soft) = (p[LOW_THRESHOLD].min(p[1]), p[2].max(0.1));
        for k in 0..self.bins {
            let octaves = (k.max(1) as f32 * rate / n / 1000.).xlog2();
            let db = 20. * (self.level[k] * scale).max(1e-9).xlog10() + octaves * p[3];
            let aim = ((db - from) / soft + 0.5).clamp(0., 1.);
            let m = &mut self.over[k];
            let rate = if aim > *m { rise } else { fall };
            *m = flush(*m + (aim - *m) * if self.ready { rate } else { 1. });
            middle[k] = (*m - loud[k]).max(0.);
        }
    }
    fn by_level(&mut self, p: &[f32]) {
        let (n, rate) = (self.frames.n as f32, self.rate.f32());
        // A sine at full scale reads zero: its window sum is 2n/pi.
        let scale = 2. / (n * 2. / PI);
        let per = |ms: f32| 1. - (-(self.frames.hop as f32) / (ms * rate / 1000.)).xexp();
        let (rise, fall) = (per(p[4]), per(p[5]));
        let soft = p[2].max(0.1);
        for k in 0..self.bins {
            let octaves = (k.max(1) as f32 * rate / n / 1000.).xlog2();
            let db = 20. * (self.level[k] * scale).max(1e-9).xlog10() + octaves * p[3];
            let aim = ((db - p[1]) / soft + 0.5).clamp(0., 1.);
            let m = &mut self.masks[0][k];
            let rate = if aim > *m { rise } else { fall };
            *m = flush(*m + (aim - *m) * if self.ready { rate } else { 1. });
        }
    }
    fn by_steadiness(&mut self, p: &[f32]) {
        // Store this frame, then judge the one in the middle of the span.
        let count = self.past.len();
        self.head = (self.head + 1) % count;
        let slot = &mut self.past[self.head];
        slot[0].copy_from_slice(&self.re);
        slot[1].copy_from_slice(&self.im);
        slot[2].copy_from_slice(&self.level);
        let middle = (self.head + count - WAIT) % count;
        let Some(hits) = &mut self.hits else { return };
        let hard = 1. + 5. * p[2];
        let bias = hits.bias(p);
        let level = &self.past[middle][2];
        let mut across = Median::new();
        for i in 0..NEAR {
            across.add(level[i.min(self.bins - 1)]);
        }
        for k in 0..self.bins {
            // A tone is steady in time, a hit is spread over frequency.
            if let Some(v) = level.get(k + NEAR) {
                across.add(*v);
            }
            if k > NEAR {
                across.remove(level[k - NEAR - 1]);
            }
            let mut along = [0f32; SPAN];
            for (i, v) in along.iter_mut().enumerate() {
                *v = self.past[(self.head + count - i) % count][2][k];
            }
            let tone = middle_of(&mut along);
            let hit = across.middle() * bias[k];
            let (a, b) = (hit.xpowf(hard), tone.xpowf(hard));
            self.masks[0][k] = if a + b > 1e-30 { a / (a + b) } else { 0. };
        }
        hits.shape(p, &mut self.masks[0]);
        let heard = &self.past[(middle + count - hits.waits()) % count];
        self.re.copy_from_slice(&heard[0]);
        self.im.copy_from_slice(&heard[1]);
        hits.measure(&self.re, &self.im, &self.masks[0]);
    }
}
fn three(kind: Kind, p: &[f32]) -> bool {
    let at = kind.first();
    matches!(kind, Kind::HarmonicSplit | Kind::LoudSplit) && choice(p[at]) == 1
}
/// The last bands leave there, in hertz, far over all that is heard.
const OVER: f32 = 96_000.;
/// Many bands that take turns at the outputs. Borders are in octaves.
pub struct Deal {
    borders: [f32; 34],
    widths: [f32; 34],
    count: usize,
    /// The output that gets what lies under the first border.
    first: usize,
    outputs: usize,
}
impl Deal {
    /// None if there is only one band for each output, at its own place.
    pub fn new(p: &[f32], place: f32) -> Option<Self> {
        let outputs = chains(p);
        // The fewest are one for each of them, with borders of their own.
        let own = choice(p[DEALT]) == 0;
        let bands = match own {
            true => outputs,
            false => COUNTS[choice(p[DEALT]).min(COUNTS.len() - 1)],
        };
        if own && place == 0. {
            return None;
        }
        let set = crossings(p).map(f32::xlog2);
        // The second crossover divides them into halves.
        let [low, middle, high, ..] = set;
        let half = (bands - 2) / 2;
        let edge = |i: usize| {
            if own && outputs > PARTS {
                set[i]
            } else if i <= half {
                low + (middle - low) * i as f32 / half as f32
            } else {
                middle + (high - middle) * (i - half) as f32 / half as f32
            }
        };
        // Bands come in from under all that is heard, and leave over it.
        let line = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let at = |v: f32| {
            let last = (bands - 1) as f32;
            if v <= 1. {
                line(10f32.xlog2(), edge(0), v)
            } else if v >= last {
                line(edge(bands - 2), OVER.xlog2(), v - last)
            } else {
                line(edge(v as usize - 1), edge(v as usize), v.fract())
            }
        };
        let (whole, part) = (place.floor(), place.fract());
        let mut deal = Self {
            borders: [0.; 34],
            widths: [p[4]; 34],
            count: 0,
            first: (-whole).rem_euclid(outputs as f32) as usize % outputs,
            outputs,
        };
        if part > 0. {
            // One more has come in under the first.
            deal.first = (deal.first + outputs - 1) % outputs;
            deal.borders[0] = at(part);
            deal.count = 1;
        }
        for i in 1..bands {
            deal.borders[deal.count] = at(i as f32 + part);
            deal.count += 1;
        }
        // No passage is wider than the bands beside it.
        for i in 1..deal.count {
            let gap = (deal.borders[i] - deal.borders[i - 1]).max(1e-3);
            deal.widths[i] = deal.widths[i].min(gap);
            deal.widths[i - 1] = deal.widths[i - 1].min(gap);
        }
        Some(deal)
    }
    /// What each output gets of a height in octaves. All of it adds up to one.
    pub fn shares(&self, octave: f32) -> [f32; MOST] {
        let mut out = [0.; MOST];
        let mut before = 0f32;
        let mut part = self.first;
        for i in 0..self.count {
            let t = (0.5 - (octave - self.borders[i]) / self.widths[i]).clamp(0., 1.);
            let under = (t * t * (3. - 2. * t)).max(before);
            out[part] += under - before;
            before = under;
            part = (part + 1) % self.outputs;
            if before >= 1. {
                break;
            }
        }
        out[part] += 1. - before;
        out
    }
}
/// How much of a frequency falls to one part. All parts add up to one.
pub fn share(hz: f32, part: usize, crossings: &[f32], slope: f32) -> f32 {
    // What lies under a crossover, over a slope given in octaves.
    let under = |i: usize| {
        let octaves = (hz / crossings[i]).max(1e-6).xlog2();
        let t = (0.5 - octaves / slope).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let before = (0..part).map(under).fold(0f32, f32::max);
    let to = if part < crossings.len() {
        under(part).max(before)
    } else {
        1.
    };
    to - before
}
/// Crossovers in order, those of all chains there can be.
pub fn crossings(p: &[f32]) -> [f32; MOST - 1] {
    let mut f = [0.; MOST - 1];
    f[..3].copy_from_slice(&p[1..4]);
    f[3..].copy_from_slice(&p[UPPER..UPPER + 4]);
    for i in 1..f.len() {
        f[i] = f[i].max(f[i - 1]);
    }
    f
}
fn middle_of(v: &mut [f32; SPAN]) -> f32 {
    for i in 1..SPAN {
        let x = v[i];
        let mut j = i;
        while j > 0 && v[j - 1] > x {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
    v[WAIT]
}
/// Sorted values of a sliding window.
struct Median {
    data: [f32; NEAR * 2 + 2],
    count: usize,
}
impl Median {
    fn new() -> Self {
        Self {
            data: [0.; NEAR * 2 + 2],
            count: 0,
        }
    }
    fn add(&mut self, x: f32) {
        let at = self.data[..self.count].partition_point(|v| *v < x);
        self.data.copy_within(at..self.count, at + 1);
        self.data[at] = x;
        self.count += 1;
    }
    fn remove(&mut self, x: f32) {
        let at = self.data[..self.count].partition_point(|v| *v < x);
        self.data.copy_within(at + 1..self.count, at);
        self.count -= 1;
    }
    fn middle(&self) -> f32 {
        self.data[self.count / 2]
    }
}

// ---------------------------------------------------------- freeze and blur

/// Left and right parts of a bin of the packed pair.
#[inline]
fn apart(re: &[f32], im: &[f32], k: usize) -> [[f32; 2]; 2] {
    let j = (re.len() - k) % re.len();
    [
        [(re[k] + re[j]) * 0.5, (im[k] - im[j]) * 0.5],
        [(im[k] + im[j]) * 0.5, (re[j] - re[k]) * 0.5],
    ]
}
/// And back, for the bin and its mirror.
#[inline]
fn together(re: &mut [f32], im: &mut [f32], k: usize, [l, r]: [[f32; 2]; 2]) {
    let j = (re.len() - k) % re.len();
    re[k] = l[0] - r[1];
    im[k] = l[1] + r[0];
    re[j] = l[0] + r[1];
    im[j] = r[0] - l[1];
}

pub(super) struct Freeze {
    frames: Frames,
    bins: usize,
    re: Box<[f32]>,
    im: Box<[f32]>,
    /// For each side by bin: held size, phase of the output, last phase of
    /// the input and how far it moves in a frame.
    size: [Box<[f32]>; 2],
    phase: [Box<[f32]>; 2],
    last: [Box<[f32]>; 2],
    step: [Box<[f32]>; 2],
    work: Box<[f32]>,
    dice: Dice,
    held: bool,
}
impl Freeze {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let n = latency(Kind::Freeze, p, rate);
        let bins = n / 2 + 1;
        let pair = || [zeros(bins), zeros(bins)];
        let mut frames = Frames::new(n, 4, 1, 1);
        // A blur can take minutes to fade, most of them at levels like that.
        frames.fft.square();
        Self {
            frames,
            bins,
            re: zeros(n),
            im: zeros(n),
            size: pair(),
            phase: pair(),
            last: pair(),
            step: pair(),
            work: zeros(bins),
            dice: Dice::new(5),
            held: false,
        }
    }
    fn frame(&mut self, p: &[f32], own: Rate) {
        self.frames.analyse(&mut self.re, &mut self.im);
        let freeze = on(p[1]);
        let hop = self.frames.hop as f32;
        // Seconds a blurred sound takes to follow the input.
        let slow = p[2] * p[2] * 6.;
        let rate = if slow < 0.01 {
            1.
        } else {
            1. - (-hop / (slow * own.f32())).xexp()
        };
        // Frames that no longer agree add up to less, by up to 4.3 dB.
        let agree = if p[4] > 1e-3 {
            ((PI * p[4]).xsin() / (PI * p[4])).powi(2)
        } else {
            1.
        };
        let more = 1. / (0.375 + 0.625 * agree).sqrt();
        let plain = !freeze && rate == 1. && p[3] == 0. && p[4] == 0.;
        for k in 0..self.bins {
            let mut out = apart(&self.re, &self.im, k);
            for ch in 0..2 {
                let [x, y] = out[ch];
                let (now, was) = (y.xatan2(x), self.last[ch][k]);
                if !freeze {
                    // Averages of power keep the loudness.
                    let power = x * x + y * y;
                    // A frozen sound that is let go starts afresh.
                    let rate = if self.held { rate.max(0.3) } else { rate };
                    let held = &mut self.size[ch][k];
                    let old = *held * *held;
                    *held = (old + (power - old) * rate).max(0.).sqrt();
                    if *held < 1e-18 {
                        // Its square would be below the normal range.
                        *held = 0.;
                    }
                    let turn = now - was;
                    self.step[ch][k] = turn - TAU * (turn / TAU).round();
                    self.last[ch][k] = now;
                }
                let phase = &mut self.phase[ch][k];
                if plain {
                    *phase = now;
                    continue;
                }
                let stray = self.dice.roll() * PI * p[4];
                let next = *phase + self.step[ch][k] + stray;
                *phase = next - TAU * (next / TAU).round();
                let (sin, cos) = phase.xsin_cos();
                let size = self.size[ch][k] * more;
                out[ch] = [size * cos, size * sin];
            }
            if !plain {
                together(&mut self.re, &mut self.im, k, out);
            }
        }
        self.held = freeze;
        if p[3] > 0. {
            self.smear(p[3]);
        }
        self.frames.synthesize(0, &mut self.re, &mut self.im);
    }
    /// Spread each bin's power over its neighbours, wider the higher it is.
    fn smear(&mut self, amount: f32) {
        for ch in 0..2 {
            let mut sum = 0.;
            for (w, s) in self.work.iter_mut().zip(&self.size[ch]) {
                sum += s * s;
                *w = sum;
            }
            for k in 0..self.bins {
                let half = 1 + (amount * amount * k as f32 * 0.35) as usize;
                let from = k.saturating_sub(half + 1);
                let to = (k + half).min(self.bins - 1);
                let mean = (self.work[to] - self.work[from]).max(0.) / (to - from) as f32;
                let gain = mean.sqrt() / self.size[ch][k].max(1e-9);
                let mut out = apart(&self.re, &self.im, k);
                let gain = gain.min(1e6);
                // Bins that all move together would gather at the edges of
                // the window, so what is spread is also turned about.
                let (sin, cos) = (self.dice.roll() * PI * amount.sqrt()).xsin_cos();
                let [x, y] = out[ch];
                out[ch] = [(x * cos - y * sin) * gain, (x * sin + y * cos) * gain];
                together(&mut self.re, &mut self.im, k, out);
            }
        }
    }
}
impl Device for Freeze {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut y = [[0f32; 2]];
            let full = self.frames.step([f[0], f[1]], &mut y);
            let gain = p.amp(5, i);
            f[0] = y[0][0] * gain;
            f[1] = y[0][1] * gain;
            if full {
                self.frame(p.to, p.rate);
            }
        }
    }
}

// ------------------------------------------------------------ pitch shifter

/// Moves every partial with the bins around it, so a note keeps its shape,
/// and turns its phase as far as the new pitch asks.
pub(super) struct Shifter {
    rate: Rate,
    frames: Frames,
    bins: usize,
    re: Box<[f32]>,
    im: Box<[f32]>,
    out: [Box<[f32]>; 2],
    level: Box<[f32]>,
    before: Box<[f32]>,
    /// Phase of the louder side last time, and how far each bin was turned.
    last: Box<[f32]>,
    now: Box<[f32]>,
    turn: [Box<[f32]>; 2],
    shape: Box<[f32]>,
    sums: Box<[f32]>,
    calm: f32,
}
impl Shifter {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let n = latency(Kind::PitchPlus, p, rate);
        let bins = n + 1;
        Self {
            rate,
            frames: Frames::new(n, 8, 2, 1),
            bins,
            re: zeros(n * 2),
            im: zeros(n * 2),
            out: [zeros(n * 2), zeros(n * 2)],
            level: zeros(bins),
            before: zeros(bins),
            last: zeros(bins),
            now: zeros(bins),
            turn: [zeros(bins), zeros(bins)],
            shape: zeros(bins),
            sums: zeros(bins + 1),
            calm: 0.,
        }
    }
    fn frame(&mut self, p: &[f32]) {
        self.frames.analyse(&mut self.re, &mut self.im);
        let ratio = ((p[1] + p[2] / 100.) / 12.).xexp2();
        let (n, hop) = (self.re.len(), self.frames.hop as f32);
        let mut rise = 0f32;
        let mut total = 1e-9f32;
        for k in 0..self.bins {
            let [l, r] = apart(&self.re, &self.im, k);
            let (a, b) = (l[0].xhypot(l[1]), r[0].xhypot(r[1]));
            self.level[k] = a.xhypot(b);
            let side = if a >= b { l } else { r };
            self.now[k] = side[1].xatan2(side[0]);
            // Treble says more about a hit than bass.
            let weight = (k as f32 / self.bins as f32).sqrt();
            rise += (self.level[k] - self.before[k]).max(0.) * weight;
            total += self.level[k] * weight;
        }
        if ratio == 1. {
            // Nothing to move: the input itself.
            self.turn.iter_mut().for_each(|t| t.fill(0.));
            self.last.copy_from_slice(&self.now);
            self.before.copy_from_slice(&self.level);
            self.frames.synthesize(0, &mut self.re, &mut self.im);
            return;
        }
        // A hit much louder than what came before keeps its own phases.
        let sudden = rise / total;
        let hit = p[4] > 0. && sudden > 0.95 - 0.55 * p[4] && sudden > self.calm * 1.5;
        self.calm = flush(self.calm.max(sudden) * 0.9);
        if p[3] > 0. {
            self.envelope();
        }
        self.out.iter_mut().for_each(|x| x.fill(0.));
        let [turn, next] = &mut self.turn;
        next.fill(0.);
        let mut k = 0;
        while k < self.bins {
            // A region runs from one valley to the next around its peak.
            let from = k;
            let mut peak = k;
            while k + 1 < self.bins && self.level[k + 1] >= self.level[k] {
                k += 1;
            }
            if self.level[k] >= self.level[peak] {
                peak = k;
            }
            while k + 1 < self.bins && self.level[k + 1] < self.level[k] {
                k += 1;
            }
            let to = k.max(from);
            k += 1;
            // The true frequency, from how far the phase has moved.
            let own = TAU * peak as f32 / n as f32;
            let moved = self.now[peak] - self.last[peak] - own * hop;
            let error = moved - TAU * (moved / TAU).round();
            let hz = own + (error / hop).clamp(-TAU * 3. / n as f32, TAU * 3. / n as f32);
            let shift = (ratio - 1.) * hz;
            let angle = if hit {
                0.
            } else {
                let sum = turn[peak] + shift * hop;
                sum - TAU * (sum / TAU).round()
            };
            next[from..=to].fill(angle);
            let bins = (shift * n as f32 / TAU).round() as i64;
            let (sin, cos) = angle.xsin_cos();
            for i in from..=to {
                let at = i as i64 + bins;
                if at < 0 || at >= self.bins as i64 {
                    continue;
                }
                let at = at as usize;
                let mut gain = 1.;
                if p[3] > 0. {
                    let change = (self.shape[at] - self.shape[i]).clamp(-9., 5.);
                    gain = (change * p[3]).xexp();
                }
                let [l, r] = apart(&self.re, &self.im, i);
                let spin = |v: [f32; 2]| {
                    [
                        (v[0] * cos - v[1] * sin) * gain,
                        (v[0] * sin + v[1] * cos) * gain,
                    ]
                };
                let (l, r) = (spin(l), spin(r));
                let [re, im] = &mut self.out;
                let j = (n - at) % n;
                // As `together`, but adding, where regions meet.
                re[at] += l[0] - r[1];
                im[at] += l[1] + r[0];
                if j != at {
                    re[j] += l[0] + r[1];
                    im[j] += r[0] - l[1];
                }
            }
        }
        self.turn.swap(0, 1);
        self.last.copy_from_slice(&self.now);
        self.before.copy_from_slice(&self.level);
        let [re, im] = &mut self.out;
        self.frames.synthesize(0, re, im);
    }
    /// The logarithm of the spectrum's outline, wide enough to hide partials.
    fn envelope(&mut self) {
        let half = (260. / self.rate.f32() * self.re.len() as f32) as usize;
        let mut sum = 0.;
        for k in 0..self.bins {
            self.sums[k] = sum;
            sum += self.level[k] * self.level[k];
        }
        self.sums[self.bins] = sum;
        for k in 0..self.bins {
            let (from, to) = (k.saturating_sub(half), (k + half + 1).min(self.bins));
            let mean = (self.sums[to] - self.sums[from]).max(0.) / (to - from) as f32;
            self.shape[k] = 0.5 * (mean + 1e-12).xln();
        }
    }
}
impl Device for Shifter {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for f in buf.chunks_exact_mut(2) {
            let mut y = [[0f32; 2]];
            let full = self.frames.step([f[0], f[1]], &mut y);
            f.copy_from_slice(&y[0]);
            if full {
                self.frame(p.to);
            }
        }
    }
}
