// SPDX-License-Identifier: GPL-3.0-or-later
//! When something follows a clip that plays from a slot, and how far it has got
//! until then. The engine goes by this to play, and the editor to show it, so
//! what is shown is what will be heard without the engine having to say more
//! than that a clip was launched.
use super::{boundary, settle, Cue, Lap, Motion, Quantum};
use crate::session::{follow, tempo, Section};

/// Waits that a changed setting is followed through at most.
const PASSED: usize = 1024;
/// Frames by which a next action may miss the end of a round, since both are
/// rounded and it settles on the next sixteenth.
const NEAR: u64 = 3;

/// The next launch point after a performance frame. The loop point counts as
/// one, since the bars start over there.
pub fn line_after(map: &[Section], lap: Option<Lap>, after: u64, q: Quantum) -> u64 {
    let at = lap.map_or(after, |lap| lap.timeline(after));
    let next = boundary(map, at, q);
    after - at + lap.map_or(next, |lap| next.min(lap.to))
}
/// Quarter notes between two performance frames, counted on over every wrap.
pub fn quarters(map: &[Section], lap: Option<Lap>, from: u64, to: u64) -> f64 {
    let place = |at: u64| {
        let Some(lap) = lap.filter(|lap| at >= lap.to) else {
            return tempo::beat(map, at as f64);
        };
        let beat = |at: u64| tempo::beat(map, at as f64);
        let gone = (at - lap.from) / lap.len();
        beat(lap.timeline(at)) + gone as f64 * (beat(lap.to) - beat(lap.from))
    };
    place(to) - place(from)
}

/// The performance frame so many quarter notes after another one, the nearest.
pub fn beyond(map: &[Section], lap: Option<Lap>, from: u64, count: f64) -> u64 {
    let far = |to: u64| quarters(map, lap, from, to);
    let mut step = 1 << 16;
    while far(from + step) < count && step < 1 << 50 {
        step *= 2;
    }
    let (mut low, mut high) = (from, from + step);
    while low < high {
        let mid = low + (high - low) / 2;
        match far(mid) < count {
            true => low = mid + 1,
            false => high = mid,
        }
    }
    match low > from && count - far(low - 1) < far(low) - count {
        true => low - 1,
        false => low,
    }
}

/// How long a clip has played and waited for its next action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wait {
    /// Performance frame of its launch, and where in the clip it began.
    pub at: u64,
    pub from: u64,
    /// How often a next action has come and let it go on, and when it last did.
    pub passed: u64,
    pub since: u64,
    /// Rounds that were over when it went on here in the middle, after the
    /// tempo of the song had changed. They count for the next action.
    pub before: u64,
}
/// A round of a clip, counted from its launch or from the last next action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// From one up.
    pub round: u64,
    /// The last round, where the next action counts them.
    pub of: Option<u64>,
}

