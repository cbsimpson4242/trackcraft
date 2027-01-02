// SPDX-License-Identifier: GPL-3.0-or-later
//! How a recording is read between its frames, where it need not be as exactly
//! as can be: rounder, or with the steps and the few bits of early machines.
use super::{
    motion::Lens,
    sampler::{Reel, Tape},
};
use crate::audio::exact::Exact;

pub const TONES: &[&str] = &["Clean", "Soft", "Old digital", "Gritty"];
pub const CLEAN: usize = 0;
pub const SOFT: usize = 1;
const GRITTY: usize = 3;
/// What closes a cycle where it begins again.
pub const SEAMS: &[&str] = &["Crossfade", "Short fade", crate::lang::twice::IS_OPEN, "Bell"];

/// The filter for reading at a speed. A soft one leaves out the upper half of
/// what a clean one lets through.
pub fn lens(tone: usize, speed: f64) -> Lens {
    match tone {
        SOFT => Lens::new(speed.abs().max(1.) * 2.),
        _ => Lens::new(speed),
    }
}
/// Whether frames are held instead of joined.
pub fn steps(tone: usize) -> bool {
    tone > SOFT
}
/// The frame that is held at frame `i`.
pub fn held(tone: usize, i: i64) -> i64 {
    match tone {
        // Half as many of them.
        GRITTY => i - i.rem_euclid(2),
        _ => i,
    }
}
/// A frame with as many bits as it was kept in: twelve, or eight that are
/// finer where it is quiet.
pub fn coarse(tone: usize, x: [f32; 2]) -> [f32; 2] {
    const BEND: f32 = 255.;
    x.map(|x| {
        let x = x.clamp(-1., 1.);
        if tone != GRITTY {
            return (x * 2_048.).round() / 2_048.;
        }
        let all = BEND.xln_1p();
        let small = (BEND * x.abs()).xln_1p() / all;
        let small = (small * 127.).round() / 127.;
        ((small * all).xexp_m1() / BEND).copysign(x)
    })
}
/// Add frames of a tape that is not read cleanly.
pub fn play(tape: &mut Tape, tone: usize, x: &[f32], r: &Reel, speed: f64, out: &mut [[f32; 2]]) {
    let speed = speed.clamp(0., 256.);
    let lens = lens(tone, speed);
    for y in out {
        let f = match steps(tone) {
            true => coarse(tone, tape.frame(x, r, held(tone, tape.at.floor() as i64))),
            false => lens.gather(tape.at, |i| tape.frame(x, r, i)),
        };
        *y = [y[0] + f[0], y[1] + f[1]];
        tape.advance(r, speed);
    }
}
/// How much of a cycle itself is heard at a share of it, against the one that
/// follows, and how loud it is.
pub fn seam(kind: usize, phase: f64) -> (f32, f32) {
    const SHORT: f64 = 0.125;
    let rise = |t: f64| (0.5 - 0.5 * (std::f64::consts::PI * t).xcos()) as f32;
    match kind {
        0 => (rise(phase), 1.),
        1 => (rise((phase / SHORT).min(1.)), 1.),
        2 => (1., 1.),
        // As loud as the others on the whole.
        _ => (1., rise(2. * phase) * (8f32 / 3.).sqrt()),
    }
}
