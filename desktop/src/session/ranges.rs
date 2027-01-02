// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer tools need beyond `range.rs`: places on a grid of any
//! step, and cuts at many places of many tracks at once. What they do with
//! marked time is in `ranges/time.rs`.
use super::{tempo, Section, Session, Track, MAX_FRAMES};
use anyhow::Result;

#[path = "ranges/curves.rs"]
pub mod curves;
#[path = "ranges/groups.rs"]
pub mod groups;
#[cfg(test)]
#[path = "ranges/tests.rs"]
mod tests;
#[path = "ranges/time.rs"]
pub mod time;

/// More lines than anybody cuts at on purpose.
pub const MOST_CUTS: usize = 4096;

/// How far apart the lines of a grid are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Bar,
    /// Quarter notes, also parts of them.
    Beats(f64),
}
impl Step {
    /// Quarter notes in the meter of a section.
    pub fn quarters(self, s: &Section) -> f64 {
        match self {
            Self::Bar => s.measure(),
            Self::Beats(b) => b,
        }
    }
    /// Quarter notes, where a bar has so many.
    pub fn quarters_or(self, bar: f64) -> f64 {
        match self {
            Self::Bar => bar,
            Self::Beats(b) => b,
        }
    }
    /// Whether whole steps fill a bar. A grid that they do not fill begins
    /// again with every bar, as it does in the piano roll.
    fn fills(self, s: &Section) -> bool {
        let n = s.measure() / self.quarters(s);
        (n - n.round()).abs() < 1e-6 && n > 0.5
    }
}

/// Beats that something is off a line at most, as frames are whole.
const NEAR: f64 = 1e-6;
/// The first line behind a frame.
fn after(map: &[Section], at: u64, step: Step) -> u64 {
    let here = tempo::at(map, at);
    let by = step.quarters(here);
    if step.fills(here) {
        return tempo::next_line(map, at, |_| by).min(MAX_FRAMES);
    }
    let end = tempo::next_line(map, at, Section::measure);
    let bar = tempo::beat(map, tempo::last_line(map, at, Section::measure) as f64);
    let first = ((tempo::beat(map, at as f64) - bar) / by - NEAR)
        .floor()
        .max(0.) as u64;
    let lines = (first..first + 4).map(|n| tempo::frame(map, bar + n as f64 * by));
    let line = lines.into_iter().find(|t| *t > at);
    line.map_or(end, |t| t.min(end)).min(MAX_FRAMES)
}
/// The last line ahead of a frame.
fn before(map: &[Section], at: u64, step: Step) -> u64 {
    let near = at.max(1) - 1;
    let here = tempo::at(map, near);
    let by = step.quarters(here);
    if step.fills(here) {
        return tempo::last_line(map, near, |_| by);
    }
    let line = tempo::last_line(map, near, Section::measure);
    let bar = tempo::beat(map, line as f64);
    let last = ((tempo::beat(map, at as f64) - bar) / by + NEAR).ceil() as u64;
    let lines = (0..=last)
        .rev()
        .map(|n| tempo::frame(map, bar + n as f64 * by));
    lines
        .into_iter()
        .find(|t| *t < at)
        .unwrap_or(line)
        .max(line)
}

