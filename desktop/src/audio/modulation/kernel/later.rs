// SPDX-License-Identifier: GPL-3.0-or-later
//! What the later kinds of modulators give at a frame.
//!
//! Those that take others in are worked out where all of them are looked at,
//! by `join`. Until then `advance` only keeps count of the time.
use super::{
    super::kinds::{
        BLEND_HEAD, CORNERS, COUNT_HEAD, DRAWN_HEAD, FEEDS, PATH_HEAD, POINTS, POINT_EACH,
        RESHAPE_HEAD, SEGMENTS, SETS_HEAD, SIDES, VOICE_HEAD,
    },
    super::{shapes, shaping, spreads},
    draw, frames, lerp, order, ranged, shape, soft, Hill, Kind, Lengths, Moment, Stage, State,
    Struck, STAGE_EACH,
};
use crate::{
    audio::{
        automation::ease,
        curves::modulated,
        exact::Exact,
        modular::dsp::{Blend, Table},
    },
    session::{
        carried::{Carry, Place, Trace},
        rate::Rate,
    },
};

/// What a track knows about a note besides its key and velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    /// How many notes have begun since playback did, with this one.
    pub count: u32,
    /// MIDI channel from zero, or `UNKNOWN`.
    pub channel: u8,
    /// The lowest place in the chord that was free.
    pub place: u8,
}
impl Tag {
    pub const UNKNOWN: u8 = u8::MAX;
}
impl Default for Tag {
    fn default() -> Self {
        Self {
            count: 0,
            channel: Self::UNKNOWN,
            place: 0,
        }
    }
}
/// None of several.
const NONE: u8 = u8::MAX;
/// An input counts as a trigger when it rises beyond this, and can do so again
/// once it was a little lower.
const EDGE: f32 = 0.5;
const REARM: f32 = 0.45;

/// Everything the later kinds remember besides.
#[derive(Clone, Copy, Debug)]
pub(super) struct More {
    /// What the meter keeps of a peak from frame to frame.
    keep: f32,
    /// The last tempo that was known.
    tempo: f64,
    /// Frames that have passed since the inputs were looked at.
    wait: f32,
    /// Where the song was, or the bars it has come to.
    place: f64,
    /// Triggers so far, or the last step that was taken.
    count: i64,
    aux: [f32; 4],
    tag: Tag,
    stack: [u8; 2],
    /// The one of several that counts now, and the one before.
    pick: [u8; 2],
    /// It has stood somewhere.
    begun: bool,
    high: bool,
    fresh: bool,
    /// On its way back through a loop.
    back: bool,
    /// The curve of the note, how far it has come, and frames whose beats have
    /// not been counted yet.
    trace: Option<&'static Trace>,
    run: Place,
    ahead: f64,
}
impl More {
    /// Keep what a follower heard for its meter.
    pub fn meter(&mut self, heard: &[f32]) {
        self.aux[1] = shapes::peak(self.aux[1], heard, self.keep);
    }
}
impl More {
    pub fn at(own: Rate) -> Self {
        Self {
            keep: own.keep(shapes::KEEP),
            tempo: 0.,
            wait: 0.,
            place: 0.,
            count: 0,
            aux: [0.; 4],
            tag: Tag::default(),
            stack: [0; 2],
            pick: [NONE; 2],
            begun: false,
            high: false,
            fresh: false,
            back: false,
            trace: None,
            run: Place::default(),
            ahead: 0.,
        }
    }
}

/// A curve through points, each a place, a level and the bend of the way to
/// the next one. Its ends extend to both sides, and a place that lies before
/// the last one counts as that.
#[cfg(test)]
pub fn curve(points: &[f32], count: usize, x: f32) -> f32 {
    lined(points, &[], count, x)
}
/// The same with the ways of its lines, see `Ways::codes`.
pub fn lined(points: &[f32], ways: &[f32], count: usize, x: f32) -> f32 {
    let mut last: Option<[f32; 3]> = None;
    for (i, q) in points.chunks_exact(POINT_EACH).take(count).enumerate() {
        let place = last.map_or(q[0], |a| q[0].max(a[0]));
        if place > x {
            return match last {
                Some([from, level, bend]) => {
                    let way = ways.get(i - 1).copied().unwrap_or(0.);
                    let part = modulated(way, (x - from) / (place - from), bend);
                    lerp(level, q[1], part)
                }
                None => q[1],
            };
        }
        last = Some([place, q[1], q[2]]);
    }
    last.map_or(0., |a| a[1])
}

/// The curve of a modulator whose points begin at `head`, from all it is set to.
fn traced(kind: Kind, p: &[f32], head: usize, x: f32) -> f32 {
    let end = head + POINTS * POINT_EACH;
    let count = p[0] as usize + 1 + p[end] as usize;
    lined(&p[head..end], &p[kind.specs().len()..], count, x)
}

