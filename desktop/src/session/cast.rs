// SPDX-License-Identifier: GPL-3.0-or-later
//! A project as the engine plays it at another rate than that of files.
//!
//! **The rule.** Every place and length in time that a project holds is a frame
//! at the rate of files, 48 kHz, whatever rate the project plays at. The editor
//! counts in the same frames. Only the engine counts at the rate of the project:
//! it is made from a copy of it, in which every place has gone to the nearest
//! frame at that rate. The copy is made anew from the project each time and
//! nothing ever comes back from it. So a change of the rate moves nothing in a
//! project, however often it is changed, older projects stay as they are, and
//! beats and ticks are worked out from the same frames as before.
//!
//! **Where a frame goes.** A place on the timeline goes to the frame there that
//! is nearest to it (`Rate::long`), half a frame away at most. A length is what
//! lies between two such places and is never converted by itself: so clips that
//! met still meet, and nothing adds up. What counts from the start of a source
//! goes where it lies on the timeline (`Grid`), which keeps the halves of a clip
//! together and a note on the start of its clip.
//!
//! **Ticks.** The beats of the tempo map become frames of files first and then
//! frames of the engine, as clips do, so a note and the clip that begins with it
//! never part.
//!
//! At the rate of files the copy is the project itself. Everything that is taken
//! apart below is named, so that whoever adds a field has to say here whether it
//! is a place in time.
use super::{
    autoclips::{Block, Held},
    events::{List, Over, Reel, Tag},
    launcher::{Cue, Edge},
    lanes::Shelf,
    notefx::{Song, Turn},
    *,
};
use crate::audio::automation::{self as auto, Curve, Point};
use std::{borrow::Cow, collections::HashMap};

/// What the engine asks about the project that its copy was made from.
#[derive(Debug)]
pub struct Origin {
    pub sections: Arc<[Section]>,
    /// What looped playback repeats.
    pub range: (u64, u64),
}

/// Lists of events and clips around them that more than one clip shares.
#[derive(Default)]
struct Shared {
    lists: HashMap<(usize, Grid), List>,
    hosts: HashMap<usize, Arc<Clip>>,
}

fn points(all: &mut Vec<Point>, grid: Grid) {
    all.iter_mut().for_each(|p| p.at = grid.to(p.at));
    auto::unmet(all);
}
fn line(all: &mut Vec<(u64, f32)>, grid: Grid) {
    all.iter_mut().for_each(|p| p.0 = grid.to(p.0));
    auto::unmet_line(all);
}
fn curves(all: &mut [Curve], grid: Grid) {
    all.iter_mut().for_each(|c| points(&mut c.points, grid));
}
fn shelf(all: &mut Shelf, grid: Grid) {
    for Held {
        param: _,
        under,
        blocks,
    } in &mut all.clips
    {
        points(under, grid);
        for Block { at, len, .. } in blocks {
            // All that it holds counts in beats.
            let end = grid.to(*at + *len);
            *at = grid.to(*at);
            *len = end - *at;
        }
    }
}
/// What lies between two places, and never nothing.
fn pair((a, b): (u64, u64), grid: Grid) -> (u64, u64) {
    let from = grid.to(a);
    (from, grid.to(b).max(from + u64::from(a < b)))
}

