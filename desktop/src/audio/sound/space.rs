// SPDX-License-Identifier: GPL-3.0-or-later
//! Algorithmic reverb. Early reflections come straight from the input, the
//! tail from sixteen delay lines that feed each other through a matrix which
//! loses nothing. All decay lies in the filter of each line, set from its
//! length, so the decay time holds at any size. Slow movement of the lines
//! keeps the tail from ringing.
use super::{
    kit::{on, Cell},
    rooms::{Back, Late, Room},
    rounds::{Trip, Trips},
    *,
};

const LINES: usize = 16;
/// Line lengths in frames at full size and at the rate of files, as all here, primes spread evenly by ratio.
pub(super) const LENGTHS: [f32; LINES] = [
    1433., 1559., 1693., 1831., 1987., 2153., 2333., 2531., 2741., 2971., 3221., 3491., 3779.,
    4099., 4441., 4813.,
];
/// Diffusers before the lines, for each side.
const DIFFUSERS: [[usize; 4]; 2] = [[229, 347, 503, 683], [241, 331, 523, 661]];
/// Early reflections: frames at full size and gain, for each side.
const EARLY: [[(f32, f32); 9]; 2] = [
    [
        (191., 0.84),
        (487., -0.71),
        (811., 0.62),
        (1171., 0.55),
        (1549., -0.47),
        (2053., 0.4),
        (2659., -0.34),
        (3307., 0.28),
        (4073., 0.22),
    ],
    [
        (227., 0.82),
        (433., 0.73),
        (877., -0.6),
        (1103., 0.54),
        (1657., 0.46),
        (1973., -0.41),
        (2797., 0.33),
        (3181., -0.29),
        (4211., 0.21),
    ],
];
/// Room in a line, times the length of a window at the rate.
const LINE: usize = 1 << 14;
/// Longest time before the last of the early ones, in frames.
const LATEST: usize = 32_500;

pub(super) const SPECS: &[Spec] = &[
    lin("Mix", 0., 1., 0.25, Percent),
    lin("Pre-delay", 0., 500., 15., Ms),
    lin("Size", 0.1, 2., 0.8, Percent),
    log("Decay", 0.1, 60., 2.2, Seconds),
    lin("Damping", 0., 1., 0.5, Percent),
    log("Damp freq", 500., 16000., 5000., Hz),
    lin("Bass decay", 0.25, 2., 1.1, Percent),
    lin("Diffusion", 0., 1., 0.8, Percent),
    lin("Early", 0., 1.5, 0.5, Percent),
    lin("Tail", 0., 1.5, 1., Percent),
    lin("Mod depth", 0., 1., 0.35, Percent),
    log("Mod rate", 0.05, 5., 0.6, Hz),
    lin("Width", 0., 1.5, 1., Percent),
    log("Low cut", 20., 2000., 60., Hz),
    log("High cut", 1000., 20000., 14000., Hz),
    lin("Freeze", 0., 1., 0., Switch),
];

/// Frames in all lines that belong to one side, and in the shortest one where it
/// is nearest.
pub(super) fn lengths(p: &[f32], rate: Rate) -> (f64, f32) {
    let (size, times) = (p[2], rate.times() as f32);
    let all: f32 = LENGTHS.iter().map(|n| n * size * times).sum();
    (all as f64 / 2., LENGTHS[0] * size * times - p[10] * 26. * size.min(1.) * times)
}

/// Allpass over a short fixed line.
struct Diffuser {
    data: Box<[f32]>,
    at: usize,
}
impl Diffuser {
    fn new(n: usize) -> Self {
        Self {
            data: vec![0.; n].into(),
            at: 0,
        }
    }
    fn run(&mut self, x: f32, g: f32) -> f32 {
        let old = self.data[self.at];
        let v = flush(x - g * old);
        self.data[self.at] = v;
        self.at += 1;
        if self.at == self.data.len() {
            self.at = 0;
        }
        old + g * v
    }
}

