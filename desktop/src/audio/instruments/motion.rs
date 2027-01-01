// SPDX-License-Identifier: GPL-3.0-or-later
//! Ways to play a zone of the sampler other than at the speed of its pitch.
//!
//! Every way reads the zone through a [`View`], which lays out its loop and
//! its direction as one long recording. A playhead moves over that recording
//! at a speed of its own, and what is heard of it follows the key:
//!
//! * a cycle repeats one period at the playhead, so that a recording becomes a
//!   table of waves that can be scanned,
//! * a texture scatters short grains around the playhead,
//! * fragments start each attack on time and leave it as it was recorded,
//! * a spectrum takes the sound at the playhead apart, see `bins.rs`.
//!
//! The state of a voice is too large to be part of it. [`Pool`] holds as many
//! as notes can sound, made before anything plays.
use super::{
    bins::Vocoder,
    character,
    dsp::{hash, increment, lerp, read as table, spread, tables, REACH, TICK},
    partials::Partials,
    sampler::{pace, Zone},
    stretched::Place,
};
use crate::session::{
    rate::Rate,
    stretch::voice::{Kit, Player},
};
use crate::audio::exact::Exact;
use serde::{Deserialize, Serialize};
use std::{
    ops::{Deref, DerefMut},
    ptr,
    sync::{
        atomic::{AtomicPtr, Ordering::*},
        Arc, OnceLock,
    },
};

/// How a zone plays. Projects name these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    /// Faster is higher, as on tape.
    #[default]
    Repitch,
    Cycle,
    Texture,
    Fragments,
    Spectral,
    /// As clips are stretched, see `stretched.rs`.
    Stretched,
}
impl Way {
    pub const ALL: [Self; 6] = [
        Self::Repitch,
        Self::Cycle,
        Self::Texture,
        Self::Fragments,
        Self::Spectral,
        Self::Stretched,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Repitch => "Repitch",
            Self::Cycle => "Cycle",
            Self::Texture => "Texture",
            Self::Fragments => "Fragments",
            Self::Spectral => "Spectral",
            Self::Stretched => "Stretched",
        }
    }
}

// ------------------------------------------------------- the recording

/// A zone as one long recording from frame zero on: turned round if it plays
/// backwards, and with its loop written out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    first: i64,
    len: i64,
    repeat: Option<(i64, i64)>,
    fade: i64,
    bounce: bool,
    turned: bool,
    /// The loop is over from this frame on.
    leave: i64,
}
impl View {
    pub fn of(z: &Zone) -> Self {
        let (start, end) = (z.start as i64, z.end as i64);
        let turn = |(a, b): (u64, u64)| {
            let (a, b) = (a as i64, b as i64);
            match z.turned {
                true => (end - b, end - a),
                false => (a - start, b - start),
            }
        };
        let repeat = z.repeat.map(turn);
        let room = repeat.map_or(0, |(a, b)| (b - a).min(a));
        Self {
            first: start,
            len: end - start,
            repeat,
            fade: if z.bounce {
                0
            } else {
                (z.fade as i64).min(room)
            },
            bounce: z.bounce,
            turned: z.turned,
            leave: i64::MAX,
        }
    }
    pub fn len(&self) -> i64 {
        self.len
    }
    pub fn loops(&self) -> bool {
        self.repeat.is_some()
    }
    /// The same recording with another loop, which fades into itself.
    fn around(self, (a, b): (i64, i64), fade: i64, bounce: bool) -> Self {
        Self {
            repeat: (a < b).then_some((a, b)),
            fade: if bounce {
                0
            } else {
                fade.min(b - a).min(a).max(0)
            },
            bounce,
            leave: i64::MAX,
            ..self
        }
    }
    /// End the loop as soon as that makes no step, from frame `v` on.
    pub fn go_on(&mut self, v: i64) {
        let Some((_, b)) = self.repeat.filter(|_| self.leave == i64::MAX) else {
            return;
        };
        let k = self.fold(v);
        // What fades into the start of the loop has to arrive there first.
        let wait = if !self.bounce && k >= b - self.fade {
            b - k
        } else {
            0
        };
        self.leave = v + wait;
    }
    /// The frame of the zone that is heard at a frame of the long recording.
    fn fold(&self, v: i64) -> i64 {
        let Some((a, b)) = self.repeat else { return v };
        if v >= self.leave {
            return self.wrap(self.leave, a, b) + (v - self.leave);
        }
        self.wrap(v, a, b)
    }
    fn wrap(&self, v: i64, a: i64, b: i64) -> i64 {
        if v < b {
            return v;
        }
        let len = b - a;
        if !self.bounce {
            return a + (v - a) % len;
        }
        match (v - a) % (2 * len) {
            m if m < len => a + m,
            m => a + 2 * len - 1 - m,
        }
    }
    /// The same for a place between frames, for the playhead.
    pub fn place(&self, v: f64) -> f64 {
        let Some((a, b)) = self.repeat else { return v };
        if v >= self.leave as f64 {
            return self.wrap(self.leave, a, b) as f64 + (v - self.leave as f64);
        }
        if v < b as f64 {
            return v;
        }
        let (a, len) = (a as f64, (b - a) as f64);
        if !self.bounce {
            return a + (v - a) % len;
        }
        match (v - a) % (2. * len) {
            m if m < len => a + m,
            m => a + 2. * len - m,
        }
    }
    fn get(&self, x: &[f32], i: i64) -> [f32; 2] {
        if !(0..self.len).contains(&i) {
            return [0.; 2];
        }
        let i = self.media(i) as usize * 2;
        x.get(i..i + 2).map_or([0.; 2], |f| [f[0], f[1]])
    }
    /// Frame of the file.
    fn media(&self, i: i64) -> i64 {
        match self.turned {
            true => self.first + self.len - 1 - i,
            false => self.first + i,
        }
    }
    /// A frame of the long recording.
    #[inline]
    pub fn frame(&self, x: &[f32], v: i64) -> [f32; 2] {
        let k = self.fold(v);
        let Some((a, b)) = self.repeat else {
            return self.get(x, k);
        };
        let into = k - (b - self.fade);
        if self.fade == 0 || into < 0 || k >= b || v >= self.leave {
            return self.get(x, k);
        }
        let t = into as f32 / self.fade as f32;
        let (p, q) = (self.get(x, k), self.get(x, k - (b - a)));
        [lerp(p[0], q[0], t), lerp(p[1], q[1], t)]
    }
    /// Frames up to the end of the loop, or up to the end.
    pub fn turn(&self) -> i64 {
        self.repeat.map_or(self.len, |r| r.1)
    }
    /// Frames after which a loop repeats.
    pub fn round(&self) -> Option<i64> {
        let len = self.repeat.map(|(a, b)| b - a)?;
        Some(if self.bounce { 2 * len } else { len })
    }
    /// The loop ends after its first pass.
    pub fn left(self) -> Self {
        let leave = self.repeat.map_or(i64::MAX, |r| r.1);
        Self { leave, ..self }
    }
    /// Frames that follow then.
    pub fn after(&self) -> i64 {
        self.len - self.repeat.map_or(self.len, |(a, b)| self.wrap(b, a, b))
    }
    /// Different for every other one.
    pub fn key(&self) -> [i64; 7] {
        let (a, b) = self.repeat.unwrap_or((-1, -1));
        let sides = i64::from(self.bounce) + 2 * i64::from(self.turned);
        [self.first, self.len, a, b, self.fade, sides, self.leave]
    }
    /// Frames of the long recording from `v` on.
    pub fn copy(&self, x: &[f32], v: i64, out: &mut [f32]) {
        let n = out.len() as i64 / 2;
        if !self.turned && v >= 0 && v + n <= self.plain() {
            let from = self.media(v) as usize * 2;
            if let Some(x) = x.get(from..from + out.len()) {
                out.copy_from_slice(x);
                return;
            }
        }
        for (i, y) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *y = self.frame(x, v + i as i64);
        }
    }
    /// Frames from the start that are the zone as it is.
    fn plain(&self) -> i64 {
        let turn = self.repeat.map_or(self.len, |(_, b)| b - self.fade);
        turn.min(self.leave)
    }
}

