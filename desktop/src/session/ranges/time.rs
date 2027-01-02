// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of marked time that `range.rs` does not have: repeating it several
//! times, and playing it backwards.
use super::super::{
    Clip, MAX_FRAMES, Session, Track, elastic::Edit, join::Pieces, stretch::Progress, tempo,
};
use super::curves::{Time, timed};
use crate::audio::automation::{self as auto, Owner, Param};
use crate::lang::Context;
use anyhow::Result;

/// More rounds than anybody asks for on purpose.
pub const MOST_ROUNDS: u32 = 999;

/// Tracks whose marked time was turned around, as they were and as they are.
/// They are put in place later, unless they have changed by then.
pub struct Turned {
    tracks: Vec<(usize, Track, Track)>,
    range: (u64, u64),
    /// Curves that turn around without a track of theirs.
    curves: Vec<(Owner, Param)>,
    /// Those of tracks that are locked and do not.
    locked: Vec<usize>,
}

impl Session {
    /// Repeat a stretch of time so many times right after itself. The rest
    /// moves back. On some tracks only, or everything with its tempo and keys.
    pub fn repeat_range(
        &mut self,
        (a, b): (u64, u64),
        times: u32,
        scope: Option<&[usize]>,
    ) -> Result<()> {
        ensure!(a < b, "Select a range of time first");
        ensure!(
            (1..=MOST_ROUNDS).contains(&times),
            "Repeat it from once to {MOST_ROUNDS} times",
            MOST_ROUNDS);
        let room = MAX_FRAMES.saturating_sub(self.end().max(b));
        ensure!(room / (b - a) >= times.into(), "Timeline limit reached");
        // Each one comes right after the first, which is the same as in order,
        // and beats stay beats where the tempo changes.
        (0..times).try_for_each(|_| self.duplicate_range((a, b), scope))
    }

