// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that play in step with the song: each is where it would be if it had
//! played since the song began, or since the start of the loop that the song
//! goes round in. That place follows from the position of the song alone, so it
//! is the same after a jump, after a wrap and whenever the clip is launched.
//!
//! Where the song has kept one tempo since then, the clip has simply played for
//! as many frames, and every later frame of it is the one that it would have
//! been, to the bit. Else beats are counted: a clip that lasts whole sixteenths
//! has come as far in its beats as the song has in its own. Such a clip is set
//! right wherever its next round would begin, and every clip where the loop of
//! the song does.
use super::{
    road::Road,
    rounds::{beyond, quarters},
    Motion,
};
use crate::session::{tempo::Bpm, Clip, Rate};

/// Frames of the project that a clip may be away from its place before it is
/// set right. Rounding alone never leaves more.
pub const NEAR: u64 = 3;

/// Where a clip starts that is launched in step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// Counted on over every round since the song began, so that the clip keeps
    /// the exact frames of a launch that was there.
    pub from: u64,
    /// The performance frame from which it would have played.
    pub first: u64,
    /// The tempo that its rounds keep.
    pub bpm: Bpm,
}

/// The tempo in which a clip lasts whole sixteenths: that of the start of the
/// song, which lengths in a project go by, or else the one where it is launched.
fn own(road: &Road, c: &Clip, bpm: Bpm, rate: Rate) -> Option<Bpm> {
    let first = road.map.first()?.bpm;
    [first, bpm].into_iter().find(|b| Motion::new(c, *b, rate).locked())
}
/// The performance frame of the project at which the song began, or the loop
/// that it is in, for one of the engine. With it, that one in the project.
fn origin(road: &Road, at: u64) -> (u64, u64) {
    let here = road.told(at);
    let Some(lap) = road.lap else { return (0, here) };
    let t = lap.timeline(here);
    match (lap.from..lap.to).contains(&t) {
        true => (here - (t - lap.from), here),
        false => (here - t, here),
    }
}
/// Whether the song has this one tempo from a performance frame to another, or
/// to its end.
fn steady(road: &Road, (from, to): (u64, Option<u64>), bpm: Bpm) -> bool {
    let line = |at: u64| road.lap.map_or(at, |lap| lap.timeline(at));
    let from = line(from);
    let to = match (to, road.lap) {
        (Some(to), _) => line(to),
        (None, Some(lap)) if from < lap.to => lap.to,
        _ => u64::MAX,
    };
    let mut parts = road.map.iter().filter(|s| s.end > from && s.frame <= to);
    parts.all(|s| s.steady() && s.bpm == bpm)
}
/// Frames of the clip for so many quarter notes of the song.
fn long(quarters: f64, bpm: Bpm, rate: Rate) -> u64 {
    (quarters * bpm.beat_at(rate)).round().max(0.) as u64
}