/// The kernel grows with speed up to this many frames on each side.
const WIDEST: f32 = 48.;
/// Leaves room for the slope below half the rate when reading faster.
const ROOM: f32 = 0.92;
/// Filter for reading at one speed.
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    wide: f32,
    half: i64,
}
/// What frames around a place count for.
struct Taps([f32; 2 * WIDEST as usize]);
impl Lens {
    pub fn new(speed: f64) -> Self {
        let wide = (speed.abs() as f32).max(1.);
        let half = match wide {
            1. => REACH as i64,
            _ => (REACH as f32 * wide / ROOM).min(WIDEST).ceil() as i64,
        };
        Self { wide, half }
    }
    /// Frames on either side that it looks at.
    pub fn half(&self) -> i64 {
        self.half
    }
    /// Work out the taps for a place between two frames, the first of which is
    /// `half` - 1 frames after the first tap.
    #[inline]
    fn tune(&self, place: f32, taps: &mut Taps) {
        let t = tables();
        let w = &mut taps.0[..2 * self.half as usize];
        if self.wide == 1. {
            w.copy_from_slice(&t.between(place));
            return;
        }
        let narrow = ROOM / self.wide;
        let start = 1. - self.half as f32 - place;
        if REACH as f32 * self.wide / ROOM <= WIDEST {
            t.kernel(start * narrow, narrow, w);
        } else {
            for (k, w) in w.iter_mut().enumerate() {
                let d = start + k as f32;
                let x = std::f32::consts::PI * d * narrow;
                let s = if x.abs() < 1e-4 { 1. } else { x.xsin() / x };
                let c = (std::f32::consts::FRAC_PI_2 * d / self.half as f32).xcos();
                *w = s * c.max(0.) * c.max(0.);
            }
        }
        let all: f32 = w.iter().sum();
        let level = if all > 0.1 { 1. / all } else { 0. };
        w.iter_mut().for_each(|w| *w *= level);
    }
    /// What the taps see around frame `i`.
    #[inline]
    fn see(&self, x: &[f32], v: &View, i: i64, taps: &Taps) -> [f32; 2] {
        let (first, last) = (i - self.half + 1, i + self.half);
        if last < 0 || (first >= v.len && !v.loops()) {
            return [0.; 2];
        }
        let w = &taps.0[..2 * self.half as usize];
        if first >= 0 && last < v.plain() {
            let from = if v.turned {
                v.media(last)
            } else {
                v.media(first)
            };
            let part = from.max(0) as usize * 2;
            if let Some(x) = x.get(part..part + 2 * w.len()) {
                // Two frames at a time, which the processor does at once.
                let mut sum = [0f32; 4];
                if v.turned {
                    for (w, f) in w.rchunks_exact(2).zip(x.chunks_exact(4)) {
                        sum[0] += w[1] * f[0];
                        sum[1] += w[1] * f[1];
                        sum[2] += w[0] * f[2];
                        sum[3] += w[0] * f[3];
                    }
                } else {
                    for (w, f) in w.chunks_exact(2).zip(x.chunks_exact(4)) {
                        sum[0] += w[0] * f[0];
                        sum[1] += w[0] * f[1];
                        sum[2] += w[1] * f[2];
                        sum[3] += w[1] * f[3];
                    }
                }
                return [sum[0] + sum[2], sum[1] + sum[3]];
            }
        }
        let mut sum = [0f32; 2];
        for (k, w) in w.iter().enumerate() {
            let f = v.frame(x, first + k as i64);
            sum[0] += w * f[0];
            sum[1] += w * f[1];
        }
        sum
    }
    /// What is heard at a place between frames.
    #[inline]
    pub fn read(&self, x: &[f32], v: &View, at: f64) -> [f32; 2] {
        let mut taps = Taps([0.; 2 * WIDEST as usize]);
        let base = at.floor();
        self.tune((at - base) as f32, &mut taps);
        self.see(x, v, base as i64, &taps)
    }
    /// The same for frames that come from anywhere.
    pub fn gather(&self, at: f64, frame: impl Fn(i64) -> [f32; 2]) -> [f32; 2] {
        let mut taps = Taps([0.; 2 * WIDEST as usize]);
        let base = at.floor();
        self.tune((at - base) as f32, &mut taps);
        let first = base as i64 - self.half + 1;
        let taps = taps.0[..2 * self.half as usize].iter().enumerate();
        taps.fold([0.; 2], |sum, (k, w)| {
            let f = frame(first + k as i64);
            [sum[0] + w * f[0], sum[1] + w * f[1]]
        })
    }
}

