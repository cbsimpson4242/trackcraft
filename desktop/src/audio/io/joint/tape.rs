// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound on its way from one callback to another, by the number of each frame.
//!
//! One side writes frame after frame. The other reads whichever frames it needs
//! at any place between them, as fast as it has to, and says when they are not
//! there. Neither ever waits for the other, and since every frame has a number,
//! a side that was away for a while finds its place again at once.
use super::*;
use crate::audio::exact::Exact;
use std::sync::atomic::Ordering::{Acquire, Release};

/// Zero crossings of the filter on each side of a frame.
const ZEROS: usize = 24;
const PHASES: usize = 256;
/// Frames in which sound comes and goes around a gap.
pub const FADE: usize = 240;
/// Most frames that are read or written at a time.
pub const MOST: usize = 4096;

pub struct Tape {
    cells: Box<[AtomicU32]>,
    pub channels: usize,
    length: usize,
    written: AtomicU64,
}
impl Tape {
    /// Holds at least so many frames.
    pub fn new(channels: usize, frames: usize) -> Self {
        let length = frames.next_power_of_two();
        Self {
            cells: (0..length * channels).map(|_| AtomicU32::new(0)).collect(),
            channels,
            length,
            written: AtomicU64::new(0),
        }
    }
    pub fn written(&self) -> u64 {
        self.written.load(Acquire)
    }
    /// The next frames, which are some channels of wider ones.
    pub fn write(&self, wide: &[f32], width: usize, first: usize) {
        let from = self.written.load(Relaxed);
        if self.channels == 0 {
            return;
        }
        for (i, frame) in wide.chunks_exact(width).enumerate() {
            let at = (from + i as u64) as usize & (self.length - 1);
            let cells = &self.cells[at * self.channels..][..self.channels];
            // A device that was opened with fewer channels leaves some silent.
            for (c, cell) in cells.iter().enumerate() {
                let x = frame.get(first + c).copied().unwrap_or(0.);
                cell.store(x.to_bits(), Relaxed);
            }
        }
        let frames = (wide.len() / width) as u64;
        self.written.store(from + frames, Release);
    }
    /// Frames of one channel, with silence where there are none.
    fn copy(&self, channel: usize, from: i64, out: &mut [f32]) {
        let written = self.written.load(Acquire) as i64;
        let there = (written - self.length as i64).max(0)..written;
        for (y, at) in out.iter_mut().zip(from..) {
            *y = match there.contains(&at) {
                true => {
                    let at = at as usize & (self.length - 1);
                    f32::from_bits(self.cells[at * self.channels + channel].load(Relaxed))
                }
                false => 0.,
            };
        }
    }
}

/// Reads between frames. One filter for each part of a frame, and one more.
struct Filter {
    rows: Vec<f32>,
    taps: usize,
}
impl Filter {
    /// `step` is how many frames of the tape make one that is read. More than
    /// one of them have to lose what would fold back.
    fn new(step: f64) -> Self {
        let wide = step.max(1.);
        let half = ((ZEROS as f64 * wide).ceil() as usize).next_multiple_of(4);
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1f64, 1f64);
            for n in 1..60 {
                term *= (x / (2 * n) as f64).powi(2);
                sum += term;
            }
            sum
        };
        let mut rows = Vec::with_capacity((PHASES + 1) * half * 2);
        for p in 0..=PHASES {
            let row = (0..half * 2).map(|j| {
                let t = j as f64 + 1. - half as f64 - p as f64 / PHASES as f64;
                let window = (1. - (t / half as f64).powi(2)).max(0.).sqrt();
                let x = t / wide;
                let sinc = match x.fract() == 0. {
                    // Whole frames are the frames themselves.
                    true => f64::from(u8::from(x == 0.)),
                    false => (std::f64::consts::PI * x).xsin() / (std::f64::consts::PI * x),
                };
                sinc * bessel(9. * window)
            });
            let row: Vec<f64> = row.collect();
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|h| (h / sum) as f32));
        }
        Self {
            rows,
            taps: half * 2,
        }
    }
    fn row(&self, n: usize) -> &[f32] {
        &self.rows[n * self.taps..][..self.taps]
    }
}