impl Session {
    /// The grid line nearest to a frame.
    pub fn step_line(&self, frame: f64, step: Step) -> u64 {
        let frame = frame.clamp(0., MAX_FRAMES as f64);
        let at = frame.round() as u64;
        let map = self.sections();
        let here = *tempo::at(&map, at);
        if let (Step::Beats(b), true) = (step, step.fills(&here)) {
            return self.grid_line(frame, b).min(MAX_FRAMES);
        }
        if step == Step::Bar {
            return tempo::nearest_line(&map, at, Section::measure).min(MAX_FRAMES);
        }
        let bar = tempo::last_line(&map, at, Section::measure);
        let next = tempo::next_line(&map, at, Section::measure);
        let by = step.quarters(&here);
        let from = tempo::beat(&map, bar as f64);
        let n = ((tempo::beat(&map, frame) - from) / by).round();
        let line = |n: f64| tempo::frame(&map, from + n * by).clamp(bar, next);
        let near = line(n);
        // The bar line may be closer than the last step before it.
        match next.abs_diff(at) < near.abs_diff(at) {
            true => next,
            false => near,
        }
        .min(MAX_FRAMES)
    }
    /// The line after a frame, or the one before it.
    pub fn step_beside(&self, at: u64, step: Step, later: bool) -> u64 {
        let map = self.sections();
        match later {
            true => after(&map, at, step),
            false => before(&map, at, step),
        }
    }
    /// Lines between two frames, both left out.
    pub fn step_lines(&self, (a, b): (u64, u64), step: Step) -> Vec<u64> {
        let map = self.sections();
        let mut out = vec![];
        let mut at = a;
        while out.len() <= MOST_CUTS {
            let next = after(&map, at, step);
            if next >= b || next <= at {
                break;
            }
            out.push(next);
            at = next;
        }
        out
    }
    /// The place so many whole steps from `origin` that is nearest to a frame.
    /// What lies beside the grid stays as far beside it.
    pub fn step_from(&self, origin: u64, frame: f64, step: Step) -> u64 {
        let map = self.sections();
        let by = step.quarters(tempo::at(&map, origin));
        let from = tempo::beat(&map, origin as f64);
        let n = ((tempo::beat(&map, frame.max(0.)) - from) / by).round();
        if n == 0. {
            return origin;
        }
        // Not before the start of the song, by whole steps.
        let n = n.max(-(from / by + 1e-6).floor());
        tempo::frame(&map, from + n * by)
    }

    /// Cut whatever some tracks play at some places, with the curves above it
    /// where these go along with clips. Says how many clips were
    /// cut, and where the parts are now.
    pub fn cut_tracks(
        &mut self,
        tracks: &[usize],
        times: &[u64],
    ) -> Result<(Vec<(usize, usize)>, usize)> {
        ensure!(
            times.len() <= MOST_CUTS,
            "Up to {MOST_CUTS} cuts at once. Choose a coarser grid",
            MOST_CUTS);
        let mut cut = 0;
        // Frames of the clips that were cut, which their parts lie in.
        let mut whole: Vec<(usize, u64, u64)> = vec![];
        for &at in times {
            let clips = self.sounding(tracks, at);
            if clips.is_empty() {
                continue;
            }
            for &(i, j) in &clips {
                let c = &self.tracks[i].lane.clips[j];
                if !whole
                    .iter()
                    .any(|w| w.0 == i && w.1 <= c.start && c.end() <= w.2)
                {
                    whole.push((i, c.start, c.end()));
                }
            }
            cut += self.split_clips_along(&clips, at)?.1;
        }
        let mut parts = vec![];
        for (i, t) in self.tracks.iter().enumerate() {
            for (j, c) in t.lane.clips.iter().enumerate() {
                let own = |w: &&(usize, u64, u64)| w.0 == i && w.1 <= c.start && c.end() <= w.2;
                if !c.is_blank() && whole.iter().any(|w| own(&w)) {
                    parts.push((i, j));
                }
            }
        }
        Ok((parts, cut))
    }
    /// The clip that is heard at a frame, or none, on each of some tracks. A
    /// frame that a clip begins with is not inside it.
    pub fn sounding(&self, tracks: &[usize], at: u64) -> Vec<(usize, usize)> {
        let on = |i: &usize| Some((*i, self.tracks.get(*i)?.clip_inside(at)?));
        tracks.iter().filter_map(on).collect()
    }
}
impl Track {
    /// The clip that a frame lies inside of, with no other one over it there.
    pub fn clip_inside(&self, at: u64) -> Option<usize> {
        let clips = &self.lane.clips;
        let inside = |j: &usize| {
            let c = &clips[*j];
            !c.is_blank() && c.start < at && at < c.end()
        };
        let mut all = (0..clips.len()).filter(inside);
        let first = all.next()?;
        // Mostly there is one. Only clips that overlap have to be sorted out.
        if all.next().is_none() && !clips.iter().any(|c| c.start == at && !c.is_blank()) {
            return Some(first);
        }
        let ends = self.clip_ends();
        (0..clips.len()).filter(inside).rfind(|j| at < ends[*j])
    }
}
