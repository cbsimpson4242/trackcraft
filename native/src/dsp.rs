// SPDX-License-Identifier: GPL-3.0-or-later
//! Signal processing: varispeed resampler, the three TrackCraft devices
//! (Web Audio compatible formulas), stereo panner, EBU R128 loudness meter and
//! a 4x oversampled true-peak estimate.

use crate::exact::Exact;
use crate::glide::Glide;
use crate::media::FrameSource;
use crate::util::Result;
use std::f64::consts::PI;

// ------------------------------------------------------------ resampler

/// Band-limited windowed-sinc resampler with an arbitrary, exact ratio.
/// `step` = source frames consumed per output frame.
pub struct Resampler<S: FrameSource> {
    src: S,
    ch: usize,
    step: f64,
    start: f64,
    produced: u64,
    half: i64,
    table: Vec<f32>,
    table_res: f64,
    buf: Vec<f32>,
    buf_first: i64,
    eof: bool,
    scratch: Vec<f32>,
}

const ZERO_CROSSINGS: f64 = 24.0;
const TABLE_RES: f64 = 256.0;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..50 {
        term *= q / (k as f64 * k as f64);
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

impl<S: FrameSource> Resampler<S> {
    /// `start` is the fractional source frame of the first output frame.
    pub fn new(src: S, step: f64, start: f64) -> Self {
        let ch = src.channels();
        let fc = if step > 1.0 { 0.97 / step } else { 0.97 };
        let half = (ZERO_CROSSINGS / fc).ceil() as i64;
        let n = (half as f64 * TABLE_RES) as usize + 2;
        let beta = 9.0;
        let i0b = bessel_i0(beta);
        let mut table = Vec::with_capacity(n);
        for i in 0..n {
            let x = i as f64 / TABLE_RES;
            let r = x / half as f64;
            let w = if r >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - r * r).sqrt()) / i0b };
            let s = if x == 0.0 { 1.0 } else { (PI * fc * x).xsin() / (PI * fc * x) };
            table.push((fc * s * w) as f32);
        }
        Resampler { src, ch, step, start, produced: 0, half, table, table_res: TABLE_RES, buf: Vec::new(), buf_first: (start.floor() as i64 - half - 1).min(0), eof: false, scratch: Vec::new() }
    }

    fn ensure(&mut self, last: i64) -> Result<()> {
        // Discard input that can no longer contribute.
        let next = self.start + self.produced as f64 * self.step;
        let keep_from = next.floor() as i64 - self.half - 1;
        if keep_from > self.buf_first {
            let drop = ((keep_from - self.buf_first) as usize).min(self.buf.len() / self.ch);
            self.buf.drain(..drop * self.ch);
            self.buf_first += drop as i64;
        }
        while self.buf_first + (self.buf.len() / self.ch) as i64 <= last && !self.eof {
            // Positions before 0 are silence; skip source positions < 0.
            let have_end = self.buf_first + (self.buf.len() / self.ch) as i64;
            if have_end < 0 {
                let zeros = ((-have_end) as usize).min(65536);
                self.buf.extend(std::iter::repeat(0.0).take(zeros * self.ch));
                continue;
            }
            self.scratch.resize(4096 * self.ch, 0.0);
            let n = self.src.read(&mut self.scratch)?;
            if n == 0 {
                self.eof = true;
            }
            self.buf.extend_from_slice(&self.scratch[..n * self.ch]);
        }
        Ok(())
    }

}

impl<S: FrameSource> FrameSource for Resampler<S> {
    fn channels(&self) -> usize {
        self.ch
    }

    fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        let frames = out.len() / self.ch;
        let last_pos = self.start + (self.produced + frames as u64) as f64 * self.step;
        self.ensure(last_pos.floor() as i64 + self.half + 1)?;
        let avail_end = self.buf_first + (self.buf.len() / self.ch) as i64;
        for f in 0..frames {
            let pos = self.start + self.produced as f64 * self.step;
            if self.eof && pos.floor() as i64 - self.half >= avail_end {
                for c in 0..self.ch {
                    out[f * self.ch + c] = 0.0;
                }
                if f == 0 {
                    return Ok(0);
                }
                return Ok(f);
            }
            let base = pos.floor() as i64;
            let frac = pos - base as f64;
            let mut acc = [0f64; 2];
            for k in (base - self.half + 1)..=(base + self.half) {
                let idx = k - self.buf_first;
                if idx < 0 || idx >= avail_end - self.buf_first {
                    continue;
                }
                let x = ((k - base) as f64 - frac).abs() * self.table_res;
                let i = x as usize;
                if i + 1 >= self.table.len() {
                    continue;
                }
                let t = x - i as f64;
                let w = self.table[i] as f64 * (1.0 - t) + self.table[i + 1] as f64 * t;
                let o = idx as usize * self.ch;
                for c in 0..self.ch {
                    acc[c] += w * self.buf[o + c] as f64;
                }
            }
            for c in 0..self.ch {
                out[f * self.ch + c] = acc[c] as f32;
            }
            self.produced += 1;
        }
        Ok(frames)
    }
}

