// SPDX-License-Identifier: GPL-3.0-or-later
//! Modules of the third part: the tuner, the project's key, switches on the
//! front, a phase that all voices share, and settings that older modules have
//! gained.
use super::{super::engine::Board, *};
use crate::session::key::{Key, SCALES};

/// Highest and lowest number of a step.
const FAR: f32 = 128.;

/// A step of a scale in semitones from its root. The root is step zero, and
/// lower ones are below zero.
pub(in crate::audio::modular) fn degree(notes: u16, n: i32) -> i32 {
    let notes = if notes & 0xFFF == 0 {
        0xFFF
    } else {
        notes & 0xFFF
    };
    let count = notes.count_ones() as i32;
    let (octave, mut left) = (n.div_euclid(count), n.rem_euclid(count));
    let mut at = 0;
    loop {
        if notes & 1 << at != 0 {
            if left == 0 {
                return octave * 12 + at;
            }
            left -= 1;
        }
        at += 1;
    }
}
/// Root and notes for a module that may take those of the project. Every note
/// belongs to a project without a key.
fn chosen(tonal: bool, board: &Board, p: &[f32]) -> (f32, u16) {
    match (tonal, board.tonal) {
        (false, _) => (p[0], scale(p[1] as usize)),
        (true, Some(key)) => (key.root as f32, key.scale().steps),
        (true, None) => (0., 0xFFF),
    }
}
/// Root in octaves, number of the scale from one, and whether it is a minor
/// one. All of them are zero without a key.
fn told(key: Option<Key>) -> (f32, f32, f32) {
    let Some(key) = key else {
        return (0., 0., 0.);
    };
    let steps = SCALES[key.scale as usize % SCALES.len()].steps;
    let minor = steps & 1 << 3 != 0 && steps & 1 << 4 == 0;
    (key.root as f32 / 12., key.scale as f32 + 1., gate(minor))
}

/// What the track plays, kept within full scale. Turned off, it is not even
/// looked at.
#[inline(always)]
pub(super) fn clipped(way: f32, x: f32) -> f32 {
    if way < 1.5 {
        return x.clamp(-1., 1.);
    }
    // As it is up to half of full scale, then ever flatter.
    let size = x.abs();
    if size <= 0.5 {
        x
    } else {
        (0.5 + 0.5 * tanh(2. * size - 1.)).copysign(x)
    }
}

/// The waves that a Sub has beyond its first three.
#[inline(always)]
pub(super) fn lower(wave: u8, t: f32, step: f32, saw: &dsp::Wave) -> f32 {
    match wave {
        1 => saw.read(t),
        // A quarter of the cycle is up.
        2 => saw.read(fract(t + 0.75)) - saw.read(t),
        _ => {
            // A square that has lost its edges: three odd partials, each as
            // long as there is room for it.
            const PARTIALS: [(f32, f32); 4] = [(1., 1.), (3., 0.22), (5., 0.06), (7., 0.015)];
            PARTIALS
                .iter()
                .filter(|(n, _)| n * step < 0.45)
                .map(|(n, a)| a * dsp::sin(fract(t * n)))
                .sum()
        }
    }
}

/// Models of an envelope.
const LINEAR: f32 = 1.;
const EXPONENTIAL: f32 = 2.;
const ANALOGUE: f32 = 3.;
/// How far a capacitor is charged in the time of an attack, and how far it is
/// emptied in that of a decay, as powers of e.
const CHARGE: f64 = 1.5;
pub(super) const EMPTY: f32 = 5.;
/// Bends of the way up and the way down.
pub(super) fn bends(model: f32, own: [f32; 2]) -> [f32; 2] {
    match model {
        LINEAR => [0.; 2],
        // The same number of decibels in the same time.
        EXPONENTIAL => [-1., 1.],
        ANALOGUE => [CHARGE as f32 / 6., EMPTY / 6.],
        _ => own,
    }
}
/// Time and bend of a way up that begins at some level. A capacitor charges by
/// the same curve wherever it starts, so it is there sooner.
pub(super) fn charge(model: f32, from: f64, frames: f32, bend: f32) -> (f32, f32) {
    if model != ANALOGUE || from <= 0. {
        return (frames, bend);
    }
    let goal = 1. / (1. - (-CHARGE).xexp());
    let rest = ((goal - from.min(1.)) / (goal - 1.)).xln() / CHARGE;
    (frames * rest as f32, bend * rest as f32)
}

