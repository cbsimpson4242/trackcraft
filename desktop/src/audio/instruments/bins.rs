// SPDX-License-Identifier: GPL-3.0-or-later
//! A phase vocoder for one voice of the sampler: how fast the recording goes
//! by, how high it is and where its resonances lie are three settings.
//!
//! The recording is stretched first, a window at a time, and then read at the
//! speed of the pitch. Each window takes its phases on from the one before by
//! what the recording itself does over the same number of frames, so any speed
//! works, down to standing still. Partials keep their neighbours in step with
//! them, which keeps the sound close. At the speed of the recording all of
//! this comes to nothing, and what comes out is what went in.
//!
//! Attacks are not stretched. Around the start of a note, and around each
//! slice that the zone has, windows run at the speed of the recording and take
//! its own phases, and the time they gain or lose is made up in between.
use super::{
    dsp::{tables, REACH, TICK},
    motion::{Bending, View},
};
use crate::session::stretch::Fft;
use std::sync::OnceLock;

/// Frames of a window.
pub const SIZES: &[&str] = &["Short", "Medium", "Long"];
const LENGTHS: [usize; 3] = [1024, 2048, 4096];
/// Windows over each frame.
const OVER: usize = 4;
/// Highest speed at which the stretched sound is read.
const FASTEST: f64 = 16.;

pub fn length(size: usize) -> usize {
    LENGTHS[size.min(LENGTHS.len() - 1)]
}
struct Plan {
    fft: Fft,
    window: Vec<f32>,
}
/// Made once, ahead of the first voice.
fn plan(size: usize) -> &'static Plan {
    static ALL: [OnceLock<Plan>; 3] = [const { OnceLock::new() }; 3];
    let size = size.min(LENGTHS.len() - 1);
    ALL[size].get_or_init(|| {
        let n = LENGTHS[size];
        let turn = |i: usize| std::f64::consts::TAU * i as f64 / n as f64;
        Plan {
            fft: Fft::new(n),
            window: (0..n).map(|i| (0.5 - 0.5 * turn(i).cos()) as f32).collect(),
        }
    })
}
pub fn warm() {
    (0..LENGTHS.len()).for_each(|i| {
        plan(i);
    });
}

