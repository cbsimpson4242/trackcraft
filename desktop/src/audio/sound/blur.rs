// SPDX-License-Identifier: GPL-3.0-or-later
//! Smears a sound without a clear echo: six short allpasses after each other,
//! then four short combs that feed each other. Every line of the right side is
//! a little longer than the one of the left, so what was in the middle spreads.
use super::{
    even::Dull,
    kit::{pole64, Tape},
    *,
};

pub(super) const SPECS: &[Spec] = &[
    lin("Mix", 0., 1., 0.5, Percent),
    log("Size", 2., 150., 30., Ms),
    lin("Density", 0., 1., 0.7, Percent),
    lin("Feedback", 0., 0.92, 0.35, Percent),
    lin("Damping", 0., 1., 0.3, Percent),
    lin("Width", 0., 1.5, 1., Percent),
    lin("Output", -24., 12., 0., Db),
];
const STAGES: usize = 6;
const COMBS: usize = 4;
const LINES: usize = STAGES + COMBS;
/// Shares of the size, none a simple fraction of another.
const SHARES: [f64; LINES] = [
    0.113, 0.191, 0.071, 0.233, 0.149, 0.293, 0.431, 0.613, 0.787, 1.,
];
/// The longest line in frames.
fn longest(rate: Rate) -> usize {
    (0.150 * 1.04 * rate.f32()) as usize + 8
}

pub(super) struct Blur {
    lines: Vec<Tape>,
    /// Wanted and present length of each line, for both sides.
    aim: [[f64; 2]; LINES],
    now: [[f64; 2]; LINES],
    dull: [[f32; 2]; COMBS],
    sized: f32,
    fresh: bool,
    rate: Rate,
    glide: f64,
    damping: f32,
    damp: Dull,
}
impl Blur {
    pub fn new(rate: Rate) -> Self {
        let line = |s: &f64| Tape::new((longest(rate) as f64 * s) as usize + 16);
        Self {
            lines: SHARES.iter().map(line).collect(),
            aim: [[3.; 2]; LINES],
            now: [[3.; 2]; LINES],
            dull: [[0.; 2]; COMBS],
            sized: 0.,
            fresh: true,
            rate,
            glide: pole64(rate, 70.),
            damping: 0.,
            damp: Dull::kept(0., rate),
        }
    }
    /// One frame through the network, as loud as it came in.
    fn pass(&mut self, mut x: [f32; 2], density: f32, back: f32, damping: f32) -> [f32; 2] {
        let glide = self.glide;
        for (now, aim) in self.now.iter_mut().zip(&self.aim) {
            for (now, aim) in now.iter_mut().zip(aim) {
                if now != aim {
                    *now += (aim - *now) * glide;
                    if (aim - *now).abs() < 1e-3 {
                        // Whole frames, which are read as they are.
                        *now = *aim;
                    }
                }
            }
        }
        let g = 0.3 + 0.42 * density;
        let (stages, combs) = self.lines.split_at_mut(STAGES);
        for (line, late) in stages.iter_mut().zip(&self.now) {
            let old = [0, 1].map(|ch| line.far(late[ch], ch));
            let put = [0, 1].map(|ch| x[ch] - g * old[ch]);
            line.write(put);
            x = [0, 1].map(|ch| old[ch] + g * put[ch]);
        }
        if self.damping != damping {
            self.damping = damping;
            self.damp = Dull::kept(0.8 * damping, self.rate);
        }
        let mut y = [[0f32; 2]; COMBS];
        let mut soft = [[0f32; 2]; COMBS];
        for (i, line) in combs.iter().enumerate() {
            for ch in 0..2 {
                y[i][ch] = line.far(self.now[STAGES + i][ch], ch);
                soft[i][ch] = self.damp.next(&mut self.dull[i][ch], y[i][ch]);
            }
        }
        // Each comb hears all of them, turned so that nothing is gained.
        let [a, b, c, d] = soft;
        let turned = [0, 1].map(|ch| {
            let (s, t) = (a[ch] + b[ch], c[ch] + d[ch]);
            let (u, v) = (a[ch] - b[ch], c[ch] - d[ch]);
            [s + t, u + v, s - t, u - v]
        });
        let mut out = x;
        for (i, line) in combs.iter_mut().enumerate() {
            // Two of them change sides on the way round.
            let from = |ch: usize| if i % 2 == 1 { 1 - ch } else { ch };
            line.write([0, 1].map(|ch| (x[ch] + turned[from(ch)][i] * back) * 0.5));
            let sign = if i % 2 == 1 { -1. } else { 1. };
            out[0] += y[i][0] * sign;
            out[1] += y[i][1] * sign;
        }
        let level = 1. / (1. + 1. / (1. - back * back)).sqrt();
        out.map(|v| v * level)
    }
}
impl Device for Blur {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        if self.sized != p[1] {
            self.sized = p[1];
            let frames = p[1] as f64 * self.rate.f64() / 1000.;
            for (aim, share) in self.aim.iter_mut().zip(SHARES) {
                *aim = [0.97, 1.03].map(|side| (frames * share * side).round().max(3.));
            }
        }
        if self.fresh {
            (self.now, self.fresh) = (self.aim, false);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let y = self.pass([f[0], f[1]], p.get(2, i), p.get(3, i), p.get(4, i));
            let gain = p.amp(6, i);
            let side = (y[0] - y[1]) * 0.5 * p.get(5, i);
            let middle = (y[0] + y[1]) * 0.5;
            f[0] = (middle + side) * gain;
            f[1] = (middle - side) * gain;
        }
    }
}
/// Level of what comes back for a click, in decibels under its loudest part,
/// and how many seconds that takes to pass.
pub(super) fn trail(p: &[f32], points: usize, rate: Rate) -> (Vec<f32>, f32) {
    let mut b = Blur::new(rate);
    let tick = Tick {
        sources: [0.; 8],
        frame: 0,
        origin: 0.,
        bar: [0., 4.],
        bpm: 120.,
        snap: true,
        jumped: true,
        rate,
    };
    b.tick(p, &tick);
    // The time after which the combs are forty decibels down.
    let round = p[1] * 0.71 / 1000.;
    let rounds = 2. / -(p[3].max(0.05)).xlog10();
    let seconds = (p[1] / 1000. * 1.4 + round * rounds).min(2.);
    let frames = ((seconds * rate.f32()) as usize).max(points);
    let mut tops = vec![0f32; points];
    for i in 0..frames {
        let x = if i == 0 { [1.; 2] } else { [0.; 2] };
        let y = b.pass(x, p[2], p[3], p[4]);
        let top = &mut tops[i * points / frames];
        *top = top.max(y[0].abs()).max(y[1].abs());
    }
    let most = tops.iter().fold(1e-9f32, |a, v| a.max(*v));
    let db = |v: f32| (20. * (v / most).max(1e-4).xlog10()).max(-72.);
    (tops.into_iter().map(db).collect(), seconds)
}
