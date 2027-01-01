// SPDX-License-Identifier: GPL-3.0-or-later
//! The delays with devices in a loop that keeps its time. What goes round and
//! what is heard are read at two places of the tape, each with filters and heads
//! of its own that do the same at another moment. See `sound/rounds.rs`.
use super::{
    rounds::{Hold, Takes},
    *,
};

pub(super) struct Late {
    /// What reads the tape for the ear. It has no tape itself.
    pub heard: Box<Echoes>,
    takes: Takes,
    laps: Box<[Lap]>,
    hold: Hold,
}
impl Late {
    pub fn tick(&mut self, t: &Tick) {
        self.takes.tick(t);
    }
}
/// Whether tap `i` goes round again.
pub(in super::super) fn turns(kind: Kind, p: &[f32], i: usize) -> bool {
    kind != Kind::FourTap || i == TAPS - 1 || p[tap(i)[2]] > 0.
}
fn toward(now: &mut f32, v: f32, ms: f32, rate: Rate) {
    let step = 1000. / (ms * rate.f32());
    *now = v.clamp(*now - step, *now + step);
}
impl Echoes {
    pub(super) fn around(&mut self, trip: Trip) {
        let mut heard = Self::on(Tape::new(0), self.kind, trip.rate);
        self.least = trip.least() as f64;
        heard.least = self.least;
        self.heads.early = trip.early as f64;
        self.heads.nearest = trip.nearest() as f64;
        self.late = Some(Box::new(Late {
            heard: Box::new(heard),
            takes: Takes::new(self.kind, trip),
            laps: vec![Lap::default(); trip.room].into(),
            hold: Hold::new(trip.rate),
        }));
    }
    fn way(&self, p: &Ramp) -> Way {
        let n = self.common;
        Way {
            low: p.to[n] > 20.5,
            high: p.to[n + 1] < 19_990.,
            diffusion: 0.,
            drive: 0.,
            cloud: choice(p.to[self.later + CHARACTER]),
            veil: choice(p.to[blur(self.kind)]),
        }
    }
    /// Go on by a frame: the heads, and all that moves by itself.
    fn move_on(&mut self, p: &Ramp, i: usize) -> [f32; 2] {
        let own = p.rate.f32();
        let later = |k: usize| f32::from(on(p.to[self.later + k]));
        let (freeze, reverse) = (later(FREEZE), later(REVERSE));
        toward(&mut self.held, freeze, 30., p.rate);
        toward(&mut self.turned, reverse, 15., p.rate);
        let cut = choice(p.to[self.later + CHANGE]) == 1;
        self.heads.step(cut, self.turned > 0.);
        let slowly = pole(p.rate, 3.);
        let depth = p.get(self.common + 3, i);
        for (ch, sway) in self.sway.iter_mut().enumerate() {
            let wave = sine(self.phase as f32 + ch as f32 * 0.25);
            *sway += (wave * depth * depth * 0.006 * own - *sway) * slowly;
            *sway = flush(*sway);
        }
        self.phase = (self.phase + self.step).fract();
        self.sway
    }
    /// What tap `t` finds at both sides, behind its filter.
    fn through(&mut self, t: usize, way: usize, y: &mut [f32; 2]) {
        let open = self.open[t];
        if open > 0. {
            let cell = &mut self.taps[way][t];
            for (ch, y) in y.iter_mut().enumerate() {
                *y += (cell.run(ch, *y as f64) as f32 - *y) * open;
            }
        }
    }
    fn open(&mut self, p: &Ramp, t: usize) {
        let on = f32::from(choice(p.to[tap(t)[0]]) > 0);
        toward(&mut self.open[t], on, 8., p.rate);
    }
    fn rest(&mut self) {
        let taps = self.taps.iter_mut().flatten();
        let cuts = self.back.cuts.iter_mut().chain(&mut self.side.cuts);
        cuts.chain(taps).for_each(Cell::rest);
    }
    /// What is heard on frame `i`, where all frames are on the tape already.
    fn hear(&mut self, tape: &Tape, p: &Ramp, i: usize, x: [f32; 2], mut way: Way) -> [f32; 2] {
        let sway = self.move_on(p, i);
        let n = self.common;
        way.diffusion = p.get(n + 2, i);
        way.drive = p.get(n + 6, i);
        let mut wet = [0f32; 2];
        if self.kind == Kind::FourTap {
            for t in 0..TAPS {
                let gain = match p.get(5 + t * 4, i) {
                    v if v <= -59.9 => 0.,
                    v => amp(v),
                };
                let pan = p.get(6 + t * 4, i);
                self.open(p, t);
                let mut y = [0, 1].map(|ch| self.heads.read(tape, t, sway, ch));
                self.through(t, 0, &mut y);
                if self.turned > 0. {
                    let mut z = [0, 1].map(|ch| self.heads.reversed(tape, t, sway, ch));
                    self.through(t, 1, &mut z);
                    y = [0, 1].map(|ch| y[ch] + (z[ch] - y[ch]) * self.turned);
                }
                wet[0] += y[0] * gain * (1. - pan).min(1.);
                wet[1] += y[1] * gain * (1. + pan).min(1.);
            }
        } else {
            let head = |ch: usize| if self.kind == Kind::DualDelay { ch } else { 0 };
            let y = [0, 1].map(|ch| self.heads.read(tape, head(ch), sway, ch));
            wet = self.back.run(y, way);
            if self.turned > 0. {
                let z = [0, 1].map(|ch| self.heads.reversed(tape, head(ch), sway, ch));
                let z = self.side.run(z, way);
                wet = [0, 1].map(|ch| wet[ch] + (z[ch] - wet[ch]) * self.turned);
            }
        }
        let (up, down) = (pole(p.rate, 3.), pole(p.rate, 250.));
        let peak = x[0].abs().max(x[1].abs());
        let rate = if peak > self.level { up } else { down };
        self.level = flush(self.level + (peak - self.level) * rate);
        let duck = 1. / (1. + p.get(n + 5, i) * 9. * self.level);
        let gain = duck * amp(way.drive * 0.4);
        let side = (wet[0] - wet[1]) * 0.5 * p.get(n + 7, i);
        let middle = (wet[0] + wet[1]) * 0.5;
        [(middle + side) * gain, (middle - side) * gain]
    }
}
impl Trips for Echoes {
    fn send(&mut self, p: &Ramp, buf: &[f32]) {
        let Some(mut late) = self.late.take() else {
            return;
        };
        let first = late.takes.count;
        late.takes.begin(p, buf.len() / 2);
        let mut way = self.way(p);
        let n = self.common;
        let four = self.kind == Kind::FourTap;
        let sends = [0, 1, 2].map(|t| self.later + TAP + t * TAP_EACH + 2);
        let sending = four && sends.iter().any(|&n| p.from[n] > 0. || p.to[n] > 0.);
        for (i, f) in buf.chunks_exact(2).enumerate() {
            let sway = self.move_on(p, i);
            way.diffusion = p.get(n + 2, i);
            way.drive = p.get(n + 6, i);
            let mut sent = [0f32; 2];
            let back = if four {
                for t in 0..if sending { TAPS - 1 } else { 0 } {
                    self.open(p, t);
                    let mut y = [0, 1].map(|ch| self.heads.read(&self.tape, t, sway, ch));
                    self.through(t, 0, &mut y);
                    let g = p.get(sends[t], i);
                    sent = [sent[0] + y[0] * g, sent[1] + y[1] * g];
                }
                let last = TAPS - 1;
                self.open(p, last);
                let mut y = [0, 1].map(|ch| self.heads.read(&self.tape, last, sway, ch));
                self.through(last, 0, &mut y);
                y
            } else {
                let head = |ch: usize| if self.kind == Kind::DualDelay { ch } else { 0 };
                [0, 1].map(|ch| self.heads.read(&self.tape, head(ch), sway, ch))
            };
            let sent = sending.then_some(sent);
            let (_, mut lap) = self.go_round(p, i, [f[0], f[1]], back, sent, way);
            if self.kind == Kind::DualDelay {
                // Its own feedback goes through the devices as well.
                (lap.round, lap.enter) = (lap.all(), lap.x);
            }
            let at = first + i;
            late.takes.pcm[at * 2..at * 2 + 2].copy_from_slice(&lap.round);
            late.laps[at] = lap;
            self.tape.write([0.; 2]);
        }
        self.late = Some(late);
    }
    fn under_way(&mut self) -> &mut [f32] {
        match &mut self.late {
            Some(late) => &mut late.takes.pcm[..late.takes.count * 2],
            None => &mut [],
        }
    }
    fn give(&mut self, buf: &mut [f32]) {
        let Some(mut late) = self.late.take() else {
            return;
        };
        let count = late.takes.count;
        let round = &mut late.takes.pcm[..count * 2];
        for (f, lap) in round.chunks_exact_mut(2).zip(&mut late.laps) {
            lap.round = late.hold.run([f[0], f[1]]);
            let feed = self.close(*lap);
            f.copy_from_slice(&feed);
        }
        self.tape.add(round);
        let heard = &mut late.heard;
        for (take, p) in late.takes.all() {
            if let Some(t) = &take.tick {
                heard.tick(p.to, t);
            }
            let way = heard.way(&p);
            let part = &mut buf[take.from * 2..(take.from + take.frames) * 2];
            for (i, f) in part.chunks_exact_mut(2).enumerate() {
                heard.heads.behind = count - take.from - i;
                let y = heard.hear(&self.tape, &p, i, [f[0], f[1]], way);
                f.copy_from_slice(&y);
            }
        }
        late.takes.clear();
        heard.rest();
        self.rest();
        self.late = Some(late);
    }
}
