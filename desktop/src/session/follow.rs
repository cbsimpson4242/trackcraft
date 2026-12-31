// SPDX-License-Identifier: GPL-3.0-or-later
//! What follows a launched clip or a scene, and when. Like the rest of the
//! launcher this is plain data and arithmetic, shared by the engine and the
//! editor.
use super::{launcher::Lap, *};

pub const MAX_BARS: u16 = 999;
pub const MAX_BEATS: u8 = 64;
/// Sections and laps one wait is followed through. A loop far shorter than the
/// wait may need more, and then the rest keeps the last tempo.
const PIECES: usize = 4096;

pub(super) fn zero(bars: &u16) -> bool {
    *bars == 0
}
pub(super) fn none(beats: &u8) -> bool {
    *beats == 0
}
pub(super) fn always(chance: &u8) -> bool {
    *chance == 100
}
pub(super) fn unseeded(seed: &u64) -> bool {
    *seed == 0
}

/// What happens once a scene has played for its bars. Only scenes with a clip
/// in them count, so gaps are passed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Then {
    Next,
    Previous,
    First,
    Last,
    Random,
    Stop,
}
impl Then {
    pub const ALL: [Self; 6] = [
        Self::Next,
        Self::Previous,
        Self::First,
        Self::Last,
        Self::Random,
        Self::Stop,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Next => "Next",
            Self::Previous => "Previous",
            Self::First => "First",
            Self::Last => "Last",
            Self::Random => "Random",
            Self::Stop => "Stop",
        }
    }
    /// The scene to go to, out of those with something in them. `pick` draws a
    /// number below the one it is given. None goes on as it is.
    pub fn from(self, now: usize, filled: &[usize], pick: impl FnOnce(usize) -> usize) -> Goal {
        let scene = match self {
            Self::Stop => return Goal::Stop,
            Self::Next => filled.iter().find(|j| **j > now),
            Self::Previous => filled.iter().rev().find(|j| **j < now),
            Self::First => filled.first(),
            Self::Last => filled.last(),
            Self::Random if filled.is_empty() => None,
            Self::Random => filled.get(pick(filled.len())),
        };
        scene.map_or(Goal::Stay, |j| Goal::Scene(*j))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Scene(usize),
    Stop,
    Stay,
}
/// The follow action of a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    pub then: Then,
    pub bars: u16,
}
impl Follow {
    pub(super) fn valid(&self) -> bool {
        (1..=MAX_BARS).contains(&self.bars)
    }
}

/// The performance frame so many bars and beats after `at`. Both have the
/// length that the meter in force where they fall gives them, and the loop
/// point starts a new bar.
pub fn after(map: &[Section], lap: Option<Lap>, at: u64, bars: u16, beats: u8) -> u64 {
    let start = lap.map_or(at, |lap| lap.timeline(at));
    // Whole bars, and quarter notes besides them.
    let mut bars = f64::from(bars);
    let mut rest = f64::from(beats) * tempo::at(map, start).unit();
    let mut now = at;
    for _ in 0..PIECES {
        let here = lap.map_or(now, |lap| lap.timeline(now));
        let s = tempo::at(map, here);
        // One frame is as close to a line as rounding leaves anything.
        let frame = |at: u64| s.speed(at as f64) / (60. * s.rate.f64());
        // Count from a sixteenth, so that rounding never adds up.
        let from = s.lead + s.gone(here as f64);
        let near = (from * 4.).round() / 4.;
        let from = if (near - from).abs() < frame(here) {
            near
        } else {
            from
        };
        let left = bars * s.measure() + rest;
        let to = s.after(from + left - s.lead).round().max(0.) as u64;
        let end = lap.map_or(s.end, |lap| s.end.min(lap.to));
        if to <= end || end <= here {
            return now + to.max(here) - here;
        }
        let gone = match end == s.end {
            true => s.span,
            false => s.gone(end as f64),
        };
        let left = (from + left - s.lead - gone).max(0.);
        let (bar, least) = (s.measure(), frame(end));
        bars = (left / bar).floor();
        rest = left - bars * bar;
        // Part of a frame is not a beat of its own.
        if rest < least {
            rest = 0.;
        } else if bar - rest < least {
            (bars, rest) = (bars + 1., 0.);
        }
        now += end - here;
        if bars == 0. && rest == 0. {
            return now;
        }
    }
    now
}