/// How a stretch of a tape was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    Well,
    /// The end of the tape was reached. The rest is silence.
    Dry,
}
/// Reads a tape at its own speed, from one place on.
pub struct Reader {
    filter: Filter,
    room: Vec<f32>,
    /// The next frame, and the part of one behind it.
    whole: i64,
    part: f64,
    /// How loud it is, for coming and going around a gap.
    level: f32,
}
impl Reader {
    /// For about so many frames of the tape for one that is read.
    pub fn new(step: f64) -> Self {
        let filter = Filter::new(step);
        let room = (MOST as f64 * step * (1. + 4. * line::OFF)) as usize + filter.taps + 4;
        Self {
            room: vec![0.; room],
            filter,
            whole: 0,
            part: 0.,
            level: 0.,
        }
    }
    /// Frames of the tape that it has to see ahead of its place.
    pub fn ahead(&self) -> usize {
        self.filter.taps / 2 + 1
    }
    pub fn place(&self) -> f64 {
        self.whole as f64 + self.part
    }
    pub fn go(&mut self, place: f64) {
        self.whole = place.floor() as i64;
        self.part = place - place.floor();
    }
    /// Go to where nothing was ever heard. What follows has no need to fade in.
    pub fn start(&mut self, place: f64) {
        self.go(place);
        self.level = 1.;
    }
    /// Nothing is heard, so it may go anywhere.
    pub fn silent(&self) -> bool {
        self.level == 0.
    }
    /// Read some frames of all channels, side by side in frames of `width`,
    /// from channel `first` on. Each moves on by `step`. `on` is off while the
    /// sound has to go away, to go on somewhere else.
    pub fn read(
        &mut self,
        tape: &Tape,
        out: &mut [f32],
        (width, first): (usize, usize),
        step: f64,
        on: bool,
    ) -> Went {
        let frames = out.len() / width;
        let half = self.filter.taps / 2;
        let end = |n: usize| self.part + n as f64 * step;
        // Straight through, if it stands on a frame and stays there.
        let plain = self.part == 0. && step == 1.;
        let need = if plain { 1 } else { half as i64 + 1 };
        let left = tape.written() as i64 - need - self.whole;
        let there = match left < 0 {
            true => 0,
            false => (((left as f64 + 1. - self.part) / step).ceil() as usize).min(frames),
        };
        let from = self.whole - if plain { 0 } else { half as i64 - 1 };
        let span = match plain {
            true => frames,
            false => end(frames).ceil() as usize + self.filter.taps + 1,
        };
        // On its way to being heard, or away from it, and down to nothing before
        // the tape ends.
        let (level, ends) = (self.level, there < frames);
        let soon = there.clamp(1, FADE) as f32;
        let loud = |i: usize| {
            let by = i as f32 / FADE as f32;
            let now = match on {
                true => (level + by).min(1.),
                false => (level - by).max(0.),
            };
            match ends {
                true => now * (there.saturating_sub(i) as f32 / soon).min(1.),
                false => now,
            }
        };
        for c in 0..tape.channels.min(width - first) {
            let room = &mut self.room[..span];
            tape.copy(c, from, room);
            for i in 0..frames {
                let y = &mut out[i * width + first + c];
                if i >= there {
                    *y = 0.;
                    continue;
                }
                let x = match plain {
                    true => room[i],
                    false => {
                        let at = self.part + i as f64 * step;
                        let whole = at as usize;
                        let row = (at - whole as f64) * PHASES as f64;
                        let (n, mix) = (row as usize, row.fract() as f32);
                        let (a, b) = (self.filter.row(n), self.filter.row(n + 1));
                        let past = &room[whole..][..self.filter.taps];
                        let mut sums = [0f32; 8];
                        let rows = (a.as_chunks::<8>().0.iter())
                            .zip(b.as_chunks::<8>().0)
                            .zip(past.as_chunks::<8>().0);
                        for ((a, b), x) in rows {
                            for (k, sum) in sums.iter_mut().enumerate() {
                                *sum += (a[k] + (b[k] - a[k]) * mix) * x[k];
                            }
                        }
                        sums.iter().sum()
                    }
                };
                let g = loud(i);
                *y = if g == 1. { x } else { x * g };
            }
        }
        self.level = if ends { 0. } else { loud(frames) };
        let end = self.part + frames as f64 * step;
        self.whole += end.floor() as i64;
        self.part = end - end.floor();
        match ends {
            true => Went::Dry,
            false => Went::Well,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(i: f64, hz: f64) -> f32 {
        (std::f64::consts::TAU * hz * i / 48_000.).xsin() as f32 * 0.5
    }
    fn full(channels: usize, frames: usize, f: impl Fn(usize, usize) -> f32) -> Tape {
        let tape = Tape::new(channels, frames);
        let all: Vec<f32> = (0..frames * channels).map(|i| f(i / channels, i % channels)).collect();
        for part in all.chunks(100 * channels) {
            tape.write(part, channels, 0);
        }
        tape
    }

    #[test]
    fn whole_frames_are_read_as_they_are_and_parts_of_them_between() {
        let tape = full(2, 40_000, |i, c| tone(i as f64, 440. * (c + 1) as f64));
        let mut r = Reader::new(1.);
        r.go(1_000.);
        r.level = 1.;
        // Beside others, in a wider frame.
        let mut out = vec![9f32; 256 * 5];
        assert_eq!(r.read(&tape, &mut out, (5, 2), 1., true), Went::Well);
        for (i, f) in out.chunks_exact(5).enumerate() {
            let x = |c: usize| tone((1_000 + i) as f64, 440. * (c + 1) as f64);
            assert_eq!([f[2], f[3]], [x(0), x(1)]);
            assert_eq!([f[0], f[1], f[4]], [9.; 3]);
        }
        assert_eq!(r.place(), 1_256.);
        for step in [1.0003, 0.9997, 48_000. / 44_100., 0.5, 2.] {
            let mut r = Reader::new(step);
            r.go(2_000.25);
            r.level = 1.;
            let mut worst = 0f32;
            let mut n = 0;
            for frames in [64usize, 7, 1_000, 256] {
                let mut out = vec![0f32; frames * 2];
                assert_eq!(r.read(&tape, &mut out, (2, 0), step, true), Went::Well);
                for f in out.chunks_exact(2) {
                    let at = 2_000.25 + f64::from(n) * step;
                    n += 1;
                    worst = worst.max((f[0] - tone(at, 440.)).abs());
                    worst = worst.max((f[1] - tone(at, 880.)).abs());
                }
            }
            assert!(worst < 3e-5, "{step}: {worst}");
        }
    }

    #[test]
    fn it_goes_and_comes_softly_around_a_gap() {
        let tape = full(1, 4_000, |_, _| 0.5);
        for step in [1., 1.001] {
            let mut r = Reader::new(1.);
            r.go(3_000.);
            let mut all = vec![];
            let mut dry = 0;
            for _ in 0..6 {
                let mut out = vec![0f32; 256];
                dry += usize::from(r.read(&tape, &mut out, (1, 0), step, true) == Went::Dry);
                all.extend(out);
            }
            assert!(dry >= 2 && r.silent());
            assert!(all.iter().any(|x| (*x - 0.5).abs() < 1e-5));
            assert_eq!(*all.last().unwrap(), 0.);
            // It moved on as if nothing had happened.
            assert!((r.place() - 3_000. - 256. * 6. * step).abs() < 1e-6);
            for w in all.windows(2) {
                assert!((w[1] - w[0]).abs() < 0.5 / 60., "a step of {}", w[1] - w[0]);
            }
        }
        // Told to go, it takes as many blocks as it needs.
        let mut r = Reader::new(1.);
        r.level = 1.;
        let mut out = vec![0f32; 100];
        for n in 0..3 {
            assert!(!r.silent());
            r.read(&tape, &mut out, (1, 0), 1., false);
            assert_eq!(out[99] == 0., n == 2);
        }
        assert!(r.silent());
    }

    #[test]
    fn an_old_frame_is_gone_and_not_taken_for_a_new_one() {
        let tape = full(1, 1_024 * 3, |i, _| i as f32);
        assert_eq!(tape.written(), 3_072);
        let mut out = [1f32; 4];
        tape.copy(0, -2, &mut out);
        assert_eq!(out[..2], [0.; 2]);
        let small = Tape::new(1, 1_024);
        small.write(&vec![1.; 1_500], 1, 0);
        small.copy(0, 474, &mut out);
        assert_eq!(out, [0., 0., 1., 1.]);
    }
}