/// What a wait goes by besides the clip.
#[derive(Clone, Copy)]
pub struct Ways<'a> {
    pub map: &'a [Section],
    pub lap: Option<Lap>,
    /// The launch grid of the project.
    pub quantum: Quantum,
    /// The older setting of a track for what comes after its clips.
    pub follow: u8,
}
impl Ways<'_> {
    /// When the next action comes, if there is one.
    pub fn due(&self, cue: &Cue, motion: &Motion, w: Wait) -> Option<u64> {
        if cue.next.is_none() && self.follow == 0 {
            return None;
        }
        let due = if cue.timed() {
            follow::after(self.map, self.lap, w.since, cue.bars, cue.beats)
        } else {
            let plays = (cue.plays as u64 * (w.passed + 1)).saturating_sub(w.before);
            let due = w.at + motion.plays(w.from, plays);
            let at = self.lap.map_or(due, |lap| lap.timeline(due));
            (due - at) + settle(self.map, at)
        };
        Some(self.on_grid(cue, due.max(w.since + 1)))
    }
    /// The launch point at or after `due`, for a next action that keeps to it.
    fn on_grid(&self, cue: &Cue, due: u64) -> u64 {
        match cue.quantum.unwrap_or(self.quantum) {
            Quantum::Off => due,
            _ if cue.next.is_none() || !cue.grid => due,
            q => line_after(self.map, self.lap, due - 1, q),
        }
    }
    /// The same once the clip or its settings have changed at `at`. Changed
    /// next actions count from the launch, and one whose time has passed comes
    /// with the end of this round.
    pub fn due_after(&self, cue: &Cue, motion: &Motion, w: &mut Wait, at: u64) -> Option<u64> {
        (w.passed, w.since) = (0, w.at);
        let due = self.due(cue, motion, *w)?;
        if due > at {
            return Some(due);
        }
        if cue.timed() {
            // Counted on from the last one that would have come.
            let mut last = due;
            for _ in 0..PASSED {
                w.since = last;
                match self.due(cue, motion, *w)? {
                    due if due > at => return Some(due),
                    due => last = due,
                }
            }
            w.since = at;
            return self.due(cue, motion, *w);
        }
        let round = motion.round(w.from, at - w.at);
        let due = w.at + motion.plays(w.from, round);
        Some(self.on_grid(cue, due)).filter(|d| *d > at)
    }
    /// Nothing came of the next action at `at`. Where that was up to chance,
    /// there is another one later.
    pub fn passed(&self, cue: &Cue, motion: &Motion, w: &mut Wait, at: u64) -> Option<u64> {
        w.passed += 1;
        w.since = at;
        let again = cue.chance < 100;
        again
            .then(|| self.due(cue, motion, *w))
            .flatten()
            .filter(|due| *due > at)
    }
}
impl Wait {
    /// The round that is heard at `now`, if the next action comes at `due`.
    pub fn count(&self, cue: &Cue, motion: &Motion, due: Option<u64>, now: u64) -> Count {
        let round = |at: u64| motion.round(self.from, at.saturating_sub(self.at));
        // Those before the last next action are over.
        let (base, before) = match self.since > self.at {
            true => (round(self.since + NEAR - 1) - 1, 0),
            false => (0, self.before),
        };
        let since = |at: u64| round(at).saturating_sub(base).max(1) + before;
        let counts = due.filter(|_| !cue.timed());
        let of = counts.map(|due| since(due.saturating_sub(NEAR).max(self.at)));
        let round = since(now);
        Count {
            round: of.map_or(round, |of| round.min(of)),
            of,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{launcher::After, Clip, Marker, Rate, Session};

    fn clip(len: u64, change: impl FnOnce(&mut Cue)) -> Clip {
        let mut c = Clip {
            len,
            ..Clip::default()
        };
        c.set_cue(change);
        c
    }
    /// Two bars at 120, then three four time at 90.
    fn song() -> Session {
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
    fn beats_are_counted_over_tempo_changes_and_wraps() {
        let map = song().sections();
        let count = |lap, from, to| quarters(&map, lap, from, to);
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        near(count(None, 0, 96_000), 4.);
        near(count(None, 168_000, 192_000 + 32_000), 2.);
        let lap = Some(Lap {
            from: 96_000,
            to: 192_000 + 96_000,
        });
        // To the wrap, once around, and some of the next round.
        near(count(lap, 0, 288_000), 11.);
        near(count(lap, 0, 480_000), 18.);
        near(count(lap, 192_000 + 64_000, 288_000 + 24_000), 2.);
        near(count(lap, 288_000, 480_000), 7.);
    }
    #[test]
    fn rounds_are_counted_to_the_frame_that_the_next_action_comes_on() {
        let map = song().sections();
        let ways = Ways {
            map: &map,
            lap: None,
            quantum: Quantum::Bar,
            follow: 0,
        };
        // A beat long, three times, but only the next bar line ends it.
        let grid = clip(24_000, |c| {
            c.plays = 3;
            c.then(Some(After::Next));
        });
        let free = clip(24_000, |c| {
            c.plays = 3;
            c.next = Some(After::Next);
        });
        for (c, of) in [(grid, 4), (free, 3)] {
            let motion = Motion::new(&c, 120, Rate::FILE);
            let w = Wait {
                at: 96_000,
                since: 96_000,
                ..Wait::default()
            };
            let due = ways.due(c.cue(), &motion, w);
            assert_eq!(due, Some(96_000 + of * 24_000));
            for now in 96_000..due.unwrap() {
                let got = w.count(c.cue(), &motion, due, now);
                let round = (now - 96_000) / 24_000 + 1;
                assert_eq!((got.round, got.of), (round, Some(of)), "{now}");
            }
        }
        // Without a next action, and with one that counts beats, no end.
        for beats in [0, 6] {
            let c = clip(24_000, |c| {
                c.beats = beats;
                c.next = (beats > 0).then_some(After::Next);
            });
            let motion = Motion::new(&c, 120, Rate::FILE);
            let w = Wait::default();
            let due = ways.due(c.cue(), &motion, w);
            let got = w.count(c.cue(), &motion, due, 5 * 24_000 + 7);
            assert_eq!((got.round, got.of), (6, None));
        }
    }
    #[test]
    fn rounds_start_over_after_a_next_action_that_let_the_clip_go_on() {
        let map = song().sections();
        let ways = Ways {
            map: &map,
            lap: None,
            quantum: Quantum::Off,
            follow: 0,
        };
        let c = clip(10_007, |c| {
            (c.plays, c.chance) = (4, 50);
            c.next = Some(After::Stop);
        });
        let motion = Motion::new(&c, 120, Rate::FILE);
        let mut w = Wait::default();
        let mut due = ways.due(c.cue(), &motion, w);
        for k in 1..20 {
            let at = due.unwrap();
            assert!(at.abs_diff(k * 4 * 10_007) <= 2);
            due = ways.passed(c.cue(), &motion, &mut w, at);
            for (ahead, round) in [(3, 1), (10_011, 2), (20_018, 3), (40_020, 4)] {
                let got = w.count(c.cue(), &motion, due, at + ahead);
                assert_eq!((got.round, got.of), (round, Some(4)), "{k} {ahead}");
            }
        }
    }
}