/// What moves along the lines and takes its share of each round. A reverb with
/// devices in its loop has two, which do the same at two moments.
#[derive(Clone)]
pub(super) struct Mover {
    /// Treble and bass states of the damping filters.
    treble: [f32; LINES],
    bass: [f32; LINES],
    /// Gain per pass for each line: middle, treble and bass.
    gains: [[f32; LINES]; 3],
    aims: [[f32; LINES]; 3],
    /// Movement of the lines, as rotating pairs.
    turn: [[f32; LINES]; 2],
    step: [[f32; LINES]; 2],
    feed: f32,
    aim: f32,
    size: f32,
    delay: f32,
    tone: [f32; 2],
    /// What stands for the first of them at another rate than that of files.
    soft: Option<even::Dull>,
    input: f32,
    last: [f32; 7],
    fresh: bool,
}
/// The lines side by side, so one frame of all of them is one row.
struct Lines {
    data: Box<[[f32; LINES]]>,
    at: usize,
}
pub(super) struct Space {
    pre: kit::Tape,
    cuts: [Cell; 2],
    diffusers: [[Diffuser; 4]; 2],
    lines: Lines,
    heard: Mover,
    /// With devices in its loop.
    late: Option<Box<Late>>,
}
impl Lines {
    /// What line `n` holds `d` frames before the one `on` writes from now.
    #[inline]
    fn read(&self, n: usize, d: f32, on: usize) -> f32 {
        let mask = self.data.len() - 1;
        let whole = d as usize;
        let t = d - whole as f32;
        let at = |k: usize| self.data[(self.at + on + mask + 1 - whole - k + 2) & mask][n];
        kit::lagrange([at(0), at(1), at(2), at(3), at(4), at(5)], t)
    }
    fn longest(&self) -> f32 {
        self.data.len() as f32 - 8.
    }
    fn write(&mut self, y: [f32; LINES]) {
        self.data[self.at] = y;
        self.at = (self.at + 1) & (self.data.len() - 1);
    }
}
impl Mover {
    fn new() -> Self {
        let mut turn = [[0.; LINES]; 2];
        for i in 0..LINES {
            // Every line starts somewhere else in its movement.
            let a = std::f32::consts::TAU * (i * 7 % LINES) as f32 / LINES as f32;
            (turn[0][i], turn[1][i]) = (a.xcos(), a.xsin());
        }
        Self {
            treble: [0.; LINES],
            bass: [0.; LINES],
            gains: [[0.; LINES]; 3],
            aims: [[0.; LINES]; 3],
            turn,
            step: [[0.; LINES]; 2],
            feed: 0.,
            aim: 0.,
            size: 0.8,
            delay: 0.,
            tone: [0.; 2],
            soft: None,
            input: 1.,
            last: [f32::NAN; 7],
            fresh: true,
        }
    }
    /// True if the filters in front have to be worked out again.
    fn tick(&mut self, p: &[f32], t: &Tick) -> bool {
        let (rate, times) = (t.rate.f32(), t.rate.times() as f32);
        let now = [p[2], p[3], p[4], p[5], p[6], p[13], p[14]];
        let moved = now[..] != self.last[..] || self.fresh;
        if moved {
            self.last = now;
            let pass = |i: usize, seconds: f32| {
                // Sixty decibels over the decay time.
                (-6.907_755 * LENGTHS[i] * p[2] * times / (seconds * rate)).xexp()
            };
            let high = p[3] * (1. - 0.93 * p[4]);
            let mut lost = 0.;
            for i in 0..LINES {
                let middle = pass(i, p[3]);
                self.aims[0][i] = middle;
                self.aims[1][i] = pass(i, high.max(0.05));
                self.aims[2][i] = pass(i, p[3] * p[6]) / middle - 1.;
                lost += 1. - middle * middle;
            }
            // A long decay stores more, so feed it less.
            self.aim = (lost / LINES as f32).sqrt() * 0.55;
            self.tone = [
                1. - (-std::f32::consts::TAU * p[5] / rate).xexp(),
                1. - (-std::f32::consts::TAU * 220. / rate).xexp(),
            ];
            self.soft = Some(even::Dull::below(p[5], t.rate)).filter(|d| !d.plain());
        }
        for i in 0..LINES {
            // Rates a little apart keep the movements from meeting.
            let hz = p[11] * (0.7 + 0.6 * ((i * 5 % LINES) as f32 / LINES as f32));
            let a = std::f32::consts::TAU * hz / rate;
            (self.step[0][i], self.step[1][i]) = (a.xcos(), a.xsin());
            // Keep the rotation at unit size.
            let r = 1.5 - 0.5 * (self.turn[0][i].powi(2) + self.turn[1][i].powi(2));
            self.turn[0][i] *= r;
            self.turn[1][i] *= r;
        }
        if self.fresh {
            self.gains = self.aims;
            self.feed = self.aim;
            self.size = p[2];
            self.delay = p[1];
            self.fresh = false;
        }
        moved
    }
    /// Everything that is on its way goes on by a frame.
    #[inline]
    fn glide(&mut self, p: &Ramp, q: &[f32], glide: f32, slow: f32) {
        self.size += (q[2] - self.size) * slow;
        self.delay = flush(self.delay + (q[1] - self.delay) * slow);
        self.feed += (self.aim - self.feed) * glide;
        self.input = flush(self.input + (f32::from(!on(p.to[15])) - self.input) * glide);
        for (now, aim) in self.gains.iter_mut().zip(&self.aims) {
            for (now, aim) in now.iter_mut().zip(aim) {
                *now = flush(*now + (aim - *now) * glide);
            }
        }
    }
    /// How far the lines move on frame `i`.
    #[inline]
    fn depth(&self, p: &Ramp, i: usize) -> f32 {
        p.get(10, i) * 26. * self.size.min(1.) * p.rate.times() as f32
    }
    /// What comes out of every line, each at its own, slowly moving distance.
    /// For the frame `on` writes from now, and read `sooner` than it is.
    #[inline]
    fn read(&mut self, lines: &Lines, p: &Ramp, i: usize, on: usize, sooner: f32) -> [f32; LINES] {
        let (size, depth) = (self.size * p.rate.times() as f32, self.depth(p, i));
        let longest = lines.longest();
        let mut y = [0f32; LINES];
        for (n, y) in y.iter_mut().enumerate() {
            let d = LENGTHS[n] * size + depth * self.turn[0][n];
            let d = (d - sooner).clamp(3., longest);
            *y = lines.read(n, d, on);
        }
        let [cos, sin] = &mut self.turn;
        for n in 0..LINES {
            let (c, s) = (cos[n], sin[n]);
            cos[n] = c * self.step[0][n] - s * self.step[1][n];
            sin[n] = s * self.step[0][n] + c * self.step[1][n];
        }
        y
    }
    /// What goes round after that, without what comes in.
    #[inline]
    fn round(&mut self, y: &mut [f32; LINES], frozen: bool) {
        // Frozen, nothing is lost and nothing comes in.
        if !frozen || self.input > 1e-4 {
            let [middle, high, bass] = &self.gains;
            let [a, b] = self.tone;
            let low: [f32; LINES] = match &self.soft {
                Some(soft) => std::array::from_fn(|n| soft.next(&mut self.treble[n], y[n])),
                None => {
                    for (low, y) in self.treble.iter_mut().zip(y.iter()) {
                        *low += (y - *low) * a;
                    }
                    self.treble
                }
            };
            for n in 0..LINES {
                let v = low[n] * middle[n] + (y[n] - low[n]) * high[n];
                self.bass[n] += (v - self.bass[n]) * b;
                y[n] += (v + self.bass[n] * bass[n] - y[n]) * self.input;
            }
        }
        mix(y);
    }
    fn rest(&mut self) {
        for v in self.treble.iter_mut().chain(&mut self.bass) {
            *v = flush(*v);
        }
    }
}
impl Space {
    pub fn new(rate: Rate) -> Self {
        Self {
            pre: kit::Tape::new(rate.of(LATEST)),
            cuts: Default::default(),
            diffusers: DIFFUSERS.map(|side| side.map(|n| Diffuser::new(rate.of(n)))),
            lines: Lines {
                data: vec![[0.; LINES]; LINE * rate.fold()].into(),
                at: 0,
            },
            heard: Mover::new(),
            late: None,
        }
    }
    /// Where the frame `n` after this one lies, in lines and early taps.
    fn early(pre: &kit::Tape, ch: usize, delay: f32, size: f32) -> f32 {
        EARLY[ch]
            .iter()
            .map(|(d, g)| pre.read(delay + d * size, ch) * g)
            .sum()
    }
    fn tune(&mut self, p: &[f32], t: &Tick) {
        self.cuts[0].plain(t.rate, true, p[13] as f64, std::f64::consts::FRAC_1_SQRT_2);
        self.cuts[1].cut(t.rate, false, p[14] as f64, std::f64::consts::FRAC_1_SQRT_2);
    }
    /// Frames of one tick, or a part of them. `back` is what the devices in the
    /// loop made of what was sent to them, for each of the frames.
    fn hear(&mut self, p: &Ramp, buf: &mut [f32], mut back: Option<&mut Back>) {
        let q = p.to;
        let (glide, slow) = (pole(p.rate, 20.), pole(p.rate, 120.));
        let frozen = on(q[15]);
        let (rate, times) = (p.rate.f32(), p.rate.times() as f32);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.heard.glide(p, q, glide, slow);
            let x = [0, 1].map(|ch| {
                let v = self.cuts[0].run(ch, f[ch] as f64);
                self.cuts[1].run(ch, v) as f32
            });
            let delay = self.heard.delay * rate / 1000. + 3.;
            let size = self.heard.size * times;
            let mut fed = [0f32; 2];
            let mut early = [0f32; 2];
            let diffusion = p.get(7, i) * 0.72;
            for ch in 0..2 {
                early[ch] = Self::early(&self.pre, ch, delay, size);
                let mut v = self.pre.read(delay, ch) * self.heard.input;
                for d in &mut self.diffusers[ch] {
                    v = d.run(v, diffusion);
                }
                fed[ch] = v * self.heard.feed;
            }
            self.pre.write(x);

            let mut y = self.heard.read(&self.lines, p, i, 0, 0.);
            // Signs from two rows of the matrix keep the sides unrelated.
            let mut out = [0f32; 2];
            for n in 0..LINES {
                out[0] += if n & 2 == 0 { y[n] } else { -y[n] };
                out[1] += if (n ^ (n >> 2)) & 1 == 0 { y[n] } else { -y[n] };
            }
            self.heard.round(&mut y, frozen);
            if let Some(back) = &mut back {
                let cut = back.turn.next(0);
                let more = back.more(i, aside(&y, &cut), self.heard.input);
                for (n, y) in y.iter_mut().enumerate() {
                    *y += more[n & 1] * cut[n >> 1];
                }
            }
            for (n, y) in y.iter_mut().enumerate() {
                *y += if n & 4 == 0 { fed[n & 1] } else { -fed[n & 1] };
                *y = if y.abs() < 1e-18 {
                    0.
                } else {
                    y.clamp(-RAIL, RAIL)
                };
            }
            self.lines.write(y);

            let (tail, first) = (p.get(9, i) * 0.7, p.get(8, i) * 0.45);
            let wet = [0, 1].map(|ch| out[ch] * tail + early[ch] * first);
            let side = (wet[0] - wet[1]) * 0.5 * p.get(12, i);
            let middle = (wet[0] + wet[1]) * 0.5;
            f[0] = middle + side;
            f[1] = middle - side;
        }
        self.heard.rest();
        self.cuts.iter_mut().for_each(Cell::rest);
    }
}
/// The two sides of what goes round that devices get, from half of the lines
/// each. Together with what is left they are all of it, and none of it twice; see
/// `rooms.rs`.
#[inline]
fn aside(y: &[f32; LINES], cut: &[f32; LINES / 2]) -> [f32; 2] {
    let mut out = [0f32; 2];
    for (n, y) in y.iter().enumerate() {
        out[n & 1] += *y * cut[n >> 1];
    }
    out
}
impl Trips for Space {
    fn send(&mut self, p: &Ramp, buf: &[f32]) {
        let Some(late) = &mut self.late else { return };
        let (glide, slow) = (pole(p.rate, 20.), pole(p.rate, 120.));
        let first = late.room.takes.count;
        late.room.takes.begin(p, buf.len() / 2);
        let frozen = on(p.to[15]);
        let round = &mut late.round;
        for i in 0..buf.len() / 2 {
            round.glide(p, p.to, glide, slow);
            let shortest = LENGTHS[0] * round.size * p.rate.times() as f32 - round.depth(p, i);
            let sooner = late.room.trip.sooner(shortest);
            let mut y = round.read(&self.lines, p, i, first + i, sooner);
            round.round(&mut y, frozen);
            let cut = late.room.turn.next(sooner as isize);
            late.room.takes.pcm[(first + i) * 2..][..2].copy_from_slice(&aside(&y, &cut));
        }
        round.rest();
    }
    fn under_way(&mut self) -> &mut [f32] {
        self.late.as_mut().map_or(&mut [], |l| l.room.under_way())
    }
    fn give(&mut self, buf: &mut [f32]) {
        let Some(mut late) = self.late.take() else {
            return;
        };
        late.room.each(|take, p, back| {
            if let Some(t) = &take.tick {
                if self.heard.tick(p.to, t) {
                    self.tune(p.to, t);
                }
            }
            let part = take.from * 2..(take.from + take.frames) * 2;
            self.hear(p, &mut buf[part], Some(back));
        });
        self.late = Some(late);
    }
}
impl Space {
    /// Go on with the sound in another one, whether the loops of both have
    /// devices in them or not. Those are other ones now.
    pub(super) fn go_on(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.pre, &mut old.pre);
        std::mem::swap(&mut self.cuts, &mut old.cuts);
        std::mem::swap(&mut self.diffusers, &mut old.diffusers);
        std::mem::swap(&mut self.lines, &mut old.lines);
        std::mem::swap(&mut self.heard, &mut old.heard);
        if let Some(late) = &mut self.late {
            match &old.late {
                Some(old) => late.round.clone_from(&old.round),
                None => late.round.clone_from(&self.heard),
            }
            late.room.open_softly();
        }
    }
}
/// Orthogonal mix of all lines, by sums and differences.
#[inline]
fn mix(x: &mut [f32; LINES]) {
    let mut h = LINES / 2;
    while h > 0 {
        let mut y = [0f32; LINES];
        for i in 0..LINES / 2 {
            // The pairs of each pass, always eight apart: this order lets the
            // same code serve all four passes.
            let (a, b) = (x[i], x[i + LINES / 2]);
            y[2 * i] = a + b;
            y[2 * i + 1] = a - b;
        }
        *x = y;
        h /= 2;
    }
    x.iter_mut().for_each(|v| *v *= 0.25);
}
impl Device for Space {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if let Some(late) = &mut self.late {
            // What is heard has its turn when the devices are done.
            late.room.takes.tick(t);
            late.round.tick(p, t);
        } else if self.heard.tick(p, t) {
            self.tune(p, t);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        self.hear(p, buf, None);
    }
    fn round_trip(&mut self, trip: Trip) {
        self.late = Some(Box::new(Late {
            room: Room::new(Kind::ReverbPlus, trip),
            round: Mover::new(),
        }));
    }
    fn trips(&mut self) -> Option<&mut dyn Trips> {
        match self.late {
            Some(_) => Some(self),
            None => None,
        }
    }
    fn space(&mut self) -> Option<&mut Space> {
        Some(self)
    }
}