// ------------------------------------------------------------ devices

/// What is left of a recursive state, or nothing at all once it has decayed
/// below `least`. A state that only ever gets smaller would otherwise end in
/// numbers below the normal range, which many processors are slow with. The
/// levels are 400 and 500 decibels below full scale.
#[inline(always)]
fn rest(x: f64, least: f64) -> f64 {
    if x.abs() < least {
        0.0
    } else {
        x
    }
}

#[derive(Clone)]
pub enum Effect {
    Filter { enabled: bool, b: [f64; 3], a: [f64; 2], z: Vec<[f64; 2]>, way: Glide<5> },
    Drive { enabled: bool, pre: f64, post: f64, way: Glide<2> },
    Delay { enabled: bool, mix: f64, feedback: f64, delay: f64, buf: Vec<Vec<f32>>, pos: usize, way: Glide<2> },
}

fn param(d: &crate::project::Device, key: &str, min: f64, max: f64, default: f64) -> f64 {
    d.params.get(key).and_then(|v| v.as_f64()).filter(|v| v.is_finite()).unwrap_or(default).clamp(min, max)
}

/// The points of `shaper`. They are worked out when the first drive is made,
/// so that playing one only reads them.
fn curve() -> &'static [f64] {
    static ALL: std::sync::OnceLock<Box<[f64]>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| (0..4097).map(|i| ((i as f64 - 2048.0) / 2048.0).xtanh()).collect())
}

/// The shaping curve the browser uses: tanh sampled at 4097 points.
fn shaper(curve: &[f64], x: f64) -> f64 {
    const N: f64 = 4097.0;
    let v = (N - 1.0) / 2.0 * (x + 1.0);
    if v <= 0.0 {
        return (-1.0f64).xtanh();
    }
    if v >= N - 1.0 {
        return 1.0f64.xtanh();
    }
    let k = v.floor();
    let f = v - k;
    let k = k as usize;
    (1.0 - f) * curve[k] + f * curve[k + 1]
}

/// Web Audio low-pass coefficients. `q` is a resonance in dB.
pub fn lowpass(cutoff: f64, q: f64, fs: f64) -> ([f64; 3], [f64; 2]) {
    let w0 = 2.0 * PI * cutoff.min(fs * 0.49) / fs;
    let alpha = w0.xsin() / (2.0 * 10f64.xpowf(q / 20.0));
    let cw = w0.xcos();
    let a0 = 1.0 + alpha;
    let b = [(1.0 - cw) / 2.0 / a0, (1.0 - cw) / a0, (1.0 - cw) / 2.0 / a0];
    (b, [-2.0 * cw / a0, (1.0 - alpha) / a0])
}

impl Effect {
    pub fn new(d: &crate::project::Device, rate: u32, bpm: f64, channels: usize) -> Effect {
        let fs = rate as f64;
        let moment = crate::mixer::moment(rate);
        match d.kind.as_str() {
            "filter" => {
                // Web Audio lowpass: Q is a resonance in dB.
                let f0 = param(d, "cutoff", 30.0, 20000.0, 2400.0);
                let q = param(d, "resonance", -6.0, 16.0, 1.0);
                let (b, a) = lowpass(f0, q, fs);
                Effect::Filter { enabled: d.enabled, b, a, z: vec![[0.0; 2]; channels], way: Glide::new(moment) }
            }
            "drive" => {
                curve();
                Effect::Drive {
                    enabled: d.enabled,
                    pre: crate::util::db_to_gain(param(d, "drive", 0.0, 24.0, 5.0)),
                    post: crate::util::db_to_gain(param(d, "output", -24.0, 3.0, -4.0)),
                    way: Glide::new(moment),
                }
            }
            _ => {
                let time = param(d, "time", 0.0625, 2.0, 0.75) * 60.0 / bpm;
                let delay = (time.min(4.0) * fs).max(128.0);
                let len = delay.ceil() as usize + 4;
                Effect::Delay {
                    enabled: d.enabled,
                    mix: param(d, "mix", 0.0, 100.0, 24.0) / 100.0,
                    feedback: param(d, "feedback", 0.0, 85.0, 32.0) / 100.0,
                    delay,
                    buf: vec![vec![0.0; len]; channels],
                    pos: 0,
                    way: Glide::new(moment),
                }
            }
        }
    }

