// SPDX-License-Identifier: GPL-3.0-or-later
//! Performance frames between a project and an engine at another rate.
//!
//! The performance counts on over every wrap of a loop. A loop that is not a
//! whole number of frames for the engine is a part of a frame longer or shorter
//! there, and a plain conversion would add that up round after round. So frames
//! go by the round that they belong to, and by their place in it.
//!
//! What waits for a beat is worked out in the project's frames, by the same
//! arithmetic at every rate, and then goes to the frame of the engine there. So
//! a launch falls on the very frame on which the clips and notes of the
//! arrangement begin at that beat, and the editor knows it to the frame as well.
use super::{boundary, rounds::line_after, Lap, Quantum};
use crate::{
    audio::automation::dice::Pass,
    session::{follow, tempo::Section, Rate, Session},
};
use std::sync::Arc;

/// How performance frames of a project and of an engine go together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gauge {
    rate: Rate,
    /// What repeats, for the project and for the engine.
    laps: Option<(Lap, Lap)>,
}
impl From<Rate> for Gauge {
    /// Where nothing repeats.
    fn from(rate: Rate) -> Self {
        Self { rate, laps: None }
    }
}
/// The round that a frame belongs to, and how far it is from the loop's start.
fn round(lap: Lap, at: u64) -> Option<(u64, u64)> {
    let len = lap.len();
    (at >= lap.to && len > 0).then(|| ((at - lap.from) / len, (at - lap.from) % len))
}
impl Gauge {
    pub fn new(rate: Rate, lap: Option<Lap>) -> Self {
        let own = |l: Lap| Lap {
            from: rate.long(l.from),
            to: rate.long(l.to),
        };
        Self {
            rate,
            laps: lap.map(|l| (l, own(l))),
        }
    }
    pub fn rate(&self) -> Rate {
        self.rate
    }
    /// The frame of the engine for one of the project.
    pub fn own(&self, at: u64) -> u64 {
        if self.rate == Rate::FILE {
            return at;
        }
        match self.laps.and_then(|(a, b)| Some((a, b, round(a, at)?))) {
            Some((a, b, (k, gone))) => {
                k * b.len() + self.rate.long(a.from + gone)
            }
            None => self.rate.long(at),
        }
    }
    /// The frame of the project that is nearest to one of the engine.
    pub fn back(&self, at: u64) -> u64 {
        if self.rate == Rate::FILE {
            return at;
        }
        match self.laps.and_then(|(a, b)| Some((a, b, round(b, at)?))) {
            Some((a, b, (k, gone))) => k * a.len() + self.rate.back(b.from + gone),
            None => self.rate.back(at),
        }
    }
    /// The same for what may begin before the start.
    pub fn early(&self, at: i64) -> i64 {
        match u64::try_from(at) {
            Ok(at) => self.back(at) as i64,
            Err(_) => -(self.rate.back(at.unsigned_abs()) as i64),
        }
    }
    /// The same between frames, and before the start.
    pub fn back_at(&self, at: f64) -> f64 {
        if self.rate == Rate::FILE {
            return at;
        }
        let whole = at.max(0.).floor() as u64;
        match self.laps.and_then(|(a, b)| Some((a, b, round(b, whole)?))) {
            Some((a, b, (k, _))) => {
                let rest = at - (k * b.len()) as f64;
                (k * a.len()) as f64 + rest / self.rate.times()
            }
            None => at / self.rate.times(),
        }
    }
    /// How far the performance is ahead of the timeline, in frames of the
    /// project: whole rounds of the loop, or any other distance.
    pub fn shift(&self, by: u64) -> u64 {
        if self.rate == Rate::FILE {
            return by;
        }
        match self.laps.filter(|(_, b)| b.len() > 0) {
            Some((a, b)) => by / b.len() * a.len() + self.rate.back(by % b.len()),
            None => self.rate.back(by),
        }
    }
    /// The pass of dice for a launch at a frame of the project, as the engine
    /// throws them. It knows its own frames alone.
    pub fn launched(&self, at: u64) -> Pass {
        Pass::heard(self.own(at), self.rate)
    }
    /// The same for whole rounds of the loop, so many frames of the project.
    pub fn passed(&self, shift: u64) -> Pass {
        let own = match self.laps.filter(|(a, _)| a.len() > 0) {
            Some((a, b)) => shift / a.len() * b.len(),
            None => self.rate.long(shift),
        };
        Pass::heard(own, self.rate)
    }
    /// The place of the engine for one of the project, between frames.
    pub fn own_at(&self, at: f64) -> f64 {
        let whole = at.max(0.).floor() as u64;
        match self.laps.and_then(|(a, b)| Some((a, b, round(a, whole)?))) {
            _ if self.rate == Rate::FILE => at,
            Some((a, b, (k, _))) => {
                let rest = at - (k * a.len()) as f64;
                (k * b.len()) as f64 + rest * self.rate.times()
            }
            None => at * self.rate.times(),
        }
    }
    /// The first frame of the project that is not before one of the engine.
    pub fn over(&self, at: u64) -> u64 {
        let mut g = self.back(at).saturating_sub(1);
        while self.own(g) < at {
            g += 1;
        }
        g
    }
    /// The last one that is not after it.
    fn under(&self, at: u64) -> u64 {
        let mut g = self.back(at) + 1;
        while g > 0 && self.own(g) > at {
            g -= 1;
        }
        g
    }
}

