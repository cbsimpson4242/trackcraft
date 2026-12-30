// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the pulses of a clock are. Each is on a beat, and a beat has one frame
//! in the tempo map, so a pulse is worked out from its number and never from the
//! one before it. Nothing adds up on a ramp or over a long song.
use crate::session::Section;

/// How far apart pulses are, and how they swing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Quarter notes between two, as a fraction.
    pub step: (u32, u32),
    /// Where the middle of a pair is, half without swing.
    pub swing: f64,
    /// Quarter notes of one half of a pair.
    pub half: f64,
}
impl Pace {
    /// The quarter note that pulse `n` falls on.
    pub fn beat(&self, n: i64) -> f64 {
        let (top, bottom) = self.step;
        self.warp((n * top as i64) as f64 / bottom as f64)
    }
    fn warp(&self, beat: f64) -> f64 {
        if self.swing == 0.5 {
            return beat;
        }
        let pair = self.half * 2.;
        // A place that is meant to be on a pair may be a hair ahead of it.
        let n = (beat / pair + 1e-9).floor();
        let x = beat / pair - n;
        let y = if x < 0.5 {
            x * 2. * self.swing
        } else {
            self.swing + (x - 0.5) * 2. * (1. - self.swing)
        };
        (n + y) * pair
    }
    /// About which pulse a beat belongs to.
    fn number(&self, beat: f64) -> i64 {
        let pair = self.half * 2.;
        let n = (beat / pair).floor();
        let y = beat / pair - n;
        let x = if y < self.swing {
            y / self.swing / 2.
        } else {
            0.5 + (y - self.swing) / (1. - self.swing) / 2.
        };
        let (top, bottom) = self.step;
        ((n + x) * pair * bottom as f64 / top as f64).round() as i64
    }
    /// The frame of pulse `n`.
    pub fn frame(&self, s: &Section, n: i64) -> i64 {
        s.frame_at(self.beat(n)).round() as i64
    }
    /// The first pulse that is not before a frame.
    pub fn next(&self, s: &Section, frame: i64) -> i64 {
        let mut n = self.number(s.beat_at(frame as f64)).max(0);
        while n > 0 && self.frame(s, n - 1) >= frame {
            n -= 1;
        }
        while self.frame(s, n) < frame {
            n += 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Bpm;

    #[test]
    fn pulses_are_found_from_any_frame() {
        let ramp = Section {
            beats: 4.,
            frame: 100_000,
            exact: 100_000.4,
            bpm: Bpm::whole(90),
            to: Bpm::whole(150),
            span: 16.,
            ..Section::default()
        };
        for s in [Section::default(), ramp] {
            for step in [(1, 48), (1, 24), (1, 3), (1, 1), (4, 1), (3, 8)] {
                for (swing, half) in [(0.5, 0.25), (0.62, 0.25), (0.75, 0.5)] {
                    let p = Pace { step, swing, half };
                    let all: Vec<i64> = (0..2000).map(|n| p.frame(&s, n)).collect();
                    assert!(all.windows(2).all(|w| w[0] < w[1]), "{p:?}");
                    for (n, at) in all.iter().enumerate().skip(1).take(300) {
                        if *at < s.frame as i64 {
                            continue;
                        }
                        assert_eq!(p.next(&s, *at), n as i64, "{p:?}");
                        assert_eq!(p.next(&s, *at + 1), n as i64 + 1, "{p:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn swing_moves_only_the_middle_of_a_pair() {
        let p = Pace {
            step: (1, 4),
            swing: 0.75,
            half: 0.25,
        };
        let all: Vec<f64> = (0..6).map(|n| p.beat(n)).collect();
        assert_eq!(all, [0., 0.375, 0.5, 0.875, 1., 1.375]);
    }
}