/// The place of a clip at a performance frame of whoever counts at the rate of
/// the road. `bpm` is the tempo there.
pub fn spot(road: &Road, c: &Clip, bpm: Bpm, at: u64) -> Spot {
    let rate = road.gauge.rate();
    let (begin, here) = origin(road, at);
    let first = road.gauge.own(begin);
    let own = own(road, c, bpm, rate);
    let gone = match own.filter(|b| !steady(road, (begin, Some(here)), *b)) {
        Some(b) => long(quarters(&road.map, road.lap, begin, here), b, rate),
        None => at - first.min(at),
    };
    let bpm = own.unwrap_or(bpm);
    let from = Motion::new(c, bpm, rate).ahead(gone);
    Spot { from, first, bpm }
}
/// The next performance frame after `at` where a clip that plays in step is
/// looked at again.
pub fn next(road: &Road, c: &Clip, bpm: Bpm, at: u64) -> Option<u64> {
    let (rate, gauge) = (road.gauge.rate(), &road.gauge);
    let (begin, here) = origin(road, at);
    let lap = road.lap.map(|lap| {
        let t = lap.timeline(here);
        let line = if t < lap.from { lap.from } else { lap.to };
        gauge.own(here + line - t)
    });
    let lap = lap.filter(|a| *a > at);
    let motion = Motion::new(c, bpm, rate);
    if !motion.locked() || !c.cue().looped || steady(road, (begin, None), bpm) {
        return lap;
    }
    let count = quarters(&road.map, road.lap, begin, here);
    let round = motion.round(motion.ahead(long(count, bpm, rate)), 0);
    let lines = (round..round + 3).map(|k| {
        let count = motion.plays(motion.entry(), k) as f64 / bpm.beat_at(rate);
        gauge.own(beyond(&road.map, road.lap, begin, count))
    });
    lines.into_iter().find(|a| *a > at).into_iter().chain(lap).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{
        launcher::{road::Gauge, Lap},
        Marker, Session,
    };
    use std::sync::Arc;

    const BEAT: u64 = 24_000;
    fn clip(len: u64, change: impl FnOnce(&mut super::super::Cue)) -> Clip {
        let mut c = Clip {
            len,
            ..Clip::default()
        };
        c.set_cue(change);
        c
    }
    fn road(s: &Session, lap: Option<Lap>) -> Road {
        Road::plain(s.sections().into(), lap)
    }
    fn pos(c: &Clip, s: Spot) -> u64 {
        let motion = Motion::new(c, s.bpm, Rate::FILE);
        motion.at(s.from, 0).unwrap().pos
    }

    #[test]
    fn one_tempo_gives_the_frames_of_a_launch_at_the_start() {
        for bpm in [120., 97.3, 133.337] {
            let s = Session {
                bpm: bpm.into(),
                ..Session::default()
            };
            let road = road(&s, None);
            let beat = Bpm::from(bpm).beat();
            for (beats, a) in [(3., 0.), (4., 1.), (0.25, 0.)] {
                let c = clip((beats * beat).round() as u64, |q| {
                    q.loop_start = (a * beat).round() as u64;
                    q.entry = 77;
                });
                let motion = Motion::new(&c, bpm, Rate::FILE);
                for at in [0, 1, 500, 100_001, 9_999_999] {
                    let got = spot(&road, &c, bpm.into(), at);
                    assert_eq!(got.first, 0);
                    for age in [0, 3, 40_000, 777_777] {
                        assert_eq!(
                            motion.at(got.from, age),
                            motion.at(motion.entry(), at + age),
                            "{bpm} {beats} {at} {age}"
                        );
                    }
                    assert_eq!(next(&road, &c, bpm.into(), at), None);
                }
            }
        }
    }
    #[test]
    fn a_loop_of_the_song_starts_every_clip_over() {
        let s = Session::default();
        let lap = Lap {
            from: 4 * BEAT,
            to: 12 * BEAT,
        };
        let road = road(&s, Some(lap));
        let c = clip(3 * BEAT, |_| {});
        let bpm = s.bpm;
        // Before the loop it goes by the start of the song, in it by that.
        for (beat, at) in [(2, 2), (3, 0), (4, 0), (5, 1), (7, 0), (11, 1), (12, 0), (21, 1)] {
            let got = spot(&road, &c, bpm, beat * BEAT + 7);
            assert_eq!(pos(&c, got), at * BEAT + 7, "{beat}");
        }
        assert_eq!(spot(&road, &c, bpm, 21 * BEAT).first, 20 * BEAT);
        for (at, then) in [(0, 4), (4, 12), (11, 12), (12, 20), (25, 28)] {
            assert_eq!(next(&road, &c, bpm, at * BEAT), Some(then * BEAT));
        }
    }
    #[test]
    fn beats_lead_where_the_tempo_changes() {
        // Two bars at 120, then 90, and a slide up to 150 from bar five.
        let mut s = Session {
            bpm: 120.into(),
            markers: vec![Marker {
                frame: 8 * BEAT,
                bpm: 90.into(),
                meter: 4,
            }],
            ..Session::default()
        };
        let map = s.sections();
        let bar = |s: &Session, n: f64| {
            beyond(&s.sections(), None, 0, n * 4.)
        };
        assert_eq!(map.len(), 2);
        let c = clip(8 * BEAT, |_| {});
        for _ in 0..2 {
            let road = road(&s, None);
            for n in [1., 2., 2.5, 3., 3.25, 5., 7.75] {
                let at = bar(&s, n);
                let bpm = s.bpm_at(at);
                let got = spot(&road, &c, bpm, at);
                let want = (n % 2. * 4. * BEAT as f64).round() as u64;
                assert!(pos(&c, got).abs_diff(want) <= 1, "{n} {got:?} {want}");
                assert_eq!(got.bpm, Bpm::whole(120));
                // It is looked at where its next round begins.
                let then = next(&road, &c, got.bpm, at).unwrap();
                assert_eq!(then, bar(&s, (n / 2.).floor() * 2. + 2.), "{n}");
            }
            // Something without beats goes by the time alone.
            let free = clip(10_007, |_| {});
            let got = spot(&road, &free, 90.into(), 1_000_000);
            assert_eq!(pos(&free, got), 1_000_000 % 10_007);
            assert_eq!(next(&road, &free, got.bpm, 1_000_000), None);
            let end = bar(&s, 4.);
            s.markers.push(Marker {
                frame: end,
                bpm: 150.into(),
                meter: 3,
            });
        }
    }
    #[test]
    fn a_clip_without_a_loop_comes_round_as_well() {
        let s = Session::default();
        let road = road(&s, None);
        let c = clip(4 * BEAT, |q| (q.looped, q.entry) = (false, BEAT));
        for (at, want) in [(0, 1), (1, 2), (3, 1), (5, 3)] {
            let got = spot(&road, &c, s.bpm, at * BEAT + 9);
            assert_eq!(got.from, want * BEAT + 9);
        }
    }
    #[test]
    fn every_rate_has_the_same_place() {
        let s = Session {
            bpm: 133.337.into(),
            markers: vec![Marker {
                frame: 192_001,
                bpm: 97.3.into(),
                meter: 3,
            }],
            ..Session::default()
        };
        let lap = Lap {
            from: 20_000,
            to: 400_001,
        };
        let c = clip((Bpm::from(133.337).beat() * 4.).round() as u64, |_| {});
        for lap in [None, Some(lap)] {
            let plain = road(&s, lap);
            for rate in Rate::ALL {
                let road = Road {
                    gauge: Gauge::new(rate, lap),
                    map: Arc::clone(&plain.map),
                    lap,
                };
                let mut own = c.clone();
                own.len = rate.long(c.len);
                own.set_cue(|q| q.round = c.len);
                for at in (0..1_500_000).step_by(99_991) {
                    let bpm = s.bpm_at(lap.map_or(at, |l| l.timeline(at)));
                    let want = spot(&plain, &c, bpm, at);
                    let got = spot(&road, &own, bpm, road.gauge.own(at));
                    let a = Motion::new(&c, want.bpm, Rate::FILE).at(want.from, 0);
                    let b = Motion::new(&own, got.bpm, rate).at(got.from, 0);
                    let (a, b) = (a.unwrap().pos, rate.back(b.unwrap().pos));
                    let off = a.abs_diff(b);
                    assert!(off <= 3 || off >= c.len - 3, "{rate:?} {at} {a} {b}");
                }
            }
        }
    }
}
