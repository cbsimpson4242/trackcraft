// SPDX-License-Identifier: GPL-3.0-or-later
//! Delays that hold more than a minute, and a bank of tuned resonators.
//!
//! What goes round in a delay does so in one place. `Echoes::go_round` takes what
//! was read from the tape, and `Echoes::close` gives back what is written to it.
//! In order, a round is: the cuts, the diffusion, the drive and the character;
//! the amounts of feedback, with the boost, and the change of sides; the devices
//! in the place called Feedback; the limiter that holds a boosted loop; what
//! comes in; and the freeze, which has the last word. So the limiter also holds
//! what those devices make louder, and a frozen tape goes round without them.
//! What is heard is taken ahead of the feedback, forwards or reversed, and goes
//! through the devices in the place called Wet. `late.rs` takes the time that
//! the devices in the loop need out of the delay.
use super::{
    kit::{choice, on, pole64, Cell, Tape},
    *,
};
use std::f32::consts::{PI, TAU};

#[path = "echoes/heads.rs"]
mod heads;
#[path = "echoes/late.rs"]
pub(super) mod late;
#[path = "echoes/veil.rs"]
mod veil;
use super::rounds::{Trip, Trips};
use heads::{smooth, Back, Guard, Heads, Way};
use veil::{Veil, BLURS};

/// Longest delay: eight bars of four beats at 20 BPM.
const SECONDS: usize = 96;
const TAPS: usize = 4;

/// What a change of the time does to the echoes that are under way.
const CHANGES: &[&str] = &["Repitch", "Crossfade"];
const CHARACTERS: &[&str] = &["Plain", "Soft cloud", "Long cloud"];
macro_rules! delay {
    ([$($own:expr),* $(,)?]) => {
        delay!([$($own),*], [])
    };
    ([$($own:expr),* $(,)?], [$($later:expr),* $(,)?]) => {
        &[
            lin("Mix", 0., 1., 0.35, Percent),
            $($own,)*
            log("Low cut", 20., 2000., 100., Hz),
            log("High cut", 500., 20000., 8000., Hz),
            lin("Diffusion", 0., 1., 0., Percent),
            lin("Mod depth", 0., 1., 0., Percent),
            log("Mod rate", 0.05, 10., 0.5, Hz),
            lin("Ducking", 0., 1., 0., Percent),
            lin("Drive", 0., 24., 0., Db),
            lin("Width", 0., 1.5, 1., Percent),
            pick("Time change", CHANGES, 0).later(),
            lin("Freeze", 0., 1., 0., Switch).later(),
            lin("Reverse", 0., 1., 0., Switch).later(),
            pick("Character", CHARACTERS, 0).later(),
            // On top of the feedback, held by a limiter in the loop.
            lin("Loop boost", 0., 6., 0., Db).later(),
            $($later.later(),)*
            // These two come last in all of them.
            pick("Blur", BLURS, 0).later(),
            super::rounds::TIMELY,
        ]
    };
}
/// Where the settings that all delays got later stand, after the first ones.
const CHANGE: usize = 0;
const FREEZE: usize = 1;
const REVERSE: usize = 2;
const CHARACTER: usize = 3;
const BOOST: usize = 4;
/// More ways to dissolve the repeats than the character has. If it is not zero,
/// it takes the place of that.
pub(super) fn blur(kind: Kind) -> usize {
    kind.specs().len() - 2
}
pub(super) fn character(kind: Kind) -> usize {
    kind.first() + CHARACTER
}
/// Those of the four taps: a filter and its cutoff for each, and what the first
/// three send back.
const CROSS: usize = 5;
const TAP: usize = 6;
const TAP_EACH: usize = 3;
/// Where filter, cutoff and feedback of a tap are. The last one feeds the tape
/// by the setting it always had.
pub(super) fn tap(t: usize) -> [usize; 3] {
    let at = Kind::FourTap.first() + TAP + t * TAP_EACH;
    [at, at + 1, if t < TAPS - 1 { at + 2 } else { 2 }]
}
const FILTERS: &[&str] = &["Off", "Low-pass", "High-pass", "Band-pass"];
const fn cutoff(name: &'static str) -> Spec {
    log(name, 40., 18_000., 1500., Hz)
}
const fn send(name: &'static str) -> Spec {
    lin(name, 0., 0.98, 0., Percent)
}
/// Feedback by setting `n`, with what the boost adds to it.
pub(super) fn feedback(kind: Kind, p: &[f32], n: usize) -> f32 {
    p[n] * amp(p[kind.first() + BOOST])
}
pub(super) fn frozen(kind: Kind, p: &[f32]) -> bool {
    on(p[kind.first() + FREEZE])
}
/// Parameters every delay ends with.
const COMMON: usize = 8;
const FEEDBACK: Spec = lin("Feedback", 0., 0.98, 0.4, Percent);
const SYNC: Spec = lin("Sync", 0., 1., 1., Switch);
const fn time(name: &'static str, ms: f32) -> Spec {
    log(name, 1., 10_000., ms, Ms)
}
const fn length(name: &'static str, beats: f32) -> Spec {
    log(name, 0.0625, 32., beats, Bars)
}
const fn level(name: &'static str, db: f32) -> Spec {
    lin(name, -60., 6., db, Db)
}
const fn place(name: &'static str, pan: f32) -> Spec {
    lin(name, -1., 1., pan, Number)
}
pub(super) const SINGLE: &[Spec] =
    delay!([time("Time", 350.), SYNC, length("Length", 0.75), FEEDBACK]);