impl Session {
    /// Something in the launcher follows by chance.
    pub fn draws(&self) -> bool {
        let scenes = self.launcher.scenes.iter();
        let slots = |t: &Track| {
            (0..self.scene_count()).any(|j| t.lane.slot(j).is_some_and(|c| c.cue().draws()))
        };
        scenes
            .filter_map(|x| x.follow)
            .any(|f| f.then == Then::Random)
            || self.tracks.iter().any(slots)
    }
}
impl launcher::Cue {
    /// What follows is a matter of chance.
    pub fn draws(&self) -> bool {
        use launcher::After::{Other, Random};
        matches!(self.next, Some(Random | Other)) || (self.next.is_some() && self.chance < 100)
    }
    /// Waits for bars and beats and not for whole plays.
    pub fn timed(&self) -> bool {
        self.bars > 0 || self.beats > 0
    }
    /// Give the clip a next action, which keeps to the launch grid as every
    /// new one does. Those of earlier projects come where the clip ends.
    pub fn then(&mut self, next: Option<launcher::After>) {
        if self.next.is_none() && next.is_some() {
            self.grid = true;
        }
        self.next = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Session {
        // Two bars of 4/4 at 120, then 3/4 at 90.
        Session {
            bpm: 120.into(),
            markers: vec![Marker {
                frame: 192_000,
                bpm: 90.into(),
                meter: 3,
            }],
            ..Session::default()
        }
    }
    #[test]
    fn a_wait_counts_bars_of_the_section_it_is_in() {
        let map = song().sections();
        let after = |at, bars, beats| after(&map, None, at, bars, beats);
        assert_eq!(after(0, 1, 0), 96_000);
        assert_eq!(after(0, 0, 3), 72_000);
        assert_eq!(after(96_000, 1, 0), 192_000);
        // One bar here and one in the other tempo, of three beats.
        assert_eq!(after(96_000, 2, 0), 192_000 + 96_000);
        assert_eq!(after(96_000, 1, 2), 192_000 + 64_000);
        assert_eq!(after(192_000, 5, 1), 192_000 + 16 * 32_000);
    }
    #[test]
    fn a_wait_goes_round_the_loop() {
        let map = song().sections();
        let lap = Some(Lap {
            from: 0,
            to: 96_000,
        });
        assert_eq!(after(&map, lap, 0, 3, 0), 288_000);
        assert_eq!(after(&map, lap, 192_000, 2, 1), 192_000 + 216_000);
        // A loop of an odd length starts its bars over.
        let lap = Some(Lap {
            from: 0,
            to: 120_000,
        });
        assert_eq!(after(&map, lap, 96_000, 1, 0), 120_000 + 72_000);
        // Even the longest wait in the shortest loop comes to an end.
        let lap = Some(Lap { from: 0, to: 256 });
        assert!(after(&map, lap, 0, MAX_BARS, 0) >= 256 * PIECES as u64 / 2);
    }
    #[test]
    fn a_wait_ends_on_the_lines_of_ramps_and_other_meters() -> Result<()> {
        use tempo::{Meter, Point};
        let mut s = Session::default();
        let point = |quarters: f64, bpm: f64, ramp| Point {
            at: tempo::parts(quarters),
            bpm: bpm.into(),
            ramp,
        };
        // Up over two bars of 4/4, down over three of 6/8, then a jump.
        s.set_tempo_map(
            &[
                point(0., 90.25, true),
                point(8., 171.5, true),
                point(17., 70., false),
                point(20., 133.3, false),
            ],
            &[
                Meter {
                    at: 0,
                    over: 4,
                    under: 4,
                },
                Meter {
                    at: tempo::parts(8.),
                    over: 6,
                    under: 8,
                },
                Meter {
                    at: tempo::parts(20.),
                    over: 3,
                    under: 4,
                },
            ],
        )?;
        let map = s.sections();
        let line = |quarters: f64| tempo::frame(&map, quarters);
        let wait = |from: f64, bars, beats| after(&map, None, line(from), bars, beats);
        assert_eq!(wait(0., 1, 0), line(4.));
        assert_eq!(wait(0., 2, 0), line(8.));
        assert_eq!(wait(0., 3, 0), line(11.));
        assert_eq!(wait(4., 2, 1), line(8. + 3. + 1.));
        // Eighths in 6/8, and quarters again behind it.
        assert_eq!(wait(8., 0, 5), line(10.5));
        assert_eq!(wait(8., 5, 1), line(23.5));
        assert_eq!(wait(17., 2, 0), line(23.));
        assert_eq!(wait(20., 7, 2), line(43.));
        // One wait after the other stays on them.
        let mut at = 0;
        for bar in 1..60u32 {
            at = after(&map, None, at, 1, 0);
            let place = match bar {
                0..=2 => 4. * f64::from(bar),
                n => 8. + 3. * f64::from(n - 2),
            };
            assert_eq!(at, line(place), "{bar}");
        }
        // Around a loop that begins and ends on the way.
        let lap = Lap {
            from: line(4.),
            to: line(14.),
        };
        let round = |bars| after(&map, Some(lap), line(8.), bars, 0);
        assert_eq!(round(2), lap.to);
        assert_eq!(round(3), lap.to + line(8.) - lap.from);
        assert_eq!(round(4), lap.to + line(11.) - lap.from);
        Ok(())
    }
    #[test]
    fn rounding_never_adds_up() {
        for bpm in [77, 113, 129, 174] {
            let s = Session {
                bpm: bpm.into(),
                ..Session::default()
            };
            let map = s.sections();
            let mut at = 0;
            for k in 1..=500u64 {
                at = after(&map, None, at, 0, 1);
                assert_eq!(at, (k * 60 * RATE as u64 + bpm as u64 / 2) / bpm as u64);
            }
        }
    }
    #[test]
    fn scenes_pass_over_gaps_and_stay_at_the_ends() {
        let filled = [1, 4, 5];
        let go = |then: Then, now| then.from(now, &filled, |n| n - 1);
        assert_eq!(go(Then::Next, 1), Goal::Scene(4));
        assert_eq!(go(Then::Next, 5), Goal::Stay);
        assert_eq!(go(Then::Previous, 4), Goal::Scene(1));
        assert_eq!(go(Then::Previous, 1), Goal::Stay);
        assert_eq!(go(Then::First, 5), Goal::Scene(1));
        assert_eq!(go(Then::Last, 1), Goal::Scene(5));
        assert_eq!(go(Then::Random, 1), Goal::Scene(5));
        assert_eq!(go(Then::Stop, 1), Goal::Stop);
        assert_eq!(Then::Random.from(0, &[], |_| 0), Goal::Stay);
    }
}