    /// What another one of the same kind still holds sounds on in this one.
    pub fn follow(&mut self, old: &mut Self) {
        match (self, old) {
            (Effect::Filter { z, way, .. }, Effect::Filter { z: was, way: old, .. }) if z.len() == was.len() => {
                std::mem::swap(z, was);
                way.follow(old);
            }
            (Effect::Drive { way, .. }, Effect::Drive { way: old, .. }) => way.follow(old),
            (Effect::Delay { buf, pos, way, .. }, Effect::Delay { buf: was, pos: at, way: old, .. }) => {
                way.follow(old);
                if buf.len() == was.len() && buf[0].len() == was[0].len() {
                    std::mem::swap(buf, was);
                    *pos = *at;
                }
            }
            _ => {}
        }
    }

    /// Settings that were changed go over from those of another one of the same
    /// kind, which has played the same until now.
    pub fn lead(&mut self, old: &mut Self) {
        match (self, old) {
            (Effect::Filter { b, a, z, way, .. }, Effect::Filter { b: d, a: c, z: was, way: old, .. }) => {
                // What a filter holds goes with its settings.
                if z.len() == was.len() && ((*b, *a) != (*d, *c) || old.moving()) {
                    std::mem::swap(z, was);
                    way.follow(old);
                }
            }
            (Effect::Drive { way, .. }, Effect::Drive { way: old, .. }) => way.follow(old),
            (Effect::Delay { way, .. }, Effect::Delay { way: old, .. }) => way.follow(old),
            _ => {}
        }
    }
    /// The same for somebody who moves the settings from frame to frame.
    pub fn step(&mut self, x: &mut [f32], ch: usize) {
        match self {
            Effect::Filter { way, .. } => way.forget(),
            Effect::Drive { way, .. } | Effect::Delay { way, .. } => way.forget(),
        }
        self.process(x, ch);
    }
    /// Process interleaved audio in place.
    pub fn process(&mut self, x: &mut [f32], ch: usize) {
        match self {
            Effect::Filter { enabled, b, a, z, way } => {
                if !*enabled {
                    return;
                }
                let [b0, b1, b2] = *b;
                way.aim([b0, b1, b2, a[0], a[1]]);
                let (mut b, mut a) = (*b, *a);
                for f in 0..x.len() / ch {
                    if way.moving() {
                        let [b0, b1, b2, a0, a1] = way.next();
                        (b, a) = ([b0, b1, b2], [a0, a1]);
                    }
                    for c in 0..ch {
                        let s = &mut z[c];
                        let i = x[f * ch + c] as f64;
                        // Transposed direct form II.
                        let y = b[0] * i + s[0];
                        s[0] = rest(b[1] * i - a[0] * y + s[1], 1e-25);
                        s[1] = rest(b[2] * i - a[1] * y, 1e-25);
                        x[f * ch + c] = y as f32;
                    }
                }
            }
            Effect::Drive { enabled, pre, post, way } => {
                if !*enabled {
                    return;
                }
                let curve = curve();
                way.aim([*pre, *post]);
                let (mut pre, mut post) = (*pre, *post);
                for frame in x.chunks_mut(ch) {
                    if way.moving() {
                        [pre, post] = way.next();
                    }
                    for v in frame {
                        *v = (shaper(curve, *v as f64 * pre) * post) as f32;
                    }
                }
            }
            Effect::Delay { enabled, mix, feedback, delay, buf, pos, way } => {
                let len = buf[0].len();
                let mut wet = if *enabled { *mix } else { 0.0 };
                let mut feedback = *feedback;
                way.aim([wet, feedback]);
                let d_int = delay.floor() as usize;
                let frac = *delay - d_int as f64;
                for f in 0..x.len() / ch {
                    if way.moving() {
                        [wet, feedback] = way.next();
                    }
                    for c in 0..ch {
                        let line = &mut buf[c];
                        let r0 = (*pos + len - d_int) % len;
                        let r1 = (*pos + len - d_int - 1) % len;
                        let y = line[r0] as f64 * (1.0 - frac) + line[r1] as f64 * frac;
                        let i = x[f * ch + c] as f64;
                        line[*pos] = rest(i + feedback * y, 1e-20) as f32;
                        x[f * ch + c] = ((1.0 - wet) * i + wet * y) as f32;
                    }
                    *pos = (*pos + 1) % len;
                }
            }
        }
    }

