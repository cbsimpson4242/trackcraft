// SPDX-License-Identifier: GPL-3.0-or-later
//! Claps, rimshots, cowbells, toms, hats and cymbals after other circuits than
//! the first ones: ringing filters and split bands on one side, and sines that
//! bend each other on the other.
//!
//! Sines only bend each other as far as their side tones stay below half the
//! sample rate, so the bright ones do not fold back however high they are tuned.
use super::*;

/// Where these begin in `NAMES`.
pub const FIRST: usize = 27;
pub const TWO_BAND_CLAP: usize = 27;
pub const FM_CLAP: usize = 28;
pub const RING_RIM: usize = 29;
pub const FM_RIM: usize = 30;
pub const STRUCK_BELL: usize = 31;
pub const FM_BELL: usize = 32;
pub const BRIDGE_TOM: usize = 33;
pub const FM_TOM: usize = 34;
pub const RINGING_CLOSED: usize = 35;
pub const RINGING_OPEN: usize = 36;
pub const FM_CLOSED: usize = 37;
pub const FM_OPEN: usize = 38;
pub const SPLIT_CYMBAL: usize = 39;
pub const FM_CYMBAL: usize = 40;
#[rustfmt::skip]
pub const NEW: [Model; 14] = [
    model(0., 280., 2.10, [("Spikes", 45.), ("Bite", 45.), ("Room", 45.), ("Drive", 10.), ("Tone", 45.), ("Width", 50.)]),
    model(930., 240., 1.20, [("Hands", 35.), ("Spacing", 45.), ("Index", 55.), ("Drive", 10.), ("Grain", 55.), ("Room", 45.)]),
    model(455., 55., 1.45, [("Interval", 55.), ("Ring", 60.), ("Click", 40.), ("Drive", 20.), ("Tone", 50.), OFF]),
    model(410., 60., 1.38, [("Index", 50.), ("Ratio", 45.), ("Index time", 35.), ("Drive", 15.), ("Body", 40.), ("Click", 35.)]),
    model(562., 380., 1.43, [("Interval", 50.), ("Overtones", 45.), ("Strike", 40.), ("Drive", 20.), ("Tone", 60.), ("Damping", 45.)]),
    model(587., 300., 1.08, [("Index", 45.), ("Interval", 50.), ("Ratio", 35.), ("Drive", 5.), ("Strike", 35.), ("Width", 30.)]),
    model(110., 500., 1.24, [("Bend", 35.), ("Noise", 30.), ("Strike", 40.), ("Drive", 10.), ("Tone", 55.), OFF]),
    model(110., 420., 1.25, [("Bend", 45.), ("Index", 45.), ("Ratio", 35.), ("Drive", 10.), ("Index time", 30.), ("Skin", 25.)]),
    model(5_200., 65., 1.00, [("Ring", 50.), ("Tone", 50.), ("Spacing", 50.), ("Width", 35.), ("Strike", 40.), ("Drive", 0.)]),
    model(5_200., 700., 1.00, [("Ring", 55.), ("Tone", 45.), ("Spacing", 50.), ("Width", 45.), ("Strike", 35.), ("Drive", 0.)]),
    model(540., 60., 1.00, [("Index", 55.), ("Ratio", 50.), ("Tone", 50.), ("Width", 35.), ("Noise", 25.), ("Drive", 0.)]),
    model(540., 600., 1.00, [("Index", 60.), ("Ratio", 50.), ("Tone", 45.), ("Width", 45.), ("Noise", 20.), ("Drive", 0.)]),
    model(300., 1_900., 1.11, [("Low band", 50.), ("Tone", 50.), ("High length", 45.), ("Width", 50.), ("Strike", 40.), ("Density", 50.)]),
    model(310., 1_900., 1.00, [("Index", 55.), ("Ratio", 50.), ("Wash", 30.), ("Width", 50.), ("Strike", 35.), ("Shimmer", 35.)]),
];

/// Pitches of the ringing hats, and of the sines that carry and that bend those
/// of the other ones, as ratios.
const RODS: [f32; 5] = [1., 1.187, 1.439, 1.712, 2.053];
const HAT: [[f32; 2]; 3] = [[9.21, 5.33], [13.07, 7.69], [17.73, 3.91]];
const CYMBAL: [[f32; 2]; 2] = [[11.31, 6.71], [17.93, 9.13]];