/// The beats that launches wait for, for whoever counts at some rate.
#[derive(Clone, Debug, Default)]
pub struct Road {
    pub gauge: Gauge,
    /// Those of the project.
    pub map: Arc<[Section]>,
    pub lap: Option<Lap>,
}
impl Road {
    /// For whoever counts as the project does.
    pub fn plain(map: Arc<[Section]>, lap: Option<Lap>) -> Self {
        Self {
            gauge: Gauge::new(Rate::FILE, lap),
            map,
            lap,
        }
    }
    /// For the engine that plays this. `s` is a project, or its copy at another
    /// rate.
    /// `map` has the sections of `s`.
    pub fn of(s: &Session, cycle: bool, map: &Arc<[Section]>) -> Self {
        let (map, (from, to)) = match &s.origin {
            Some(o) => (o.sections.clone(), o.range),
            None => (map.clone(), s.cycle_range()),
        };
        let lap = cycle.then_some(Lap { from, to });
        Self {
            gauge: Gauge::new(s.rate, lap),
            map,
            lap,
        }
    }
    fn plainly(&self) -> bool {
        self.gauge.rate == Rate::FILE
    }
    /// The next launch point after a performance frame. The loop point counts as
    /// one, since the bars start over there.
    pub fn line_after(&self, after: u64, q: Quantum) -> u64 {
        if self.plainly() {
            return line_after(&self.map, self.lap, after, q);
        }
        if q == Quantum::Off {
            return after;
        }
        let mut from = self.gauge.under(after);
        loop {
            let next = line_after(&self.map, self.lap, from, q);
            let own = self.gauge.own(next);
            if own > after {
                return own;
            }
            from = next.max(from + 1);
        }
    }
    /// The performance frame so many bars and beats after another.
    pub fn after(&self, at: u64, bars: u16, beats: u8) -> u64 {
        if self.plainly() {
            return follow::after(&self.map, self.lap, at, bars, beats);
        }
        let from = self.told(at);
        self.gauge.own(follow::after(&self.map, self.lap, from, bars, beats))
    }
    /// The sixteenth next to a frame of the project, if one is as near as
    /// rounding leaves it.
    fn near(&self, at: u64) -> Option<u64> {
        let here = self.lap.map_or(at, |lap| lap.timeline(at));
        let near = boundary(&self.map, here.saturating_sub(3), Quantum::Sixteenth);
        (near.abs_diff(here) <= 2).then(|| at - here + near)
    }
    /// A frame, or the sixteenth next to it. Lengths of clips are rounded to
    /// frames, and a chain of next actions must not add those up.
    pub fn settle(&self, at: u64) -> u64 {
        if self.plainly() {
            return self.near(at).unwrap_or(at);
        }
        self.near(self.gauge.back(at)).map_or(at, |g| self.gauge.own(g))
    }
    /// The frame of the project that a frame of the engine stands for: the one
    /// of a beat, if that is where the engine has it.
    pub fn told(&self, at: u64) -> u64 {
        if self.plainly() {
            return at;
        }
        let back = self.gauge.back(at);
        let near = self.near(back).filter(|g| self.gauge.own(*g) == at);
        near.unwrap_or(back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Marker;

    fn song() -> Session {
        Session {
            bpm: 133.337.into(),
            markers: vec![Marker {
                frame: 192_001,
                bpm: 97.3.into(),
                meter: 3,
            }],
            ..Session::default()
        }
    }

    #[test]
    fn frames_of_a_loop_never_drift_apart() {
        let lap = Lap {
            from: 10_007,
            to: 77_778,
        };
        for rate in Rate::ALL {
            let g = Gauge::new(rate, Some(lap));
            let own = g.laps.unwrap().1;
            for k in [0u64, 1, 2, 3, 999, 1_000_003] {
                for gone in [0, 1, 159, 30_000, lap.len() - 1] {
                    let at = lap.from + k * lap.len() + gone;
                    let there = g.own(at);
                    // As far into the same round.
                    assert_eq!(there, k * own.len() + rate.long(lap.from + gone));
                    assert!(g.back(there).abs_diff(at) <= u64::from(rate < Rate::FILE));
                    assert!((g.back_at(there as f64) - at as f64).abs() <= 0.6);
                    assert_eq!(g.shift(k * own.len()), k * lap.len());
                    assert!(g.own(g.over(there)) >= there && g.own(g.under(there)) <= there);
                }
            }
            for at in (0..200_000).step_by(37) {
                assert!(g.own(at) <= g.own(at + 1), "{rate:?} {at}");
                assert!(g.own(g.over(at)) >= at);
                assert!(g.own(g.under(at)) <= at);
            }
        }
    }

    #[test]
    fn launch_points_are_the_beats_of_the_project_at_every_rate() {
        let s = song();
        let lap = Lap {
            from: 20_000,
            to: 400_001,
        };
        for lap in [None, Some(lap)] {
            let plain = Road::plain(s.sections().into(), lap);
            for rate in Rate::ALL {
                let road = Road {
                    gauge: Gauge::new(rate, lap),
                    ..plain.clone()
                };
                for q in [Quantum::Sixteenth, Quantum::Quarter, Quantum::Bar] {
                    let (mut a, mut b) = (0, 0);
                    for _ in 0..500 {
                        let old = b;
                        b = road.line_after(b, q);
                        // Two of them may be on one frame of a lower rate: the
                        // end of the loop, and a beat right behind it.
                        while road.gauge.own(a) <= old {
                            a = plain.line_after(a, q);
                        }
                        assert_eq!(road.gauge.own(a), b, "{rate:?} {q:?} {lap:?} {a} after {old}");
                        assert_eq!(road.gauge.own(road.told(b)), b);
                        assert!(road.told(b).abs_diff(a) <= 1);
                        assert_eq!(road.settle(b), b);
                        // The end of the loop need not be a sixteenth.
                        if plain.near(a) == Some(a) && road.line_after(b, q) > b + 2 {
                            assert_eq!(road.settle(b + 1), b);
                        }
                    }
                }
                let far = |r: &Road, at| r.after(at, 3, 1);
                let line = plain.line_after(0, Quantum::Bar);
                let own = road.gauge.own(line);
                assert_eq!(road.gauge.own(far(&plain, line)), far(&road, own));
            }
        }
    }
}