/// A shape between those of a set, from -1 to 1. `t` is the place in its
/// cycle, 0 to 1.
pub fn scan(set: usize, position: f32, t: f32) -> f32 {
    let last = places(set);
    let at = position.clamp(0., 1.) * last as f32;
    let i = (at as usize).min(last - 1);
    let one = |k: usize| single(set, k, t);
    let part = at - i as f32;
    if part <= 0. {
        one(i)
    } else {
        lerp(one(i), one(i + 1), part)
    }
}
/// Steps from the first shape of a set to its last.
fn places(set: usize) -> usize {
    match set {
        0 => 3,
        1 | 7 => 7,
        2 => 4,
        _ => 5,
    }
}
fn single(set: usize, k: usize, t: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let leaning = |peak: f32| {
        if t < peak {
            2. * t / peak - 1.
        } else {
            1. - 2. * (t - peak) / (1. - peak)
        }
    };
    match set {
        0 => shape([0, 1, 2, 4][k], t as f64, 0.5, 0),
        1 => (TAU * (k + 1) as f32 * t).xsin(),
        2 => {
            if t < [0.5, 0.35, 0.2, 0.1, 0.05][k] {
                1.
            } else {
                -1.
            }
        }
        3 => {
            let n = [2., 3., 4., 6., 8., 16.][k];
            2. * (t * n).floor().min(n - 1.) / (n - 1.) - 1.
        }
        4 => ((TAU * t).xsin() * (k + 1) as f32 * PI / 2.).xsin(),
        5 => leaning([0.5, 0.4, 0.3, 0.2, 0.1, 0.02][k]),
        6 => 2. * (PI * (k + 1) as f32 * t).xsin().abs() * (1. - t) - 1.,
        _ => {
            // Eight numbers around a circle.
            let x = t.clamp(0., 1.) * 8.;
            let i = (x as i64).min(7);
            let level = |i: i64| draw(k as u32 + 0x5CA7, i % 8);
            2. * lerp(level(i), level(i + 1), soft(x - i as f32)) - 1.
        }
    }
}
/// Where a beat lies when every second part of a pair comes late: the straight
/// beat that sounds at `beat`. The same as the swing of notes.
fn unswung(beat: f64, grid: f64, swing: f64) -> f64 {
    let base = (beat / (grid * 2.)).floor() * grid * 2.;
    let (at, late) = (beat - base, grid * (1. + swing));
    base + if at < late {
        at / (1. + swing)
    } else {
        grid + (at - late) / (1. - swing)
    }
}

/// The number, 0 to 1, that Stack position draws for a voice.
pub fn chance(p: &[f32], own: u32, seed: u32, at: usize) -> f32 {
    let note = if p[1] >= 0.5 { seed } else { 0 };
    let chosen = (p[2] as u32 + 1).wrapping_mul(0x9E37_79B9);
    draw(own ^ chosen ^ note, at as i64)
}