/// How far one sine may bend another in turns, so that no side tone of more
/// than a thousandth lies beyond half the sample rate. Both pitches are shares
/// of that rate. A higher rate than that of files leaves no more room, or the
/// same stroke would be brighter there.
pub(super) fn depth(wish: f32, carrier: f32, by: f32, rate: Rate) -> f32 {
    let (carrier, by) = (carrier * rate.room(), by * rate.room());
    // Of this side tone upwards nothing may be left.
    let nth = (0.5 - carrier) / by.max(1e-6);
    let most = 0.34 * (nth - 2.).max(0.).xpowf(1.22);
    wish.min(most / std::f32::consts::TAU)
}
/// Metal of sines and metal that rings: neither starts in step.
pub(super) fn loose(model: usize) -> bool {
    matches!(model, FM_CLOSED | FM_OPEN | SPLIT_CYMBAL | FM_CYMBAL)
}
/// Seconds that it sounds beyond its decay.
pub(super) fn more(model: usize) -> f32 {
    match model {
        TWO_BAND_CLAP => 0.06,
        FM_CLAP => 0.125,
        _ => 0.,
    }
}
pub(super) fn falls(s: &Strike, long: f32, rate: Rate) -> [f32; 4] {
    let k = s.knobs;
    match s.model {
        TWO_BAND_CLAP => [long, 1., 1., 1.],
        FM_CLAP => [long, 1., 1., 1.],
        RING_RIM => [long, rate.ms(3.), 1., 1.],
        FM_RIM => [long, rate.ms(between(3., 80., k[2])), rate.ms(3.), long * 0.8],
        STRUCK_BELL => [rate.ms(4.), 1., 1., 1.],
        FM_BELL => [long, long * 0.45, rate.ms(5.), 1.],
        BRIDGE_TOM => [long * 0.6, rate.ms(4.), 1., 1.],
        FM_TOM => [
            long,
            rate.ms(between(20., 300., k[0])),
            rate.ms(between(10., 500., k[4])),
            rate.ms(20.),
        ],
        RINGING_CLOSED | RINGING_OPEN => [long, rate.ms(7.), 1., 1.],
        FM_CLOSED | FM_OPEN => [long, long * 0.7, rate.ms(6.), 1.],
        SPLIT_CYMBAL => [long, long * lerp(0.12, 0.9, k[2]), rate.ms(9.), 1.],
        _ => [long, long * 0.6, rate.ms(7.), long * 0.8],
    }
}