pub(super) const DUAL: &[Spec] = delay!([
    SYNC,
    time("L time", 250.),
    length("L length", 0.5),
    lin("L feedback", 0., 0.98, 0.4, Percent),
    time("R time", 375.),
    length("R length", 0.75),
    lin("R feedback", 0., 0.98, 0.4, Percent),
    lin("Crossfeed", 0., 1., 0., Percent),
]);
pub(super) const PONG: &[Spec] = delay!([
    time("Time", 250.),
    SYNC,
    length("Length", 0.5),
    FEEDBACK,
    pick("First side", &["Left", "Right"], 0),
]);
pub(super) const FOUR: &[Spec] = delay!(
    [
        SYNC,
        // The fourth tap feeds the line again.
        lin("Feedback", 0., 0.98, 0.3, Percent),
        time("1 Time", 125.),
        length("1 Length", 0.25),
        level("1 Level", -3.),
        place("1 Pan", -0.6),
        time("2 Time", 250.),
        length("2 Length", 0.5),
        level("2 Level", -5.),
        place("2 Pan", 0.6),
        time("3 Time", 375.),
        length("3 Length", 0.75),
        level("3 Level", -7.),
        place("3 Pan", -0.3),
        time("4 Time", 500.),
        length("4 Length", 1.),
        level("4 Level", -9.),
        place("4 Pan", 0.3),
    ],
    [
        // How much of what goes round changes sides.
        lin("Crossfeed", 0., 1., 0., Percent),
        pick("1 Filter", FILTERS, 0),
        cutoff("1 Cutoff"),
        send("1 Send back"),
        pick("2 Filter", FILTERS, 0),
        cutoff("2 Cutoff"),
        send("2 Send back"),
        pick("3 Filter", FILTERS, 0),
        cutoff("3 Cutoff"),
        send("3 Send back"),
        pick("4 Filter", FILTERS, 0),
        cutoff("4 Cutoff"),
    ]
);

/// The level that a boosted loop is held to.
#[cfg(test)]
pub(super) fn ceiling() -> f32 {
    heads::CEILING
}
/// The times of a delay in milliseconds: one, two, or four of them.
pub fn times(kind: Kind, p: &[f32], bpm: f64) -> Vec<f64> {
    let one = |sync: usize, ms: usize, beats: usize| delay_ms(p, sync, ms, beats, bpm);
    match kind {
        Kind::DualDelay => vec![one(1, 2, 3), one(1, 5, 6)],
        Kind::FourTap => (0..TAPS).map(|t| one(1, 3 + t * 4, 4 + t * 4)).collect(),
        _ => vec![one(2, 1, 3)],
    }
}
fn delay_ms(p: &[f32], sync: usize, ms: usize, beats: usize, bpm: f64) -> f64 {
    if on(p[sync]) {
        catalog::beats(p[beats]) as f64 * 60_000. / bpm.max(1.)
    } else {
        p[ms] as f64
    }
}