/// The looped path.
struct Long<'a> {
    p: &'a [f32],
    /// Frames for each frame that is written.
    slow: f32,
    rate: Rate,
}
impl<'a> Long<'a> {
    fn new(p: &'a [f32], tempo: f64, rate: Rate) -> Self {
        // Written for 120 beats a minute.
        let slow = if p[2] >= 0.5 && tempo > 0. {
            (2. / rate.f64() / tempo) as f32
        } else {
            1.
        };
        Self {
            p,
            slow: slow / p[3].max(1e-3),
            rate,
        }
    }
    /// How many more than the first settings say: segments, and those that the
    /// loop begins and ends with.
    fn more(&self, i: usize) -> usize {
        self.p[PATH_HEAD + SEGMENTS * STAGE_EACH + i] as usize
    }
    fn last(&self) -> usize {
        (self.p[0] as usize + self.more(0)).min(SEGMENTS - 1)
    }
    /// How far the way through a segment has got.
    fn way(&self, i: usize, t: f32) -> f32 {
        let way = self.p.get(Kind::Path.specs().len() + i);
        modulated(way.copied().unwrap_or(0.), t, self.each(i)[2])
    }
    fn each(&self, i: usize) -> &[f32] {
        &self.p[PATH_HEAD + i * STAGE_EACH..][..STAGE_EACH]
    }
    /// The level that a segment starts from.
    fn before(&self, i: usize) -> f32 {
        i.checked_sub(1).map_or(self.p[1], |j| self.each(j)[1])
    }
    /// Where it is while nothing goes on.
    fn rest(&self) -> f32 {
        if self.p[12] >= 0.5 {
            0.
        } else {
            0.5
        }
    }
    fn length(&self, i: usize) -> f64 {
        // A loop of segments without any length must still get on.
        (frames(self.each(i)[0], self.rate) * self.slow).max(1.) as f64
    }
    fn ends(&self) -> (usize, usize) {
        let [from, to] = [1, 2].map(|i| self.p[5 + i] as usize + self.more(i));
        (from, to.min(self.last()))
    }
    fn looped(&self, s: &State) -> bool {
        let on = match self.p[4] as usize {
            0 => false,
            1 => s.gate,
            _ => true,
        };
        let (from, to) = self.ends();
        on && from <= to
    }
    fn level(&self, s: &State) -> f32 {
        match s.stage {
            Stage::Idle | Stage::Wait => self.rest(),
            Stage::Run(i) => {
                let e = self.each(i as usize);
                if s.more.back {
                    lerp(
                        self.before(i as usize),
                        e[1],
                        self.way(i as usize, 1. - s.t),
                    )
                } else {
                    lerp(s.from, e[1], self.way(i as usize, s.t))
                }
            }
            Stage::Held => self.each(self.last())[1],
            Stage::Release => lerp(s.from, self.rest(), ease(s.t, self.p[10])),
        }
    }
    fn len(&self, stage: Stage) -> Option<f64> {
        match stage {
            Stage::Run(i) => Some(self.length(i as usize)),
            Stage::Release => Some((frames(self.p[9], self.rate) * self.slow) as f64),
            _ => None,
        }
    }
    /// The stage is over. Go on to the next one.
    fn next(&self, s: &mut State) {
        let Stage::Run(i) = s.stage else {
            (s.stage, s.t) = (Stage::Idle, 0.);
            return;
        };
        let i = i as usize;
        let (from, to) = self.ends();
        let (on, there) = (self.looped(s), self.p[5] >= 0.5);
        let next = if s.more.back {
            s.from = self.before(i);
            if on && i > from {
                Some(i - 1)
            } else {
                s.more.back = false;
                Some(i)
            }
        } else {
            s.from = self.each(i)[1];
            if on && i == to {
                s.more.back = there;
                Some(if there { to } else { from })
            } else {
                Some(i + 1).filter(|i| *i <= self.last())
            }
        };
        s.t = 0.;
        s.stage = next.map_or(Stage::Held, |i| Stage::Run(i as u8));
    }
    /// Move on by any number of frames.
    fn go(&self, s: &mut State, mut left: f64) {
        // A settings change can have taken the last segments away.
        if let Stage::Run(i) = s.stage {
            s.stage = Stage::Run((i as usize).min(self.last()) as u8);
        }
        while let Some(len) = self.len(s.stage).filter(|_| left > 0.) {
            let need = (1. - s.t as f64) * len;
            if left < need {
                s.t += (left / len) as f32;
                return;
            }
            left -= need;
            self.next(s);
            let (from, to) = self.ends();
            if s.stage == Stage::Run(from as u8) && !s.more.back && self.looped(s) {
                // Whole rounds lead back here.
                let round: f64 = (from..=to).map(|i| self.length(i)).sum();
                let there = self.p[5] >= 0.5;
                let round = if there { 2. * round } else { round };
                if left >= round && !there {
                    // Behind the first round it starts from where the last ended.
                    s.from = self.each(to)[1];
                }
                left %= round;
            }
        }
    }
    fn start(&self, s: &mut State, from: f32) {
        (s.from, s.stage, s.t) = (from, Stage::Run(0), 0.);
        s.more.back = false;
    }
}
/// The envelope of a key that has come up.
fn after(p: &[f32], rate: Rate) -> Hill {
    Hill {
        wait: 0.,
        lens: [0, 1, 2].map(|i| frames(p[i], rate)),
        sustain: 0.,
        release: 0.,
        up: p[3],
        down: p[4],
    }
}
/// How much each corner counts. All of them together make one.
fn weights(p: &[f32], out: &mut [f32; CORNERS]) {
    let count = if p[0] >= 0.5 { 8 } else { 4 };
    let (x, y) = (p[2].clamp(0., 1.), p[3].clamp(0., 1.));
    out.fill(0.);
    if p[1] < 0.5 {
        let at = x * (count - 1) as f32;
        let i = (at as usize).min(count - 2);
        (out[i], out[i + 1]) = (1. - (at - i as f32), at - i as f32);
    } else if count == 4 {
        // Lower left, lower right, upper left, upper right.
        *out = [
            (1. - x) * (1. - y),
            x * (1. - y),
            (1. - x) * y,
            x * y,
            0.,
            0.,
            0.,
            0.,
        ];
    } else {
        // Around a square, from its lower left corner towards the right. In
        // the middle all of them are alike.
        let (a, b) = (2. * x - 1., 2. * y - 1.);
        let r = a.abs().max(b.abs());
        let even = (1. - r) / 8.;
        out.fill(even);
        if r > 0. {
            let (a, b) = (a / r, b / r);
            let at = if b <= -1. {
                a + 1.
            } else if a >= 1. {
                b + 3.
            } else if b >= 1. {
                5. - a
            } else {
                7. - b
            };
            let i = at as usize;
            out[i % 8] += r * (1. - (at - i as f32));
            out[(i + 1) % 8] += r * (at - i as f32);
        }
    }
}
/// Where the corners of a blend are drawn, across and up, 0 to 1.
pub fn corner(p: &[f32], i: usize) -> [f32; 2] {
    let count = if p[0] >= 0.5 { 8 } else { 4 };
    if p[1] < 0.5 {
        return [i as f32 / (count - 1) as f32, 0.5];
    }
    if count == 4 {
        return [(i % 2) as f32, (i / 2) as f32];
    }
    [
        [0., 0.],
        [0.5, 0.],
        [1., 0.],
        [1., 0.5],
        [1., 1.],
        [0.5, 1.],
        [0., 1.],
        [0., 0.5],
    ][i % 8]
}