/// Bins of both channels: left, then right, each as real and imaginary parts.
type Bin = [f32; 4];
fn power(b: &Bin) -> f32 {
    b.iter().map(|x| x * x).sum()
}
#[derive(Clone)]
pub struct Vocoder {
    /// Which window it uses, and the longest there is room for.
    size: usize,
    most: usize,
    /// The stretched sound around where it is read.
    ring: Vec<[f32; 2]>,
    /// Centre of the next window, and where it is read.
    next: i64,
    at: f64,
    /// The window before: what it read, and what it wrote.
    last: i64,
    was: Vec<Bin>,
    wrote: Vec<Bin>,
    begun: bool,
    /// An attack on its way: its place in the recording, and in the stretched
    /// sound. `struck` once a window has taken its phases.
    lock: Option<(f64, f64)>,
    struck: bool,
    /// What `look` was told last, and frames that were read since.
    now: (f64, f64, f64, f32),
    read: u32,
}
impl Vocoder {
    /// Room for windows of up to `most` frames.
    pub fn new(most: usize) -> Self {
        let bins = most / 2 + 1;
        Self {
            size: 0,
            most,
            // Written to once here, so that the first note finds its memory
            // in place. What is in it does not count.
            ring: vec![[1e-30; 2]; most * 2],
            next: 0,
            at: 0.,
            last: 0,
            was: vec![[1e-30; 4]; bins],
            wrote: vec![[1e-30; 4]; bins],
            begun: false,
            lock: None,
            struck: false,
            now: (0., 0., 1., 0.),
            read: 0,
        }
    }
    pub fn begin(&mut self, size: usize) {
        let mut size = size.min(LENGTHS.len() - 1);
        while LENGTHS[size] > self.most {
            size -= 1;
        }
        self.size = size;
        self.begun = false;
    }
    /// Write what this tick reads. `now` has the place of the playhead, its
    /// speed and that of the pitch, and the share of the sample rate that the
    /// partials of the recording lie apart.
    pub fn look(
        &mut self,
        x: &[f32],
        view: &View,
        cuts: &[i64],
        set: &Bending,
        now: (f64, f64, f64, f32),
        first: bool,
    ) {
        let hop = (LENGTHS[self.size] / OVER) as i64;
        let (place, speed) = (now.0, now.2.clamp(1. / FASTEST, FASTEST));
        (self.now, self.read) = ((now.0, now.1, speed, now.3), 0);
        if first {
            self.ring.fill([0.; 2]);
            (self.next, self.at) = (-hop, 0.);
            self.begun = false;
            // A note begins with an attack, wherever it begins.
            self.lock = set.attacks.then_some((place, 0.));
            self.struck = false;
        }
        let need = self.at + speed * TICK as f64 + REACH as f64 + 2.;
        self.write(x, view, cuts, set, need);
    }
    /// Everything up to this place is there.
    fn ready(&self) -> f64 {
        (self.next - LENGTHS[self.size] as i64 / 2) as f64
    }
    /// Go on writing until everything up to this place is there. It needs much
    /// room for its work, which most frames can do without.
    #[inline(never)]
    fn write(&mut self, x: &[f32], view: &View, cuts: &[i64], set: &Bending, need: f64) {
        let n = LENGTHS[self.size];
        let hop = (n / OVER) as i64;
        let (place, rate, speed, apart) = self.now;
        let place = place + rate * self.read as f64;
        while need > self.ready() {
            // Where the playhead is once this window is heard.
            let c = self.next as f64;
            let pace = rate / speed;
            let mut p = place + (c - self.at) * pace;
            let half = n as f64 / 2.;
            if let Some((_, when)) = self.lock.filter(|_| set.attacks) {
                if c >= when + half {
                    self.lock = None;
                }
            }
            if set.attacks && pace > 0. {
                // The next attack that this window can hear.
                let from = view.place(p);
                let i = cuts.partition_point(|m| *m as f64 <= from);
                if let Some(m) = cuts.get(i) {
                    let when = c + (*m as f64 - from) / pace;
                    let clear = self.lock.is_none_or(|(_, w)| when > w + half / 2.);
                    if when - c <= half && clear {
                        self.lock = Some((p + (*m as f64 - from), when));
                        self.struck = false;
                    }
                }
            }
            let mut fresh = !self.begun;
            if let Some((m, when)) = self.lock {
                p = m - (when - c);
                if !self.struck && c >= when - hop as f64 {
                    (fresh, self.struck) = (true, true);
                }
            }
            let how = (speed, apart * n as f32, fresh);
            self.window(x, view, set, p.round() as i64, how);
            self.next += hop;
        }
    }
    /// Read `n` frames of the recording around `p`, and take them apart.
    fn hear(plan: &Plan, x: &[f32], view: &View, p: i64, re: &mut [f32], im: &mut [f32]) {
        let n = plan.window.len() as i64;
        for (i, w) in plan.window.iter().enumerate() {
            let f = view.frame(x, p - n / 2 + i as i64);
            (re[i], im[i]) = (f[0] * w, f[1] * w);
        }
        plan.fft.run(re, im);
    }
    /// The two channels of a bin that were transformed as one.
    fn apart(re: &[f32], im: &[f32], k: usize) -> Bin {
        let j = (re.len() - k) % re.len();
        let (a, b, c, d) = (re[k], im[k], re[j], -im[j]);
        [(a + c) * 0.5, (b + d) * 0.5, (b - d) * 0.5, (c - a) * 0.5]
    }
    fn window(
        &mut self,
        x: &[f32],
        view: &View,
        set: &Bending,
        p: i64,
        (speed, apart, fresh): (f64, f32, bool),
    ) {
        let plan = plan(self.size);
        let n = LENGTHS[self.size];
        let (hop, bins) = (n / OVER, n / 2 + 1);
        let len = view.len();
        let mask = self.ring.len() as i64 - 1;
        // Frames that no window has reached so far.
        let edge = self.next + (n / 2) as i64;
        for i in edge - hop as i64..edge {
            self.ring[(i & mask) as usize] = [0.; 2];
        }
        let reach = n as i64 / 2;
        if !view.loops() && (p > len + reach || p < -reach) {
            (self.begun, self.last) = (false, p);
            return;
        }
        let (mut re, mut im) = ([0f32; 4096], [0f32; 4096]);
        let (re, im) = (&mut re[..n], &mut im[..n]);
        let turn = !fresh && self.begun;
        if turn && p - self.last != hop as i64 {
            // What the recording does over the frames between two windows.
            Self::hear(plan, x, view, p - hop as i64, re, im);
            for (k, was) in self.was[..bins].iter_mut().enumerate() {
                *was = Self::apart(re, im, k);
            }
        }
        Self::hear(plan, x, view, p, re, im);
        let mut now = [[0f32; 4]; 2049];
        let now = &mut now[..bins];
        let mut loud = [0f32; 2049];
        for (k, (b, loud)) in now.iter_mut().zip(&mut loud).enumerate() {
            *b = Self::apart(re, im, k);
            *loud = power(b);
        }
        let loud = &loud[..bins];
        if turn {
            self.lock_phases(now, loud);
        } else {
            self.wrote[..bins].copy_from_slice(now);
        }
        self.was[..bins].copy_from_slice(now);
        (self.begun, self.last) = (true, p);
        // Reading faster moves everything up: resonances go back from there,
        // and what would pass half of the sample rate goes away.
        let pull = speed.log2() as f32 * (1. - set.follow) - set.formant / 12.;
        let level = Self::bend(loud, pull.exp2(), apart);
        let top = (bins as f64 / speed.max(1.)) as f32;
        let scale = 1. / (1.5 * n as f32);
        for (k, (b, level)) in self.wrote[..bins].iter().zip(level).enumerate() {
            let over = ((top - k as f32) / (0.06 * top)).clamp(0., 1.);
            let gain = level * scale * if speed > 1. { over } else { 1. };
            let [a, b, c, d] = b.map(|x| x * gain);
            if k == 0 || k == n / 2 {
                // These have no phase of their own.
                (re[k], im[k]) = (a, c);
                continue;
            }
            (re[k], im[k]) = (a - d, b + c);
            (re[n - k], im[n - k]) = (a + d, c - b);
        }
        plan.fft.run(im, re);
        let from = self.next - (n / 2) as i64;
        for (i, w) in plan.window.iter().enumerate() {
            let y = &mut self.ring[((from + i as i64) & mask) as usize];
            y[0] += re[i] * w;
            y[1] += im[i] * w;
        }
    }
    /// Take phases on from the window before. The bins around a partial turn
    /// as its middle does.
    fn lock_phases(&mut self, now: &[Bin], loud: &[f32]) {
        let bins = now.len();
        let peak = |k: usize| {
            let near = |j: usize| loud.get(j).copied().unwrap_or(0.);
            let below = (1..=2).all(|d| k < d || loud[k - d] < loud[k]);
            below && (1..=2).all(|d| near(k + d) <= loud[k])
        };
        let angle = |wrote: &[Bin], was: &[Bin], k: usize| -> [f32; 2] {
            let (w, h) = (&wrote[k], &was[k]);
            let re = w[0] * h[0] + w[1] * h[1] + w[2] * h[2] + w[3] * h[3];
            let im = w[1] * h[0] - w[0] * h[1] + w[3] * h[2] - w[2] * h[3];
            let size = (re * re + im * im).sqrt();
            if size > 1e-20 {
                [re / size, im / size]
            } else {
                [1., 0.]
            }
        };
        let turn = |out: &mut Bin, b: &Bin, [c, s]: [f32; 2]| {
            *out = [
                b[0] * c - b[1] * s,
                b[0] * s + b[1] * c,
                b[2] * c - b[3] * s,
                b[2] * s + b[3] * c,
            ];
        };
        let next = |k: usize| (k..bins).find(|k| peak(*k));
        let Some(mut here) = next(0) else {
            self.wrote[..bins].copy_from_slice(now);
            return;
        };
        let mut from = 0;
        while from < bins {
            let after = next(here + 1);
            // The quietest bin between two partials parts them.
            let to = after.map_or(bins, |b| {
                let least = |a: &usize, b: &usize| loud[*a].total_cmp(&loud[*b]);
                (here + 1..b).min_by(least).unwrap_or(b)
            });
            let by = angle(&self.wrote, &self.was, here);
            for (out, b) in self.wrote[from..to].iter_mut().zip(&now[from..to]) {
                turn(out, b, by);
            }
            from = to;
            here = after.unwrap_or(bins);
        }
    }
    /// Levels that move resonances: at each bin, how loud the sound is around
    /// `by` times its frequency, against how loud it is there.
    fn bend(loud: &[f32], by: f32, apart: f32) -> impl Iterator<Item = f32> {
        let mut out = [1f32; 2049];
        if (by - 1.).abs() > 1e-3 {
            // Sums over a band about each bin show the resonances without the
            // partials.
            let bins = loud.len();
            let mut sums = [0f32; 2050];
            for (k, x) in loud.iter().enumerate() {
                sums[k + 1] = sums[k] + x.sqrt();
            }
            let around = |k: f32| {
                let wide = apart.clamp(5., 80.);
                let a = (k - wide).max(0.) as usize;
                let b = ((k + wide) as usize + 1).min(bins);
                if a >= b {
                    return 0.;
                }
                (sums[b] - sums[a]).max(0.) / (b - a) as f32
            };
            let floor = sums[bins] / bins as f32 * 1e-4 + 1e-12;
            for (k, y) in out[..bins].iter_mut().enumerate() {
                let k = k as f32;
                let gain = (around(k * by) + floor) / (around(k) + floor);
                *y = gain.clamp(0.01, 30.);
            }
        }
        out.into_iter()
    }
    pub fn render(
        &mut self,
        x: &[f32],
        view: &View,
        cuts: &[i64],
        set: &Bending,
        speed: f64,
        out: &mut [[f32; 2]],
    ) {
        let speed = speed.clamp(1. / FASTEST, FASTEST);
        let mut rest = out;
        while !rest.is_empty() {
            // Frames that are faster than the last look knew need more of it.
            let need = self.at + REACH as f64 + 2.;
            if need > self.ready() {
                self.write(x, view, cuts, set, need);
            }
            let more = ((self.ready() - need) / speed) as usize + 1;
            let (now, later) = rest.split_at_mut(more.min(rest.len()));
            self.play(speed, now);
            rest = later;
        }
    }
    /// Read frames that are all there.
    fn play(&mut self, speed: f64, out: &mut [[f32; 2]]) {
        let (t, mask) = (tables(), self.ring.len() as i64 - 1);
        self.read += out.len() as u32;
        for y in out {
            let base = self.at.floor();
            let first = base as i64 - REACH as i64 + 1;
            for (k, w) in t.between((self.at - base) as f32).iter().enumerate() {
                let f = self.ring[((first + k as i64) & mask) as usize];
                y[0] += w * f[0];
                y[1] += w * f[1];
            }
            self.at += speed;
        }
    }
}
