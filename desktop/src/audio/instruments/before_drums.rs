// SPDX-License-Identifier: GPL-3.0-or-later
//! Pads as earlier builds played them, line by line. Whatever a project of
//! theirs can hold has to sound the same to the last bit.
use super::*;
use crate::audio::instruments::dsp::FS;
use crate::audio::instruments::voices::still;
use crate::audio::instruments::{Kind, Patch};

#[derive(Clone)]
struct Old {
    pad: usize,
    seed: u32,
    at: u64,
    pitch: f32,
    phase: [u32; 6],
    noise: Noise,
    decay: [Decay; 3],
    /// Falling pitch.
    sweep: f32,
    filter: Filter,
    tape: Tape,
    level: f32,
    pressure: f32,
}
impl Old {
    fn frames(ms: f32) -> f32 {
        ms * FS / 1000.
    }
    /// A pulse without its harmonics above hearing.
    #[inline(always)]
    fn pulse(table: &[f32; SIZE + 1], phase: u32) -> f32 {
        read(table, phase) - read(table, phase.wrapping_add(1 << 31))
    }
}
impl Voice for Old {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        let pad = s.layer as usize % PADS;
        let x = &set.pads[pad];
        let c = x.knobs[2];
        let long = Self::frames(x.decay.max(5.));
        // How fast each part of the sound falls.
        let decay = match x.engine {
            2 => [long, Self::frames(8.), 1.],
            3 => [long * lerp(0.2, 1., c), long, Self::frames(4.)],
            4 | 8 => [long, Self::frames(6.), long * 0.5],
            5 => [long, Self::frames(9.), 1.],
            6 => [long, Self::frames(18.), 1.],
            7 => [long, Self::frames(20.), 1.],
            9 => [long, long * 0.5, Self::frames(6.)],
            _ => [long; 3],
        };
        let mut tape = Tape::default();
        if x.engine == SAMPLE {
            let all = set.wave(&p.waves, pad, 0).map_or(0, |w| w.len() / 2);
            tape.at = (all as f32 * x.start.min(0.99)).floor() as f64;
        }
        Self {
            pad,
            seed: s.seed,
            at: 0,
            pitch: s.key as f32,
            // Struck metal never starts in step.
            phase: from_fn(|i| {
                if matches!(x.engine, 4 | 8) {
                    hash(s.seed, i as u32)
                } else {
                    0
                }
            }),
            noise: Noise::new(s.seed),
            decay: decay.map(Decay::new),
            sweep: 1.,
            filter: Filter::default(),
            tape,
            level: lerp(1., s.velocity, x.velocity),
            pressure: 1.,
        }
    }
    fn look(&mut self, set: &Set, _: &Program, m: &Mods) {
        let x = &set.pads[self.pad];
        let [a, b, ..] = x.knobs;
        self.pitch = m.pitch - m.key as f32 + x.tune;
        self.pressure = 1. + m.pressure;
        let bright = m.timbre * 2.;
        let up = |low: f32, high: f32, t: f32| low * (high / low).xpowf(t) * bright.xexp2();
        let (mode, cutoff, resonance) = match x.engine {
            SAMPLE => (
                0,
                if a >= 0.5 {
                    20_000.
                } else {
                    up(200., 20_000., a * 2.)
                },
                0.,
            ),
            3 => (3, up(400., 6_000., b), 0.1),
            4 => (3, up(3_000., 12_000., b), 0.15),
            5 => (2, up(600., 2_600., b), 0.35),
            6 => (0, up(300., 6_000., 0.5), 0.),
            7 => (2, up(500., 5_000., b), 0.3),
            8 => (3, up(1_500., 9_000., b), 0.1),
            _ => (0, 20_000., 0.),
        };
        self.filter.tune(mode, cutoff, resonance, 0.);
        let time = match x.engine {
            2 => lerp(8., 90., b),
            6 => lerp(10., 160., b),
            9 => 10.,
            _ => 1.,
        };
        self.sweep *= (-(TICK as f32) / Self::frames(time)).xexp();
    }
    fn render(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]]) {
        let x = &set.pads[self.pad];
        let [a, b, c, d] = x.knobs;
        let t = tables();
        let hertz = |f: f32| f / FS * (self.pitch / 12.).xexp2();
        let drive = |x: f32, d: f32| {
            if d > 0. {
                soften(x * (1. + d * 8.)) / (1. + d * 8.).sqrt()
            } else {
                x
            }
        };
        match x.engine {
            SAMPLE => {
                if let Some(wave) = set.wave(&p.waves, self.pad, 0) {
                    let reel = Reel {
                        start: 0,
                        end: wave.len() as u64 / 2,
                        repeat: None,
                        fade: 0,
                    };
                    let speed = (self.pitch as f64 / 12.).xexp2();
                    self.tape.play(wave, &reel, speed, out);
                }
                self.filter.run(out);
                for y in out.iter_mut() {
                    let fall = if x.decay >= WHOLE {
                        1.
                    } else {
                        self.decay[0].next()
                    };
                    *y = y.map(|x| drive(x, b) * fall);
                }
            }
            2 | 6 => {
                let (root, octaves) = if x.engine == 2 {
                    (49., a * 5.)
                } else {
                    (98., a * 2.)
                };
                let add = step(hertz(root) * (octaves * self.sweep).xexp2());
                let mut side = [[0f32; 2]; TICK];
                let side = &mut side[..out.len()];
                for y in side.iter_mut() {
                    let hit = self.noise.white() * self.decay[1].next();
                    *y = [hit * c * 0.8; 2];
                }
                self.filter.run(side);
                for (y, hit) in out.iter_mut().zip(side) {
                    let tone = read(&t.sine, self.phase[0]) * self.decay[0].next();
                    self.phase[0] = self.phase[0].wrapping_add(add);
                    let z = drive(tone * 0.95 + hit[0], d) * 0.95;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            3 => {
                let adds = [185., 330.].map(|f| step(hertz(f) * (0.6 * self.sweep).xexp2()));
                let mut side = [[0f32; 2]; TICK];
                let side = &mut side[..out.len()];
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.decay[1].next(); 2];
                }
                self.filter.run(side);
                for (y, snap) in out.iter_mut().zip(side) {
                    let body = read(&t.sine, self.phase[0]) + 0.6 * read(&t.sine, self.phase[1]);
                    for (p, add) in self.phase.iter_mut().zip(adds) {
                        *p = p.wrapping_add(add);
                    }
                    let body = body * self.decay[0].next() * (1. - 0.6 * a) * 0.7;
                    let z = drive(body + snap[0] * a * 1.1, d) * 0.9;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            4 | 8 => {
                let root = if x.engine == 4 { 540. } else { 330. };
                let shares: [f32; 6] =
                    from_fn(|i| hertz(root * lerp(1., METAL[i], 0.6 + 0.8 * d.max(0.5))));
                let steps = shares.map(step);
                let saws = shares.map(|s| t.saw.at(level(s)));
                let long = x.engine == 8;
                for y in out.iter_mut() {
                    let mut metal = [0f32; 2];
                    for i in 0..6 {
                        let z = Self::pulse(saws[i], self.phase[i]);
                        self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                        // Partials lean to both sides.
                        let side = if i % 2 == 0 { d } else { -d } * 0.5;
                        metal[0] += z * (1. - side);
                        metal[1] += z * (1. + side);
                    }
                    let hiss = self.noise.white();
                    let fall = self.decay[0].next();
                    let tick = self.decay[1].next() * c;
                    let air = if long { self.decay[2].next() * c } else { 0. };
                    *y = metal.map(|m| {
                        let z = lerp(hiss, m * 0.3, a);
                        z * fall * (1. - 0.3 * air) + hiss * (tick + air * fall) * 0.6
                    });
                }
                self.filter.run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| x * 0.9));
            }
            5 => {
                // A few hands, then the room.
                let gap = Self::frames(lerp(4., 18., a));
                for (i, y) in out.iter_mut().enumerate() {
                    let at = (self.at + i as u64) as f32;
                    let hand = (at / gap).floor();
                    let burst = if hand < 3. {
                        (-(at - hand * gap) / Self::frames(2.5)).xexp()
                    } else {
                        0.
                    };
                    let tail = if at >= 3. * gap {
                        self.decay[0].next() * lerp(0.35, 1., c)
                    } else {
                        0.
                    };
                    let level = burst + tail;
                    let (l, r) = (self.noise.white(), self.noise.white());
                    *y = [l * level, lerp(l, r, d) * level];
                }
                self.filter.run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| x * 1.6));
            }
            7 => {
                let shares = [560., 560. * lerp(1.25, 1.7, a)].map(hertz);
                let steps = shares.map(step);
                let saws = shares.map(|s| t.saw.at(level(s)));
                for y in out.iter_mut() {
                    let mut z = 0.;
                    for i in 0..2 {
                        z += Self::pulse(saws[i], self.phase[i]);
                        self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                    }
                    let level = self.decay[0].next() * lerp(1., 0.45, c) + self.decay[1].next() * c;
                    *y = [z * level * 0.6; 2];
                }
                self.filter.run(out);
                out.iter_mut()
                    .for_each(|y| *y = y.map(|x| drive(x * 1.2, d) * 0.8));
            }
            9 => {
                let root = hertz(820.) * (0.4 * self.sweep).xexp2();
                let steps = [step(root), step(root * lerp(1.3, 3.2, a))];
                for y in out.iter_mut() {
                    let low = read(&t.sine, self.phase[0]) * self.decay[0].next();
                    let high = read(&t.sine, self.phase[1]) * self.decay[1].next() * b;
                    let hit = self.noise.next(0.5) * self.decay[2].next() * c;
                    for (p, add) in self.phase.iter_mut().zip(steps) {
                        *p = p.wrapping_add(add);
                    }
                    let z = drive(low * 0.7 + high * 0.5 + hit * 0.6, d) * 0.9;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            CLASSIC => {
                let fall = classic_decay(x.key) / x.stretch();
                for (i, y) in out.iter_mut().enumerate() {
                    let i = self.at + i as u64;
                    let level = (-fall * (i as f32 / FS)).xexp() * 0.7;
                    let z = classic(x.key, i, Rate::FILE) * level;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            _ => {}
        }
        let level = self.level * self.pressure;
        for y in out.iter_mut() {
            *y = [y[0] * level * x.gain[0], y[1] * level * x.gain[1]];
        }
        self.at += out.len() as u64;
    }
}

fn draw(n: &mut Noise) -> f32 {
    n.white() * 0.5 + 0.5
}
#[test]
fn pads_of_earlier_builds_sound_the_same_to_the_bit() {
    let mut n = Noise::new(78);
    let wave: Vec<f32> = (0..20_000).map(|_| n.white() * 0.5).collect();
    for round in 0..40 {
        let mut patch = Patch::new(Kind::Drums);
        for pad in 0..PADS {
            for (i, p) in PAD.iter().enumerate().take(FIRST) {
                patch.put(place(pad, i), p.plain(draw(&mut n)));
            }
            patch.put(place(pad, 0), (pad % ENGINES.len()) as f32);
            patch.pad_mut(pad).sample = Some(0);
        }
        let text = serde_json::to_string(&patch).unwrap();
        for new in [".model", ".e\"", ".f\"", ".accent", ".mute", ".solo"] {
            assert!(!text.contains(new), "{new}");
        }
        assert_eq!(serde_json::from_str::<Patch>(&text).unwrap(), patch);
        let waves = vec![Wave::Memory(wave.clone().into())];
        let p = Program::new(&patch, waves, round, 120).unwrap();
        let super::super::Set::Drums(set) = &p.set else {
            unreachable!()
        };
        for pad in 0..PADS {
            let velocity = draw(&mut n);
            let key = set.base.saturating_add(pad as u8).min(127);
            let start = Start {
                place: [0, 1],
                key,
                channel: 0,
                layer: pad as u16,
                part: 0,
                hushed: 0.,
                tag: 0,
                velocity,
                seed: round,
                time: 0,
                beats: None,
                from: key as f32,
                glide: 0.,
                alone: true,
                curves: still(),
                carry: Default::default(),
                wheels: [0.; 5],
                left: 1,
            };
            let set = &**set;
            let (mut x, mut y) = (Old::new(set, &p, &start), Sound::new(set, &p, &start));
            for tick in 0..300 {
                let mods = Mods {
                    pitch: key as f32 + draw(&mut n) * 0.2,
                    pressure: 0.3,
                    timbre: -0.2,
                    velocity,
                    key,
                };
                x.look(set, &p, &mods);
                y.look(set, &p, &mods);
                let mut out = [[[0f32; 2]; TICK]; 2];
                let cut = (draw(&mut n) * TICK as f32) as usize;
                let [a, b] = &mut out;
                for part in [0..cut, cut..TICK] {
                    x.render(set, &p, &mut a[part.clone()]);
                    y.render(set, &p, &mut b[part]);
                }
                let bits = |x: &[[f32; 2]; TICK]| x.map(|y| y.map(f32::to_bits));
                assert_eq!(bits(&out[0]), bits(&out[1]), "pad {pad} tick {tick}");
            }
        }
    }
}