impl State {
    fn tempo(&mut self, now: &Moment) -> Moment {
        if now.tempo > 0. {
            self.more.tempo = now.tempo;
        }
        Moment {
            tempo: self.more.tempo,
            ..*now
        }
    }
    /// Move towards a value, starting on it.
    fn trail(&mut self, to: f32, ms: f32, dt: f32) {
        let len = self.frames(ms);
        if len <= 0. || !self.more.begun {
            (self.level, self.more.begun) = (to, true);
        } else {
            self.level = to + (self.level - to) * (-dt / len).xexp();
        }
    }
    /// On or off, with a time for the way there.
    fn switch(&mut self, on: bool, rise: f32, fall: f32, dt: f32) {
        let (to, len) = if on {
            (1., self.frames(rise))
        } else {
            (0., self.frames(fall))
        };
        let first = !std::mem::replace(&mut self.more.begun, true);
        let step = if len > 0. && !first { dt / len } else { 1. };
        self.level += (to - self.level).clamp(-step, step);
    }
    /// One of several is chosen. The way to its value takes some time.
    fn choose(&mut self, now: u8, ms: f32, dt: f32, value: impl Fn(u8) -> f32) {
        if !std::mem::replace(&mut self.more.begun, true) {
            self.more.pick = [now; 2];
            self.t = 1.;
        } else if self.more.pick[0] != now {
            self.from = self.level;
            self.more.pick = [now, self.more.pick[0]];
            self.t = 0.;
        }
        let len = self.frames(ms);
        self.t = if len > 0. {
            (self.t + dt / len).min(1.)
        } else {
            1.
        };
        self.level = lerp(self.from, value(now), self.t);
    }
    /// How much of one of several counts on this way.
    fn chosen(&self, i: usize) -> f32 {
        let is = |k: u8| usize::from(k) == i;
        let [now, was] = self.more.pick;
        match (is(now), is(was)) {
            (true, true) => 1.,
            (true, false) => self.t,
            (false, true) => 1. - self.t,
            _ => 0.,
        }
    }
    /// An input has risen far enough to count.
    fn rises(&mut self, x: f32) -> bool {
        let high = if self.more.high { REARM } else { EDGE };
        let was = std::mem::replace(&mut self.more.high, x >= high);
        self.more.high && !was
    }
    fn hertz(beats: f32, hz: f32, length: f32) -> (bool, f64) {
        if beats >= 0.5 {
            (true, 1. / Lengths::beats(length))
        } else {
            (false, hz as f64)
        }
    }
    /// The note's place among all of them, from zero.
    fn nth(&self) -> i64 {
        self.more.tag.count.max(1) as i64 - 1
    }
    /// What the track knows about the note that was struck last.
    pub fn tell(&mut self, tag: Tag) {
        self.more.tag = tag;
    }
    /// Take in a value that comes from outside of all modulators: a knob of the
    /// project. A value of another kind of source would come in here as well.
    pub fn supply(&mut self, value: f32) {
        self.more.aux[0] = value;
    }
    /// Take on the curve that a note carries for a setting, by its number.
    pub fn carry(&mut self, c: &Carry, setting: u32) {
        self.more.trace = c.find(setting);
        (self.more.run, self.more.ahead) = (c.place(), 0.);
    }
    /// Take in where the song is: its share, the bars that have passed, the
    /// beats since the last change of tempo, beats a minute, and whether the
    /// song goes on at all and plays a fill.
    pub fn place(&mut self, share: f32, bars: f64, beats: f64, bpm: f32, on: [bool; 2]) {
        let on = f32::from(on[0]) + 2. * f32::from(on[1]);
        self.more.aux = [share, beats.rem_euclid(1.) as f32, bpm, on];
        self.more.place = bars;
    }