impl Song {
    fn cast(self, rate: Rate) -> Self {
        let Self { at, lap, from } = self;
        let first = rate.long(from);
        Self {
            at: rate.signed(at),
            lap: rate.long(from + lap) - first,
            from: first,
        }
    }
}
impl Turn {
    fn cast(self, grid: Grid) -> Self {
        let Self {
            from,
            to,
            cycle: _,
            song,
            hush,
            pass: _,
        } = self;
        let (first, end) = pair((from, to), grid);
        Self {
            from: first,
            to: end,
            song: song.map(|s| s.cast(grid.rate())),
            hush: hush.map(|h| grid.to(from + h) - first),
            ..self
        }
    }
}
impl events::Turn {
    fn cast(self, grid: Grid) -> Self {
        // Its rounds have a length between frames, which is kept.
        Self::of(grid.to(self.from), self.frames() * grid.rate().times())
    }
}
impl Cue {
    /// `place` turns frames from the start of the clip.
    fn cast(&mut self, place: impl Fn(u64) -> u64) {
        let Self {
            loop_start,
            loop_len,
            entry,
            // Set for slots.
            round: _,
            kept: _,
            name: _,
            color: _,
            quantum: _,
            mode: _,
            looped: _,
            legato: _,
            next: _,
            plays: _,
            bars: _,
            beats: _,
            second: _,
            chance: _,
            grid: _,
            start: _,
            release: _,
            other: _,
            end: _,
        } = self;
        let end = place(*loop_start + *loop_len);
        *loop_start = place(*loop_start);
        // Zero goes on to the end of the clip.
        if *loop_len > 0 {
            *loop_len = (end - *loop_start).max(1);
        }
        *entry = place(*entry);
    }
}
impl Clip {
    /// This clip for the engine. `outer` counts the frames of what it lies on:
    /// the timeline, or the content of the clip that it is an event of.
    fn cast(&self, outer: Grid, shared: &mut Shared) -> Self {
        let Self {
            elastic,
            start,
            offset,
            len,
            fade_in,
            fade_out,
            silent,
            straight,
            launch,
            blend,
            turn,
            curves: moves,
            level,
            brace: _,
            takes: _,
            flow,
            off,
            comment,
            notes,
            reel,
            audio,
            past,
            tail,
            tag,
            grid: _,
            told: _,
            along,
            over,
        } = self;
        let rate = outer.rate();
        // Where its source begins, which may be long before it.
        let zero = *start as i64 - *offset as i64;
        let grid = outer.later(zero);
        let begins = outer.signed(zero);
        let first = outer.to(*start);
        // Fades of one of the stretches of a clip count from where that began.
        let whole = zero - *along as i64;
        let fades = outer.later(whole);
        let mut level = level.clone();
        line(&mut level.envelope, fades);
        let mut moves = moves.clone();
        curves(&mut moves, grid);
        let edge = |e: &Edge| {
            let Edge { at, out, rate: _ } = *e;
            Edge {
                at: grid.signed(at),
                out,
                rate,
            }
        };
        Self {
            // Only looked at to see whether it is the same as before.
            elastic: elastic.clone(),
            start: first,
            offset: (first as i64 - begins) as u64,
            len: outer.to(start + len) - first,
            fade_in: fade_in.map(|f| pair(f, fades)),
            fade_out: fade_out.map(|f| pair(f, fades)),
            silent: *silent,
            straight: *straight,
            launch: launch.as_ref().map(|cue| {
                let mut cue = cue.clone();
                cue.cast(|x| grid.to(offset + x) - grid.to(*offset));
                cue
            }),
            blend: blend.iter().map(edge).collect(),
            turn: turn.map(|t| t.cast(grid)),
            curves: moves,
            level,
            // The engine knows nothing of these.
            brace: None,
            takes: None,
            flow: flow.as_ref().map(|f| f.cast(rate)),
            off: *off,
            comment: comment.clone(),
            notes: notes.clone(),
            reel: reel.as_ref().map(|r| Box::new(r.cast(grid, shared))),
            audio: *audio,
            past: *past,
            // None of it counts if it is all tail.
            tail: tail.map(|t| match t.checked_sub(*offset) {
                None | Some(0) => 0,
                Some(own) => (outer.to(start + own) as i64 - begins) as u64,
            }),
            tag: tag.as_ref().map(|t| {
                let Tag { gone, .. } = &**t;
                // Its curves are told how much time has passed.
                let gone = first as i64 - outer.signed(*start as i64 - *gone as i64);
                Box::new(Tag {
                    gone: gone as u64,
                    ..(**t).clone()
                })
            }),
            grid,
            told: Some((*start, *offset, *len)),
            along: (begins - outer.signed(whole)) as u64,
            over: over.as_ref().map(|o| o.cast(rate, shared)),
        }
    }
    /// The same for a clip in a slot, which begins on a frame wherever it is
    /// launched.
    fn cast_slot(&self, rate: Rate, shared: &mut Shared) -> Self {
        let outer = Grid::new(rate, -(self.start as i64));
        let mut out = self.cast(outer, shared);
        let (a, b) = self.loop_range();
        out.set_cue(|cue| {
            cue.round = if cue.looped { b - a } else { 0 };
            cue.kept = Some(Arc::new(self.clone()));
        });
        out
    }
}
impl Over {
    fn cast(&self, rate: Rate, shared: &mut Shared) -> Self {
        let Self { host, by, event } = self;
        let at = Arc::as_ptr(host) as usize;
        let known = shared.hosts.get(&at).cloned();
        let new = known.unwrap_or_else(|| {
            let new = Arc::new(host.cast(rate.into(), shared));
            shared.hosts.insert(at, new.clone());
            new
        });
        Self {
            by: new.grid.signed(*by),
            host: new,
            event: *event,
        }
    }
}
impl Reel {
    /// `grid` counts the frames of the content.
    fn cast(&self, grid: Grid, shared: &mut Shared) -> Self {
        let mut out = self.clone();
        out.repeat = self.repeat.map(|t| t.cast(grid));
        let old = self.shared();
        let key = (old.id(), grid);
        let known = shared.lists.get(&key).cloned();
        out.set(known.unwrap_or_else(|| {
            let new = old.each(|e| e.cast(grid, shared));
            shared.lists.insert(key, new.clone());
            new
        }));
        out
    }
}
impl Lane {
    /// Everything of it that is a place in time.
    fn cast(&mut self, rate: Rate, shared: &mut Shared) {
        // Clips that stand in for slots begin on a frame there, and elsewhere in
        // the arrangement.
        self.slots = Some(self.launches());
        let Self {
            clips,
            slots,
            pan_curve,
            automation,
            curves: moves,
            strands,
            rig,
            // Clips of automation in slots count in beats.
            sweeps: _,
            // Notes count in ticks. A sound behind them is read as files are.
            notes: _,
            sequence: _,
            // The rest is no place in time.
            modular: _,
            routing: _,
            sound: _,
            plugin: _,
            bypass: _,
            players: _,
            feed: _,
            group: _,
            stepped: _,
            follow: _,
            has_appended_audio: _,
            chain: _,
            depth: _,
            pan_depth: _,
            period: _,
            voice: _,
            swing: _,
            name: _,
            volume: _,
            pan: _,
            mute: _,
            solo: _,
            fx: _,
            cutoff: _,
            effect_print: _,
            send: _,
            comp_group: _,
            bus: _,
            duck: _,
            midi: _,
            folder: _,
            look: _,
            modulation: _,
            record: _,
            rest: _,
            comment: _,
            stem: _,
        } = self;
        let grid = Grid::from(rate);
        for c in clips {
            *c = c.cast(grid, shared);
        }
        for c in slots.iter_mut().flatten().flatten() {
            *c = c.cast_slot(rate, shared);
        }
        line(pan_curve, grid);
        line(automation, grid);
        curves(moves, grid);
        shelf(strands, grid);
        for cell in rig.iter_mut().flat_map(|r| &mut r.cells) {
            cell.lane.cast(rate, shared);
        }
    }
}
/// Clips for whoever plays them at `rate`, without the rest of the project.
pub(in crate::session) fn clips_at(all: &[Clip], rate: Rate) -> Vec<Clip> {
    let mut shared = Shared::default();
    let cast = all.iter().map(|c| c.cast(Grid::from(rate), &mut shared));
    cast.collect()
}
impl Session {
    /// This project for the engine that plays it: at the rate that is chosen.
    pub fn at_own(&self) -> Cow<'_, Self> {
        match self.rate == Rate::FILE {
            true => self.at_rate(self.chosen),
            false => Cow::Borrowed(self),
        }
    }
    /// Lets the engine work at another rate from here on. Nothing in the project
    /// moves by that, since its places are frames of files at every rate.
    pub fn run_at(&mut self, rate: Rate) {
        self.chosen = rate;
    }
    /// How many tracks have clips of audio that is converted to the rate of the
    /// project as it is read, because nothing has the frames for it. What notes
    /// play is worked out at every rate.
    pub fn converted(&self) -> usize {
        let rate = self.chosen;
        let far = |t: &Track| {
            let clips = t.lane.all_clips().filter(|c| !t.keys(c) && !c.is_blank());
            clips.into_iter().any(|c| !t.media_of(c).has_at(rate, c.offset, c.len))
        };
        self.tracks.iter().filter(|t| far(t)).count()
    }
    /// This project for an engine that runs at `rate`. At the rate of files it
    /// is the project itself.
    pub fn at_rate(&self, rate: Rate) -> Cow<'_, Self> {
        debug_assert!(self.rate == Rate::FILE, "only a project is cast");
        if rate == self.rate {
            return Cow::Borrowed(self);
        }
        let mut shared = Shared::default();
        let grid = Grid::from(rate);
        // What is deactivated is gone before anything is laid out, or the clips
        // that are laid here would be heard all the same.
        let awake = self.woken();
        let mut out = Self::clone(&awake);
        // Repeats are written out, and events are chosen, as the project has
        // them. Doing that in other frames would round a second time.
        for (t, new) in awake.tracks.iter().zip(&mut out.tracks) {
            let spelled = awake.spelled(t);
            if let Cow::Owned(laid) = spelled.laid() {
                let cast = laid.iter().map(|c| c.cast(grid, &mut shared));
                new.laid = Some(cast.collect());
            } else if let Cow::Owned(t) = &spelled {
                let cast = t.lane.clips.iter().map(|c| c.cast(grid, &mut shared));
                new.laid = Some(cast.collect());
            }
        }
        let Self {
            rate: own,
            tracks,
            routing,
            cues,
            cycle,
            globals,
            tonal,
            strands,
            // The tempo map is read as the project has it, see `sections`.
            markers: _,
            tempo: _,
            // The rest is no place in time.
            play: _,
            launcher: _,
            meter: _,
            quantum: _,
            bpm: _,
            master: _,
            bus_gain: _,
            extra_groups: _,
            folders: _,
            info: _,
            chosen,
            mappings: _,
            stems: _,
            stretching: _,
            outside: _,
            origin,
            counted,
        } = &mut out;
        *origin = Some(Arc::new(Origin {
            sections: self.sections().into(),
            range: self.cycle_range(),
        }));
        (*own, *chosen) = (rate, rate);
        for t in tracks {
            t.lane.cast(rate, &mut shared);
        }
        for b in &mut routing.buses {
            curves(&mut b.curves, grid);
        }
        curves(&mut routing.master.curves, grid);
        curves(&mut globals.curves, grid);
        cues.iter_mut().for_each(|f| f.frame = rate.long(f.frame));
        tonal.marks.iter_mut().for_each(|m| m.frame = rate.long(m.frame));
        *cycle = cycle.map(|c| pair(c, grid));
        *counted = counted.map(|at| grid.to(at));
        for (_, all) in &mut strands.buses {
            shelf(all, grid);
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests;
