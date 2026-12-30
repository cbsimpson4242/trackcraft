// SPDX-License-Identifier: GPL-3.0-or-later
//! Mixes made of sources that are known, to measure how well they are told
//! apart. All of it is synthesized here: drums from decaying tones and noise, a
//! bass line, a sung vowel with vibrato, glides and hissed consonants, and
//! chords of detuned oscillators.
use super::spectrum::Sound;
use crate::audio::exact::Exact;
use std::f64::consts::TAU;

/// Drums, bass, voice and chords, which is the order of the stems.
#[derive(Clone)]
pub struct Mix {
    pub name: &'static str,
    pub sources: [Sound; 4],
}
impl Mix {
    pub fn sum(&self) -> Sound {
        let mut out = vec![[0f32; 2]; self.sources[0].len()];
        self.sources
            .iter()
            .for_each(|s| super::spectrum::add(&mut out, s));
        out
    }
}
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as i32 as f64 / i32::MAX as f64
    }
}
fn key(n: f64) -> f64 {
    440. * ((n - 69.) / 12.).xexp2()
}
/// Beats a second of every mix.
const PACE: f64 = 1.9;

fn blank(rate: f64, seconds: f64) -> Sound {
    vec![[0.; 2]; (rate * seconds) as usize]
}
/// Add `f(seconds since then)` from a moment on, `pan` from -1 to 1.
fn put(out: &mut Sound, rate: f64, at: f64, long: f64, pan: f64, mut f: impl FnMut(f64) -> f64) {
    let first = (at * rate).round() as usize;
    for i in 0..(long * rate) as usize {
        let Some(y) = out.get_mut(first + i) else {
            return;
        };
        let x = f(i as f64 / rate);
        y[0] += (x * (1. - pan.max(0.))) as f32;
        y[1] += (x * (1. + pan.min(0.))) as f32;
    }
}
pub fn drums(rate: f64, seconds: f64) -> Sound {
    let mut out = blank(rate, seconds);
    let mut noise = Noise(11);
    let mut beat = 0;
    while beat as f64 / PACE < seconds {
        let at = beat as f64 / PACE;
        if beat % 4 != 3 {
            put(&mut out, rate, at, 0.4, 0., |t| {
                let turns = 50. * t + 110. / 42. * (1. - (-42. * t).xexp());
                let click = (-900. * t).xexp() * 0.25;
                0.62 * ((TAU * turns).xsin() + click) * (-13. * t).xexp()
            });
        }
        if beat % 2 == 1 {
            let mut last = 0.;
            put(&mut out, rate, at, 0.35, 0.05, |t| {
                let n = noise.next();
                let bright = n - 0.6 * last;
                last = n;
                let skin = (TAU * 186. * t).xsin() + 0.6 * (TAU * 331. * t).xsin();
                0.2 * skin * (-26. * t).xexp() + 0.24 * bright * (-17. * t).xexp()
            });
        }
        for half in 0..2 {
            let open = beat % 8 == 6 && half == 1;
            let fall = if open { 9. } else { 60. };
            let mut last = (0., 0.);
            let long = if open { 0.4 } else { 0.12 };
            put(
                &mut out,
                rate,
                at + half as f64 * 0.5 / PACE,
                long,
                0.35,
                |t| {
                    let n = noise.next();
                    let y = n - 2. * last.0 + last.1;
                    last = (n, last.0);
                    0.05 * y * (-fall * t).xexp()
                },
            );
        }
        beat += 1;
    }
    out
}
pub fn bass(rate: f64, seconds: f64) -> Sound {
    let mut out = blank(rate, seconds);
    let line = [33., 33., 40., 36., 29., 29., 36., 31.];
    let mut at = 0.;
    let mut i = 0;
    while at < seconds {
        let long = [1.5, 0.5, 1., 1.][i % 4] / PACE;
        let hz = key(line[i % 8]);
        put(&mut out, rate, at, long, 0., |t| {
            let count = (900. / hz) as usize;
            let tones = (1..=count).map(|k| {
                let k = k as f64;
                (TAU * hz * k * t).xsin() / k.xpowf(1.4) * (-t * k * 0.8).xexp()
            });
            let gate = (t / 0.006).min(1.) * ((long * 0.92 - t) / 0.02).clamp(0., 1.);
            0.3 * gate * tones.sum::<f64>()
        });
        at += long;
        i += 1;
    }
    out
}
/// Level of a vowel at a frequency, from its resonances.
fn vowel(which: usize, hz: f64) -> f64 {
    let forms = [
        [(730., 1.), (1090., 0.55), (2440., 0.22), (3400., 0.12)],
        [(300., 1.), (2290., 0.35), (3010., 0.3), (3700., 0.14)],
        [(570., 1.), (840., 0.6), (2410., 0.15), (3300., 0.1)],
        [(530., 1.), (1840., 0.45), (2480., 0.25), (3500., 0.12)],
    ][which % 4];
    let ring = |&(at, gain): &(f64, f64)| {
        let wide = 60. + at * 0.05;
        gain / (1. + ((hz - at) / wide).powi(2)).sqrt()
    };
    forms.iter().map(ring).sum::<f64>() * (1. + (200. / hz).powi(2)).recip().sqrt()
}
pub fn voice(rate: f64, seconds: f64) -> Sound {
    let mut out = blank(rate, seconds);
    let mut noise = Noise(5);
    let tune = [57., 60., 62., 64., 62., 60., 59., 55.];
    let (mut at, mut i) = (0.35, 0);
    let mut before = tune[0];
    while at < seconds {
        let long = [0.62, 0.9, 0.45, 1.3][i % 4] / PACE * 1.25;
        let to = tune[i % 8];
        let hiss = if i % 3 == 1 { 0.05 } else { 0.11 };
        // The consonant ends where the vowel begins.
        let mut last = (0., 0.);
        put(&mut out, rate, at - hiss, hiss + 0.015, 0., |t| {
            let n = noise.next();
            let y = n - 1.2 * last.0 + 0.5 * last.1;
            last = (n, y);
            let shape = (t / (hiss * 0.6)).min(1.) * ((hiss + 0.015 - t) / 0.02).clamp(0., 1.);
            0.045 * y * shape * shape
        });
        let mut turns = 0.;
        let from = before;
        put(&mut out, rate, at, long, 0., |t| {
            let come = 1. - (-t / 0.045).xexp();
            let shake = 0.45 * (TAU * 5.6 * t).xsin() * ((t - 0.12) / 0.2).clamp(0., 1.);
            let hz = key(from + (to - from) * come + shake + 0.12 * (TAU * 2.3 * t).xsin());
            turns += hz / rate;
            let count = (8500. / hz) as usize;
            let tones = (1..=count.min(48)).map(|k| {
                let k = k as f64;
                (TAU * turns * k).xsin() * vowel(i, hz * k) / k.xpowf(0.35)
            });
            let gate = (t / 0.03).min(1.) * ((long - t) / 0.06).clamp(0., 1.);
            0.13 * gate * tones.sum::<f64>()
        });
        before = to;
        at += long + if i % 4 == 3 { 0.7 } else { 0.13 };
        i += 1;
    }
    out
}
/// `wide` from 0, the same on both sides, to 1.
pub fn chords(rate: f64, seconds: f64, wide: f64) -> Sound {
    let mut out = blank(rate, seconds);
    let all = [
        [57., 60., 64., 69.],
        [57., 60., 65., 69.],
        [55., 60., 64., 67.],
        [55., 59., 62., 67.],
    ];
    let long = 4. / PACE;
    let mut bar = 0;
    while bar as f64 * long < seconds {
        for (n, note) in all[bar % 4].iter().enumerate() {
            for (side, detune) in [(-1., 0.06), (1., -0.06), (-0.4, 0.02), (0.4, -0.03)] {
                let hz = key(note + detune * if wide > 0. { 1. } else { 0.3 });
                let phase = (n * 7) as f64 * 0.13 + detune * 9.;
                put(&mut out, rate, bar as f64 * long, long, side * wide, |t| {
                    let count = (5000. / hz) as usize;
                    let tones = (1..=count.min(20)).map(|k| {
                        let k = k as f64;
                        (TAU * (hz * k * t + phase * k)).xsin() / k.xpowf(1.2)
                    });
                    let gate = (t / 0.02).min(1.) * ((long - t) / 0.05).clamp(0., 1.);
                    0.028 * gate * tones.sum::<f64>()
                });
            }
        }
        bar += 1;
    }
    out
}
/// Mixes of some seconds at a rate.
pub fn all(rate: f64, seconds: f64) -> Vec<Mix> {
    let none = || blank(rate, seconds);
    let (d, b) = (drums(rate, seconds), bass(rate, seconds));
    let v = voice(rate, seconds);
    let (w, m) = (chords(rate, seconds, 1.), chords(rate, seconds, 0.));
    let mix = |name, sources| Mix { name, sources };
    vec![
        mix(
            "full, wide chords",
            [d.clone(), b.clone(), v.clone(), w.clone()],
        ),
        mix("full, mono", [d.clone(), b.clone(), v.clone(), m]),
        mix("drums and bass", [d.clone(), b.clone(), none(), none()]),
        mix("voice and chords", [none(), none(), v.clone(), w.clone()]),
        mix("no voice", [d.clone(), b.clone(), none(), w.clone()]),
        mix("voice alone", [none(), none(), v, none()]),
        mix("drums alone", [d, none(), none(), none()]),
        mix("bass alone", [none(), b, none(), none()]),
        mix("chords alone", [none(), none(), none(), w]),
    ]
}