/// Four short allpasses that smear an echo a little more on every pass.
struct Smear {
    lines: [Box<[f32]>; 4],
    at: [usize; 4],
}
impl Smear {
    fn new(side: usize, rate: Rate) -> Self {
        let line = |n: usize| -> Box<[f32]> { vec![0.; rate.of(n + side * 26)].into() };
        Self {
            lines: [line(149), line(389), line(251), line(607)],
            at: [0; 4],
        }
    }
    fn run(&mut self, mut x: f32, g: f32) -> f32 {
        for (line, at) in self.lines.iter_mut().zip(&mut self.at) {
            let old = line[*at];
            let v = flush(x - g * old);
            line[*at] = v;
            *at = (*at + 1) % line.len();
            x = old + g * v;
        }
        x
    }
}

/// A frame on its way round.
#[derive(Clone, Copy, Default)]
struct Lap {
    /// What came in, and that on the sides where it enters. The dual delay adds
    /// its own feedback to it.
    x: [f32; 2],
    enter: [f32; 2],
    round: [f32; 2],
    boost: f32,
    /// How far the tape is held, and what it repeats.
    held: f32,
    same: [f32; 2],
}
impl Lap {
    /// All that goes round in the dual delay.
    fn all(&self) -> [f32; 2] {
        [0, 1].map(|ch| self.enter[ch] - self.x[ch] + self.round[ch])
    }
}

