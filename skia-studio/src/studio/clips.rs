// SPDX-License-Identifier: GPL-3.0-or-later
//! What the arrangement does with clips as things of their own: draw, link,
//! loop, slide, join, turn round and send them to the launcher and back.
//!
//! Every pointer gesture here has a key that does the same. Edges and content
//! follow the pointer by doing the real edit on a copy of the project, so what
//! is seen while dragging is what is there afterwards.
pub use super::midi::sheet::{
    layers::{Layer, Switch},
    Title,
};
use super::*;
use crate::session::{clips::Looping, stretch::Progress, takes::Place, PPQ};
use crate::lang::Context;
use anyhow::Result;
use arrange::{count, On};

/// Clips as their track and their place on it.
type Picked = Vec<(usize, usize)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A new clip without notes in the marked time, or one bar at the playhead.
    Draw,
    /// Copy behind itself. The copy shares its notes.
    Link,
    Unlink,
    Join,
    /// Repeat what the clip shows, or stop repeating.
    Loop,
    /// Repeat for another grid step, or for one less.
    LoopOut(i32),
    /// Copy until the end of the marked time, the next clip or the playhead.
    Fill,
    /// Move an edge by a grid step. True is the left one.
    Edge(bool, i32),
    /// Stretch what is in the clip by moving an edge a grid step.
    Stretch(bool, i32),
    /// Move the notes or the sound under the clip.
    Slide(i32),
    Reverse,
    /// Twice as fast, or half as fast.
    Speed(bool),
    Quantize,
    Transpose(i32),
    Fit,
    Crop,
    Ring,
    /// Put the selected clips into free slots of their tracks.
    ToSlots,
    /// Everything in the marked time as a new scene.
    ToScene,
}

/// What a drag at a clip does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Move an edge. True is the left one.
    Edge(bool),
    /// Draw the clip out to repeat what it shows.
    Repeat,
    /// Move what is in the clip, and leave the clip where it is.
    Slide,
    /// Move an edge, and what is in the clip with it.
    Stretch(bool),
}
impl Way {
    /// `by` in frames of the timeline, or ticks of the content.
    fn apply(self, s: &mut Session, clips: &[(usize, usize)], by: i64) -> Result<()> {
        match self {
            Self::Edge(left) => s.resize_clips(clips, left, by),
            Self::Slide => s.slip_clips_along(clips, by),
            Self::Repeat => repeat(s, clips, by),
            // This takes longer. See `clips/edge.rs`.
            Self::Stretch(_) => Ok(()),
        }
    }
    fn label(self, n: usize) -> String {
        match self {
            Self::Edge(_) => told!("Trim {count}", count = count(n, "clip")),
            Self::Repeat => told!("Repeat {count}", count = count(n, "clip")),
            Self::Slide => say("Slide clip content").into(),
            Self::Stretch(_) => told!("Stretch {count}", count = count(n, "clip")),
        }
    }
}
/// Notes and events repeat inside their clip. A clip that plays one stretch of
/// sound repeats as copies, the last one cut.
fn repeat(s: &mut Session, clips: &[(usize, usize)], by: i64) -> Result<()> {
    let notes = |c: &(usize, usize)| s.tracks[c.0].lane.clips[c.1].notes.is_some();
    let (keys, audio): (Vec<_>, Vec<_>) = clips.iter().partition(|c| notes(c));
    if !keys.is_empty() {
        s.loop_out_along(&keys, by)?;
    }
    for (i, j) in audio {
        let c = &s.tracks[i].lane.clips[j];
        let (end, len) = (c.end(), c.len as i64);
        if c.reel.is_some() {
            if !c.loops() && by > 0 {
                s.loop_clips(&[(i, j)], Looping::Shown)?;
            }
            let before = [((i, j), s.heard_time((i, j)))];
            s.resize_clips(&[(i, j)], false, by.max(1 - len))?;
            s.new_rounds(&before)?;
            continue;
        }
        match by > 0 {
            true => drop(s.repeat_clips_along(&[(i, j)], end + by as u64, false)?),
            false => s.resize_clips(&[(i, j)], false, by)?,
        }
    }
    Ok(())
}
/// Why the pages about notes have nothing to show.
pub(super) const NO_NOTES: &str =
    "There are no notes on this track. Draw a clip first, or choose another track";