    /// Play a stretch of time backwards on some tracks. Clips are cut at both
    /// ends of it. Each one changes places and direction, and notes that were
    /// shared with clips elsewhere stay as they are there. Curves of these
    /// tracks that follow clips turn around over the same time, and so do those
    /// of buses and the project with everything.
    #[cfg(test)]
    pub fn turned_range(
        &self,
        range: (u64, u64),
        scope: Option<&[usize]>,
        progress: &Progress,
    ) -> Result<Turned> {
        self.turned_marked(range, scope, &[], progress)
    }
    /// The same with some curves that are marked beside these tracks.
    pub fn turned_marked(
        &self,
        (a, b): (u64, u64),
        scope: Option<&[usize]>,
        beside: &[(Owner, Param)],
        progress: &Progress,
    ) -> Result<Turned> {
        ensure!(a < b, "Select a range of time first");
        let mut out = vec![];
        for i in 0..self.tracks.len() {
            let own = &self.tracks[i];
            let touched = |c: &Clip| !c.is_blank() && c.start < b && c.end() > a;
            if scope.is_some_and(|s| !s.contains(&i)) {
                continue;
            }
            let clips = own.lane.clips.iter().any(touched);
            let mut s = self.clone();
            if clips {
                s.turn_track(i, (a, b), progress)?;
            }
            let mut curves = false;
            if self.goes_along(Owner::Track(i)) {
                let all = s.go_along(Owner::Track(i)).into_iter();
                let all: Vec<_> = all.map(|p| (Owner::Track(i), p)).collect();
                curves = s.time_curves((a, b), Time::Reverse, &all)?;
            }
            if clips || curves {
                out.push((i, own.clone(), s.tracks.swap_remove(i)));
            }
        }
        // Those of the tracks have turned with them.
        let known = |o: Owner, p: &Param| match o.host() {
            Owner::Track(i) => scope.is_none_or(|s| s.contains(&i)) && self.follows(o, p),
            _ => false,
        };
        let mut curves = beside.to_vec();
        if scope.is_none() {
            let all = self.owners().into_iter();
            let all = all.filter(|o| !matches!(o, Owner::Track(_)));
            curves.extend(all.flat_map(|o| self.go_along(o).into_iter().map(move |p| (o, p))));
        }
        curves.retain(|(o, p)| {
            let points = auto::points(self, *o, p).unwrap_or_default();
            *p != Param::Tempo && !known(*o, p) && timed(&points, (a, b), Time::Reverse) != points
        });
        let mut one = vec![];
        curves.retain(|c| {
            !one.contains(c) && {
                one.push(c.clone());
                true
            }
        });
        ensure!(
            !out.is_empty() || !curves.is_empty(),
            "Nothing in the marked time"
        );
        Ok(Turned {
            tracks: out,
            range: (a, b),
            curves,
            locked: match scope {
                Some(all) => all.to_vec(),
                None => (0..self.tracks.len()).collect(),
            },
        })
    }
    /// Put tracks that were turned around in place.
    pub fn place_turned(&mut self, done: Turned) -> Result<()> {
        for (i, before, after) in done.tracks {
            let t = self.tracks.get_mut(i).filter(|t| t.lane == before.lane);
            *t.context("The track changed meanwhile. Repeat the edit")? = after;
        }
        for i in done.locked {
            self.kept_over(Owner::Track(i), (done.range.0, done.range.1 - 1));
        }
        self.time_curves(done.range, Time::Reverse, &done.curves)?;
        Ok(())
    }
    fn turn_track(&mut self, i: usize, (a, b): (u64, u64), progress: &Progress) -> Result<()> {
        if self.tracks[i].takes_notes() {
            self.use_phrases(i)?;
        }
        // Turned around it is other content, which would count its passes from
        // the first again. Events with operators go on as they were counted, and
        // so do those behind.
        self.keep_passes(i, |c| c.end() > a);
        let t = &mut self.tracks[i];
        // What another clip covers is not heard, and is not heard afterwards.
        t.cut_covered((a, b));
        let parts = |c: &Clip| [c.slice(0, a), c.slice(a, b), c.slice(b, u64::MAX)];
        let clips = t.lane.clips.iter().filter(|c| !c.is_blank());
        t.lane.clips = clips.flat_map(parts).flatten().collect();
        t.lane.settle_clips();
        let notes = t.takes_notes();
        let inside = |c: &Clip| a <= c.start && c.end() <= b;
        if notes {
            // The rounds of a loop are written out, as the last one may be cut.
            loop {
                let clips = self.tracks[i].lane.clips.iter();
                let looped = clips
                    .enumerate()
                    .find(|(_, c)| inside(c) && c.heard() && c.loops());
                let Some(j) = looped.map(|x| x.0) else { break };
                let whole = self.join(i, &Pieces::Clips(vec![j]), progress)?;
                self.place_joined(whole)?;
            }
        }
        let clips = self.tracks[i].lane.clips.iter().enumerate();
        let all: Vec<usize> = clips.filter(|(_, c)| inside(c)).map(|x| x.0).collect();
        if notes {
            let own: Vec<_> = all.iter().map(|j| (i, *j)).collect();
            self.unlink_clips(&own)?;
            self.reverse_clips(&own)?;
        } else {
            for j in &all {
                let done = self.warped(i, *j, &[Edit::Reverse], progress)?;
                self.adopt(done)?;
            }
        }
        // Clips of notes change places by their beats.
        let map = self.sections();
        let ends = tempo::beat(&map, a as f64) + tempo::beat(&map, b as f64);
        let winds = notes && !self.tempo.is_default();
        for j in all {
            let c = &mut self.tracks[i].lane.clips[j];
            c.start = match winds {
                true => tempo::frame(&map, ends - tempo::beat(&map, c.end() as f64)).max(a),
                false => a + b - c.end(),
            };
        }
        self.tracks[i].lane.settle_clips();
        Ok(())
    }
}