pub(super) struct Echoes {
    kind: Kind,
    /// Where the settings begin that all delays have, and those that came
    /// later.
    common: usize,
    later: usize,
    tape: Tape,
    heads: Heads,
    back: Back,
    /// For what is not on the plain way round: reversed echoes, and what the
    /// first three of four taps send back.
    side: Back,
    guard: Guard,
    /// Filters of the four taps, forwards and reversed, how far each is on and
    /// what it is tuned to.
    taps: [[Cell; TAPS]; 2],
    open: [f32; TAPS],
    tuned: [[f32; 2]; TAPS],
    /// How far the tape is held, and how far it is heard backwards.
    held: f32,
    turned: f32,
    phase: f64,
    step: f64,
    sway: [f32; 2],
    level: f32,
    last: [f32; 2],
    fresh: bool,
    /// Whatever goes round is at least this many frames long.
    least: f64,
    /// For a loop that keeps its time.
    late: Option<Box<late::Late>>,
}
/// Sine of a phase in cycles. A call of its own, which keeps the loop over
/// frames around it short enough for the compiler to do it well.
#[inline(never)]
fn sine(phase: f32) -> f32 {
    (TAU * phase).xsin()
}
impl Echoes {
    pub fn new(kind: Kind, rate: Rate) -> Self {
        // Memory the delay never reaches is never touched either.
        Self::on(Tape::new(SECONDS * rate.usize() + 1024), kind, rate)
    }
    fn on(tape: Tape, kind: Kind, rate: Rate) -> Self {
        Self {
            kind,
            common: kind.first() - COMMON,
            later: kind.first(),
            tape,
            heads: Heads::new(rate),
            back: Back::new(rate),
            side: Back::new(rate),
            guard: Guard::new(rate),
            taps: Default::default(),
            open: [0.; TAPS],
            tuned: [[f32::NAN; 2]; TAPS],
            held: 0.,
            turned: 0.,
            phase: 0.,
            step: 0.,
            sway: [0.; 2],
            level: 0.,
            last: [0.; 2],
            fresh: true,
            least: 0.,
            late: None,
        }
    }
    /// The first half of the way round, for one frame: `x` comes in, `back` was
    /// read from the tape, and `sent` is what other taps give back. Returns what
    /// is heard of `back`, and the rest of the way.
    #[inline]
    fn go_round(
        &mut self,
        p: &Ramp,
        i: usize,
        x: [f32; 2],
        back: [f32; 2],
        sent: Option<[f32; 2]>,
        way: Way,
    ) -> ([f32; 2], Lap) {
        let y = self.back.run(back, way);
        let boost = p.get(self.later + BOOST, i);
        let up = if boost > 0. { amp(boost) } else { 1. };
        // What comes in, and what goes round again.
        let mut enter = x;
        let mut round = match self.kind {
            Kind::DualDelay => {
                let cross = p.get(8, i);
                let own = [y[0] * (p.get(4, i) * up), y[1] * (p.get(7, i) * up)];
                enter = [x[0] + own[0], x[1] + own[1]];
                [(own[1] - own[0]) * cross, (own[0] - own[1]) * cross]
            }
            Kind::PingPong => {
                // Both sides enter on one, and change over on each pass.
                let g = p.get(4, i) * up;
                enter = [0.; 2];
                enter[choice(p.to[5])] = (x[0] + x[1]) * 0.5;
                [y[1] * g, y[0] * g]
            }
            Kind::FourTap => {
                let mut g = p.get(2, i);
                let mut all = g;
                if let Some(sent) = sent {
                    let sends =
                        (0..TAPS - 1).map(|t| p.get(self.later + TAP + t * TAP_EACH + 2, i));
                    all += sends.sum::<f32>();
                    let share = up * (0.98 / all).min(1.);
                    g *= share;
                    let sent = self.side.run(sent, way);
                    [y[0] * g + sent[0] * share, y[1] * g + sent[1] * share]
                } else {
                    [y[0] * (g * up), y[1] * (g * up)]
                }
            }
            _ => {
                let g = p.get(4, i) * up;
                [y[0] * g, y[1] * g]
            }
        };
        if self.kind == Kind::FourTap {
            let cross = p.get(self.later + CROSS, i);
            if cross > 0. {
                let [l, r] = round;
                round = [l + (r - l) * cross, r + (l - r) * cross];
            }
        }
        let mut same = [0.; 2];
        if self.held > 0. {
            // The tape repeats itself and hears nothing new.
            let last = match self.kind {
                Kind::DualDelay => [0, 1],
                Kind::FourTap => [TAPS - 1; 2],
                _ => [0; 2],
            };
            same = [0, 1].map(|ch| self.heads.held(&self.tape, last[ch], ch));
            if self.kind == Kind::PingPong {
                same.swap(0, 1);
            }
        }
        let lap = Lap {
            x,
            enter,
            round,
            boost,
            held: self.held,
            same,
        };
        (y, lap)
    }
    /// The other half, behind the devices on the way. Returns what the tape
    /// gets. Nothing else writes to it.
    #[inline]
    fn close(&mut self, lap: Lap) -> [f32; 2] {
        let Lap {
            mut enter,
            mut round,
            ..
        } = lap;
        if lap.boost > 0. {
            if self.kind == Kind::DualDelay {
                round = lap.all();
                enter = lap.x;
            }
            round = self.guard.run(round, lap.boost);
        }
        let mut feed = [enter[0] + round[0], enter[1] + round[1]];
        for ch in 0..2 {
            if lap.held >= 1. {
                feed[ch] = lap.same[ch];
            } else if lap.held > 0. {
                feed[ch] += (lap.same[ch] - feed[ch]) * lap.held;
            }
        }
        feed
    }
}
impl Device for Echoes {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if let Some(late) = &mut self.late {
            late.tick(t);
        }
        let c = &p[self.common..];
        if self.last != [c[0], c[1]] {
            self.last = [c[0], c[1]];
            let q = std::f64::consts::FRAC_1_SQRT_2;
            for back in [&mut self.back, &mut self.side] {
                back.cuts[0].plain(t.rate, true, c[0] as f64, q);
                back.cuts[1].cut(t.rate, false, c[1] as f64, q);
            }
        }
        let mut exact = [0.; TAPS];
        let mut frames = |i: usize, sync: usize, ms: usize, beats: usize| {
            let frames = delay_ms(p, sync, ms, beats, t.bpm) * t.rate.f64() / 1000.;
            exact[i] = frames;
            // Repeats that fall on a frame are exact, so round what is synced.
            if on(p[sync]) { frames.round() } else { frames }.max(3.)
        };
        let aim = &mut self.heads.aim;
        match self.kind {
            Kind::DualDelay => {
                aim[..2].copy_from_slice(&[frames(0, 1, 2, 3), frames(1, 1, 5, 6)]);
            }
            Kind::FourTap => {
                for i in 0..TAPS {
                    aim[i] = frames(i, 1, 3 + i * 4, 4 + i * 4);
                    let [kind, cut, _] = tap(i);
                    let now = [p[kind], p[cut]];
                    if self.tuned[i] != now && choice(now[0]) > 0 {
                        self.tuned[i] = now;
                        let (kind, q) = (choice(now[0]).min(3) - 1, 0.9);
                        self.taps
                            .iter_mut()
                            .for_each(|c| c[i].pass(t.rate, kind, now[1] as f64, q));
                    }
                }
            }
            _ => aim[0] = frames(0, 2, 1, 3),
        }
        if self.least > 0. {
            for i in (0..TAPS).filter(|&i| late::turns(self.kind, p, i)) {
                (aim[i], exact[i]) = (aim[i].max(self.least), exact[i].max(self.least));
            }
        }
        self.heads.tick(exact, t);
        self.step = c[4] as f64 / t.rate.f64();
        if t.jumped {
            self.phase = (t.frame as f64 * self.step).rem_euclid(1.);
            self.back.veil.seek(t.frame);
            self.side.veil.seek(t.frame);
        }
        if self.fresh {
            // As it is set, not on the way there.
            self.held = f32::from(on(p[self.later + FREEZE]));
            self.turned = f32::from(on(p[self.later + REVERSE]));
            if self.kind == Kind::FourTap {
                self.open = [0, 1, 2, 3].map(|i| f32::from(choice(p[tap(i)[0]]) > 0));
            }
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        self.echo(p, buf, None);
    }
    fn run_around(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue, around: super::nest::Around) {
        self.echo(p, buf, Some(around));
    }
    fn round_trip(&mut self, trip: Trip) {
        self.around(trip);
    }
    fn trips(&mut self) -> Option<&mut dyn Trips> {
        match self.late {
            Some(_) => Some(self),
            None => None,
        }
    }
    fn echoes(&mut self) -> Option<&mut Echoes> {
        Some(self)
    }
}
impl Echoes {
    /// Everything that moves along the tape, from another one of its kind.
    fn step_in(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.heads, &mut old.heads);
        // Where it reads beside that is its own.
        std::mem::swap(&mut self.heads.early, &mut old.heads.early);
        std::mem::swap(&mut self.heads.nearest, &mut old.heads.nearest);
        std::mem::swap(&mut self.heads.behind, &mut old.heads.behind);
        std::mem::swap(&mut self.back, &mut old.back);
        std::mem::swap(&mut self.side, &mut old.side);
        std::mem::swap(&mut self.guard, &mut old.guard);
        std::mem::swap(&mut self.taps, &mut old.taps);
        (self.open, self.tuned) = (old.open, old.tuned);
        (self.held, self.turned) = (old.held, old.turned);
        (self.phase, self.step, self.sway) = (old.phase, old.step, old.sway);
        (self.level, self.last, self.fresh) = (old.level, old.last, old.fresh);
    }
    /// Go on with the tape of another one. What is heard goes on as it was,
    /// whether the loops of both have devices in them or not.
    pub(super) fn go_on(&mut self, old: &mut Self) {
        if self.kind != old.kind {
            return;
        }
        std::mem::swap(&mut self.tape, &mut old.tape);
        match (self.late.take(), old.late.take()) {
            (Some(mut a), Some(mut b)) => {
                self.step_in(old);
                a.heard.step_in(&mut b.heard);
                (self.late, old.late) = (Some(a), Some(b));
            }
            (Some(mut a), None) => {
                a.heard.step_in(old);
                self.late = Some(a);
            }
            (None, Some(mut b)) => {
                self.step_in(&mut b.heard);
                old.late = Some(b);
            }
            (None, None) => self.step_in(old),
        }
    }
    fn echo(&mut self, p: &Ramp, buf: &mut [f32], around: Option<super::nest::Around>) {
        // What goes round through other devices is put back a tick late at
        // most, so nothing may be read sooner than that.
        self.heads.nearest = if around.is_some() {
            TICK as f64 + 4.
        } else {
            3.
        };
        let mut laps = [Lap::default(); TICK];
        let n = self.common;
        let mut way = Way {
            low: p.to[n] > 20.5,
            high: p.to[n + 1] < 19_990.,
            diffusion: 0.,
            drive: 0.,
            cloud: choice(p.to[self.later + CHARACTER]),
            veil: choice(p.to[blur(self.kind)]),
        };
        let own = p.rate.f32();
        let slowly = pole(p.rate, 3.);
        let (up, down) = (pole(p.rate, 3.), pole(p.rate, 250.));
        let cut = choice(p.to[self.later + CHANGE]) == 1;
        let toward = |now: &mut f32, v: f32, ms: f32| {
            let step = 1000. / (ms * own);
            *now = v.clamp(*now - step, *now + step);
        };
        let later = [FREEZE, REVERSE].map(|k| f32::from(on(p.to[self.later + k])));
        let four = self.kind == Kind::FourTap;
        let sends = [0, 1, 2].map(|t| self.later + TAP + t * TAP_EACH + 2);
        let sending = four && sends.iter().any(|&n| p.from[n] > 0. || p.to[n] > 0.);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            toward(&mut self.held, later[0], 30.);
            toward(&mut self.turned, later[1], 15.);
            self.heads.step(cut, self.turned > 0.);
            let x = [f[0], f[1]];
            let depth = p.get(n + 3, i);
            for (ch, sway) in self.sway.iter_mut().enumerate() {
                let wave = sine(self.phase as f32 + ch as f32 * 0.25);
                *sway += (wave * depth * depth * 0.006 * own - *sway) * slowly;
                *sway = flush(*sway);
            }
            self.phase = (self.phase + self.step).fract();
            let sway = self.sway;
            way.diffusion = p.get(n + 2, i);
            way.drive = p.get(n + 6, i);

            // What each kind reads, and what each side sends round again.
            let mut wet = [0f32; 2];
            let mut sent = [0f32; 2];
            let mut back = match self.kind {
                Kind::DualDelay => [0, 1].map(|ch| self.heads.read(&self.tape, ch, sway, ch)),
                Kind::FourTap => [0.; 2],
                _ => [0, 1].map(|ch| self.heads.read(&self.tape, 0, sway, ch)),
            };
            for t in 0..if four { TAPS } else { 0 } {
                let gain = match p.get(5 + t * 4, i) {
                    v if v <= -59.9 => 0.,
                    v => amp(v),
                };
                let pan = p.get(6 + t * 4, i);
                let mut y = [0, 1].map(|ch| self.heads.read(&self.tape, t, sway, ch));
                toward(
                    &mut self.open[t],
                    f32::from(choice(p.to[tap(t)[0]]) > 0),
                    8.,
                );
                let open = self.open[t];
                let filter = |cell: &mut Cell, y: &mut [f32; 2]| {
                    for (ch, y) in y.iter_mut().enumerate() {
                        *y += (cell.run(ch, *y as f64) as f32 - *y) * open;
                    }
                };
                if open > 0. {
                    filter(&mut self.taps[0][t], &mut y);
                }
                if t == TAPS - 1 {
                    back = y;
                } else if sending {
                    let g = p.get(sends[t], i);
                    sent = [sent[0] + y[0] * g, sent[1] + y[1] * g];
                }
                if self.turned > 0. {
                    let mut z = [0, 1].map(|ch| self.heads.reversed(&self.tape, t, sway, ch));
                    if open > 0. {
                        filter(&mut self.taps[1][t], &mut z);
                    }
                    y = [0, 1].map(|ch| y[ch] + (z[ch] - y[ch]) * self.turned);
                }
                wet[0] += y[0] * gain * (1. - pan).min(1.);
                wet[1] += y[1] * gain * (1. + pan).min(1.);
            }
            let sent = sending.then_some(sent);
            let turned = (self.turned > 0. && !four).then(|| {
                // The loop itself runs forwards, so every repeat is reversed.
                let head = |ch: usize| if self.kind == Kind::DualDelay { ch } else { 0 };
                let z = [0, 1].map(|ch| self.heads.reversed(&self.tape, head(ch), sway, ch));
                self.side.run(z, way)
            });
            let (y, lap) = self.go_round(p, i, x, back, sent, way);
            if around.is_some() {
                laps[i] = lap;
                self.tape.write([0.; 2]);
            } else {
                let feed = self.close(lap);
                self.tape.write(feed);
            }
            if !four {
                wet = y;
            }
            if let Some(z) = turned {
                wet = [0, 1].map(|ch| y[ch] + (z[ch] - y[ch]) * self.turned);
            }
            let peak = x[0].abs().max(x[1].abs());
            let rate = if peak > self.level { up } else { down };
            self.level = flush(self.level + (peak - self.level) * rate);
            let duck = 1. / (1. + p.get(n + 5, i) * 9. * self.level);
            let gain = duck * amp(way.drive * 0.4);
            let side = (wet[0] - wet[1]) * 0.5 * p.get(n + 7, i);
            let middle = (wet[0] + wet[1]) * 0.5;
            f[0] = (middle + side) * gain;
            f[1] = (middle - side) * gain;
        }
        if let Some(around) = around {
            let laps = &mut laps[..buf.len() / 2];
            let mut round = [0f32; TICK * 2];
            let round = &mut round[..buf.len()];
            for (f, lap) in round.chunks_exact_mut(2).zip(laps.iter_mut()) {
                if self.kind == Kind::DualDelay {
                    // Its own feedback has to go through them as well.
                    (lap.round, lap.enter) = (lap.all(), lap.x);
                }
                f.copy_from_slice(&lap.round);
            }
            around(round);
            for (f, lap) in round.chunks_exact_mut(2).zip(laps) {
                lap.round = [f[0], f[1]];
                let feed = self.close(*lap);
                f.copy_from_slice(&feed);
            }
            self.tape.add(round);
        }
        let taps = self.taps.iter_mut().flatten();
        let cuts = self.back.cuts.iter_mut().chain(&mut self.side.cuts);
        cuts.chain(taps).for_each(Cell::rest);
    }
}

