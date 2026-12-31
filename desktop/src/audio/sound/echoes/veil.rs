// SPDX-License-Identifier: GPL-3.0-or-later
//! More ways to dissolve the repeats of a delay, one of which takes the place
//! of the two clouds. All of them stand on allpasses, which take their time but
//! nothing of the level, so a loop that fades fades with them as well.
use super::*;
use crate::audio::exact::Exact;

/// The first leaves it to the character.
pub const BLURS: &[&str] = &[
    "As character",
    "Haze",
    "Droplets",
    "Coil",
    "Smoke",
    "Glimmer",
];
pub const HAZE: usize = 1;
pub const DROPLETS: usize = 2;
pub const COIL: usize = 3;
pub const SMOKE: usize = 4;
pub const GLIMMER: usize = 5;

/// Lengths of the lines in frames, at the rate of files like all that follow.
const HAZES: [usize; 4] = [691, 1123, 1847, 2659];
const DROPS: [usize; 4] = [2269, 3907, 6151, 9973];
const SMOKES: [usize; 4] = [487, 907, 1571, 2311];
/// The right side is so much later in each of them.
const ASIDE: [usize; 4] = [23, 37, 53, 71];
/// How far haze moves its lines, and how often in a second.
const WANDER: f32 = 14.;
const WANDERS: [f64; 4] = [0.23, 0.31, 0.19, 0.27];
/// Turns of smoke between the sides in a second.
const DRIFT: f64 = 0.11;
/// Stages of the coil, and the frames in each. Of its treble there is more than
/// one image, as in a real one.
const STAGES: usize = 48;
const STEP: usize = 4;
/// Length of the pieces that are played an octave higher.
const PIECE: usize = 2880;

/// One allpass of gain `g`, for both sides: `old` comes out of its line, and
/// what it returns goes in.
#[inline]
fn pass(y: &mut [f32; 2], old: [f32; 2], g: f32) -> [f32; 2] {
    [0, 1].map(|ch| {
        let put = flush(y[ch] - g * old[ch]);
        y[ch] = old[ch] + g * put;
        put
    })
}

