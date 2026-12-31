// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes from a sound. The chains of a replacer are struck whenever what the
//! track plays by itself comes over a threshold, on that very frame.
//!
//! How loud a stroke is shows only a moment later, so the detector looks on for
//! some frames before it says so. The track reads that much further ahead,
//! together with the latency of the chains, and everything is in time again.
use super::*;
use session::notefx::{hash, Told};

/// Frames in which a stroke shows how loud it is, in whole ticks.
pub(super) fn look(rate: Rate) -> usize {
    rate.of(128).next_multiple_of(automation::TICK as usize)
}
/// Settings behind the gain.
pub(super) const MIX: usize = 1;
const THRESHOLD: usize = 2;
const LOW: usize = 3;
const HIGH: usize = 4;
const HOLD: usize = 5;
const KEY: usize = 6;
const VELOCITY: usize = 7;
const COUNT: usize = 8;
pub(super) const SPECS: &[Spec] = &[
    GAIN,
    lin("Mix", 0., 1., 1., Unit::Percent),
    lin("Threshold", -60., 0., -24., Unit::Db),
    sound::log("Low cut", 20., 20_000., 20., Unit::Hz),
    sound::log("High cut", 20., 20_000., 20_000., Unit::Hz),
    sound::log("Hold", 5., 2_000., 60., Unit::Ms),
    key("Key", 60.),
    lin("Level to velocity", 0., 1., 1., Unit::Percent),
];
/// Frames between two looks at the settings.
const EVERY: u64 = 16;
/// How far below the threshold it has to fall again, and how much louder than
/// what still rings another stroke is.
const BACK: f32 = 0.7;
const RISE: f32 = 2.;

#[derive(Clone, Copy)]
enum State {
    Rest,
    /// It has been struck, and this is its peak so far.
    Struck(u64, f32),
    /// Its note is held since that frame.
    Held(u64, u64),
}
/// Two poles for one side, below or above a cutoff.
#[derive(Clone, Copy, Default)]
struct Poles([[f32; 2]; 2]);
impl Poles {
    fn run(&mut self, side: usize, x: f32, k: f32) -> f32 {
        let [a, b] = &mut self.0[side];
        *a += k * (x - *a);
        *b += k * (*a - *b);
        *b
    }
}
pub(super) struct Replacer {
    rate: Rate,
    lines: Vec<Line>,
    values: [f32; COUNT],
    state: State,
    level: f32,
    low: Poles,
    /// The second half of what is taken away below.
    lower: Poles,
    high: Poles,
    /// The sound itself waits for the notes.
    pub dry: Wait,
    pub told: Vec<Told>,
}
impl Replacer {
    pub fn new(rig: &Rig, lines: &mut Vec<Line>, rate: Rate) -> Self {
        let specs = rig.specs();
        let line = |k: usize| {
            let rest = specs[k].norm(rig.params[k]);
            automation::one(lines, Param::Rig(k as u8), rest, rate)
        };
        Self {
            rate,
            lines: (MIX..COUNT).map(line).collect(),
            values: std::array::from_fn(|k| rig.params[k]),
            state: State::Rest,
            level: 0.,
            low: Poles::default(),
            lower: Poles::default(),
            high: Poles::default(),
            dry: Wait::default(),
            told: Vec::with_capacity(BLOCK),
        }
    }
    pub fn visit(&mut self, f: Visit) {
        self.lines.iter_mut().for_each(f);
    }
    /// What comes out in the end follows the song as late as it is.
    pub fn late(&mut self, frames: usize) {
        self.lines[0].behind(frames);
        self.dry = Wait::new(frames);
    }
    fn look(&mut self, at: u64) {
        for (k, l) in self.lines.iter_mut().enumerate().skip(1) {
            self.values[MIX + k] = SPECS[MIX + k].value(l.at(at));
        }
    }
    pub fn mix(&mut self, at: u64) -> f32 {
        self.lines[0].at(at)
    }
    /// Listen to some frames of the timeline and note who is struck.
    pub fn listen(&mut self, start: u64, shift: u64, pcm: &[f32]) {
        self.told.clear();
        let rate = self.rate.f32();
        let fall = (-1. / (0.012 * rate)).xexp();
        let pole = |hz: f32| 1. - (-std::f32::consts::TAU * hz / rate).xexp();
        let look = look(self.rate) as u64;
        let mut next = start;
        let [mut over, mut low, mut high, mut hold] = [0.; 4];
        for (i, f) in pcm.chunks_exact(2).enumerate() {
            let at = start + i as u64;
            if at >= next {
                self.look(at);
                next = (at / EVERY + 1) * EVERY;
                over = 10f32.xpowf(self.values[THRESHOLD] / 20.);
                low = match self.values[LOW] {
                    hz if hz <= 20.5 => 0.,
                    hz => pole(hz),
                };
                high = match self.values[HIGH] {
                    hz if hz >= 19_900. => 1.,
                    hz => pole(hz),
                };
                hold = (self.values[HOLD] * rate / 1_000.).round();
            }
            let mut now = 0f32;
            for (side, x) in f.iter().enumerate() {
                let mut x = if x.is_finite() { *x } else { 0. };
                if low > 0. {
                    x -= self.low.run(side, x, low);
                    x -= self.lower.run(side, x, low);
                }
                if high < 1. {
                    x = self.high.run(side, x, high);
                }
                now = now.max(x.abs());
            }
            let rest = self.level * fall;
            self.level = rest.max(now);
            let frame = at + shift;
            match self.state {
                State::Rest if now >= over => self.state = State::Struck(frame, now),
                State::Rest => {}
                State::Struck(since, peak) => {
                    let peak = peak.max(now);
                    self.state = State::Struck(since, peak);
                    if frame >= since + look {
                        let id = hash(0x5E9A, frame);
                        self.tell(frame, id, Some(peak));
                        self.state = State::Held(frame, id);
                    }
                }
                State::Held(since, id) if frame >= since + hold as u64 => {
                    let again = now >= over && now > rest * RISE;
                    if again || self.level < over * BACK {
                        self.tell(frame, id, None);
                        self.state = match again {
                            true => State::Struck(frame, now),
                            false => State::Rest,
                        };
                    }
                }
                State::Held(..) => {}
            }
        }
    }
    fn tell(&mut self, frame: u64, id: u64, peak: Option<f32>) {
        let loud = peak.map_or(0., |p| 1. + 126. * (1. + p.max(1e-6).xlog10() / 3.));
        let follow = self.values[VELOCITY];
        let velocity = 100. + (loud - 100.) * follow;
        if self.told.len() < self.told.capacity() {
            self.told.push(Told {
                frame,
                id,
                on: peak.is_some(),
                key: self.values[KEY].round() as u8,
                velocity: velocity.round().clamp(1., 127.) as u8,
                channel: 0,
                expression: Default::default(),
                glide: 1,
            });
        }
    }
}
