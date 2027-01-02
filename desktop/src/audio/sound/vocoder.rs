// SPDX-License-Identifier: GPL-3.0-or-later
//! Vocoder: the level of the input in each of up to forty bands shapes the
//! same bands of a carrier, an oscillator here or the sidechain key. Bands
//! run side by side, four to a vector register.
use super::{
    even::{Dull, Grain},
    kit::{choice, Dice},
    *,
};

pub const MOST: usize = 40;
pub(super) const CARRIERS: &[&str] = &["Saw", "Pulse", "Noise", "Sidechain"];
pub(super) const SPECS: &[Spec] = &[
    MIX,
    lin("Bands", 8., MOST as f32, 20., Number).fixed(),
    pick("Carrier", CARRIERS, 0),
    lin("Note", 24., 84., 45., Key),
    pick("Key track", &["Off", "Last note", "Chord"], 0),
    log("Attack", 0.5, 100., 4., Ms),
    log("Release", 5., 1000., 40., Ms),
    lin("Formant", -12., 12., 0., Semitones),
    log("Bandwidth", 0.25, 3., 1., Percent),
    lin("Unvoiced", 0., 1., 0.3, Percent),
    log("Lowest", 50., 400., 100., Hz),
    log("Highest", 2000., 16000., 9000., Hz),
    lin("Output", -24., 24., 6., Db),
];
/// Centre of band `i`, evenly spread by pitch.
pub fn centre(p: &[f32], i: usize) -> f32 {
    let n = count(p) as f32;
    p[10] * (p[11] / p[10]).xpowf(i as f32 / (n - 1.))
}
pub fn count(p: &[f32]) -> usize {
    (p[1].round() as usize).clamp(8, MOST)
}

type Row = [f32; MOST];
/// A band-pass of the fourth order for every band.
struct Rows {
    a: [Row; 3],
    k: Row,
    state: [[Row; 2]; 2],
}
impl Rows {
    fn new() -> Self {
        Self {
            a: [[0.; MOST]; 3],
            k: [1.; MOST],
            state: [[[0.; MOST]; 2]; 2],
        }
    }
    fn tune(&mut self, rate: f32, i: usize, hz: f32, q: f32) {
        let g = (std::f32::consts::PI * hz.min(rate * 0.45) / rate).xtan();
        let k = 1. / q;
        let a = 1. / (1. + g * (g + k));
        self.a[0][i] = a;
        self.a[1][i] = g * a;
        self.a[2][i] = g * g * a;
        self.k[i] = k;
    }
    #[inline]
    fn run(&mut self, x: &Row) -> Row {
        let mut v = *x;
        let [a1, a2, a3] = &self.a;
        for [s1, s2] in &mut self.state {
            for i in 0..MOST {
                let v3 = v[i] - s2[i];
                let v1 = a1[i] * s1[i] + a2[i] * v3;
                let v2 = s2[i] + a2[i] * s1[i] + a3[i] * v3;
                s1[i] = 2. * v1 - s1[i];
                s2[i] = 2. * v2 - s2[i];
                v[i] = v1 * self.k[i];
            }
        }
        v
    }
    fn rest(&mut self) {
        for s in self.state.iter_mut().flatten().flatten() {
            *s = flush(*s);
        }
    }
}