/// Those lengths at the rate in use.
struct Sizes {
    haze: [usize; 4],
    drops: [usize; 4],
    smoke: [usize; 4],
    aside: [usize; 4],
    wander: f32,
    step: usize,
}
pub(super) struct Veil {
    lines: [Box<[[f32; 2]]>; 4],
    at: usize,
    /// The stages of the coil, one after the other.
    coil: Box<[[f32; 2]]>,
    /// How open one of the pieces an octave higher is, on each of its frames.
    piece: Box<[f32]>,
    sizes: Sizes,
    rate: Rate,
    /// The step in which it comes and goes.
    step: f32,
    dull: [f32; 2],
    /// How fast that follows, for a cut at 2600 Hz.
    part: f32,
    /// Frames of the song, for all that moves.
    frame: u64,
    /// The one in use, and how much of it is heard.
    kind: usize,
    share: f32,
    /// It has run before, so another kind has to come in softly.
    begun: bool,
}
impl Veil {
    pub fn new(rate: Rate) -> Self {
        let all = |n: [usize; 4]| n.map(|n| rate.of(n));
        let sizes = Sizes {
            haze: all(HAZES),
            drops: all(DROPS),
            smoke: all(SMOKES),
            aside: all(ASIDE),
            wander: WANDER * rate.times() as f32,
            step: rate.of(STEP),
        };
        let piece = rate.of(PIECE);
        let open = |place: usize| smooth(1. - (2. * place as f32 / piece as f32 - 1.).abs());
        Self {
            lines: DROPS.map(|n| vec![[0.; 2]; rate.of(n + 128)].into()),
            at: 0,
            coil: vec![[0.; 2]; sizes.step * STAGES].into(),
            piece: (0..piece).map(open).collect(),
            sizes,
            rate,
            step: 1. / (0.015 * rate.f32()),
            dull: [0.; 2],
            part: 1. - (-TAU * 2600. / rate.f32()).xexp(),
            frame: 0,
            kind: 0,
            share: 0.,
            begun: false,
        }
    }
    /// What moves does so with the song, so an export hears the same.
    pub fn seek(&mut self, frame: u64) {
        self.frame = frame;
    }
    /// `kind` as in `BLURS`, zero is none.
    #[inline]
    pub fn run(&mut self, x: [f32; 2], kind: usize) -> [f32; 2] {
        self.frame = self.frame.wrapping_add(1);
        let first = !std::mem::replace(&mut self.begun, true);
        if first && kind != 0 {
            (self.kind, self.share) = (kind, 1.);
        }
        if kind == 0 && self.share == 0. {
            return x;
        }
        let step = self.step;
        if self.share == 0. {
            self.kind = kind;
            self.lines.iter_mut().for_each(|l| l.fill([0.; 2]));
            self.coil.fill([0.; 2]);
            self.dull = [0.; 2];
        }
        self.share = if kind == self.kind {
            (self.share + step).min(1.)
        } else {
            (self.share - step).max(0.)
        };
        let y = match self.kind {
            HAZE => self.haze(x),
            DROPLETS => self.still(x, self.sizes.drops, 4, 0.5),
            COIL => self.coiled(x),
            SMOKE => self.smoke(x),
            _ => self.glimmer(x),
        };
        self.at = self.at.wrapping_add(1);
        let share = smooth(self.share);
        [0, 1].map(|ch| x[ch] + (y[ch] - x[ch]) * share)
    }
    /// A wave between -1 and 1, so many times a second.
    fn wave(&self, often: f64, from: f64) -> f32 {
        let turn = (self.frame as f64 * (often / self.rate.f64()) + from).fract();
        (TAU * turn as f32).xsin()
    }
    /// So many allpasses that stand still.
    #[inline]
    fn still(&mut self, x: [f32; 2], sizes: [usize; 4], count: usize, g: f32) -> [f32; 2] {
        let mut y = x;
        let aside = self.sizes.aside;
        for (i, line) in self.lines.iter_mut().take(count).enumerate() {
            let len = line.len();
            let now = self.at % len;
            let old = [0, 1].map(|ch| line[(now + len - sizes[i] - ch * aside[i]) % len][ch]);
            line[now] = pass(&mut y, old, g);
        }
        y
    }
    /// Allpasses whose lengths wander, each at a pace of its own.
    fn haze(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut y = x;
        let moved = [0, 1, 2, 3]
            .map(|i| [0., 0.25].map(|side| self.wave(WANDERS[i], side + i as f64 * 0.37) * self.sizes.wander));
        let Sizes { haze, aside, .. } = self.sizes;
        for (i, line) in self.lines.iter_mut().enumerate() {
            let len = line.len();
            let now = self.at % len;
            let old = [0, 1].map(|ch| {
                let late = haze[i] as f32 + moved[i][ch];
                let whole = late as usize;
                let read = |n: usize| line[(now + len - n - ch * aside[i]) % len][ch];
                // Through four frames, as two of them would take the treble.
                let [a, b, c, d] = [whole - 1, whole, whole + 1, whole + 2].map(read);
                let t = late - whole as f32;
                let (e, f) = ((c - a) * 0.5, (d - b) * 0.5);
                let (g, h) = (b - c, e + f);
                b + t * (e + t * (-3. * g - e - h + t * (2. * g + h)))
            });
            line[now] = pass(&mut y, old, 0.6);
        }
        // A line that gets shorter is played a trace louder than it was.
        y.map(|v| v * 0.995)
    }
    /// The bass takes longer through a coil than the middle.
    fn coiled(&mut self, x: [f32; 2]) -> [f32; 2] {
        let step = self.sizes.step;
        let now = self.at % step;
        let mut y = x;
        for (i, stage) in self.coil.chunks_exact_mut(step).enumerate() {
            // The sides are wound a little differently.
            let a = [0.72, if i % 4 == 0 { 0.64 } else { 0.72 }];
            let old = stage[now];
            for ch in 0..2 {
                let out = old[ch] - a[ch] * y[ch];
                stage[now][ch] = flush(y[ch] + a[ch] * out);
                y[ch] = out;
            }
        }
        y
    }
    /// A cloud that gets duller and drifts from side to side.
    fn smoke(&mut self, x: [f32; 2]) -> [f32; 2] {
        let y = self.still(x, self.sizes.smoke, 4, 0.66);
        // Turning the pair of sides around gains nothing.
        let (sin, cos) = (0.6 * self.wave(DRIFT, 0.)).xsin_cos();
        let y = [y[0] * cos - y[1] * sin, y[0] * sin + y[1] * cos];
        [0, 1].map(|ch| {
            self.dull[ch] = flush(self.dull[ch] + (y[ch] - self.dull[ch]) * self.part);
            y[ch] + (self.dull[ch] - y[ch]) * 0.6
        })
    }
    /// Part of it is played an octave higher, behind three allpasses.
    fn glimmer(&mut self, x: [f32; 2]) -> [f32; 2] {
        let piece = self.piece.len();
        let tape = &mut self.lines[3];
        let len = tape.len();
        let now = self.at % len;
        tape[now] = x;
        let up = [0, 1].map(|ch| {
            // Two heads that go twice as fast as the tape, one of them at its
            // loudest where the other goes back.
            let head = |half: usize| {
                let place = self.frame as usize + ch * piece / 4 + half * piece / 2;
                let place = place % piece;
                tape[(now + len - (piece - place)) % len][ch] * self.piece[place]
            };
            head(0) + head(1)
        });
        let mixed = [0, 1].map(|ch| 0.6 * x[ch] + 0.4 * up[ch]);
        self.still(mixed, self.sizes.haze, 3, 0.6)
    }
}
