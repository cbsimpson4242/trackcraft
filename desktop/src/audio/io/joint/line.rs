// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a stream is at any moment, although its callbacks come when the system
//! finds the time for them.
//!
//! Every callback says how far the device has come. A straight line through all
//! these moments forgets the older ones slowly, so a callback that is a little
//! late moves it by next to nothing, while the true speed of the device is known
//! better and better. Two such lines, one of each device, tell how their clocks
//! drift apart. Nothing here allocates, locks or asks for the time.
use super::*;
use std::sync::atomic::{fence, Ordering::*};

/// The most that a clock may be off what it is said to be, as a share.
pub const OFF: f64 = 0.002;
/// How fast the line forgets once it is settled, in turns a second.
const SLOW: f64 = 0.015;
/// One moment moves the line by no more than if it were so many seconds off.
const LATE: f64 = 0.001;
/// Further off than that for so many callbacks in a row, and the device has
/// really jumped.
const JUMP: f64 = 0.003;
const JUMPS: u32 = 8;

/// A straight line: frames at a moment in seconds, and frames a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub time: f64,
    pub frame: f64,
    pub speed: f64,
}
impl Line {
    pub fn at(&self, time: f64) -> f64 {
        self.frame + (time - self.time) * self.speed
    }
    pub fn when(&self, frame: f64) -> f64 {
        self.time + (frame - self.frame) / self.speed
    }
}

/// Finds the line of one stream.
pub struct Smooth {
    line: Line,
    rate: f64,
    seen: u32,
    began: f64,
    far: u32,
}
impl Smooth {
    pub fn new(rate: f64) -> Self {
        Self {
            line: Line {
                speed: rate,
                ..Line::default()
            },
            rate,
            seen: 0,
            began: 0.,
            far: 0,
        }
    }
    pub fn line(&self) -> Line {
        self.line
    }
    /// Seconds that it has been looking without a jump.
    pub fn age(&self) -> f64 {
        match self.seen {
            0 => 0.,
            _ => self.line.time - self.began,
        }
    }
    /// The device was at `frame` at that time. True if it has jumped there.
    pub fn look(&mut self, time: f64, frame: f64) -> bool {
        let since = time - self.line.time;
        let there = self.line.at(time);
        let off = (frame - there) / self.rate;
        self.far = match self.seen > 0 && off.abs() > JUMP {
            true => self.far + 1,
            false => 0,
        };
        // A first look, a second one at the same time or a gap in time itself.
        let lost = self.seen > 0 && since > 1.;
        if self.seen == 0 || lost || self.far >= JUMPS {
            let jumped = self.seen > 0;
            (self.seen, self.far, self.began) = (1, 0, time);
            self.line = Line {
                time,
                frame,
                ..self.line
            };
            return jumped;
        }
        if since <= 0. {
            return false;
        }
        self.seen = self.seen.saturating_add(1);
        // At first every moment counts alike, as in a line of least squares.
        let n = f64::from(self.seen);
        let w = std::f64::consts::TAU * SLOW * since;
        let near = (2. * (2. * n - 1.) / (n * (n + 1.))).max(std::f64::consts::SQRT_2 * w);
        let turn = (6. / (n * (n + 1.))).max(w * w);
        let off = match self.seen < 8 {
            true => off,
            false => off.clamp(-LATE, LATE),
        } * self.rate;
        let speed = self.line.speed + turn.min(1.) * off / since;
        self.line = Line {
            time,
            frame: there + near.min(1.) * off,
            speed: speed.clamp(self.rate * (1. - OFF), self.rate * (1. + OFF)),
        };
        false
    }
}

/// A line that one callback writes and others read. A reader that catches the
/// writer halfway tries a few times more and then keeps what it had.
#[derive(Default)]
pub struct Board {
    /// Odd while the others change. None were written yet at zero.
    turn: AtomicU64,
    parts: [AtomicU64; 3],
}
impl Board {
    pub fn write(&self, line: Line) {
        let turn = self.turn.load(Relaxed) & !1;
        self.turn.store(turn + 1, Relaxed);
        fence(Release);
        for (to, x) in self.parts.iter().zip([line.time, line.frame, line.speed]) {
            to.store(x.to_bits(), Relaxed);
        }
        self.turn.store(turn + 2, Release);
    }
    pub fn clear(&self) {
        self.turn.store(0, Release);
    }
    pub fn read(&self) -> Option<Line> {
        for _ in 0..16 {
            let turn = self.turn.load(Acquire);
            if turn == 0 {
                return None;
            }
            let [time, frame, speed] =
                [0, 1, 2].map(|i| f64::from_bits(self.parts[i].load(Relaxed)));
            fence(Acquire);
            if turn & 1 == 0 && self.turn.load(Relaxed) == turn {
                return Some(Line { time, frame, speed });
            }
            std::hint::spin_loop();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_finds_the_speed_of_a_clock_through_late_callbacks() {
        let (rate, off) = (48_000., 180e-6);
        let mut line = Smooth::new(rate);
        let mut dice = 1u32;
        let mut late = || {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(dice >> 8) / f64::from(1 << 24) * 0.001
        };
        let mut worst = 0f64;
        for n in 0..60 * 188 {
            let frame = f64::from(n) * 256.;
            let time = 5. + frame / (rate * (1. + off));
            assert!(!line.look(time + late(), frame));
            if n > 10 * 188 {
                // Late callbacks are late by half of the most on average.
                let there = line.line().at(time + 0.0005);
                worst = worst.max((there - frame).abs());
            }
        }
        // Far less than the callbacks, although nothing says how late each is.
        assert!(worst < 0.000_1 * rate, "{worst} frames");
        let speed = line.line().speed / rate - 1.;
        assert!((speed - off).abs() < 3e-6, "{speed}");
        // A device that has run dry is somewhere else from then on.
        let at = |n: u32| 5. + 60. + f64::from(n) * 256. / rate;
        let jumps = (0..40).filter(|n| line.look(at(*n), 60. * rate + f64::from(*n) * 256. - 2_000.));
        assert_eq!(jumps.count(), 1);
        assert!(line.age() < 1.);
    }

    #[test]
    fn a_board_gives_whole_lines_only() {
        let board = Arc::new(Board::default());
        assert_eq!(board.read(), None);
        let stop = Arc::new(AtomicBool::new(false));
        let (b, s) = (board.clone(), stop.clone());
        let writer = thread::spawn(move || {
            let mut n = 0.;
            while !s.load(Relaxed) {
                n += 1.;
                b.write(Line {
                    time: n,
                    frame: n * 2.,
                    speed: n * 3.,
                });
            }
        });
        for _ in 0..200_000 {
            if let Some(l) = board.read() {
                assert_eq!((l.frame, l.speed), (l.time * 2., l.time * 3.));
            }
        }
        stop.store(true, Relaxed);
        writer.join().unwrap();
        board.clear();
        assert_eq!(board.read(), None);
    }
}
