// SPDX-License-Identifier: GPL-3.0-or-later
//! Marked time in single curves: what an edit of time does to the clips of a
//! track, done to a curve that was marked without its track, or beside others.
//! Where automation clips lie in a lane, they go along like the clips of a
//! track, see `autoclips/timed.rs`.
use super::super::{
    lanes::{draw, rest, stretch},
    range::{with_rest, without},
    Session, MAX_FRAMES,
};
use crate::audio::automation::{self as auto, Owner, Param, Point};
use anyhow::Result;

/// What happens to a stretch of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Time {
    /// It is emptied, and stays as long as it was.
    Clear,
    /// It is taken out, and what follows moves up.
    Delete,
    /// Empty time of its length goes in where it begins.
    Insert,
    /// It comes again so many times, and what follows moves back.
    Again(u32),
    Reverse,
    /// The curve gets a point at both ends and stays as it is.
    Cut,
}

/// A curve after an edit of the time from `a` to `b`.
pub fn timed(points: &[Point], (a, b): (u64, u64), what: Time) -> Vec<Point> {
    if points.is_empty() || a >= b {
        return points.to_vec();
    }
    // Its last frame, as the one after belongs to what follows.
    let (len, span) = (b - a, (a, b - 1));
    let mut out = match what {
        Time::Clear => rest(points, span),
        Time::Delete => without(points.to_vec(), a, b),
        Time::Insert => with_rest(points.to_vec(), a, len),
        Time::Again(times) => {
            let one = stretch::lift(points, span);
            let later = with_rest(points.to_vec(), b, len * u64::from(times));
            let rounds = (0..u64::from(times)).map(|k| (b + k * len, len - 1, &one[..]));
            stretch::put_all(later, &rounds.collect::<Vec<_>>())
        }
        Time::Reverse => {
            let inner = auto::within(points, span);
            let inner = auto::turned(&inner, |at| span.0 + span.1 - at);
            draw::lay(points, span, inner)
        }
        Time::Cut => {
            let mut all = points.to_vec();
            auto::cut(&mut all, a);
            auto::cut(&mut all, b);
            all
        }
    };
    out.retain(|p| p.at <= MAX_FRAMES);
    out
}

impl Session {
    /// The same for curves of tracks, buses and the project, all but the one
    /// of the tempo and those that are locked. Says whether any of them is
    /// another one now.
    pub fn time_curves(
        &mut self,
        range: (u64, u64),
        what: Time,
        curves: &[(Owner, Param)],
    ) -> Result<bool> {
        let mut changed = false;
        for (owner, param) in curves.iter().filter(|c| c.1 != Param::Tempo) {
            if self.locked(*owner, param) {
                self.kept_locked(*owner, param);
                continue;
            }
            if self.held(*owner, param).is_some() {
                // Automation clips are moved, copied and turned around as such.
                changed |= self.time_blocks(*owner, param, range, what)?;
                continue;
            }
            let old = auto::points(self, *owner, param).unwrap_or_default();
            let new = timed(&old, range, what);
            if new != old {
                auto::store(self, *owner, param, new)?;
                changed = true;
            }
        }
        Ok(changed)
    }
}