    pub(super) fn advance_later(
        &mut self,
        table: Option<&Table>,
        kind: Kind,
        p: &[f32],
        now: &Moment,
        dt: f32,
        heard: &[f32],
    ) {
        let blind = now.tempo <= 0.;
        let now = &self.tempo(now);
        self.more.wait += dt;
        match kind {
            Kind::Drawn => {
                let noted = p[6] >= 0.5;
                let (beats, rate) = Self::hertz(p[1], p[2], p[3]);
                self.turn(now, dt, noted, beats, rate);
                if p[8] > super::super::LEAST && (noted || !blind) {
                    self.trail(self.drawn(p, now), p[8], dt);
                }
            }
            Kind::Scan => {
                let noted = p[7] >= 0.5;
                let (beats, rate) = Self::hertz(p[2], p[3], p[4]);
                self.turn(now, dt, noted, beats, rate);
                if p[8] > super::super::LEAST && (noted || !blind) {
                    self.trail(self.scanned(table, p, now), p[8], dt);
                }
            }
            Kind::Swung => {
                // Counts beats, so that its swing falls on those of the note.
                self.turn(now, dt, p[9] >= 0.5, true, 1.);
            }
            Kind::Vibrato => {
                let (beats, rate) = Self::hertz(p[2], p[3], p[4]);
                // It begins at the root of its shape when the delay is over.
                let on = (self.age as f32 - self.frames(p[5])).clamp(0., dt);
                self.turn(now, on, true, beats, rate);
                self.trail(self.touch[0].clamp(0., 1.), 5., dt);
            }
            Kind::Path => {
                let long = Long::new(p, now.tempo, self.own);
                let beats = p[2] >= 0.5 && !blind;
                let step = match beats {
                    true => now.even(dt as f64),
                    false => dt as f64,
                };
                if p[11] < 2. || blind {
                    long.go(self, step);
                    self.more.place += dt as f64;
                    return;
                }
                let on = self.more.begun && (now.frame - self.more.place - dt as f64).abs() < 2.;
                if on {
                    long.go(self, step);
                } else {
                    // All the way from the beginning of the song.
                    self.gate = true;
                    long.start(self, p[1]);
                    long.go(
                        self,
                        match beats {
                            // As long as all beats so far would take here.
                            true => (now.beat / now.tempo).max(0.),
                            false => now.frame.max(0.),
                        },
                    );
                }
                (self.more.begun, self.more.place) = (true, now.frame);
            }
            Kind::After => {
                let hill = after(p, self.own);
                self.run(dt, |s| hill.len(s.stage), |s| hill.next(s.stage));
            }
            Kind::Cue => {
                let hill = Hill::new(Kind::Adsr, p, self.own);
                let on = |s: &mut Self, n: usize| {
                    s.run(n as f32, |s| hill.len(s.stage), |s| hill.next(s.stage));
                };
                let mut since = 0;
                for (i, x) in heard.iter().enumerate() {
                    if *x == self.more.aux[0] {
                        continue;
                    }
                    on(self, i - since);
                    since = i;
                    self.more.aux[0] = *x;
                    self.from = hill.level(self);
                    self.t = 0.;
                    if *x == 0. {
                        self.stage = Stage::Release;
                    } else {
                        self.stage = hill.first();
                        self.more.aux[1] = x.abs();
                    }
                }
                on(self, heard.len() - since);
            }
            Kind::Pitches => {
                let key = (self.key.round() as i64).rem_euclid(12) as u8;
                let held = self.gate || p[13] < 0.5;
                let key = if held { key } else { NONE };
                self.choose(key, p[12], dt, |k| p.get(k as usize).copied().unwrap_or(0.));
            }
            Kind::Channel => {
                let known = self.more.tag.channel;
                let channel = if known == Tag::UNKNOWN {
                    p[SIDES + 2] as u8
                } else {
                    known % SIDES as u8
                };
                let held = self.gate || p[SIDES + 1] < 0.5;
                let channel = if held { channel } else { NONE };
                self.choose(channel, p[SIDES], dt, |k| {
                    p.get(k as usize).copied().unwrap_or(0.)
                });
            }
            Kind::Carried => {
                let Some(t) = self.more.trace else {
                    self.level = self.more.aux[0];
                    return;
                };
                let run = &mut self.more.run;
                run.frames += dt as f64;
                self.more.ahead += dt as f64;
                // Where nobody knows the tempo, it is made up for at the next
                // look.
                if now.tempo > 0. {
                    run.beats += now.gone(std::mem::take(&mut self.more.ahead));
                }
                self.level = t.at(*run);
            }
            Kind::Global => self.trail(ranged(2. * self.more.aux[0] - 1., p[1]), p[2], dt),
            Kind::Offered => {
                let low = if p[1] < 0.5 { -1. } else { 0. };
                self.trail(self.more.aux[0].clamp(low, 1.), p[2], dt);
            }
            Kind::VoltIn => {
                self.level = super::super::volts::follow(p, &mut self.more.aux[0], heard, self.own);
            }
            _ => {}
        }
    }
    /// A follower that takes the mean of what it hears, or of its power, before
    /// it goes up or down with that.
    pub(super) fn averaged(&mut self, p: &[f32], heard: &[f32]) {
        let pole = |ms: f32| match self.frames(ms) {
            n if n > 0. => 1. - (-1. / n).xexp(),
            _ => 1.,
        };
        let rates = [pole(p[1]), pole(p[2])];
        let (over, power) = (pole(p[7]), p[6] >= 1.5);
        let ways = shapes::Ways::new(p, self.own);
        self.more.meter(heard);
        for x in heard {
            let x = if power { x * x } else { *x };
            let mean = &mut self.more.aux[0];
            *mean += (x - *mean) * over;
            let x = if power { mean.sqrt() } else { *mean };
            if let Some(ways) = &ways {
                self.level = ways.follow(self.level, x);
                continue;
            }
            let rate = rates[usize::from(x <= self.level)];
            self.level += (x - self.level) * rate;
        }
        for x in [&mut self.level, &mut self.more.aux[0]] {
            if *x < 1e-15 {
                *x = 0.;
            }
        }
    }
    /// The peaks that a follower hears, behind its filters and its gain.
    pub fn hears(&self, p: &[f32]) -> f32 {
        self.more.aux[1] * 10f32.xpowf(p[3] / 20.)
    }
    /// The sound itself goes through gain, filter and rectifier, frame by frame.
    pub fn wave(&mut self, p: &[f32], heard: &[f32], mut each: impl FnMut(usize, f32)) {
        let gain = 10f32.xpowf(p[1] / 20.);
        let low = p[2] >= 0.5;
        let pole = 1. - (-std::f32::consts::TAU * p[3] / self.own.f32()).xexp();
        let size = p[4] >= 0.5;
        for (i, x) in heard.iter().enumerate() {
            let mut x = x * gain;
            if low {
                let [a, b, ..] = &mut self.more.aux;
                *a += (x - *a) * pole;
                *b += (*a - *b) * pole;
                x = *b;
            }
            let x = if size { x.abs() } else { x };
            self.level = x.clamp(-1., 1.);
            each(i, self.level);
        }
        for x in &mut self.more.aux[..2] {
            if x.abs() < 1e-15 {
                *x = 0.;
            }
        }
    }
    fn drawn(&self, p: &[f32], now: &Moment) -> f32 {
        let noted = p[6] >= 0.5;
        let mut at = self.cycles(now, noted) + p[4] as f64;
        if p[6] >= 1.5 {
            at += draw(self.seed ^ 0xD1CE, 3) as f64;
        }
        let at = match p[7] as usize {
            0 => at.rem_euclid(1.),
            1 => at.clamp(0., 1.),
            _ => {
                let way = at.rem_euclid(2.);
                way.min(2. - way)
            }
        };
        let v = traced(Kind::Drawn, p, DRAWN_HEAD, at as f32);
        ranged(2. * v - 1., p[5])
    }
    fn scanned(&self, table: Option<&Table>, p: &[f32], now: &Moment) -> f32 {
        let at = self.cycles(now, p[7] >= 0.5) + p[5] as f64;
        let at = at.rem_euclid(1.) as f32;
        let (set, how) = (p[0] as usize, Blend::of(p[9]));
        let x = match table {
            // Slow enough for every harmonic. They may meet above full scale.
            Some(t) => t.blend(how, p[1], at, t.top(1e-6)).clamp(-1., 1.),
            None => scan(set, how.share_among(places(set), p[1]), at),
        };
        ranged(x, p[6])
    }
    /// Work out one that takes others in. `x` has what they give, and `wired`
    /// whether there is anybody.
    pub fn join(
        &mut self,
        kind: Kind,
        p: &[f32],
        x: &[f32; FEEDS],
        wired: [bool; FEEDS],
        now: &Moment,
        own: u32,
    ) {
        let now = &self.tempo(now);
        let dt = std::mem::take(&mut self.more.wait);
        match kind {
            Kind::Ramp => {
                let again = self.rises(x[0]) && p[0] < 2.;
                let beats = p[1] >= 0.5;
                let len = if beats {
                    Lengths::beats(p[3]) * (p[4] as f64 + 1.)
                } else {
                    p[2] as f64 / 1000.
                };
                let delay = self.frames(p[5]);
                if p[0] >= 2. {
                    self.turn(now, 0., false, beats, 1. / len);
                    let late = match beats {
                        true => now.gone(delay as f64),
                        false => delay as f64 * (1. / self.own.f64()),
                    };
                    self.more.place = self.cycles(now, false) - late / len;
                    return;
                }
                if again {
                    // It was somewhere between the last look and this one.
                    (self.phase, self.more.aux[0]) = (0., 0.);
                    self.more.place = 0.;
                    return;
                }
                let waits = (delay - self.more.aux[0]).clamp(0., dt);
                self.more.aux[0] += waits;
                self.turn(now, dt - waits, true, beats, 1. / len);
                self.more.place = self.phase;
            }
            Kind::Sets => {
                let count = p[0] as i64 + 1;
                let len = Lengths::beats(p[2]);
                let seed = if p[1] == 1. { own ^ self.seed } else { own };
                let step = match p[1] as usize {
                    0 => (now.beat / len).floor() as i64,
                    1 => {
                        self.turn(now, dt, true, true, 1. / len);
                        self.phase.floor() as i64
                    }
                    2 => self.nth(),
                    _ => {
                        if self.rises(x[0]) {
                            self.more.count += 1;
                        }
                        self.more.count
                    }
                };
                let pick = order(p[4] as usize, step, count, seed) as u8;
                // The same step can come twice in a row.
                self.choose(pick, p[3], dt, |_| 1.);
            }
            Kind::Reshape => {
                let at = match p[1] as usize {
                    0 if p[2] >= 0.5 => x[0],
                    0 => (x[0] + 1.) / 2.,
                    1 => self.key / 127.,
                    _ => self.velocity,
                };
                let v = traced(kind, p, RESHAPE_HEAD, at.clamp(0., 1.));
                self.level = ranged(2. * v - 1., p[3]);
            }
            Kind::Formula => {
                let both = |v: f32| if p[1] >= 0.5 { v } else { 2. * v - 1. };
                let at = match p[0] as usize {
                    0 => x[0],
                    1 => both(self.key / 127.),
                    _ => both(self.velocity),
                };
                self.level = shaping::formed(p, at);
            }
            Kind::Hold => {
                let take = match p[0] as usize {
                    0 => {
                        let (beats, rate) = Self::hertz(p[1], p[2], p[3]);
                        self.turn(now, 0., false, beats, rate);
                        let step = self.cycles(now, false).floor() as i64;
                        std::mem::replace(&mut self.more.count, step) != step
                    }
                    1 => std::mem::take(&mut self.more.fresh),
                    _ => self.rises(x[1]),
                };
                if take || !self.more.begun {
                    self.from = x[0].clamp(-1., 1.);
                }
                self.trail(self.from, p[4], dt);
            }
            Kind::Select => {
                let last = p[1] + 1.;
                let at = p[0].clamp(0., 1.) * last;
                let to = if p[2] < 0.5 {
                    x[(at.round() as usize).min(FEEDS - 1)]
                } else {
                    let i = (at as usize).min(FEEDS - 2);
                    lerp(x[i], x[i + 1], at - i as f32)
                };
                self.trail(to.clamp(-1., 1.), p[3], dt);
            }
            Kind::Mix => {
                let sum: f32 = x.iter().zip(p).map(|(x, level)| x * level).sum();
                let n = wired.iter().filter(|w| **w).count();
                let share = if p[4] >= 0.5 { n.max(1) } else { 1 };
                self.level = (sum / share as f32).clamp(-1., 1.);
            }
            Kind::Compare => {
                // It has to come back over the whole gap to turn around.
                let (level, half) = (p[0], p[1] / 2.);
                let high = if self.more.high {
                    x[0] >= level - half
                } else {
                    x[0] > level + half
                };
                self.more.high = high;
                self.switch(high != (p[2] >= 0.5), p[3], p[4], dt);
            }
            Kind::Toggle => {
                let turns = if p[0] < 0.5 {
                    self.more.tag.count as i64
                } else {
                    if self.rises(x[0]) {
                        self.more.count += 1;
                    }
                    self.more.count
                };
                let turns = turns / (p[1] as i64 + 1) + i64::from(p[2] >= 0.5);
                self.switch(turns % 2 == 1, p[3], p[4], dt);
            }
            _ => {}
        }
    }
    /// False for those that `read` works out.
    pub(super) fn give_later(
        &self,
        table: Option<&Table>,
        kind: Kind,
        p: &[f32],
        now: &Moment,
        own: u32,
        out: &mut [f32],
    ) -> bool {
        // Some have a value of their own for each output behind the first.
        let mut each = |first: f32, f: &dyn Fn(usize) -> f32| {
            out[0] = first;
            for (i, y) in out[1..].iter_mut().enumerate() {
                *y = f(i);
            }
        };
        let amount = |head: usize, i: usize| p.get(head + i).copied().unwrap_or(0.);
        let none = |_: usize| 0.;
        let smooth = |i: usize| p[i] > super::super::LEAST;
        match kind {
            Kind::Drawn if smooth(8) => each(self.level, &none),
            Kind::Drawn => each(self.drawn(p, now), &none),
            Kind::Scan if smooth(8) => each(self.level, &none),
            Kind::Scan => each(self.scanned(table, p, now), &none),
            Kind::Swung => {
                let noted = p[9] >= 0.5;
                let grid = if p[4] >= 0.5 { 0.5 } else { 0.25 };
                let beat = unswung(self.cycles(now, noted), grid, p[3].min(0.95) as f64);
                let cycles = beat / Lengths::beats(p[1]) * (p[2] as f64 + 1.) + p[6] as f64;
                let seed = if noted { own ^ self.seed } else { own };
                each(
                    ranged(shape(p[0] as usize, cycles, p[7], seed), p[8]),
                    &none,
                );
            }
            Kind::Vibrato => {
                let x = shape([0, 1, 4][p[1] as usize % 3], self.phase, 0.5, 0);
                let since = self.age as f32 - self.frames(p[5]);
                let fade = match self.frames(p[6]) {
                    n if n > 0. => (since / n).clamp(0., 1.),
                    _ => f32::from(since >= 0.),
                };
                let depth = p[7] * fade * lerp(1., self.level, p[8]);
                // A tremolo only ever makes it softer.
                let x = if p[0] >= 0.5 { (x - 1.) / 2. } else { x };
                each(x * depth, &none);
            }
            Kind::Path => {
                let v = Long::new(p, self.more.tempo, self.own).level(self);
                each(ranged(2. * v - 1., p[12]), &none);
            }
            Kind::After => each(after(p, self.own).level(self), &none),
            Kind::Cue => {
                let level = Hill::new(Kind::Adsr, p, self.own).level(self);
                each(level * lerp(1., self.more.aux[1], p[7]), &none);
            }
            Kind::Ramp => {
                let at = self.more.place;
                let t = if at < 0. {
                    0.
                } else if p[8] >= 0.5 {
                    at.rem_euclid(1.)
                } else {
                    at.min(1.)
                };
                let v = ease(t as f32, p[6]);
                let v = if p[7] >= 0.5 { 1. - v } else { v };
                each(ranged(2. * v - 1., p[9]), &none);
            }
            Kind::Blend => {
                let mut w = [0.; CORNERS];
                weights(p, &mut w);
                let one = |i: usize| w.get(i).map_or(0., |w| w * amount(BLEND_HEAD, i));
                each((0..CORNERS).map(one).sum(), &one);
            }
            Kind::Sets => {
                for (i, y) in out.iter_mut().enumerate() {
                    *y = self.chosen(i) * amount(SETS_HEAD, i);
                }
            }
            Kind::Pitches | Kind::Channel => {
                each(self.level, &|i| self.chosen(i) * amount(0, i));
            }
            Kind::Count => {
                let count = p[0] as i64 + 1;
                let step = order(p[3] as usize, self.nth() / (p[2] as i64 + 1), count, own);
                let v = if p[1] >= 0.5 {
                    amount(COUNT_HEAD, step)
                } else {
                    step as f32 / (count - 1).max(1) as f32
                };
                each(ranged(2. * v - 1., p[4]), &none);
            }
            Kind::Voice => {
                let last = p[1] as usize;
                let at = if p[0] < 0.5 {
                    (self.more.tag.place as usize).min(last)
                } else {
                    self.nth() as usize % (last + 1)
                };
                // Stacked voices take the place of notes, or divide what lies
                // between them.
                let [layer, layers] = self.more.stack.map(usize::from);
                let (at, last) = match p[VOICE_HEAD + SIDES] as usize {
                    0 => (at, last),
                    1 => (layer, layers.max(1) - 1),
                    _ => (at * layers.max(1) + layer, (last + 1) * layers.max(1) - 1),
                };
                let part = at as f32 / last.max(1) as f32;
                let v = match p[2] as usize {
                    0 => part,
                    1 if last == 0 => 0.,
                    1 => 2. * part - 1.,
                    2 => (-(at as f32)).xexp2(),
                    3 => 1. / (at + 1) as f32,
                    _ => amount(VOICE_HEAD, at % SIDES),
                };
                each(v, &|i| {
                    if i == at % SIDES {
                        amount(VOICE_HEAD, i)
                    } else {
                        0.
                    }
                });
            }
            Kind::Stack => {
                let [at, count] = self.more.stack.map(usize::from);
                let v = spreads::value(p, at, count, || chance(p, own, self.seed, at));
                each(v, &none);
            }
            Kind::Song => {
                let [share, beat, bpm, on] = self.more.aux;
                let (playing, fill) = (on % 2., f32::from(on >= 2.));
                let bars = (self.more.place / (p[0] as f64 + 1.)).rem_euclid(1.) as f32;
                let (from, to) = (p[1], p[2]);
                let tempo = if from == to {
                    f32::from(bpm >= to)
                } else {
                    ((bpm - from) / (to - from)).clamp(0., 1.)
                };
                for (y, x) in out
                    .iter_mut()
                    .zip([share, bars, beat, tempo, playing, fill])
                {
                    *y = ranged(2. * x - 1., p[3]);
                }
            }
            Kind::Voicing => {
                let by = match p[3] as usize {
                    0 => 1.,
                    1 => self.velocity,
                    _ => (self.more.tag.place as f32 / 7.).min(1.),
                };
                for (y, x) in out.iter_mut().zip([p[0], p[1], p[2] * by]) {
                    *y = x;
                }
            }
            Kind::Fader => {
                let all = shaping::faded(p[1] as usize, p[0]);
                for (y, v) in out.iter_mut().zip(all) {
                    *y = ranged(2. * v - 1., p[2]);
                }
            }
            Kind::Formula => each(self.level, &none),
            Kind::Slice => {
                for (y, v) in out.iter_mut().zip(&self.more.aux[..3]) {
                    *y = ranged(*v, p[0]);
                }
            }
            Kind::Signal | Kind::Reshape | Kind::Global | Kind::Hold | Kind::Offered => {
                each(self.level, &none)
            }
            Kind::VoltIn => each(self.level, &none),
            Kind::Carried => each(self.level, &none),
            Kind::Select | Kind::Mix | Kind::Compare | Kind::Toggle => each(self.level, &none),
            _ => return false,
        }
        true
    }
    pub(super) fn strike_later(&mut self, kind: Kind, p: &[f32], note: &Struck) {
        match kind {
            Kind::Stack | Kind::Voice => self.more.stack = note.stack,
            Kind::Slice => self.more.aux[..3].copy_from_slice(&note.slice),
            Kind::Drawn if p[6] >= 0.5 => self.phase = 0.,
            Kind::Scan if p[7] >= 0.5 => self.phase = 0.,
            Kind::Swung if p[9] >= 0.5 => self.phase = 0.,
            Kind::Vibrato => self.phase = 0.,
            Kind::Path if p[11] < 2. && !(p[11] >= 1. && self.gate) => {
                let long = Long::new(p, self.more.tempo, self.own);
                let from = match self.stage {
                    Stage::Idle => p[1],
                    _ => long.level(self),
                };
                long.start(self, from);
            }
            Kind::Ramp if p[0] == 1. => {
                (self.phase, self.more.aux[0], self.more.wait) = (0., 0., 0.);
            }
            Kind::Sets if p[1] == 1. => (self.phase, self.more.wait) = (0., 0.),
            Kind::Hold => self.more.fresh = true,
            _ => {}
        }
    }
    pub(super) fn lift_later(&mut self, kind: Kind, p: &[f32]) {
        match kind {
            Kind::After => {
                self.from = after(p, self.own).level(self);
                (self.stage, self.t) = (Stage::Run(0), 0.);
            }
            Kind::Path
                if p[11] < 2.
                    && p[8] < 0.5
                    && !matches!(self.stage, Stage::Idle | Stage::Release) =>
            {
                self.from = Long::new(p, self.more.tempo, self.own).level(self);
                (self.stage, self.t) = (Stage::Release, 0.);
                self.more.back = false;
            }
            _ => {}
        }
    }
}