// --------------------------------------------------------------- resonators

pub const VOICES: usize = 6;
pub(super) const RESONATORS: &[Spec] = &[
    lin("Mix", 0., 1., 0.5, Percent),
    lin("Root", 24., 96., 48., Key),
    pick("Key track", &["Off", "Last note", "Chord"], 0),
    pick("Model", &["String", "Pipe", "Bell"], 0),
    log("Decay", 0.05, 20., 1.5, Seconds),
    lin("Damping", 0., 1., 0.3, Percent),
    lin("Spread", 0., 1., 0.5, Percent),
    lin("Output", -24., 24., 0., Db),
    lin("1 Pitch", -24., 36., 0., Semitones),
    level("1 Level", 0.),
    lin("2 Pitch", -24., 36., 7., Semitones),
    level("2 Level", -3.),
    lin("3 Pitch", -24., 36., 12., Semitones),
    level("3 Level", -3.),
    lin("4 Pitch", -24., 36., 16., Semitones),
    level("4 Level", -60.),
    lin("5 Pitch", -24., 36., 19., Semitones),
    level("5 Level", -60.),
    lin("6 Pitch", -24., 36., 24., Semitones),
    level("6 Level", -60.),
];
/// Frequency of resonator `i`, before key tracking.
pub fn pitch(p: &[f32], i: usize) -> f32 {
    hertz(p[1] + p[8 + i * 2])
}
fn hertz(key: f32) -> f32 {
    (440. * ((key - 69.) / 12.).xexp2()).min(9000.)
}

