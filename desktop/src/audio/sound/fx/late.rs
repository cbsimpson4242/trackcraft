// SPDX-License-Identifier: GPL-3.0-or-later
//! The echo with devices in a loop that keeps its time: what goes round and what
//! is heard are read at two places of the line. See `sound/rounds.rs`.
use super::{
    super::rounds::{Hold, Takes, Trip, Trips},
    *,
};

/// What each of the two readers has of its own.
struct Reader {
    low: Svf,
    high: Svf,
    now: f32,
    aim: f32,
    fresh: bool,
}
impl Reader {
    fn new() -> Self {
        Self {
            low: Svf::default(),
            high: Svf::default(),
            now: 0.,
            aim: 0.,
            fresh: true,
        }
    }
    fn tick(&mut self, p: &[f32], frames: f64, rate: Rate) {
        self.low.pass(rate, Kind::Highpass, p[5], FRAC_1_SQRT_2);
        self.high.pass(rate, Kind::Lowpass, p[6], FRAC_1_SQRT_2);
        self.aim = frames as f32;
    }
    /// The delay on the next frame. Slow enough for changes to sound like tape.
    fn step(&mut self, tape: f32) -> f32 {
        let rate = if self.fresh { 1. } else { tape };
        self.fresh = false;
        glide(&mut self.now, self.aim, rate)
    }
    fn cut(&mut self, ch: usize, x: f32) -> f32 {
        self.low.run(ch, self.high.run(ch, x))
    }
}
pub(super) struct Late {
    trip: Trip,
    line: Delay,
    round: Reader,
    heard: Reader,
    takes: Takes,
    hold: Hold,
}
impl Late {
    fn new(trip: Trip) -> Self {
        Self {
            trip,
            line: echo_line(trip.rate),
            round: Reader::new(),
            heard: Reader::new(),
            takes: Takes::new(Kind::Echo, trip),
            hold: Hold::new(trip.rate),
        }
    }
    pub fn tick(&mut self, p: &[f32], t: &Tick) {
        self.takes.tick(t);
        let frames = echo_frames(p, t).max(self.trip.least() as f64);
        self.round.tick(p, frames, t.rate);
    }
}
impl Fx {
    pub fn round_trip(&mut self, trip: Trip) {
        if let State::Echo(line, ..) = &mut self.state {
            // The other way has a line of its own.
            *line = Delay::new(8);
            self.late = Some(Box::new(Late::new(trip)));
        }
    }
    pub fn trips(&mut self) -> Option<&mut dyn Trips> {
        self.late.as_deref_mut().map(|l| l as &mut dyn Trips)
    }
    /// Go on with the line of another one. What is heard goes on as it was,
    /// whether the loops of both have devices in them or not. A sweep goes on
    /// whole.
    pub fn go_on(&mut self, old: &mut Self) {
        if self.sweeps().is_some() && self.sweeps() == old.sweeps() {
            return std::mem::swap(self, old);
        }
        let (State::Echo(line, low, high), State::Echo(line2, low2, high2)) =
            (&mut self.state, &mut old.state)
        else {
            return;
        };
        match (&mut self.late, &mut old.late) {
            (Some(a), Some(b)) => {
                std::mem::swap(&mut a.line, &mut b.line);
                std::mem::swap(&mut a.heard, &mut b.heard);
                std::mem::swap(&mut a.round, &mut b.round);
            }
            (Some(a), None) => {
                std::mem::swap(&mut a.line, line2);
                let heard = &mut a.heard;
                (heard.low, heard.high) = (*low2, *high2);
                (heard.now, heard.fresh) = (old.lag[0], old.fresh);
            }
            (None, Some(b)) => {
                std::mem::swap(line, &mut b.line);
                (*low, *high) = (b.heard.low, b.heard.high);
                (self.lag[0], self.fresh) = (b.heard.now, b.heard.fresh);
            }
            (None, None) => {
                std::mem::swap(line, line2);
                (*low, *high) = (*low2, *high2);
                (self.lag[0], self.fresh) = (old.lag[0], old.fresh);
            }
        }
    }
}
impl Trips for Late {
    fn send(&mut self, p: &Ramp, buf: &[f32]) {
        let first = self.takes.count;
        self.takes.begin(p, buf.len() / 2);
        let tape = pole(p.rate, 80.);
        let round = self.takes.pcm[first * 2..].chunks_exact_mut(2);
        for (i, (x, round)) in buf.chunks_exact(2).zip(round).enumerate() {
            let nearest = self.trip.nearest() as f32;
            let d = (self.round.step(tape) - self.trip.early as f32).max(nearest);
            let cross = p.get(7, i);
            let y = [0, 1].map(|ch| self.round.cut(ch, self.line.read(d, ch)));
            for ch in 0..2 {
                round[ch] = (y[ch] + (y[1 - ch] - y[ch]) * cross) * p.get(4, i);
            }
            self.line.write([
                x[0] + ((x[0] + x[1]) * 0.5 - x[0]) * cross,
                x[1] * (1. - cross),
            ]);
        }
    }
    fn under_way(&mut self) -> &mut [f32] {
        &mut self.takes.pcm[..self.takes.count * 2]
    }
    fn give(&mut self, buf: &mut [f32]) {
        let count = self.takes.count;
        let round = &mut self.takes.pcm[..count * 2];
        for f in round.chunks_exact_mut(2) {
            f.copy_from_slice(&self.hold.run([f[0], f[1]]));
        }
        self.line.add(round);
        for (take, p) in self.takes.all() {
            if let Some(t) = &take.tick {
                let frames = echo_frames(p.to, t).max(self.trip.least() as f64);
                self.heard.tick(p.to, frames, t.rate);
            }
            let tape = pole(p.rate, 80.);
            let part = &mut buf[take.from * 2..(take.from + take.frames) * 2];
            for (i, f) in part.chunks_exact_mut(2).enumerate() {
                let d = self.heard.step(tape);
                let behind = count - take.from - i;
                for (ch, y) in f.iter_mut().enumerate() {
                    *y = self.heard.cut(ch, self.line.behind(d, behind, ch));
                }
            }
        }
        self.takes.clear();
    }
}