// ------------------------------------------------------------- settings

pub const LENGTHS: &[&str] = &["1/2 cycle", "1 cycle", "2 cycles", "4 cycles", "8 cycles"];
const PERIODS: [f64; 5] = [0.5, 1., 2., 4., 8.];
pub const WINDOWS: &[&str] = &["Bell", "Flat", "Strike", "Swell"];
pub const DIRECTIONS: &[&str] = &["Forward", "Backward", "Either"];
/// Where fragments begin.
pub const CUTS: &[&str] = &["Slices", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/32"];
/// The same in quarter notes.
const STEPS: [f64; 7] = [0., 4., 2., 1., 0.5, 0.25, 0.125];
pub const TAILS: &[&str] = &["Silence", "Loop", "Back and forth"];

/// What the settings of the sampler say about its playhead.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    /// The one that it is heard at.
    pub rate: Rate,
    /// Times the speed of the recording, or of the song.
    pub speed: f32,
    pub tempo: bool,
    pub bpm: f32,
    /// The tempo changes on the way, so fragments count the beats.
    pub winds: bool,
    /// Share of the zone.
    pub position: f32,
    pub cycle: Cycling,
    pub grains: Grains,
    pub cuts: Cutting,
    pub bins: Bending,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Cycling {
    pub length: usize,
    /// Semitones.
    pub formant: f32,
    pub smooth: bool,
    /// How frames are read, and what closes the cycle. See `character.rs`.
    pub tone: usize,
    pub seam: usize,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Grains {
    /// Frames.
    pub size: f32,
    /// Grains in a second.
    pub density: f32,
    pub scatter: f32,
    pub window: usize,
    pub direction: usize,
    /// Frames.
    pub spray: f32,
    /// Semitones.
    pub detune: f32,
    pub spread: f32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Cutting {
    pub every: usize,
    pub tail: usize,
    pub hold: f32,
    /// Frames.
    pub fade: f32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Bending {
    pub size: usize,
    /// Semitones.
    pub formant: f32,
    /// How far resonances go along with the pitch.
    pub follow: f32,
    pub attacks: bool,
    pub partials: Partials,
}
impl Motion {
    /// Frames of the zone for each frame that is heard.
    pub fn rate(&self, z: &Zone) -> f64 {
        let speed = self.speed as f64;
        if !self.tempo || z.beats <= 0. {
            return speed * pace(self.rate);
        }
        let song = z.beats as f64 * 60. / self.bpm.max(1.) as f64 * self.rate.f64();
        speed * (z.end - z.start) as f64 / song
    }
    /// Frames of the zone between fragments, or None where they begin at slices.
    fn grid(&self, z: &Zone, slices: bool) -> Option<f64> {
        let step = match self.cuts.every {
            0 if slices => return None,
            0 => 0.25,
            i => STEPS[i.min(STEPS.len() - 1)],
        };
        let beat = match z.beats {
            b if b > 0. => (z.end - z.start) as f64 / b as f64,
            _ => 60. / self.bpm.max(1.) as f64 * (self.rate.f64() * pace(self.rate)),
        };
        Some((step * beat).max(64.))
    }
}
/// Where fragments of a zone begin, in the frames of its view. The first is
/// zero.
pub fn slices(z: &Zone) -> Arc<[i64]> {
    let len = (z.end - z.start) as i64;
    let place = |m: &u64| match z.turned {
        true => z.end as i64 - *m as i64,
        false => *m as i64 - z.start as i64,
    };
    let inside = z.marks.iter().map(place).filter(|p| 0 < *p && *p < len);
    let mut all: Vec<i64> = std::iter::once(0).chain(inside).collect();
    all.sort_unstable();
    all.dedup();
    all.into()
}

// ---------------------------------------------------------------- voices

/// Grains of one voice at once.
pub const MOST: usize = 32;
#[derive(Clone, Copy, Default)]
struct Grain {
    /// Place in the recording, and how it moves on.
    at: f64,
    step: f64,
    /// Below zero it has yet to start.
    age: i32,
    len: i32,
    gain: [f32; 2],
    window: u8,
}
/// Frames over which one fragment takes over from another.
const SEAM: usize = 48;
/// Frames over which a wave that jumps to another place fades over.
const JUMP: usize = 5 * TICK;
/// Pitch of a zone as a share of the rate of its recording.
fn own_pitch(z: &Zone) -> f32 {
    increment(z.root as f32 - z.cents as f32 / 100., Rate::FILE)
}
#[derive(Clone, Copy, Default)]
struct Slice {
    on: bool,
    view: View,
    at: f64,
    age: i32,
    /// Frames it is heard, if its gate is shorter than its time.
    hold: i32,
    /// Where its material ends, if it runs out before the next one starts.
    end: Option<f64>,
    /// Frames until it is gone.
    out: Option<i32>,
    first: bool,
}
/// The machine of a desk, which costs memory to make. A copy of a desk has none
/// until a [`Lease`] gives it the one that lay ready.
struct Clip(Option<Box<Player>>);
impl Clone for Clip {
    fn clone(&self) -> Self {
        Self(None)
    }
}
/// The state of one voice. Large, so voices borrow theirs from a [`Pool`].
#[derive(Clone)]
pub struct Desk {
    way: Way,
    view: View,
    /// Frames the playhead has travelled, and where it was a tick ago.
    head: f64,
    place: f64,
    seed: u32,
    count: u32,
    begun: bool,
    // One cycle of the wave.
    phase: f64,
    /// Which cycle is heard at both ends of this tick, where it is heading,
    /// and one that is fading out.
    cells: [f64; 2],
    wanted: f64,
    was: (f64, i32),
    /// Frames of this tick that are done.
    frame: usize,
    // Grains.
    until: f32,
    grains: [Grain; MOST],
    /// Start of the fragment that plays, or its number where the tempo changes.
    cut: f64,
    /// Fragments of the grid that have passed under a changing tempo, and what
    /// the position added last.
    passed: Option<(f64, f64)>,
    slices: [Slice; 3],
    bins: Option<Vocoder>,
    /// For zones that are stretched as clips are.
    clip: Clip,
    spot: Place,
}
impl Desk {
    /// `bins` is the longest window that a spectrum may need.
    fn new(bins: Option<usize>, kits: &[Arc<Kit>]) -> Self {
        Self {
            way: Way::default(),
            view: View::default(),
            head: 0.,
            place: 0.,
            seed: 0,
            count: 0,
            begun: false,
            phase: 0.,
            cells: [0.; 2],
            wanted: 0.,
            was: (0., 0),
            frame: 0,
            until: 0.,
            grains: [Grain::default(); MOST],
            cut: 0.,
            passed: None,
            slices: [Slice::default(); 3],
            bins: bins.map(Vocoder::new),
            clip: Clip((!kits.is_empty()).then(|| Box::new(Player::new(kits)))),
            spot: Place::default(),
        }
    }
    /// Be the state of a new voice that is stretched as a clip is: nearest to
    /// this pitch, in cents, and so much longer than the recording.
    pub fn begin_clip(&mut self, kit: &Arc<Kit>, how: (f32, f64), late: f32) {
        self.way = Way::Stretched;
        self.spot = Place::default();
        if let Some(p) = &mut self.clip.0 {
            p.begin(kit, how, late);
        }
    }
    /// Once every tick: the pitch above the recording in semitones, and how
    /// much longer the next round of a loop is to be.
    pub fn look_clip(&mut self, up: f32, ratio: f64, rate: Rate) {
        if let Some(p) = &mut self.clip.0 {
            p.pace(ratio);
            self.spot.look(p, up, rate);
        }
    }
    /// Whether it is one of those.
    pub fn is_clip(&self) -> bool {
        self.way == Way::Stretched
    }
    pub fn skip_clip(&mut self, frames: u64) {
        if let Some(p) = &mut self.clip.0 {
            self.spot.skip(p, frames);
        }
    }
    pub fn play_clip(&mut self, rush: f64, out: &mut [[f32; 2]]) {
        if let Some(p) = &mut self.clip.0 {
            self.spot.play(p, rush, out);
        }
    }
    /// Be the state of a new voice. `late` is where it begins, as a share.
    pub fn begin(&mut self, z: &Zone, m: &Motion, late: f32, seed: u32) {
        self.way = z.way;
        self.view = View::of(z);
        let len = self.view.len() as f64;
        // Backwards from the start there would be nothing.
        self.head = match m.speed < 0. {
            true => len * (1. - late as f64),
            false => len * late as f64,
        };
        (self.seed, self.count, self.begun) = (seed, 0, false);
        (self.phase, self.cells, self.was) = (0., [0.; 2], (0., 0));
        self.until = 0.;
        self.passed = None;
        self.grains.fill(Grain::default());
        self.slices.fill(Slice::default());
        if let Some(b) = &mut self.bins {
            b.begin(m.bins.size);
        }
    }
    /// The key is up, and the loop is only for while it is down.
    pub fn go_on(&mut self) {
        if let (Way::Stretched, Some(p)) = (self.way, &mut self.clip.0) {
            return p.leave();
        }
        let v = self.place.max(0.).ceil() as i64;
        self.view.go_on(v);
    }
    fn chance(&mut self) -> f32 {
        self.count = self.count.wrapping_add(1);
        spread(hash(self.seed, self.count))
    }
    /// Count fragments of `grid` frames at this tempo while the playhead goes
    /// on by `by` frames. `v` is where it is before that.
    fn count(&mut self, grid: f64, m: &Motion, v: f64, by: f64) {
        let shift = m.position as f64 * self.view.len() as f64;
        let (gone, was) = self.passed.unwrap_or((v / grid, shift));
        self.passed = Some((gone + (shift - was + by) / grid, shift));
    }
    /// Move the playhead over a tick, and return where it is at both ends.
    fn travel(&mut self, m: &Motion, rate: f64, frames: f64) -> (f64, f64) {
        let shift = m.position as f64 * self.view.len() as f64;
        let from = self.head + shift;
        self.head += rate * frames;
        if let Some((a, b)) = self.view.repeat.filter(|_| rate < 0.) {
            // Backwards, a loop goes on from its end.
            let turn = (b - a) as f64 * if self.view.bounce { 2. } else { 1. };
            if self.head + shift < a as f64 {
                self.head += turn;
            }
        }
        self.place = from;
        (from, from + rate * frames)
    }
    /// Pass over frames that nobody hears.
    pub fn skip(&mut self, z: &Zone, m: &Motion, pitch: f32, frames: u64) {
        let rate = m.rate(z);
        if m.winds && z.way == Way::Fragments && z.beats <= 0. {
            let inside = |k: &u64| z.start < *k && *k < z.end;
            if let Some(grid) = m.grid(z, z.marks.iter().any(inside)) {
                let v = self.head + m.position as f64 * self.view.len() as f64;
                let v = self.view.place(v);
                self.count(grid, m, v, rate * frames as f64);
            }
        }
        self.head += rate * frames as f64;
        if let Some((a, b)) = self.view.repeat {
            let len = (b - a) as f64 * 2.;
            if rate < 0. && self.head < a as f64 {
                self.head += ((a as f64 - self.head) / len).ceil() * len;
            }
        }
        let turns = increment(pitch, m.rate) as f64 * frames as f64;
        self.phase = (self.phase + turns / PERIODS[m.cycle.length.min(4)]).fract();
        self.begun = false;
        self.grains.fill(Grain::default());
        self.slices.fill(Slice::default());
        if let Some(b) = &mut self.bins {
            b.begin(m.bins.size);
        }
    }
    /// Look at slow changes, once every tick. `speed` is that of the pitch.
    pub fn look(&mut self, x: &[f32], z: &Zone, cuts: &[i64], m: &Motion, speed: f64) {
        let rate = m.rate(z);
        match self.way {
            Way::Repitch | Way::Stretched => {}
            Way::Cycle => {
                self.travel(m, rate, TICK as f64);
                self.scan(z, m);
            }
            Way::Texture => self.scatter(m, rate, speed),
            Way::Fragments => self.chop(z, cuts, m, rate, speed),
            Way::Spectral => {
                self.travel(m, rate, TICK as f64);
                let from = self.place;
                if let Some(b) = &mut self.bins {
                    let first = !std::mem::replace(&mut self.begun, true);
                    let now = (from, rate, speed, own_pitch(z));
                    b.look(x, &self.view, cuts, (&m.bins, m.rate), now, first);
                }
            }
        }
    }
    /// Add up to a tick of frames. `pitch` is what should be heard at which
    /// `speed`, and `rush` how much faster that is than at the last look.
    pub fn render(
        &mut self,
        x: &[f32],
        z: &Zone,
        cuts: &[i64],
        m: &Motion,
        (pitch, speed, rush): (f32, f64, f64),
        out: &mut [[f32; 2]],
    ) {
        match self.way {
            Way::Repitch => {}
            Way::Stretched => self.play_clip(rush, out),
            Way::Cycle => self.turn(x, z, m, pitch, out),
            Way::Texture => {
                for g in self.grains.iter_mut().filter(|g| g.len > 0) {
                    g.play(x, &self.view, rush, out);
                }
            }
            Way::Fragments => {
                let (lens, seam) = (Lens::new(speed), m.rate.of(SEAM) as i32);
                for s in self.slices.iter_mut().filter(|s| s.on) {
                    s.play(x, &lens, speed, (m.cuts.fade, seam), out);
                }
            }
            Way::Spectral => {
                if let Some(b) = &mut self.bins {
                    b.render(x, &self.view, cuts, (&m.bins, m.rate), speed, out);
                }
            }
        }
    }

    // -------------------------------------------------------------- cycles

    /// The wave between two cycles of the recording, where `cell` counts them.
    /// Cycles begin and end on whole frames, so that all of them are read
    /// through the same taps.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn cycle(
        &self,
        x: &[f32],
        lens: &Lens,
        taps: &Taps,
        cell: f64,
        long: f64,
        reach: i64,
        (tone, seam): (usize, usize),
    ) -> [f32; 2] {
        // Two periods that fade into each other close the cycle.
        let (up, level) = character::seam(seam, self.phase);
        let i = (self.phase * reach as f64).floor() as i64;
        let steps = character::steps(tone);
        let see = |from: i64| match steps {
            true => {
                let i = from + character::held(tone, i);
                character::coarse(tone, self.view.frame(x, i))
            }
            false => lens.see(x, &self.view, from + i, taps),
        };
        let one = |k: f64| {
            let from = (k * long).round() as i64;
            let a = see(from);
            if seam > 0 {
                let b = if up < 1. { see(from + reach) } else { a };
                return [0, 1].map(|c| lerp(b[c], a[c], up) * level);
            }
            let b = see(from + reach);
            [lerp(b[0], a[0], up), lerp(b[1], a[1], up)]
        };
        let (k, t) = (cell.floor(), cell.fract() as f32);
        let a = one(k);
        if t < 1e-6 {
            return a;
        }
        let b = one(k + 1.);
        [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
    }
    /// Frames from one cycle to the next, and those that one is made of.
    fn period(z: &Zone, m: &Motion) -> (f64, f64) {
        let long = PERIODS[m.cycle.length.min(4)] / own_pitch(z) as f64;
        (long, long * (m.cycle.formant as f64 / 12.).xexp2())
    }
    /// Which cycle is at the playhead.
    fn scan(&mut self, z: &Zone, m: &Motion) {
        let (long, reach) = Self::period(z, m);
        // The last cycle that is whole. After the end, it stays there.
        let last = ((self.view.len() as f64 - 2. * reach) / long).max(0.);
        let last = if self.view.loops() { f64::MAX } else { last };
        let wanted = (self.view.place(self.place).max(0.) / long).min(last);
        self.frame = 0;
        let first = !std::mem::replace(&mut self.begun, true);
        if !m.cycle.smooth {
            // It changes where one cycle ends and the next begins.
            self.wanted = wanted.floor();
            if first {
                self.cells = [self.wanted; 2];
            }
            self.cells[0] = self.cells[1];
            return;
        }
        let now = self.cells[1];
        self.cells = [now, wanted];
        if first {
            self.cells = [wanted; 2];
        } else if (wanted - now).abs() > 1.5 {
            // A jump fades over, so that it makes no step.
            if self.was.1 == 0 {
                (self.was, self.cells) = ((now, m.rate.of(JUMP) as i32), [wanted; 2]);
            } else {
                self.cells = [now; 2];
            }
        }
    }
    fn turn(&mut self, x: &[f32], z: &Zone, m: &Motion, pitch: f32, out: &mut [[f32; 2]]) {
        let (long, reach) = Self::period(z, m);
        let step = increment(pitch, m.rate) as f64 / PERIODS[m.cycle.length.min(4)];
        let reach = reach.round().max(1.);
        let how = (m.cycle.tone, m.cycle.seam);
        let lens = character::lens(how.0, step * reach);
        let mut taps = Taps([0.; 2 * WIDEST as usize]);
        let jump = m.rate.of(JUMP) as f32;
        let reach = reach as i64;
        for y in out {
            let place = self.phase * reach as f64;
            lens.tune((place - place.floor()) as f32, &mut taps);
            self.frame += 1;
            let [a, b] = self.cells;
            let cell = a + (b - a) * self.frame as f64 / TICK as f64;
            let mut z = self.cycle(x, &lens, &taps, cell, long, reach, how);
            if self.was.1 > 0 {
                let t = self.was.1 as f32 / jump;
                let old = self.cycle(x, &lens, &taps, self.was.0, long, reach, how);
                z = [lerp(z[0], old[0], t), lerp(z[1], old[1], t)];
                self.was.1 -= 1;
            }
            y[0] += z[0];
            y[1] += z[1];
            self.phase += step;
            if self.phase >= 1. {
                self.phase = self.phase.fract();
                if !m.cycle.smooth {
                    self.cells = [self.wanted; 2];
                }
            }
        }
    }

    // -------------------------------------------------------------- grains

    fn scatter(&mut self, m: &Motion, rate: f64, speed: f64) {
        let g = &m.grains;
        let (from, _) = self.travel(m, rate, TICK as f64);
        let apart = m.rate.f32() / g.density.max(0.1);
        if !std::mem::replace(&mut self.begun, true) {
            // As if it had been going on for ever.
            let mut age = apart;
            while age < g.size {
                self.grain(m, from, speed, age as i32);
                age += apart * (1. + g.scatter * 0.9 * self.chance());
            }
        }
        while self.until < TICK as f32 {
            let delay = self.until as i32;
            self.grain(m, from + rate * delay as f64, speed, -delay);
            self.until += (apart * (1. + g.scatter * 0.9 * self.chance())).max(1.);
        }
        self.until -= TICK as f32;
    }
    /// Start a grain, which is `age` frames old already.
    fn grain(&mut self, m: &Motion, place: f64, speed: f64, age: i32) {
        let g = &m.grains;
        // Every grain draws the same number of chances.
        let [a, b, c, d] = std::array::from_fn(|_| self.chance());
        let end = self.view.len() as f64;
        if !self.view.loops() && place >= end || place + g.size as f64 * speed < 0. {
            return;
        }
        let Some(slot) = self.grains.iter_mut().find(|g| g.len == 0) else {
            return;
        };
        let speed = speed * (g.detune as f64 * b as f64 / 12.).xexp2();
        let long = g.size.max(16.) as i32;
        let back = match g.direction {
            0 => false,
            1 => true,
            _ => d < 0.,
        };
        // How far away it begins is a time in the recording.
        let from = (place + (g.spray * a) as f64 * pace(m.rate)).max(0.);
        let step = if back { -speed } else { speed };
        let from = if back {
            from + long as f64 * speed
        } else {
            from
        };
        // Grains that are alike add up in step, others as noise does.
        let window = [0.5, 0.875, 0.3, 0.3][g.window.min(3)];
        let fs = m.rate.f32();
        let over = (g.density / fs * long as f32).min(MOST as f32) * window;
        let loose = (g.spray / (0.01 * fs) + g.detune * 2.).min(1.);
        let level = over.max(1.).xpowf(0.5 * loose - 1.);
        let side = g.spread * c;
        *slot = Grain {
            at: from + step * age.max(0) as f64,
            step,
            age,
            len: long,
            gain: [level * (1. - side.max(0.)), level * (1. + side.min(0.))],
            window: g.window as u8,
        };
    }

    // ----------------------------------------------------------- fragments

    fn chop(&mut self, z: &Zone, cuts: &[i64], m: &Motion, rate: f64, speed: f64) {
        let (from, to) = self.travel(m, rate, TICK as f64);
        let seam = m.rate.of(SEAM) as i32;
        let len = self.view.len() as f64;
        let grid = m.grid(z, cuts.len() > 1);
        let counted = grid.filter(|_| m.winds && z.beats <= 0.);
        if let Some(g) = counted {
            let by = if self.begun { to - from } else { 0. };
            self.count(g, m, from, by);
        }
        let ends = |v: f64| !self.view.loops() && !(0. ..len).contains(&v);
        // The fragment around a place: where it starts, and where the next does.
        let around = |v: f64| -> (f64, f64) {
            let last = self.view.repeat.map_or(len, |(_, b)| b as f64);
            let (a, b) = match grid {
                Some(g) => ((v / g).floor() * g, (v / g).floor() * g + g),
                None => {
                    let i = cuts.partition_point(|c| *c as f64 <= v).max(1);
                    let next = cuts.get(i).map_or(last, |c| *c as f64);
                    (cuts[i - 1] as f64, next)
                }
            };
            // A loop begins with a fragment of its own.
            let first = self.view.repeat.map_or(0., |(a, _)| a as f64);
            let a = if first <= v && a < first { first } else { a };
            (a, if b > last && a < last { last } else { b })
        };
        let begun = std::mem::replace(&mut self.begun, true);
        let now = if begun { to } else { from };
        if ends(now) {
            for s in self.slices.iter_mut().filter(|s| s.on) {
                s.out.get_or_insert(seam);
            }
            self.cut = f64::MAX;
            return;
        }
        let v = self.view.place(now);
        let (mut a, mut b) = around(v);
        let again = self.view.loops() && rate > 0. && v < self.view.place(from);
        let mut name = a;
        if let (Some(g), Some((gone, _))) = (counted, &mut self.passed) {
            if again {
                *gone = v / g;
            }
            // As long as the next one is at this tempo.
            name = gone.floor();
            let first = self.view.repeat.map_or(0., |(a, _)| a as f64);
            a = v - (*gone - name) * g;
            a = if again { a.max(first) } else { a };
            b = a + g;
        }
        if begun && name == self.cut && !again {
            return;
        }
        self.cut = name;
        // The first one starts at once, wherever the playhead is. The others
        // start on the frame where it crosses into them.
        let past = if rate >= 0. { v - a } else { b - v };
        let delay = match begun && rate != 0. {
            true => TICK as f64 - (past / rate.abs()).min(TICK as f64),
            false => 0.,
        };
        let start = if begun { a } else { v };
        let next = (b - start) / rate.abs().max(1e-9);
        let own = (b - start) / speed.max(1e-9);
        // It runs out before the next one takes over.
        let short = own < next - 2.;
        let (sa, sb) = (start as i64, b as i64);
        let middle = sa + (sb - sa) / 2;
        let view = match m.cuts.tail {
            i @ (1 | 2) if short => {
                let fade = (sb - middle) / 4;
                self.view.around((middle, sb), fade, i == 2)
            }
            _ => View {
                // Heard on while the next one takes over.
                ..self.view
            },
        };
        for s in self.slices.iter_mut().filter(|s| s.on) {
            s.out.get_or_insert(seam + delay as i32);
        }
        let free = self.slices.iter().position(|s| !s.on);
        // With none free, the one closest to its end goes.
        let i = free.unwrap_or_else(|| {
            let left = |i: &usize| self.slices[*i].out.unwrap_or(i32::MAX);
            (0..self.slices.len()).min_by_key(left).unwrap_or(0)
        });
        let hold = match m.cuts.hold {
            h if h >= 1. => i32::MAX,
            h => (next * h as f64).min(1e9) as i32,
        };
        self.slices[i] = Slice {
            on: true,
            view,
            at: start - speed * (delay - delay.floor()),
            age: -(delay.floor() as i32),
            hold,
            end: (short && m.cuts.tail == 0).then_some(b),
            out: None,
            first: !begun,
        };
    }
}
impl Grain {
    /// It moves at the pitch it began with, times `rush`.
    fn play(&mut self, x: &[f32], view: &View, rush: f64, out: &mut [[f32; 2]]) {
        let step = self.step * rush;
        let (t, lens) = (tables(), Lens::new(step));
        for y in out {
            if self.age < 0 {
                self.age += 1;
                continue;
            }
            if self.age >= self.len {
                self.len = 0;
                return;
            }
            let p = (self.age as f32 + 0.5) / self.len as f32;
            let w = window(&t.sine, self.window, p);
            let f = lens.read(x, view, self.at);
            y[0] += f[0] * w * self.gain[0];
            y[1] += f[1] * w * self.gain[1];
            self.at += step;
            self.age += 1;
        }
    }
}
/// Level of a grain at a share of its life.
fn window(sine: &[f32; super::dsp::SIZE + 1], kind: u8, t: f32) -> f32 {
    match kind {
        0 => {
            let s = table(sine, (t as f64 * 2147483648.) as u32);
            s * s
        }
        1 => {
            let x = (t.min(1. - t) * 8.).min(1.);
            x * x * (3. - 2. * x)
        }
        2 => (t * 40.).min(1.) * (1. - t).powi(3),
        _ => ((1. - t) * 40.).min(1.) * t.powi(3),
    }
}
/// The window of a grain, for its picture.
pub fn shape(kind: usize, t: f32) -> f32 {
    window(&tables().sine, kind as u8, t.clamp(0., 1.))
}
impl Slice {
    fn play(
        &mut self,
        x: &[f32],
        lens: &Lens,
        speed: f64,
        (fade, seam): (f32, i32),
        out: &mut [[f32; 2]],
    ) {
        for y in out {
            if let Some(left) = &mut self.out {
                *left -= 1;
                if *left < 0 {
                    self.on = false;
                    return;
                }
            }
            if self.age < 0 {
                self.age += 1;
                continue;
            }
            let mut gain = 1.;
            if !self.first && self.age < seam {
                gain = (self.age + 1) as f32 / (seam + 1) as f32;
            }
            if let Some(left) = self.out {
                gain *= (left.min(seam) + 1) as f32 / (seam + 1) as f32;
            }
            let fade = fade.max(seam as f32);
            if let Some(end) = self.end {
                let left = ((end - self.at) / speed) as f32;
                gain *= (left / fade).clamp(0., 1.);
            }
            if self.age as f32 + fade > self.hold as f32 {
                gain *= ((self.hold - self.age) as f32 / fade).clamp(0., 1.);
            }
            if gain > 0. {
                let f = lens.read(x, &self.view, self.at);
                y[0] += f[0] * gain;
                y[1] += f[1] * gain;
            }
            self.at += speed;
            self.age += 1;
        }
    }
}

// ------------------------------------------------------------------ pool

/// Desks for the voices of one track, made before anything plays. Taking one
/// and giving it back neither waits nor allocates. A render that sounds more
/// voices at once than keys can hold makes more of its own.
pub struct Pool {
    spare: Box<[AtomicPtr<Desk>]>,
    bins: Option<usize>,
    /// What its desks can stretch. It is kept here so that no voice is the last
    /// to hold one.
    kits: Arc<[Arc<Kit>]>,
    /// The one before, while its desks may still be out.
    elder: OnceLock<Arc<Self>>,
}
impl Pool {
    pub fn new(count: usize, bins: Option<usize>) -> Arc<Self> {
        Self::made(count, bins, Arc::new([]))
    }
    /// Desks for voices that play these.
    pub fn of_clips(count: usize, kits: Arc<[Arc<Kit>]>) -> Arc<Self> {
        Self::made(count, None, kits)
    }
    fn made(count: usize, bins: Option<usize>, kits: Arc<[Arc<Kit>]>) -> Arc<Self> {
        let desk = |_| AtomicPtr::new(Box::into_raw(Box::new(Desk::new(bins, &kits))));
        Arc::new(Self {
            spare: (0..count).map(desk).collect(),
            bins,
            kits: kits.clone(),
            elder: OnceLock::new(),
        })
    }
    /// Whether voices that were to have the other one can take this.
    pub fn serves(&self, other: &Self) -> bool {
        let same = self.kits.len() == other.kits.len()
            && self.kits.iter().zip(&*other.kits).all(|(a, b)| Arc::ptr_eq(a, b));
        same && self.spare.len() >= other.spare.len() && self.bins >= other.bins
    }
    /// Take over the room of an older set, or keep it while its voices sound.
    pub fn hand(own: &mut Option<Arc<Self>>, old: &mut Option<Arc<Self>>) {
        let Some(was) = &*old else { return };
        match &*own {
            Some(new) if !was.serves(new) => new.outlive(was),
            _ => std::mem::swap(own, old),
        }
    }
    /// Keep another one for as long as this is there.
    pub fn outlive(&self, old: &Arc<Self>) {
        let _ = self.elder.set(old.clone());
    }
    pub fn lease(self: &Arc<Self>) -> Lease {
        for slot in &self.spare {
            if slot.load(Relaxed).is_null() {
                continue;
            }
            let desk = slot.swap(ptr::null_mut(), AcqRel);
            if !desk.is_null() {
                // SAFETY: only `new` and `Lease::drop` put pointers here, both
                // from a box, and the swap took it out for nobody else.
                let desk = Some(unsafe { Box::from_raw(desk) });
                let home = self.clone();
                return Lease { desk, home };
            }
        }
        Lease {
            desk: Some(Box::new(Desk::new(self.bins, &self.kits))),
            home: self.clone(),
        }
    }
    /// Desks that nobody uses.
    #[cfg(test)]
    pub fn free(&self) -> usize {
        let all = self.spare.iter();
        all.filter(|s| !s.load(Relaxed).is_null()).count()
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        for slot in &mut self.spare {
            let desk = *slot.get_mut();
            if !desk.is_null() {
                // SAFETY: as above, and nobody else can reach the pool now.
                drop(unsafe { Box::from_raw(desk) });
            }
        }
    }
}
/// A desk while a voice uses it.
pub struct Lease {
    /// Always there until it is dropped.
    desk: Option<Box<Desk>>,
    home: Arc<Pool>,
}
impl Deref for Lease {
    type Target = Desk;
    fn deref(&self) -> &Desk {
        self.desk.as_ref().expect("a desk in use")
    }
}
impl DerefMut for Lease {
    fn deref_mut(&mut self) -> &mut Desk {
        self.desk.as_mut().expect("a desk in use")
    }
}
impl Clone for Lease {
    fn clone(&self) -> Self {
        let mut other = self.home.lease();
        let mut clip = other.clip.0.take();
        (*other).clone_from(self);
        if let (Some(new), Some(old)) = (&mut clip, &self.clip.0) {
            (**new).clone_from(old);
        }
        other.clip.0 = clip;
        other
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let Some(desk) = self.desk.take() else { return };
        let desk = Box::into_raw(desk);
        for slot in &self.home.spare {
            let empty = slot.compare_exchange(ptr::null_mut(), desk, AcqRel, Relaxed);
            if empty.is_ok() {
                return;
            }
        }
        // SAFETY: it came out of a box just now and found no place.
        drop(unsafe { Box::from_raw(desk) });
    }
}