struct Voice {
    line: Tape,
    low: [f32; 2],
    bell: Cell,
    /// Delay in frames, loop gain, damping and input, moving and wanted.
    now: [f32; 4],
    aim: [f32; 4],
    /// What the bell is tuned to.
    tuned: [f32; 2],
}
pub(super) struct Bank {
    voices: Box<[Voice; VOICES]>,
    cut: Cell,
    fresh: bool,
    last: Box<[f32]>,
    heard: (u8, usize, [u8; 8]),
}
/// The longest wave of a string or pipe, in frames at the rate of files.
const LONGEST: usize = 8180;
impl Bank {
    pub fn new(rate: Rate) -> Self {
        let voice = |_| Voice {
            line: Tape::new(rate.of(LONGEST)),
            low: [0.; 2],
            bell: Cell::default(),
            now: [0.; 4],
            aim: [0.; 4],
            tuned: [0.; 2],
        };
        let mut cut = Cell::default();
        cut.plain(rate, true, 25., std::f64::consts::FRAC_1_SQRT_2);
        Self {
            voices: Box::new([0, 1, 2, 3, 4, 5].map(voice)),
            cut,
            fresh: true,
            last: vec![f32::NAN; RESONATORS.len()].into(),
            heard: (0, 0, [0; 8]),
        }
    }
    fn tune(&mut self, rate: Rate, p: &[f32], keys: &super::link::Keys) {
        let (track, model) = (choice(p[2]), choice(p[3]));
        for (i, v) in self.voices.iter_mut().enumerate() {
            let offset = p[8 + i * 2];
            let key = match track {
                1 if keys.last > 0 => keys.last as f32 + offset,
                // In a chord the voices share the held keys between them.
                2 if keys.count > 0 => {
                    let held = keys.held[i % keys.count] as f32;
                    held + 12. * (i / keys.count) as f32
                }
                _ => p[1] + offset,
            };
            let hz = hertz(key);
            let w = std::f64::consts::TAU * hz as f64 / rate.f64();
            // A pipe closed at one end turns the wave over: half as long.
            let period = rate.f32() / hz * if model == 1 { 0.5 } else { 1. };
            // What each pass loses, part of it in a filter that takes more
            // from the overtones. The pitch itself decays as stated.
            let lost = 3. * period as f64 / (p[4] as f64 * rate.f64());
            let share = 0.9 * p[5] as f64;
            let s = 10f64.xpowf(-2. * lost * share);
            let (m, n) = (1. - s * w.xcos(), 1. - s);
            let a = if n > 1e-12 {
                (m - (m * m - n * n).max(0.).sqrt()) / n
            } else {
                0.
            };
            let late = (a * w.xsin()).xatan2(1. - a * w.xcos()) / w;
            let g = 10f64.xpowf(-lost * (1. - share));
            let feed = (2. * lost as f32).max(1e-5).sqrt();
            v.aim = [(period - late as f32).max(3.), g as f32, a as f32, feed];
            let tuned = [hz, p[4]];
            if v.tuned != tuned {
                v.tuned = tuned;
                let q = PI * hz * p[4] / 6.907_755;
                v.bell.resonate(rate, hz as f64, q.max(0.5) as f64);
            }
        }
    }
}
impl Device for Bank {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        if self.last[..] != *p {
            self.last.copy_from_slice(p);
            self.heard.1 = usize::MAX;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let keys = cue.keys();
        let heard = (keys.last, keys.count, keys.held);
        if heard != self.heard {
            self.heard = heard;
            self.tune(p.rate, p.to, &keys);
            if self.fresh {
                self.voices.iter_mut().for_each(|v| v.now = v.aim);
                self.fresh = false;
            }
        }
        let glide = pole(p.rate, 12.);
        let model = choice(p.to[3]);
        let turn = if model == 1 { -1. } else { 1. };
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let x = [0, 1].map(|ch| self.cut.run(ch, f[ch] as f64) as f32);
            let spread = p.get(6, i);
            let mut out = [0f32; 2];
            for (n, v) in self.voices.iter_mut().enumerate() {
                for (now, aim) in v.now.iter_mut().zip(v.aim) {
                    *now = flush(*now + (aim - *now) * glide);
                }
                let level = p.get(9 + n * 2, i);
                if level <= -59.9 && p.from[9 + n * 2] <= -59.9 {
                    continue;
                }
                let gain = amp(level) * ((level + 60.) * 0.2).min(1.);
                let y = if model == 2 {
                    [0, 1].map(|ch| v.bell.run(ch, x[ch] as f64) as f32 * 4.)
                } else {
                    let mut feed = [0f32; 2];
                    let y = [0, 1].map(|ch| {
                        let y = v.line.read(v.now[0], ch);
                        v.low[ch] = flush(y + (v.low[ch] - y) * v.now[2]);
                        feed[ch] = x[ch] * v.now[3] + v.low[ch] * v.now[1] * turn;
                        y
                    });
                    v.line.write(feed);
                    y
                };
                // Voices fan out from the middle by turns.
                let pan = spread * (n as f32 / 5.) * if n % 2 == 0 { -1. } else { 1. };
                out[0] += y[0] * gain * (1. - pan).min(1.);
                out[1] += y[1] * gain * (1. + pan).min(1.);
            }
            let output = p.amp(7, i);
            f[0] = out[0] * output;
            f[1] = out[1] * output;
        }
        self.cut.rest();
        self.voices.iter_mut().for_each(|v| v.bell.rest());
    }
}
