// SPDX-License-Identifier: GPL-3.0-or-later
//! Drums for effects and hard music, which came after the other two rounds.
use super::*;
use crate::audio::exact::Exact;

/// Where these begin in `NAMES`.
pub const FIRST: usize = flavours::FIRST + flavours::NEW.len();
pub const FOLD_KICK: usize = FIRST;
#[rustfmt::skip]
pub const NEW: [Model; 1] = [
    model(48., 520., 1.27, [("Sweep", 50.), ("Fold", 50.), ("Fold time", 40.), ("Drive", 20.), ("Rumble", 35.), ("Grit", 25.)]),
];
/// Turns that a full fold bends the wave by at its start, which is a little
/// over three times around the sine.
const FOLDS: f32 = 1.6;
/// What is left of the fold when it has opened: a sine of a sine that is only
/// rounder than one.
const REST: f32 = 0.14;

pub(super) fn falls(s: &Strike, long: f32, rate: Rate) -> [f32; 4] {
    [
        long,
        rate.ms(70.),
        rate.ms(between(15., 600., s.knobs[2])),
        rate.ms(14.),
    ]
}

impl Hit {
    pub(super) fn look_heavy(&mut self, lift: f32) {
        // Both the grit and what moves the rumble are noise behind a filter.
        let [one, two] = &mut self.filter;
        one.tune(0, (5_500. * lift).clamp(20., 19_000.), 0.);
        two.tune(0, 90., 0.);
    }
    pub(super) fn render_heavy(
        &mut self,
        s: &Strike,
        share: f32,
        out: &mut [[f32; 2]],
        side: &mut [[f32; 2]],
    ) {
        let (k, at, rate) = (s.knobs, self.at, self.rate);
        let sine = &tables().sine;
        let amount = (k[0] * 5.5).xexp2() - 1.;
        // `out` holds the slow noise until it is written over.
        for (y, hit) in out.iter_mut().zip(side.iter_mut()) {
            let hiss = self.noise.white();
            *hit = [hiss * self.fall[3].next(); 2];
            *y = [hiss; 2];
        }
        self.filter[0].run(side);
        self.filter[1].run(out);
        for (i, (y, hit)) in out.iter_mut().zip(side).enumerate() {
            let slow = y[0];
            let add = share * (1. + amount * self.fall[1].next());
            let x = read(sine, self.phase[0]);
            // The wave goes through a sine that it is too large for, and so is
            // folded back again and again. The higher its pitch, the less, as
            // each fold is a harmonic.
            let wish = REST + FOLDS * k[1] * self.fall[2].next();
            let bent = read(sine, turns(x * flavours::depth(wish, 0., add)));
            let x = lerp(x, bent, (k[1] * 4.).min(1.));
            // The tone goes on underneath after the stroke, pushed about by
            // slow noise, and swells while the stroke fades.
            let t = (at + i as u64) as f32 / rate.f32();
            let swell = 1. - (-t / 0.09).xexp();
            let low = read(sine, self.phase[1].wrapping_add(turns(slow * k[4] * 2.5)));
            self.phase[0] = self.phase[0].wrapping_add(step(add));
            self.phase[1] = self.phase[1].wrapping_add(step(share));
            let level = self.fall[0].next();
            let body = x * level * (1. - 0.3 * k[4] * swell) + low * level * swell * k[4] * 0.6;
            let grit = hit[0] * k[5] * (0.6 + 1.2 * x.abs());
            *y = [drive(body + grit, k[3]); 2];
        }
    }
}
