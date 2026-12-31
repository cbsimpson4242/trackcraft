// SPDX-License-Identifier: GPL-3.0-or-later
//! The Sample module where it does more than play once or go round: gated, with
//! a loop that begins behind the start and blends into itself, or with many
//! recordings laid over the keys.
use super::*;

/// The part of a recording that a voice plays.
struct Cut<'a> {
    s: &'a Sample,
    /// Where it starts, where it comes back to and where it ends.
    start: f64,
    back: f64,
    end: f64,
    /// Frames in which the end of the loop blends into its beginning.
    fade: f64,
    /// 0 plays once, 1 goes round and 2 back and forth.
    way: u8,
    /// Octaves away from the pitch that it was recorded at, for middle C.
    root: f32,
    sides: [f32; 2],
}
impl<'a> Cut<'a> {
    fn of(s: &'a Sample, zone: usize, p: &[f32], shift: f32) -> Self {
        let zone = s.zones().and_then(|m| Some((m, m.zones.get(zone)?)));
        let mut out = Self {
            s,
            start: 0.,
            back: 0.,
            end: s.frames() as f64,
            fade: 0.,
            way: p[5] as u8,
            root: if p[7] == 0. { (p[0] - 60.) / 12. } else { 0. },
            sides: [1.; 2],
        };
        let mut whole = (0., out.end);
        let mut own = None;
        if let Some((many, z)) = zone {
            out.s = &many.sounds[z.sample as usize];
            let all = out.s.frames() as f64;
            whole = ((z.start as f64).min(all - 1.), (z.end as f64).min(all));
            whole.1 = whole.1.max(whole.0 + 1.);
            if p[7] == 0. {
                out.root = (z.root as f32 - 60.) / 12. - z.cents as f32 / 1200.;
            }
            out.sides = z.side();
            // A loop of its own, unless the module has one for all of them.
            own = z.repeat.filter(|_| out.way == 0 && !z.once);
            if own.is_some() {
                out.way = 1 + u8::from(z.bounce);
            }
        }
        let size = whole.1 - whole.0;
        let place = |x: f32| whole.0 + x.clamp(0., 1.) as f64 * size;
        out.end = place(p[4]).max(whole.0 + 1.);
        out.start = place(p[3] + shift).min(out.end - 1.);
        out.back = place(p[9]).max(out.start).min(out.end - 1.);
        if let Some((a, b)) = own {
            out.end = (b as f64).clamp(whole.0 + 1., whole.1);
            out.back = (a as f64).clamp(whole.0, out.end - 1.);
            out.start = out.start.min(out.end - 1.);
        }
        let room = out.end - out.back;
        out.fade = if out.way == 1 {
            let fade = (p[10] as f64 * room).floor();
            if fade >= 1. {
                fade.min(room - 1.)
            } else {
                0.
            }
        } else {
            0.
        };
        out
    }
    fn read(&self, at: f64, ch: usize) -> f32 {
        let whole = dsp::floor64(at);
        let (at, part) = (whole as i64, (at - whole) as f32);
        let [a, b, d, e] = [-1, 0, 1, 2].map(|k| self.s.at(at + k, ch));
        hermite(a, b, d, e, part)
    }
}

/// The settings are Root key, Tune, Fine, Start, End, Loop, Level, Keys, Gated,
/// Loop from and Crossfade.
pub(super) fn play(io: &Io, out: &mut [Buf], p: &[f32], c: &mut Cell, s: &Sample) {
    let x = io.x;
    let gated = p[8] > 0.;
    let fall = io.now.rate.keep(0.95);
    let mut last = None;
    for i in io.a..io.b {
        let shift = x[2][0][i];
        let was = c.gate;
        if c.opened(x[0][0][i]) {
            // The last sound fades under the new one.
            c.hold = c.svf[0];
            if let Some(many) = s.zones() {
                let key = (60. + x[1][0][i] * 12.).round().clamp(0., 127.) as u8;
                let velocity = (io.lane.velocity * 127.).round().clamp(1., 127.) as u8;
                c.n[2] = match many.pick(key, velocity, io.lane.random) {
                    Some(zone) => zone as i32,
                    None => -1,
                };
            }
            (c.attack, c.n[0], c.n[1], c.n[3]) = (c.n[2] >= 0, 1, 1, 0);
            c.phase = f64::NAN;
        } else if gated && was && !c.gate && c.attack {
            c.hold = c.svf[0];
            c.attack = false;
        }
        let at = (c.n[2], shift);
        if last.as_ref().is_none_or(|(l, _)| *l != at) {
            last = Some((at, Cut::of(s, c.n[2].max(0) as usize, p, shift)));
        }
        let cut = &last.as_ref().expect("made above").1;
        if c.phase.is_nan() {
            c.phase = cut.start;
        }
        let gain = cut.s.scale() * p[6];
        let left = if cut.way == 0 {
            ((cut.end - c.phase) as f32 / 64.).clamp(0., 1.)
        } else {
            1.
        };
        // How far the beginning of the loop has taken over from its end.
        let into = c.phase - cut.back;
        let blend = (c.n[3] == 1 && into < cut.fade).then(|| (into / cut.fade) as f32);
        for ch in 0..io.chans {
            let y = if c.attack {
                let mut y = cut.read(c.phase, ch);
                if let Some(t) = blend {
                    let old = cut.read(cut.end - cut.fade + into, ch);
                    y = old + (y - old) * t;
                }
                y * left * gain * cut.sides[ch]
            } else {
                0.
            };
            c.hold[ch] = flush(c.hold[ch] * fall);
            let y = y + c.hold[ch];
            c.svf[0][ch] = y;
            out[ch][i] = y * x[3][ch][i];
        }
        if c.attack {
            let tune = p[1] / 12. + p[2] / 1200. - cut.root;
            let rate = cut.s.rate as f32 / io.rate;
            c.phase += (rate * exp2(x[1][0][i] + tune)) as f64 * c.n[0] as f64;
            let turn = cut.end - cut.fade;
            match cut.way {
                0 => c.attack = c.phase < cut.end,
                1 if c.phase >= turn => {
                    c.phase = cut.back + (c.phase - turn) % (turn - cut.back);
                    c.n[3] = 1;
                }
                2 if c.phase >= cut.end => {
                    c.n[0] = -1;
                    c.phase = (2. * cut.end - c.phase).clamp(cut.back, cut.end);
                }
                2 if c.n[0] < 0 && c.phase < cut.back => {
                    c.n[0] = 1;
                    c.phase = (2. * cut.back - c.phase).clamp(cut.back, cut.end);
                }
                _ => {}
            }
        }
        out[2][i] = gate(c.n[1] == 1 && !c.attack);
    }
}