/// Where an oscillator is in its cycle when a voice begins. The lines of a
/// unison are `by` apart from each other already.
pub(super) fn launch(c: &mut Cell, io: &Io, way: f32, from: f32, seed: u64, step: f32) {
    if c.n[3] != 0 {
        return;
    }
    c.n[3] = 1;
    let frame = io.now.moment(io.a);
    let more = match way as u8 {
        0 => 0.,
        1 => (random(seed, frame) as f64 + 1.) / 2.,
        // As if it had been running since the song began.
        _ => (io.now.at(io.a) * io.now.times() * step as f64).fract(),
    };
    c.phase = (c.phase + from as f64 + more).rem_euclid(1.);
}

impl Work<'_> {
    pub(super) fn third(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        match self.kind {
            Kind::Sixteen => return self.sixteen(io, out),
            Kind::Fizz => return self.rough(io, out, rough::Model::Fizz),
            Kind::Grit => return self.rough(io, out, rough::Model::Grit),
            Kind::Ripple => return self.rough(io, out, rough::Model::Ripple),
            Kind::Tuner => {
                let Space::Tuner(t) = &mut *self.space else {
                    return;
                };
                let times = io.now.times() as usize;
                for i in r {
                    let sum = x[0][0][i] + x[0][io.chans - 1][i];
                    t.hear(sum * 0.5, times, p[1]);
                    let (pitch, cents, found) = t.tell(p[0]);
                    for ch in 0..io.chans {
                        out[ch][i] = x[0][ch][i];
                    }
                    (out[2][i], out[4][i], out[6][i]) = (pitch, cents, found);
                }
                return;
            }
            _ => {}
        }
        let c = &mut self.cells[io.slot];
        let blink = (io.rate * 0.001).max(1.) as i32;
        match self.kind {
            Kind::ScaleSteps => {
                let (root, notes) = chosen(self.tonal, io.board, p);
                let range = p[3];
                for i in r {
                    let v = x[0][0][i];
                    let n = match p[2] as u8 {
                        0 => dsp::floor(v * range).clamp(0., range - 1.),
                        1 => dsp::floor((v + 1.) * 0.5 * range).clamp(0., range - 1.),
                        _ => v.clamp(-FAR, FAR).round(),
                    };
                    let n = (n + p[4]).clamp(-FAR, FAR);
                    if c.moved([n, root, notes as f32]) {
                        let new = (degree(notes, n as i32) as f32 + root) / 12.;
                        if c.attack && new != c.level {
                            c.n[0] = blink;
                        }
                        (c.level, c.attack) = (new, true);
                    }
                    out[0][i] = c.level + p[5] + x[1][0][i];
                    out[2][i] = n;
                    out[4][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::RootKey => {
                let key = io.board.tonal;
                let (root, number, minor) = told(key);
                let notes = key.map_or(0xFFF, |k| k.scale().steps);
                let base = (root * 12.).round() as i32;
                if c.attack && (c.hold[0], c.hold[1]) != (root, number) {
                    c.n[0] = blink;
                }
                (c.hold, c.attack) = ([root, number], true);
                for i in r {
                    out[0][i] = root + p[0];
                    out[2][i] = number;
                    out[4][i] = minor;
                    let note = (x[0][0][i] * 12.).round() as i32 - base;
                    out[6][i] = gate(notes & 1 << note.rem_euclid(12) != 0);
                    out[8][i] = gate(c.n[0] > 0);
                    c.n[0] = (c.n[0] - 1).max(0);
                }
            }
            Kind::ToggleIn => {
                for i in r {
                    if c.opened(x[0][0][i]) {
                        c.n[0] ^= 1;
                    }
                    let on = (p[0] > 0.) != (c.n[0] == 1);
                    out[0][i] = gate(on);
                    out[2][i] = gate(!on);
                }
            }
            Kind::ToggleOut => {
                for i in r {
                    out[0][i] = gate(x[0][0][i] > GATE);
                }
            }
            // One phase for everybody.
            _ => {
                for i in r {
                    let at = match p[0] as u8 {
                        0 => io.now.beat(i),
                        1 => io.now.bars(i),
                        _ => io.now.at(i) * io.now.times() / io.rate as f64,
                    };
                    let turns = at * p[1] as f64;
                    let turns = if p[3] == 1. { -turns } else { turns };
                    let t = turns + (p[2] + x[0][0][i]) as f64;
                    let cycle = t.floor();
                    let t = fract((t - cycle) as f32);
                    let t = if p[3] == 2. {
                        // Up on even cycles and down on odd ones.
                        let odd = cycle.rem_euclid(2.) != 0.;
                        let t = if odd { 1. - t } else { t };
                        t.min(1. - f32::EPSILON / 2.)
                    } else {
                        t
                    };
                    out[0][i] = t;
                    out[2][i] = gate((turns.rem_euclid(1.)) < 0.5);
                    out[4][i] = (cycle.rem_euclid(1024.)) as f32;
                }
            }
        }
    }
}