const VOICES: usize = 6;
pub(super) struct Vocoder {
    bands: usize,
    listen: Rows,
    speak: [Rows; 2],
    level: Row,
    phase: [f32; VOICES],
    step: [f32; VOICES],
    voices: usize,
    dice: Dice,
    grain: Grain,
    /// Treble and bass of the input, to tell hiss from voice.
    parts: [f32; 3],
    last: [f32; 4],
}
impl Vocoder {
    pub fn new(p: &[f32]) -> Self {
        Self {
            bands: count(p),
            listen: Rows::new(),
            speak: [Rows::new(), Rows::new()],
            level: [0.; MOST],
            phase: [0., 0.37, 0.71, 0.13, 0.53, 0.89],
            step: [0.; VOICES],
            voices: 1,
            dice: Dice::new(31),
            grain: Grain::NEW,
            parts: [0.; 3],
            last: [f32::NAN; 4],
        }
    }
}
/// Rounds the corner of a saw or pulse over one step, so it does not alias.
#[inline]
fn corner(phase: f32, step: f32) -> f32 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        t * t + t + t + 1.
    } else {
        0.
    }
}
impl Device for Vocoder {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let now = [p[7], p[8], p[10], p[11]];
        if now == self.last {
            return;
        }
        self.last = now;
        // Neighbours meet three decibels down at a bandwidth of one.
        let ratio = (p[11] / p[10]).xpowf(1. / (self.bands - 1) as f32);
        let q = 1.1 / (ratio.sqrt() - 1. / ratio.sqrt()) / p[8];
        let shift = (p[7] / 12.).xexp2();
        let rate = t.rate.f32();
        for i in 0..self.bands {
            let hz = centre(p, i);
            self.listen.tune(rate, i, hz, q);
            self.speak.iter_mut().for_each(|s| s.tune(rate, i, hz * shift, q));
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let q = p.to;
        let carrier = choice(q[2]);
        let keys = cue.keys();
        let hz = |key: f32| 440. * ((key - 69.) / 12.).xexp2() / p.rate.f32();
        self.voices = match choice(q[4]) {
            1 if keys.last > 0 => {
                self.step[0] = hz(keys.last as f32);
                1
            }
            2 if keys.count > 0 => {
                let n = keys.count.min(VOICES);
                for (step, key) in self.step.iter_mut().zip(&keys.held[..n]) {
                    *step = hz(*key as f32);
                }
                n
            }
            _ => {
                self.step[0] = hz(q[3]);
                1
            }
        };
        let (attack, release) = (pole(p.rate, q[5]), pole(p.rate, q[6]));
        let (slow, loud, fold) = (p.rate.ease(0.002), p.rate.noise(), p.rate.fold());
        let part = Dull::new(0.41, p.rate);
        let n = self.bands;
        let scale = 1. / (self.voices as f32).sqrt();
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let x = (f[0] + f[1]) * 0.5;
            // More above four kilohertz than below: hiss, not voice.
            let high = x - part.next(&mut self.parts[0], x);
            self.parts[1] += (high * high - self.parts[1]) * slow;
            self.parts[2] += (x * x - self.parts[2]) * slow;
            let hiss = (2.5 * self.parts[1] / (self.parts[2] + 1e-9) - 0.6).clamp(0., 1.);
            let hiss = hiss * p.get(9, i);

            let noise = self.grain.next(fold, || self.dice.roll()) * loud;
            let mut own = 0.;
            for v in 0..self.voices {
                let step = self.step[v];
                self.phase[v] = (self.phase[v] + step).fract();
                let t = self.phase[v];
                own += match carrier {
                    0 => 2. * t - 1. - corner(t, step),
                    1 => {
                        let half = (t + 0.7).fract();
                        let up = if t < 0.3 { 1. } else { -1. };
                        up + corner(t, step) - corner(half, step) + 0.4
                    }
                    _ => 0.,
                };
            }
            let own = own * scale * 0.7;
            let source = match carrier {
                2 => [noise; 2],
                3 => cue.key(i).map(|k| k + (noise * 0.4 - k) * hiss),
                _ => [own + (noise - own) * hiss; 2],
            };
            let heard = self.listen.run(&[x; MOST]);
            for b in 0..n {
                let v = heard[b].abs();
                let rate = if v > self.level[b] { attack } else { release };
                self.level[b] += (v - self.level[b]) * rate;
            }
            let output = p.amp(12, i) * 5.;
            for ch in 0..2 {
                let mut fed = [0f32; MOST];
                for b in 0..n {
                    fed[b] = source[ch] * self.level[b];
                }
                let y = self.speak[ch].run(&fed);
                f[ch] = y[..n].iter().sum::<f32>() * output;
            }
        }
        self.listen.rest();
        self.speak.iter_mut().for_each(Rows::rest);
        for v in self.level.iter_mut().chain(&mut self.parts) {
            *v = flush(*v);
        }
    }
}