const FILL: &str = "Mark time behind the clips, or put the playhead there";
/// An edge or the content of clips on its way.
pub struct Pull {
    pub way: Way,
    /// The project before it, with notes in clips.
    base: Session,
    clips: Vec<(usize, usize)>,
    /// The clip that is held.
    at: (usize, usize),
    by: i64,
}

impl Studio {
    /// Clips of notes and of sound among the selected ones.
    fn kinds(&self) -> (Picked, Picked) {
        let s = &self.now.session;
        let notes = |c: &(usize, usize)| !s.tracks[c.0].sound_at(c.1);
        self.picked().into_iter().partition(notes)
    }
    /// The bar line at or before a frame, and the one after it.
    fn bar_at(&self, at: u64) -> (u64, u64) {
        let map = self.now.session.sections();
        let step = session::Section::measure;
        let first = session::tempo::last_line(&map, at, step);
        (first, session::tempo::next_line(&map, first, step))
    }
    /// Frames from one grid step to the next at an edge.
    fn edge_step(&self, at: u64, d: i32) -> i64 {
        self.snap_beside(at, d) as i64 - at as i64
    }

    pub fn clip_do(&mut self, k: Key) -> Result<()> {
        if let Some(why) = self.clip_refusal(k) {
            bail!(why);
        }
        let clips = self.picked();
        let n = count(clips.len(), "clip");
        let (notes, audio) = self.kinds();
        match k {
            Key::Draw => {
                let time = self.arrange.range;
                let (from, to) = time.unwrap_or_else(|| self.bar_at(self.cursor));
                let marked = self.arrange.lanes.clone().filter(|_| time.is_some());
                let tracks = marked.unwrap_or_else(|| vec![self.now.track]);
                self.clip_draw(&tracks, from, to)
            }
            Key::Link => {
                let label = told!("Duplicate {n} as linked", n);
                let new = self.arrange_change(&label, |s| {
                    s.duplicate_clips_along(&clips, true)
                })?;
                self.pick_new(new);
                self.status = say("Linked copy   •   An edit in one is an edit in both").into();
                Ok(())
            }
            Key::Unlink => {
                self.arrange_change("Make clip unique", |s| s.unlink_clips(&clips).map(|_| ()))
            }
            Key::Join => {
                if clips.len() == 1 {
                    let (i, j) = clips[0];
                    let next = self.next_clip(i, j).context("No clip behind this one")?;
                    self.pick_clips(vec![(i, j), (i, next)]);
                }
                self.arrange.on = On::Clips;
                self.join_clips()
            }
            Key::Loop => {
                let s = &self.now.session;
                let on = |c: &(usize, usize)| s.tracks[c.0].lane.clips[c.1].loops();
                let off = clips.iter().all(on);
                let (label, what) = match off {
                    true => ("Clip loop off", Looping::Off),
                    false => ("Loop what the clip shows", Looping::Shown),
                };
                self.arrange_change(label, |s| s.loop_clips(&clips, what))
            }
            Key::LoopOut(d) => {
                let end = self.clip_end(&clips);
                let by = self.edge_step(end, d);
                self.arrange_change(&Way::Repeat.label(clips.len()), |s| repeat(s, &clips, by))
            }
            Key::Fill => {
                let s = &self.now.session;
                let (_, last) = s.clip_span(&clips).context("Select a clip first")?;
                let until = self.fill_end(&clips, last);
                let until = until.context(FILL)?;
                let new = self.arrange_change(&told!("Repeat {n}", n), |s| {
                    s.repeat_clips_along(&clips, until, false)
                })?;
                self.status = counted!(new.len(), "{n} copy added   •   Ctrl+Z to undo", "{n} copies added   •   Ctrl+Z to undo").into();
                Ok(())
            }
            Key::Edge(left, d) => {
                let (i, j) = clips[0];
                let c = &self.now.session.tracks[i].lane.clips[j];
                let by = self.edge_step(if left { c.start } else { c.end() }, d);
                ensure!(by != 0, "Already at the start");
                let way = Way::Edge(left);
                self.arrange_change(&way.label(clips.len()), |s| way.apply(s, &clips, by))
            }
            Key::Stretch(left, d) => {
                let (i, j) = clips[0];
                let c = &self.now.session.tracks[i].lane.clips[j];
                let by = self.edge_step(if left { c.start } else { c.end() }, d);
                self.clips_stretch(clips, (i, j), left, by)
            }
            Key::Slide(d) => {
                let step = if self.snap {
                    let at = self.now.session.tracks[clips[0].0].lane.clips[clips[0].1].start;
                    (self.snap_beats(at) * PPQ as f64).round() as i64
                } else {
                    PPQ as i64 / 96
                };
                let label = Way::Slide.label(clips.len());
                self.arrange_change(&label, |s| {
                    s.slip_clips_along(&clips, -i64::from(d) * step)
                })
            }
            Key::Reverse if notes.is_empty() => {
                (self.now.track, self.now.clip) = audio[0];
                self.wave_command(clip::Key::Reverse)
            }
            Key::Reverse => self.arrange_change("Reverse notes", |s| {
                s.reverse_clips_along(&notes)
            }),
            Key::Speed(fast) => {
                let (label, num, den) = match fast {
                    true => ("Double speed", 1, 2),
                    false => ("Half speed", 2, 1),
                };
                self.arrange_change(label, |s| {
                    s.scale_clips_along(&notes, num, den)
                })
            }
            Key::Quantize if notes.is_empty() => {
                (self.now.track, self.now.clip) = audio[0];
                self.wave_command(clip::Key::Quantize)
            }
            Key::Quantize => {
                let grid = self.midi.roll.grid;
                self.arrange_change("Quantise clips", |s| s.quantize_clips(&notes, grid))
            }
            Key::Transpose(by) => {
                let label = match by.abs() {
                    12 if by > 0 => say("Transpose up an octave").to_string(),
                    12 => say("Transpose down an octave").into(),
                    _ => told!("Transpose {by:+}", by),
                };
                self.arrange_change(&label, |s| s.transpose_clips(&notes, by))
            }
            Key::Fit => self.arrange_change("Fit clips to their notes", |s| s.fit_clips(&notes)),
            Key::Crop => {
                let to = self.arrange.range;
                self.arrange_change("Crop clips", |s| s.crop_clips_along(&clips, to))?;
                self.arrange.range = None;
                Ok(())
            }
            Key::Ring => {
                let s = &self.now.session;
                let on = !notes.iter().all(|c| s.tracks[c.0].lane.clips[c.1].rings());
                let label = match on {
                    true => "Notes ring on behind the clip",
                    false => "Notes end with the clip",
                };
                self.arrange_change(label, |s| {
                    s.each_clip(&notes, |c| {
                        if let Some(v) = &mut c.notes {
                            v.ring = on;
                        }
                    })
                })
            }
            Key::ToSlots => {
                let mut last = (0, 0);
                self.arrange_change(&told!("Send {n} to the launcher", n), |s| {
                    for &(i, j) in &clips {
                        let count = s.scene_count();
                        let mut all = 0..count;
                        let free = all.find(|k| s.slot_free(i, *k));
                        let slot = free.unwrap_or(count);
                        if slot == count {
                            s.insert_scene(count)?;
                        }
                        s.slot_clip((i, j), i, slot)?;
                        last = (i, slot);
                    }
                    Ok(())
                })?;
                self.grid_scene(last.1);
                self.status = said!("{n} copied to scene {last}   •   Ctrl+Z to undo", n, last = last.1 + 1);
                Ok(())
            }
            Key::ToScene => {
                let range = self
                    .arrange
                    .range
                    .context("Mark some time on the ruler first")?;
                let lanes = self.arrange.lanes.clone();
                let scene = self.arrange_change("New scene from marked time", |s| {
                    s.scene_from(range, lanes.as_deref(), &Progress::default())
                })?;
                self.grid_scene(scene);
                self.status = said!(
                    "Marked time is scene {scene} now   •   Ctrl+Z to undo",
                    scene = scene + 1
                );
                Ok(())
            }
        }
    }
    /// Why one of them cannot do anything now.
    pub(super) fn clip_refusal(&self, k: Key) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let s = &self.now.session;
        if s.tracks.is_empty() {
            return Some(commands::NO_TRACKS);
        }
        let (notes, audio) = self.kinds();
        let none = notes.is_empty() && audio.is_empty();
        match k {
            Key::Draw => None,
            Key::ToScene => {
                let marked = self.arrange.range.is_some();
                (!marked).then_some("Mark some time on the ruler first")
            }
            _ if none => Some("Select a clip first"),
            Key::Unlink => {
                let linked = |c: &(usize, usize)| s.tracks[c.0].lane.linked_at(Place::Clip(c.1));
                let linked = notes.iter().chain(&audio).any(linked);
                (!linked).then_some("This clip is not linked")
            }
            Key::Join if notes.len() + audio.len() == 1 => {
                let one = notes.first().or(audio.first())?;
                let next = self.next_clip(one.0, one.1);
                next.is_none().then_some("No clip behind this one")
            }
            Key::Speed(_) | Key::Transpose(_) | Key::Fit | Key::Ring if notes.is_empty() => {
                Some("Select a clip of notes first")
            }
            Key::Edge(left, d) | Key::Stretch(left, d) => {
                let (i, j) = *self.picked().first()?;
                let c = &s.tracks[i].lane.clips[j];
                let by = self.edge_step(if left { c.start } else { c.end() }, d);
                (by == 0).then_some("Already at the start")
            }
            Key::Fill => {
                let clips = self.picked();
                let (_, last) = s.clip_span(&clips)?;
                let until = self.fill_end(&clips, last);
                until.is_none().then_some(FILL)
            }
            _ => None,
        }
    }
    /// The clip that begins next on a track.
    fn next_clip(&self, i: usize, j: usize) -> Option<usize> {
        let clips = &self.now.session.tracks[i].lane.clips;
        let c = clips.get(j)?;
        let later = clips.iter().enumerate();
        let later = later.filter(|(k, x)| *k != j && !x.is_blank() && x.start > c.start);
        later.min_by_key(|(_, x)| x.start).map(|x| x.0)
    }
    /// Where the clip with the focus ends, or the last one.
    fn clip_end(&self, clips: &[(usize, usize)]) -> u64 {
        let here = (self.now.track, self.now.clip);
        let one = if clips.contains(&here) {
            here
        } else {
            clips[0]
        };
        self.now.session.tracks[one.0].lane.clips[one.1].end()
    }
    /// How far copies can go: over the marked time, up to a playhead behind the
    /// clips, or up to the next clip.
    fn fill_end(&self, clips: &[(usize, usize)], last: u64) -> Option<u64> {
        let marked = self.arrange.range.map(|r| r.1);
        let marked = marked.or(Some(self.cursor)).filter(|x| *x > last);
        let next = || {
            let tracks = &self.now.session.tracks;
            let all = clips.iter().flat_map(|c| &tracks[c.0].lane.clips);
            let later = all.filter(|c| !c.is_blank() && c.start > last);
            later.map(|c| c.start).min()
        };
        marked.or_else(next)
    }
    /// New clips without notes. The last one is open for notes at once.
    pub(super) fn clip_draw(&mut self, tracks: &[usize], from: u64, to: u64) -> Result<()> {
        let count = self.now.session.tracks.len();
        let tracks: Vec<usize> = tracks.iter().filter(|i| **i < count).copied().collect();
        ensure!(!tracks.is_empty(), "Choose a track");
        let named = self.names_clips();
        let new = self.arrange_change("New clip", |s| {
            let draw = |i: &usize| Ok((*i, s.draw_clip(*i, from, to)?));
            let new = tracks.iter().map(draw).collect::<Result<Vec<_>>>()?;
            if named {
                let spots: Vec<_> = new.iter().map(|x| (x.0, Place::Clip(x.1))).collect();
                s.name_new(&spots);
            }
            Ok(new)
        })?;
        self.pick_new(new);
        let mut all = tracks.iter().map(|i| &self.now.session.tracks[*i].lane);
        self.status = match all.any(|l| l.mute_keys()) {
            true => say("New clip of notes   •   No instrument plays them on this track yet").into(),
            false => say("New clip   •   Enter opens it, Ctrl+Z takes it away").into(),
        };
        Ok(())
    }
    /// A clip where an empty lane was double-clicked: the bar there, as far as
    /// the clips beside it leave room.
    pub(super) fn clip_in_bar(&mut self, track: usize, at: u64) -> Result<()> {
        let (mut from, mut to) = self.bar_at(at);
        let t = self
            .now
            .session
            .tracks
            .get(track)
            .context("Choose a track")?;
        for c in t.lane.clips.iter().filter(|c| !c.is_blank()) {
            if c.end() <= at {
                from = from.max(c.end());
            } else if c.start > at {
                to = to.min(c.start);
            }
        }
        self.clip_draw(&[track], from, to)
    }

    // ------------------------------------------------------------ pointer

    /// A pointer that went down on a clip moves its edges, or with Ctrl and Alt
    /// what is in it. False if it is about something else.
    pub(super) fn clip_pull(&mut self, x: f32) -> bool {
        let Some(d) = &self.drag else { return false };
        let mods = self.midi.roll.mods;
        let begun = self.arrange.pull.as_ref().map(|p| p.way);
        let (way, i, j) = match d.hit.action {
            // What was begun goes on when the key is let go.
            Left(i, j) | Right(i, j) if matches!(begun, Some(Way::Stretch(_))) => {
                (begun.unwrap_or(Way::Slide), i, j)
            }
            Left(i, j) | Right(i, j) if begun.is_none() && mods.alt && !mods.ctrl => {
                (Way::Stretch(d.hit.action == Left(i, j)), i, j)
            }
            Left(i, j) => (Way::Edge(true), i, j),
            Right(i, j) if begun == Some(Way::Repeat) => (Way::Repeat, i, j),
            Right(i, j) if begun.is_none() && mods.ctrl => (Way::Repeat, i, j),
            Right(i, j) => (Way::Edge(false), i, j),
            Clip(i, j) if begun.is_some() || mods.ctrl && mods.alt && !d.changed => {
                (Way::Slide, i, j)
            }
            _ => return false,
        };
        if begun.is_none() {
            let base = match d.base.session.phrased() {
                Ok(s) => s,
                Err(e) => {
                    self.status = said!("{e:#}", e);
                    return true;
                }
            };
            let clips = match self.arrange.clips.contains(&(i, j)) {
                true => self.arrange.clips.clone(),
                false => vec![(i, j)],
            };
            self.arrange.pull = Some(Pull {
                way,
                base,
                clips,
                at: (i, j),
                by: 0,
            });
        }
        let wide = self.ruler().map_or(1., |h| h.w.max(1.)) as f64;
        let dt = (x - d.x) as f64 * self.span as f64 / wide;
        let pull = self.arrange.pull.as_ref().unwrap();
        let c = &pull.base.tracks[i].lane.clips[j];
        let by = match way {
            Way::Slide => {
                // Content goes where the pointer goes: to the right comes what
                // was earlier.
                let from = self.at(d.x) as f64;
                let map = pull.base.sections();
                let beat = |x: f64| session::tempo::beat(&map, x.max(0.));
                let ticks = (beat(from + dt) - beat(from)) * PPQ as f64;
                let whole = self.snap_beats(c.start) * PPQ as f64;
                let step = if self.snap && !self.tool_free() {
                    whole.max(1.)
                } else {
                    1.
                };
                -((ticks / step).round() * step) as i64
            }
            Way::Edge(true) | Way::Stretch(true) => {
                self.snap_from(c.start, c.start as f64 + dt) as i64 - c.start as i64
            }
            _ => {
                let to = self
                    .snap_from(c.end(), c.end() as f64 + dt)
                    .max(c.start + 1);
                to as i64 - c.end() as i64
            }
        };
        if by == pull.by && d.changed {
            return true;
        }
        let next = match way {
            Way::Stretch(left) => pull.preview(left, by),
            _ => {
                let mut next = pull.base.clone();
                way.apply(&mut next, &pull.clips, by).map(|()| next)
            }
        };
        match next {
            Ok(next) => {
                self.now.session = next;
                self.arrange.pull.as_mut().unwrap().by = by;
                self.drag.as_mut().unwrap().changed = true;
                if let Some(s) = self.clips_stretching() {
                    self.status = said!("Stretch {label}", label = s.label);
                }
            }
            Err(e) => self.status = said!("{e:#}", e),
        }
        true
    }
    /// Let go of an edge. True if there was one.
    pub(super) fn clip_pulled(&mut self, d: &Drag) -> Result<bool> {
        let Some(p) = self.arrange.pull.take() else {
            return Ok(false);
        };
        self.arrange.let_go();
        self.now = d.base.clone();
        if let Way::Stretch(left) = p.way {
            self.clips_stretch(p.clips, p.at, left, p.by)?;
        } else if p.by != 0 {
            let label = p.way.label(p.clips.len());
            self.arrange_change(&label, |s| p.way.apply(s, &p.clips, p.by))?;
        }
        Ok(true)
    }
    /// A clip of the arrangement was dropped on a slot. True if it was.
    pub(super) fn clip_to_slot(&mut self, d: &Drag, from: (usize, usize)) -> Result<bool> {
        let (x, y) = self.arrange.pointer;
        let Some(Grid(launch::Part::Cell(i, j) | launch::Part::Play(i, j))) =
            self.hit(x, y).map(|h| h.action)
        else {
            return Ok(false);
        };
        self.now = d.base.clone();
        self.arrange_change("Copy clip to slot", |s| s.slot_clip(from, i, j))?;
        self.grid_scene(j);
        self.status = said!("Clip copied to scene {number}   •   Ctrl+Z to undo", number = j + 1);
        Ok(true)
    }
    /// Split a clip where the pointer is.
    pub(super) fn clip_cut(&mut self, i: usize, j: usize, at: u64) -> Result<()> {
        let c = self
            .now
            .session
            .tracks
            .get(i)
            .and_then(|t| t.lane.clips.get(j));
        let inside = c.is_some_and(|c| c.start < at && at < c.end());
        ensure!(inside, "Point inside the clip to split it");
        let new = self.arrange_change("Split clip", |s| Ok(s.split_clips_along(&[(i, j)], at)?.0))?;
        self.pick_clips(new);
        Ok(())
    }

    // ----------------------------------------------------------- launcher

    /// Show the notes of the chosen slot in the piano roll.
    pub(super) fn slot_open(&mut self) -> Result<()> {
        if self.sweep_here().is_some() {
            return self.sweep_open();
        }
        ensure!(!self.live.head, "Choose a slot first");
        let (i, j) = (self.now.track, self.live.slot);
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        ensure!(t.lane.slot(j).is_some(), "This slot is empty");
        if !t.lane.keys_at(Place::Slot(j)) {
            return self.events_of_slot(i, j);
        }
        self.action(Tab(Tab::Notes))?;
        self.midi.sheet.slot = Some((i, j));
        self.midi.sheet.all = false;
        self.status = said!("{slot_name} in the piano roll", slot_name = self.slot_name(i, j));
        Ok(())
    }
    /// Why it cannot be shown.
    pub(super) fn slot_refusal(&self, unlink: bool) -> Option<&'static str> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let c = t.lane.slot(self.live.slot);
        match c {
            _ if self.live.head => Some("Choose a slot first"),
            None if self.sweep_here().is_some() => Some("Automation clips are not linked"),
            None => Some("This slot is empty"),
            Some(_) if unlink && !t.lane.linked_at(Place::Slot(self.live.slot)) => {
                Some("This clip is not linked")
            }
            _ => None,
        }
    }
    /// A copy in the next free slot that shares its notes.
    pub(super) fn slot_link(&mut self) -> Result<()> {
        ensure!(!self.live.head, "Choose a slot first");
        let (i, j) = (self.now.track, self.live.slot);
        let count = self.now.session.scene_count();
        ensure!(i < self.now.session.tracks.len(), "Choose a track");
        let free = (j + 1..count).find(|&k| self.now.session.slot_free(i, k));
        let to = free.unwrap_or(count);
        self.grid_change("Linked copy", |s| {
            if to == count {
                s.insert_scene(count)?;
            }
            s.link_slot(i, j, to)
        })?;
        self.grid_scene(to);
        Ok(())
    }
    pub(super) fn slot_unlink(&mut self) -> Result<()> {
        ensure!(!self.live.head, "Choose a slot first");
        let (i, j) = (self.now.track, self.live.slot);
        self.grid_change("Clip is unique", |s| {
            ensure!(s.unlink_slot(i, j)?, "This clip is not linked");
            Ok(())
        })
    }
    /// The whole scene at the playhead. Again for another pass behind it.
    pub(super) fn scene_arrange(&mut self, scene: usize, at: u64) -> Result<()> {
        ensure!(
            !self.live.running,
            "Stop the performance before changing the arrangement"
        );
        let mut end = at;
        self.grid_change("Scene written into the arrangement", |s| {
            end = s.arrange_scene(scene, at)?;
            Ok(())
        })?;
        self.arrange_refresh();
        self.cursor = end.min(self.now.session.end());
        Ok(())
    }
}

#[path = "clips/edge.rs"]
mod edge;
#[path = "clips/patterns.rs"]
pub mod patterns;
#[path = "clips/reach.rs"]
mod reach;
#[cfg(test)]
#[path = "clips/speed.rs"]
mod speed;
#[cfg(test)]
#[path = "clips/tests.rs"]
mod tests;