    pub fn approximation(&self) -> Option<&'static str> {
        match self {
            Effect::Drive { enabled: true, .. } => Some("drive is rendered without the browser's 2x oversampling; aliasing above ~10 kHz can differ slightly"),
            _ => None,
        }
    }
}

/// Web Audio StereoPannerNode gains. Returns (ll, rl, lr, rr) such that
/// outL = ll*inL + rl*inR and outR = lr*inL + rr*inR.
pub fn pan_matrix(pan: f64, input_channels: usize) -> [f64; 4] {
    let p = pan.clamp(-1.0, 1.0);
    if input_channels == 1 {
        let x = (p + 1.0) / 2.0;
        let (gl, gr) = ((x * PI / 2.0).xcos(), (x * PI / 2.0).xsin());
        return [gl, 0.0, gr, 0.0];
    }
    if p <= 0.0 {
        let x = p + 1.0;
        [1.0, (x * PI / 2.0).xcos(), 0.0, (x * PI / 2.0).xsin()]
    } else {
        let x = p;
        [(x * PI / 2.0).xcos(), 0.0, (x * PI / 2.0).xsin(), 1.0]
    }
}

// ------------------------------------------------------------ loudness

#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}
impl Biquad {
    #[inline]
    pub(crate) fn step(&self, y: f64, s: &mut [f64; 2]) -> f64 {
        let o = self.b[0] * y + s[0];
        s[0] = rest(self.b[1] * y - self.a[0] * o + s[1], 1e-25);
        s[1] = rest(self.b[2] * y - self.a[1] * o, 1e-25);
        o
    }
}
/// The two filters that loudness is weighted by.
pub(crate) fn weighting(rate: u32) -> [Biquad; 2] {
    let fs = rate as f64;
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (PI * f0 / fs).xtan();
    let vh = 10f64.xpowf(g / 20.0);
    let vb = vh.xpowf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let pre = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (PI * f0 / fs).xtan();
    let d = 1.0 + k / q + k * k;
    let rlb = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d] };
    [pre, rlb]
}

/// ITU-R BS.1770-4 / EBU R128 loudness meter with gating, loudness range,
/// sample peak and optional 4x true-peak estimate.
pub struct Meter {
    ch: usize,
    k: [Biquad; 2],
    z: Vec<[[f64; 2]; 2]>,
    weights: Vec<f64>,
    sub_len: usize,
    sub_count: usize,
    sub_acc: f64,
    subs: Vec<f64>,
    pub peak: f64,
    pub clipped: u64,
    tp: Option<TruePeak>,
    pub frames: u64,
}

pub struct Loudness {
    pub integrated: f64,
    pub range: f64,
    pub momentary_max: f64,
    pub short_term_max: f64,
    pub peak_db: f64,
    pub true_peak_db: Option<f64>,
    pub clipped: u64,
}

pub(crate) fn energy_to_lufs(e: f64) -> f64 {
    if e <= 0.0 {
        f64::NEG_INFINITY
    } else {
        -0.691 + 10.0 * e.xlog10()
    }
}

impl Meter {
    pub fn new(rate: u32, ch: usize, true_peak: bool) -> Meter {
        let weights = (0..ch).map(|c| if ch == 6 && c == 3 { 0.0 } else if ch == 6 && c >= 4 { 1.41 } else { 1.0 }).collect();
        Meter {
            ch,
            k: weighting(rate),
            z: vec![[[0.0; 2]; 2]; ch],
            weights,
            sub_len: ((rate as f64) / 10.0).round() as usize,
            sub_count: 0,
            sub_acc: 0.0,
            subs: Vec::new(),
            peak: 0.0,
            clipped: 0,
            tp: if true_peak { Some(TruePeak::new(ch)) } else { None },
            frames: 0,
        }
    }

    pub fn push(&mut self, x: &[f32]) {
        let ch = self.ch;
        for f in 0..x.len() / ch {
            let mut e = 0.0;
            for c in 0..ch {
                let v = x[f * ch + c] as f64;
                let a = v.abs();
                if a > self.peak {
                    self.peak = a;
                }
                if a > 1.0 {
                    self.clipped += 1;
                }
                let mut y = v;
                for (s, bq) in self.z[c].iter_mut().zip(self.k.iter()) {
                    y = bq.step(y, s);
                }
                e += self.weights[c] * y * y;
            }
            self.sub_acc += e;
            self.sub_count += 1;
            if self.sub_count == self.sub_len {
                self.subs.push(self.sub_acc / self.sub_len as f64);
                self.sub_acc = 0.0;
                self.sub_count = 0;
            }
        }
        if let Some(tp) = &mut self.tp {
            tp.push(x);
        }
        self.frames += (x.len() / ch) as u64;
    }