impl Hit {
    pub(super) fn look_new(&mut self, s: &Strike, hz: f32, long: f32, lift: f32) {
        let (k, rate) = (s.knobs, self.rate);
        let up = |low: f32, high: f32, t: f32| (between(low, high, t) * lift).clamp(20., 19_000.);
        // What is below stays behind when a hit gets brighter, and where that is
        // most of the sound it may not go as far.
        let less = |low: f32, high: f32, t: f32| {
            (between(low, high, t) * lift.xpowf(0.25)).clamp(20., 15_000.)
        };
        let t = self.at as f32 / rate.f32();
        let [one, two] = &mut self.filter;
        let m = &mut self.modes;
        match self.model {
            TWO_BAND_CLAP => {
                let low = up(550., 1_900., k[4]) * self.ratio;
                one.tune(2, low.min(9_000.), 0.55);
                two.tune(2, (low * 2.45).min(17_000.), 0.45);
            }
            FM_CLAP => one.tune(3, 350., 0.),
            RING_RIM => one.tune(2, up(500., 5_000., k[4]) * self.ratio.min(3.), 0.15),
            FM_RIM => one.tune(3, 90., 0.),
            STRUCK_BELL => {
                let ratios = [1., lerp(1.33, 1.62, k[0]), 2.31, 3.02, 4.43];
                for (i, (m, r)) in m.iter_mut().zip(ratios).enumerate() {
                    let damp = match i {
                        0 | 1 => 1.,
                        _ => lerp(1., 0.2, k[5]),
                    };
                    m.tune(hz * r, long * damp);
                }
                one.tune(0, up(900., 16_000., k[4]), 0.);
            }
            FM_BELL => one.tune(3, 200., 0.),
            BRIDGE_TOM => {
                let bend = 1. + k[0] * 0.7 * (-t / 0.035).xexp();
                m[0].tune(hz * bend, long);
                m[1].tune(hz * 2.03 * bend, long * 0.3);
                one.tune(0, up(300., 9_000., k[4]), 0.);
                two.tune(0, (420. * lift * self.ratio).min(9_000.), 0.);
            }
            FM_TOM => one.tune(0, up(2_000., 9_000., 0.5), 0.),
            RINGING_CLOSED | RINGING_OPEN => {
                let apart = lerp(0.35, 1.35, k[2]);
                let ring = rate.ms(between(1.5, 45., k[0]));
                for (m, r) in m.iter_mut().zip(RODS) {
                    m.tune(hz * r.xpowf(apart), ring);
                }
                one.tune(3, less(2_500., 11_000., k[1]), 0.1);
            }
            FM_CLOSED | FM_OPEN => one.tune(3, less(2_000., 10_000., k[2]), 0.1),
            SPLIT_CYMBAL => {
                let low = less(1_800., 5_500., k[1]);
                one.tune(2, low, 0.3);
                two.tune(3, (low * 2.1).min(15_000.), 0.05);
            }
            _ => one.tune(3, 700., 0.),
        }
    }
    /// A sine that others bend by so many turns.
    #[inline(always)]
    fn bent(&self, i: usize, by: f32) -> f32 {
        read(&tables().sine, self.phase[i].wrapping_add(turns(by)))
    }
    #[inline(always)]
    fn go(&mut self, i: usize, share: f32) {
        self.phase[i] = self.phase[i].wrapping_add(step(share));
    }
    pub(super) fn render_new(
        &mut self,
        s: &Strike,
        share: f32,
        out: &mut [[f32; 2]],
        side: &mut [[f32; 2]],
    ) {
        let (k, at, wide) = (s.knobs, self.at, self.push);
        let rate = self.rate;
        let push = |i: usize| pushed(at + i as u64, wide);
        let ends = |out: &mut [[f32; 2]], d: f32| {
            out.iter_mut().for_each(|y| *y = y.map(|x| drive(x, d)));
        };
        match self.model {
            TWO_BAND_CLAP => {
                // One capacitor is charged three times and runs down in between.
                // What is left after the last time is the room.
                let gap = rate.ms(lerp(5., 16., k[0]));
                for (i, y) in out.iter_mut().enumerate() {
                    let t = (at + i as u64) as f32;
                    let spike = match t < gap * 3. {
                        true => 1. - (t % gap) / gap * 0.92,
                        false => 0.08 * (1. - (t - gap * 3.) / rate.ms(6.)).max(0.),
                    };
                    let room = match t < gap * 2. {
                        true => 0.,
                        false => self.fall[0].next() * lerp(0.08, 0.7, k[2]),
                    };
                    let (l, r) = (self.noise.white(), self.noise.white_too());
                    let level = spike + room;
                    *y = [l * level, lerp(l, r, k[5]) * level];
                }
                side.copy_from_slice(out);
                self.filter[0].run(out);
                self.filter[1].run(side);
                for (y, high) in out.iter_mut().zip(side) {
                    let mix = |a: f32, b: f32| a * (1.3 - 0.7 * k[1]) + b * k[1] * 1.6;
                    *y = [mix(y[0], high[0]), mix(y[1], high[1])];
                }
                ends(out, k[3]);
            }
            FM_CLAP => {
                let hands = 2. + (k[0] * 4.).round();
                let gap = rate.ms(lerp(4., 20., k[1]));
                let open = rate.of(12) as f32;
                for (i, y) in out.iter_mut().enumerate() {
                    let t = (at + i as u64) as f32;
                    let hand = (t / gap).floor().min(hands - 1.);
                    let since = t - hand * gap;
                    let burst = (since / open).min(1.) * (-since / rate.ms(3.)).xexp();
                    let tail = match hand >= hands - 1. {
                        true => self.fall[0].next() * lerp(0.1, 0.9, k[5]),
                        false => 0.,
                    };
                    // Noise moves the sine that bends the other one, so that no
                    // two hands are alike.
                    let drawn = self.noise.draw();
                    let grain = self.held.next(drawn) * k[4] * 0.5;
                    let index = k[2] * lerp(0.25, 0.7, burst.max(tail));
                    let by = self.bent(1, grain) * index;
                    let x = self.bent(0, by);
                    self.go(0, share);
                    self.go(1, share * 1.73);
                    *y = [x * (burst + tail); 2];
                }
                self.filter[0].run(out);
                ends(out, k[3]);
            }
            RING_RIM => {
                let t = tables();
                let shares = [share, share * lerp(1.35, 3.4, k[0])];
                // With half of their harmonics, as two multiplied reach twice
                // as far.
                let saws = shares.map(|x| t.saw.at(level(x * 2. * rate.room())));
                for (y, hit) in out.iter_mut().zip(side.iter_mut()) {
                    let [a, b] = from_fn(|i| pulse(saws[i], self.phase[i]));
                    self.go(0, shares[0]);
                    self.go(1, shares[1]);
                    let x = lerp((a + b) * 0.5, a * b * 1.2, k[1]) * self.fall[0].next();
                    *y = [x; 2];
                    let click = self.noise.white() * self.fall[1].next();
                    *hit = [click * k[2]; 2];
                }
                self.filter[0].run(out);
                for (y, hit) in out.iter_mut().zip(side) {
                    *y = [drive((y[0] + hit[0] * 0.6) * 1.4, k[3]); 2];
                }
            }
            FM_RIM => {
                let ratio = between(1.41, 6.13, k[1]);
                let most = depth(k[0] * 0.9, share, share * ratio, rate);
                for y in out.iter_mut() {
                    let by = self.bent(1, 0.) * most * self.fall[1].next();
                    let x = self.bent(0, by) * self.fall[0].next();
                    let body = self.bent(2, 0.) * self.fall[3].next() * k[4];
                    self.go(0, share);
                    self.go(1, share * ratio);
                    self.go(2, share * 0.497);
                    let click = self.noise.white() * self.fall[2].next() * k[5] * 0.7;
                    *y = [x * (1. - 0.4 * k[4]) + body * 0.8 + click; 2];
                }
                self.filter[0].run(out);
                ends(out, k[3]);
            }
            STRUCK_BELL => {
                for (i, y) in out.iter_mut().enumerate() {
                    let hit = self.noise.white() * self.fall[0].next() * k[2];
                    let p = push(i) + hit * rate.step(0.03);
                    let [a, b, c, d, e] = from_fn(|i| self.modes[i].next(p));
                    let over = (c * 0.7 + d * 0.5 + e * 0.4) * k[1];
                    *y = [drive((a * 0.7 + b * 0.8 + over + hit * 0.25) * 0.7, k[3]); 2];
                }
                self.filter[0].run(out);
            }
            FM_BELL => {
                let two = share * lerp(1.31, 1.63, k[1]);
                let ratio = between(1.5, 7.07, k[2]);
                let wish = k[0] * 0.5;
                let most = [share, two].map(|c| depth(wish, c, share * ratio, rate));
                for y in out.iter_mut() {
                    let bend = self.bent(2, 0.) * self.fall[1].next();
                    let level = self.fall[0].next();
                    let a = self.bent(0, bend * most[0]) * level * 0.6;
                    let b = self.bent(1, bend * most[1]) * level * 0.55;
                    self.go(0, share);
                    self.go(1, two);
                    self.go(2, share * ratio);
                    let tick = self.noise.white() * self.fall[2].next() * k[4] * 0.7;
                    let lean = k[5] * 0.7;
                    *y = [
                        a * (1. + lean) + b * (1. - lean) + tick,
                        a * (1. - lean) + b * (1. + lean) + tick,
                    ];
                }
                self.filter[0].run(out);
                ends(out, k[3]);
            }
            BRIDGE_TOM => {
                // Both draw from the noise in turn, so that blocks do not matter.
                for (tick, y) in out.iter_mut().zip(side.iter_mut()) {
                    *y = [self.noise.white() * self.fall[0].next(); 2];
                    *tick = [self.noise.white_too() * self.fall[1].next() * k[2] * 0.12; 2];
                }
                self.filter[1].run(side);
                for (i, (y, air)) in out.iter_mut().zip(side).enumerate() {
                    let p = push(i);
                    let body = self.modes[0].next(p) + self.modes[1].next(p) * k[2] * 0.5;
                    let knock = p * wide as f32 * 0.3 * k[2];
                    *y = [body + knock + y[0] + air[0] * k[1] * 1.8; 2];
                }
                self.filter[0].run(out);
                ends(out, k[3]);
            }
            FM_TOM => {
                let amount = (k[0] * 2.2).xexp2() - 1.;
                let ratio = between(0.5, 5.2, k[2]);
                for y in out.iter_mut() {
                    let now = share * (1. + amount * self.fall[1].next());
                    let wish = k[1] * k[1] * 1.4 * self.fall[2].next();
                    let by = self.bent(1, 0.) * depth(wish, now, now * ratio, rate);
                    let x = self.bent(0, by) * self.fall[0].next();
                    self.go(0, now);
                    self.go(1, now * ratio);
                    let skin = self.noise.next(-0.4) * self.fall[3].next() * k[5] * 0.6;
                    *y = [x + skin; 2];
                }
                self.filter[0].run(out);
                ends(out, k[3]);
            }
            RINGING_CLOSED | RINGING_OPEN => {
                // As loud however long the rods ring.
                let ring = rate.ms(between(1.5, 45., k[0]));
                let even = (13.8f32 / ring).sqrt() * 0.29;
                for y in out.iter_mut() {
                    // `even` goes by how many frames they ring.
                    let (drawn, other) = (self.noise.draw(), self.noise.white_too());
                    let hiss = self.noise.hiss(drawn);
                    let hit = self.fall[0].next() + self.fall[1].next() * k[4] * 1.2;
                    let x = drawn * hit;
                    let mut sides = [0f32; 2];
                    for (i, m) in self.modes.iter_mut().enumerate() {
                        let z = m.next(x) * even;
                        let lean = if i % 2 == 0 { k[3] } else { -k[3] } * 0.8;
                        sides[0] += z * (1. - lean);
                        sides[1] += z * (1. + lean);
                    }
                    let air = (1. - k[0]) * hit * 0.08;
                    *y = [
                        sides[0] + hiss * air,
                        sides[1] + lerp(hiss, other, k[3]) * air,
                    ];
                }
                self.filter[0].run(out);
                ends(out, k[5]);
            }
            FM_CLOSED | FM_OPEN | FM_CYMBAL => {
                let hat = self.model != FM_CYMBAL;
                let pairs: &[[f32; 2]] = if hat { &HAT } else { &CYMBAL };
                let bent = lerp(0.8, 1.25, k[1]);
                let wish = k[0] * 0.55;
                // Tuned beyond hearing, a pair goes quiet instead of folding.
                let parts: [(f32, f32, f32, f32); 3] = from_fn(|i| {
                    let Some([carrier, by]) = pairs.get(i) else {
                        return Default::default();
                    };
                    let (c, m) = (share * carrier, share * by * bent);
                    let loud = ((0.46 - c * rate.room()) / 0.04).clamp(0., 1.);
                    (c, m, depth(wish, c, m, rate), loud)
                });
                // A little apart in pitch they beat.
                let beat = if hat { 0. } else { k[5] * 0.0035 };
                for y in out.iter_mut() {
                    let level = self.fall[0].next();
                    let index = self.fall[1].next();
                    let mut sides = [0f32; 2];
                    for (i, (c, m, most, loud)) in parts.iter().enumerate().take(pairs.len()) {
                        let by = self.bent(i + 3, 0.) * most * index;
                        let z = self.bent(i, by) * loud * 0.29;
                        self.go(i, *c);
                        self.go(i + 3, *m);
                        let lean = if i % 2 == 0 { k[3] } else { -k[3] } * 0.8;
                        sides[0] += z * (1. - lean);
                        sides[1] += z * (1. + lean);
                    }
                    if !hat {
                        let z = self.bent(2, 0.) * 0.2 * k[5] * parts[0].3;
                        self.go(2, parts[0].0 * (1. + beat));
                        sides = sides.map(|x| x + z);
                    }
                    let (a, b) = (self.noise.white(), self.noise.white_too());
                    let hiss = [a, lerp(a, b, k[3])];
                    let tick = self.fall[2].next();
                    let (wash, tick) = match hat {
                        true => (level * k[4] * 0.6, tick * k[4]),
                        false => (self.fall[3].next() * k[2] * 0.6, tick * k[4]),
                    };
                    for ((y, z), h) in y.iter_mut().zip(sides).zip(hiss) {
                        *y = z * level + h * (wash + tick * 0.7) * 0.58;
                    }
                }
                self.filter[0].run(out);
                if hat {
                    ends(out, k[5]);
                }
            }
            SPLIT_CYMBAL => {
                self.bank(k[3], out);
                side.copy_from_slice(out);
                self.filter[0].run(out);
                self.filter[1].run(side);
                for (y, high) in out.iter_mut().zip(side) {
                    let (low, short) = (self.fall[0].next(), self.fall[1].next());
                    let tick = self.fall[2].next() * k[4] * 0.8;
                    for (y, h) in y.iter_mut().zip(high) {
                        let deep = *y * (low * 1.6 * k[0] + tick);
                        *y = deep + *h * (short * (1.2 - 0.5 * k[0]) + low * 0.15 + tick);
                    }
                }
            }
            _ => {}
        }
    }
}