    /// Weighted energy of every tenth of a second so far.
    pub fn energies(&self) -> &[f64] {
        &self.subs
    }

    /// Highest true peak so far as linear gain, or the sample peak without it.
    pub fn highest(&self) -> f64 {
        self.tp.as_ref().map_or(self.peak, |t| t.peak.max(self.peak))
    }

    pub fn result(&self) -> Loudness {
        let window = |n: usize| -> Vec<f64> {
            if self.subs.len() < n {
                return Vec::new();
            }
            (0..=self.subs.len() - n).map(|i| self.subs[i..i + n].iter().sum::<f64>() / n as f64).collect()
        };
        let blocks = window(4);
        let abs: Vec<f64> = blocks.iter().copied().filter(|&e| energy_to_lufs(e) > -70.0).collect();
        let integrated = if abs.is_empty() {
            f64::NEG_INFINITY
        } else {
            let rel = energy_to_lufs(abs.iter().sum::<f64>() / abs.len() as f64) - 10.0;
            let gated: Vec<f64> = abs.iter().copied().filter(|&e| energy_to_lufs(e) > rel).collect();
            energy_to_lufs(gated.iter().sum::<f64>() / gated.len().max(1) as f64)
        };
        let short = window(30);
        let s_abs: Vec<f64> = short.iter().copied().filter(|&e| energy_to_lufs(e) > -70.0).collect();
        let range = if s_abs.len() < 2 {
            0.0
        } else {
            let rel = energy_to_lufs(s_abs.iter().sum::<f64>() / s_abs.len() as f64) - 20.0;
            let mut l: Vec<f64> = s_abs.iter().map(|&e| energy_to_lufs(e)).filter(|&v| v > rel).collect();
            l.sort_by(|a, b| a.partial_cmp(b).unwrap());
            if l.len() < 2 {
                0.0
            } else {
                let pct = |p: f64| l[((l.len() - 1) as f64 * p).round() as usize];
                pct(0.95) - pct(0.10)
            }
        };
        let maxl = |v: &[f64]| v.iter().copied().map(energy_to_lufs).fold(f64::NEG_INFINITY, f64::max);
        Loudness {
            integrated,
            range,
            momentary_max: maxl(&blocks),
            short_term_max: maxl(&short),
            peak_db: crate::util::gain_to_db(self.peak),
            true_peak_db: self.tp.as_ref().map(|t| crate::util::gain_to_db(t.peak.max(self.peak))),
            clipped: self.clipped,
        }
    }
}

/// What the interpolation multiplies the last twelve samples by, latest first,
/// for each of four places between two samples.
pub(crate) fn phases() -> [[f64; 12]; 4] {
    let taps = 48;
    let beta = 7.0;
    let i0b = bessel_i0(beta);
    let mut phases = [[0.0; 12]; 4];
    for n in 0..taps {
        let t = n as f64 - (taps as f64 - 1.0) / 2.0;
        let x = t / 4.0;
        let s = if x == 0.0 { 1.0 } else { (PI * x).xsin() / (PI * x) };
        let r = 2.0 * n as f64 / (taps as f64 - 1.0) - 1.0;
        phases[n % 4][n / 4] = s * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0b;
    }
    phases
}

/// 4x polyphase interpolation (48-tap Kaiser windowed sinc) for dBTP.
struct TruePeak {
    ch: usize,
    phases: [[f64; 12]; 4],
    hist: Vec<[f64; 12]>,
    peak: f64,
}

impl TruePeak {
    fn new(ch: usize) -> TruePeak {
        TruePeak { ch, phases: phases(), hist: vec![[0.0; 12]; ch], peak: 0.0 }
    }

    fn push(&mut self, x: &[f32]) {
        for f in 0..x.len() / self.ch {
            for c in 0..self.ch {
                let h = &mut self.hist[c];
                h.copy_within(0..11, 1);
                h[0] = x[f * self.ch + c] as f64;
                for ph in &self.phases {
                    let mut acc = 0.0;
                    for k in 0..12 {
                        acc += ph[k] * h[k];
                    }
                    let a = acc.abs();
                    if a > self.peak {
                        self.peak = a;
                    }
                }
            }
        }
    }
}

/// Deterministic TPDF dither source for 16-bit output.
pub struct Dither {
    state: u64,
}

impl Dither {
    pub fn new() -> Dither {
        Dither { state: 0x9E3779B97F4A7C15 }
    }
    fn uniform(&mut self) -> f64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn tpdf(&mut self) -> f64 {
        self.uniform() - self.uniform()
    }
}
