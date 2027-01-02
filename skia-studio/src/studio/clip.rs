// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio side of the Notes tab: one clip with its waveform, onsets, warp
//! markers, region and envelopes. Time here is in frames after the clip start,
//! which may be negative for audio hidden before it. Drawing is in
//! `workspace/clip.rs` and shares `Frame` with this module, so what is drawn is
//! exactly what can be grabbed.
#[path = "clip/ahead.rs"]
mod ahead;

use super::{bounce::After, roll::Area, *};
use crate::session::{
    edits::Cut,
    elastic::{Edit, Warp, MAX_CENTS},
    join::Pieces,
    level::{MAX_GAIN, MAX_POINT, MAX_POINTS},
    onsets::{analyze, Analysis, Tempo},
    bounce::Tail,
    stretch::{Mode, Progress},
    Clip as Audio, Media,
};
use std::{cell::RefCell, collections::VecDeque, sync::Arc, time::Duration};

#[path = "tools/wave.rs"]
pub(super) mod strokes;

pub const INTRO: &str =
    "Double-click for a warp marker   •   Drag to mark a region   •   H lists the keys";
/// Closest zoom, in frames.
const CLOSEST: f64 = 256.;
/// Pointer reach around markers, points and edges.
const REACH: f32 = 6.;
/// Most source frames read at once for drawing. Wider views use peaks.
const DETAIL: u64 = 1 << 19;
/// Samples, and pieces of audio, that are kept for drawing at most.
const HELD: usize = 1 << 23;
const PIECES: usize = 2_048;
const GRIDS: [(f64, &str); 7] = [
    (4., "1/1"),
    (1., "1/4"),
    (0.5, "1/8"),
    (1. / 3., "1/8 T"),
    (0.25, "1/16"),
    (1. / 6., "1/16 T"),
    (0.125, "1/32"),
];
/// Loudness targets in LUFS.
pub(super) const TARGET: f64 = -14.;

const FITTING: &str = "Fitting audio to the tempo";

/// What clicks and drags on the waveform edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Warp,
    Gain,
    Pitch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Gain,
    Pan,
    Pitch,
    Sense,
    Strength,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slices {
    Onsets,
    Markers,
    Grid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Move the cursor by grid steps, or by pixels while the grid is off.
    Cursor(i8),
    /// The same, stretching the region from where it was.
    Extend(i8),
    Edge(bool),
    /// Next or previous marker or envelope point.
    Pick(i8),
    /// Next or previous onset.
    Onset(i8),
    Add,
    Remove,
    Escape,
    /// Move the selected marker or point in time. Finely with `true`.
    Nudge(i8, bool),
    /// Change the selected envelope point.
    Level(i8, bool),
    Knob(Knob, i8, bool),
    /// Trim the start (`true`) or the end by the grid.
    Trim(bool, i8),
    Lane(i8),
    Mode(i8),
    /// Formants, or what fills the time after slices.
    Option(i8),
    Grid(i8),
    Quantize,
    Follow,
    Fit,
    Slice(Slices),
    Kit(Slices),
    Reverse,
    Normalize(bool),
    Loop,
    Locate,
    Consolidate,
    Crop,
    Next,
    Zoom(i8),
    Scroll(i8),
    Whole,
    Help,
}
impl Key {
    /// Steps repeated while the key is held form one edit.
    fn held(self) -> bool {
        matches!(
            self,
            Self::Nudge(..) | Self::Level(..) | Self::Knob(..) | Self::Trim(..) | Self::Extend(_)
        )
    }
    /// Whether a step by this key and one by `next` make one edit.
    fn continues(self, next: Self) -> bool {
        match (self, next) {
            (Self::Knob(a, ..), Self::Knob(b, ..)) => a == b,
            (Self::Trim(a, _), Self::Trim(b, _)) => a == b,
            (Self::Nudge(..) | Self::Level(..), Self::Nudge(..) | Self::Level(..)) => true,
            _ => std::mem::discriminant(&self) == std::mem::discriminant(&next),
        }
    }
    fn repeats(self) -> bool {
        self.held()
            || matches!(
                self,
                Self::Cursor(_) | Self::Pick(_) | Self::Onset(_) | Self::Zoom(_) | Self::Scroll(_)
            )
    }
    /// Changes only what is shown.
    pub fn views(self) -> bool {
        matches!(
            self,
            Self::Cursor(_)
                | Self::Edge(_)
                | Self::Pick(_)
                | Self::Onset(_)
                | Self::Escape
                | Self::Lane(_)
                | Self::Grid(_)
                | Self::Locate
                | Self::Zoom(_)
                | Self::Scroll(_)
                | Self::Whole
                | Self::Help
        )
    }
}
/// Areas of the editor that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Ruler,
    /// Warp markers and onsets.
    Markers,
    /// Region braces.
    Brace,
    Wave,
    Bar,
    Knob(Knob),
    Do(Key),
    /// Not on screen: a key that is held down.
    Keyboard,
}

/// Maps clip time to pixels.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub area: Area,
    pub start: f64,
    pub span: f64,
}
impl Frame {
    pub fn x(&self, t: f64) -> f32 {
        self.area.x + ((t - self.start) / self.span * self.area.w as f64) as f32
    }
    pub fn time(&self, x: f32) -> f64 {
        self.start + (x - self.area.x) as f64 / self.area.w as f64 * self.span
    }
}
/// Height of an envelope value, from 0 at the bottom to 1 at the top.
pub fn height(lane: Lane, value: f32) -> f32 {
    match lane {
        Lane::Pitch => 0.5 + value / (2 * MAX_CENTS) as f32,
        // Unity in the middle.
        _ => (value / MAX_POINT).max(0.).sqrt(),
    }
}
fn value_at(lane: Lane, h: f32) -> f32 {
    let h = h.clamp(0., 1.);
    match lane {
        Lane::Pitch => (h - 0.5) * (2 * MAX_CENTS) as f32,
        _ => h * h * MAX_POINT,
    }
}
pub fn decibels(x: f32) -> String {
    if x < 1e-4 {
        say("-inf dB").into()
    } else {
        told!("{level:+.1} dB", level = 20. * x.log10())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// (source frame, pointer distance from it in clip time)
    Marker(u64, f64),
    /// Mark a region from here.
    Region(f64),
    /// Move the region: pointer to its start, and its length.
    Slide(f64, f64),
    /// Trim the start or the end.
    Trim(bool),
    /// Envelope point by number.
    Point(usize),
    /// Pointer to the left end of the scroll bar's thumb, as a share.
    Bar(f64),
    Knob(Knob),
    Scrub,
}

/// Finds what an edit sounds like away from the window. The result changes the
/// session only if what it was made from is still there.
pub(super) type Apply = Box<dyn FnOnce(&mut Revision) -> Result<()> + Send>;
type Work = Box<dyn FnOnce(&Session, &Progress) -> Result<Apply> + Send>;
pub(super) struct Task {
    pub work: Work,
    /// For the progress line, and for the status once it is done.
    pub doing: &'static str,
    pub done: String,
    /// The clip as it was, and the map to show for it until then.
    pub shown: Option<(Audio, Warp)>,
    /// An arrangement whose tempo its audio is being fitted to.
    pub tempo: Option<Revision>,
}
struct Running {
    handle: JoinHandle<Result<Apply>>,
    progress: Arc<Progress>,
    /// Audio of the tracks as the work began.
    media: Vec<Arc<session::Media>>,
    doing: &'static str,
    done: String,
    shown: Option<(Audio, Warp)>,
    tempo: Option<Revision>,
}

/// Identifies the audio an analysis belongs to.
type Heard = (PathBuf, Vec<(u64, u64, u64)>, (u64, u64), u8);
struct Listen {
    key: Heard,
    handle: JoinHandle<Result<(Analysis, Option<Tempo>)>>,
    progress: Arc<Progress>,
}

/// Source audio kept for drawing.
#[derive(Default)]
struct Samples {
    media: Option<Arc<Media>>,
    from: u64,
    data: Vec<f32>,
}

pub struct Wave {
    /// Track and clip on show.
    shown: Option<(usize, usize)>,
    /// First clip time in view, and how much is in view.
    pub start: f64,
    pub span: f64,
    /// The view covers the whole clip and keeps doing so.
    pub(super) whole: bool,
    pub cursor: f64,
    /// Selected warp marker, as its source frame.
    pub marker: Option<u64>,
    /// Selected envelope point.
    pub point: Option<usize>,
    pub lane: Lane,
    /// The project's mode for new clips, if it says one.
    pub(super) usual: Option<Mode>,
    /// Clips that work under way or waiting is about.
    pub(super) over: Vec<(usize, Audio)>,
    pub help: bool,
    pub hover: Option<f64>,
    pub grid: usize,
    /// Quarter notes of the grid that all editors share, in place of its own.
    pub(super) step: Option<f64>,
    pub strength: u8,
    /// Strength when its drag began.
    pub(super) before: u8,
    /// Repeat the marked region while looping.
    pub looping: bool,
    /// Consecutive clips of a track that range edits cover: (track, from, to).
    pub extent: Option<(usize, u64, u64)>,
    grab: Option<Grab>,
    /// A warp that is being dragged, not yet rendered.
    draft: Option<(Warp, Edit)>,
    /// The other end of a region made with the keyboard.
    anchor: Option<f64>,
    /// The key whose repeats are being collected into one edit.
    held: Option<Key>,
    clicks: u8,
    running: Option<Running>,
    queue: VecDeque<Task>,
    listen: Option<Listen>,
    ahead: ahead::Ahead,
    heard: Option<(Heard, Analysis, Option<Tempo>)>,
    /// Audio that could not be read. It is not tried again.
    lost: Option<Heard>,
    /// How long an edit may hold up the window before it moves to the
    /// background.
    pub patience: Duration,
    /// The last pieces of audio that were drawn, newest last.
    samples: RefCell<VecDeque<Samples>>,
}
impl Default for Wave {
    fn default() -> Self {
        Self {
            shown: None,
            start: 0.,
            span: RATE as f64,
            whole: true,
            cursor: 0.,
            marker: None,
            point: None,
            lane: Lane::Warp,
            help: false,
            hover: None,
            grid: 4,
            step: None,
            strength: 100,
            before: 100,
            looping: false,
            extent: None,
            grab: None,
            draft: None,
            anchor: None,
            held: None,
            clicks: 1,
            running: None,
            queue: VecDeque::new(),
            listen: None,
            ahead: Default::default(),
            heard: None,
            lost: None,
            usual: None,
            over: vec![],
            patience: if cfg!(test) {
                Duration::from_secs(120)
            } else {
                Duration::from_millis(30)
            },
            samples: Default::default(),
        }
    }
}
impl Drop for Wave {
    fn drop(&mut self) {
        // Nothing waits for these any more. They stop within a moment, and their
        // scratch files go with them.
        if let Some(r) = self.running.take() {
            r.progress.cancel();
            let _ = r.handle.join();
        }
        if let Some(l) = self.listen.take() {
            l.progress.cancel();
            let _ = l.handle.join();
        }
    }
}

impl Wave {
    /// The last press was a double click.
    pub(super) fn twice(&self) -> bool {
        self.clicks >= 2
    }
    /// Forget audio that can be read again.
    pub(super) fn rest(&mut self) {
        self.samples = Default::default();
    }
    pub fn frame(&self, area: Area) -> Frame {
        Frame {
            area,
            start: self.start,
            span: self.span.max(CLOSEST),
        }
    }
    pub(super) fn grid_step(&mut self, d: i32) {
        self.grid = (self.grid as i32 + d).clamp(0, GRIDS.len() as i32 - 1) as usize;
        self.step = None;
    }
    /// Go by the grid that all editors share.
    pub(super) fn grid_take(&mut self, beats: f64) {
        self.step = Some(beats);
        let same = |g: &(f64, &str)| (g.0 - beats).abs() < 1e-6;
        self.grid = GRIDS.iter().position(same).unwrap_or(self.grid);
    }
    pub fn grid_name(&self) -> String {
        match self.step {
            Some(b) => super::tools::grid::step_name(session::ranges::Step::Beats(b)),
            None => say(GRIDS[self.grid].1).into(),
        }
    }
    pub fn grid_beats(&self) -> f64 {
        self.step.unwrap_or(GRIDS[self.grid].0)
    }
    /// The map to draw: a drag or a pending edit first, then the clip's own.
    pub fn map(&self, c: &Audio) -> Option<Warp> {
        self.drafted(c).cloned().or_else(|| self.settled(c).ok())
    }
    /// A map that is dragged or on its way, but not rendered yet.
    pub fn drafted(&self, c: &Audio) -> Option<&Warp> {
        self.draft
            .as_ref()
            .map(|d| &d.0)
            .or_else(|| self.pending(c))
    }
    fn pending(&self, c: &Audio) -> Option<&Warp> {
        // Work on another clip, or on this one before it changed, is not its.
        let own = |s: &&(Audio, Warp)| s.0 == *c;
        let queued = self.queue.iter().rev().filter_map(|t| t.shown.as_ref());
        let running = self.running.iter().filter_map(|r| r.shown.as_ref());
        queued.chain(running).find(own).map(|s| &s.1)
    }
    /// Tempo changes that wait for their audio. Taking them stops that work,
    /// so a further step can start from where they were going.
    /// None if the arrangement `id` is not the one they were made from.
    pub(super) fn pending_tempo(&mut self, id: u64) -> Option<Revision> {
        self.take_tempo().filter(|r| r.id == id)
    }
    /// The same, left as it is.
    pub(super) fn coming_tempo(&self, id: u64) -> Option<&Revision> {
        let queued = self.queue.iter().rev().find_map(|t| t.tempo.as_ref());
        let running = self.running.as_ref().and_then(|r| r.tempo.as_ref());
        queued.or(running).filter(|r| r.id == id)
    }
    fn take_tempo(&mut self) -> Option<Revision> {
        if let Some(t) = self.queue.iter_mut().rev().find(|t| t.tempo.is_some()) {
            let r = t.tempo.take();
            self.queue.retain(|t| t.doing != FITTING);
            return r;
        }
        let r = self.running.as_mut()?;
        let tempo = r.tempo.take()?;
        r.progress.cancel();
        Some(tempo)
    }
    /// The map once all edits under way are done.
    pub(super) fn settled(&self, c: &Audio) -> Result<Warp> {
        match self.pending(c) {
            Some(w) => Ok(w.clone()),
            None => {
                let w = Warp::of(c)?;
                let new = self.usual.filter(|_| c.elastic.is_none());
                let style = session::stretch::Style::fresh();
                Ok(new.map_or(w.clone(), |mode| w.styled(session::stretch::Style { mode, ..style })))
            }
        }
    }
    /// The clip waits for audio that is still being stretched. Until then it
    /// plays as it was.
    pub fn waits(&self, track: usize, c: &Audio) -> bool {
        self.working() && self.over.iter().any(|o| o.0 == track && o.1 == *c)
    }
    /// What is being worked on, and how far it is.
    pub fn progress(&self) -> Option<(&'static str, u64)> {
        if let Some(r) = &self.running {
            return Some((r.doing, r.progress.percent().min(100)));
        }
        let l = self.listen.as_ref()?;
        Some(("Finding onsets", l.progress.percent().min(100)))
    }
    #[cfg(test)]
    pub fn rendered(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.handle.is_finished())
    }
    pub fn working(&self) -> bool {
        self.running.is_some()
    }
    /// Onsets of the clip on show, as its map counts source frames.
    pub fn onsets(&self, w: &Warp) -> Vec<u64> {
        match &self.heard {
            Some((_, heard, _)) => w.seen(heard.onsets(w.style().sense).into_iter()),
            None => vec![],
        }
    }
    pub fn tempo(&self) -> Option<&Tempo> {
        self.heard.as_ref()?.2.as_ref()
    }
    /// Whether onsets are known for this clip.
    pub fn listened(&self) -> bool {
        self.heard.is_some()
    }
    /// Lowest and highest sample of both channels in each of `n` columns.
    /// `source` maps the edge of a column to a media frame.
    pub fn columns(
        &self,
        media: &Arc<Media>,
        n: usize,
        source: impl Fn(usize) -> f64,
    ) -> Vec<[f32; 4]> {
        let edges: Vec<f64> = (0..=n).map(source).collect();
        let low = edges.iter().copied().fold(f64::MAX, f64::min).max(0.) as u64;
        let high = edges.iter().copied().fold(0., f64::max).ceil() as u64 + 2;
        let high = high.min(media.frames);
        let mut out = vec![[0.; 4]; n];
        if low >= high {
            return out;
        }
        let mut all = self.samples.borrow_mut();
        let fine = high - low <= DETAIL;
        if fine {
            let has = |s: &Samples| {
                let have = s.from..s.from + s.data.len() as u64 / 2;
                let same = s.media.as_ref().is_some_and(|m| Arc::ptr_eq(m, media));
                same && have.contains(&low) && high <= have.end
            };
            // Every event of a clip has a piece of its own.
            if let Some(i) = all.iter().rposition(has) {
                if let Some(s) = all.remove(i) {
                    all.push_back(s);
                }
            } else {
                // Some room on both sides, so scrolling reads rarely.
                let room = ((high - low) / 2).min(DETAIL / 4);
                let from = low.saturating_sub(room);
                let len = (high + room).min(media.frames) - from;
                match media.samples(from, len) {
                    Ok(data) => {
                        all.push_back(Samples {
                            media: Some(media.clone()),
                            from,
                            data,
                        });
                        let mut held: usize = all.iter().map(|s| s.data.len()).sum();
                        while all.len() > 1 && (held > HELD || all.len() > PIECES) {
                            held -= all.pop_front().map_or(0, |s| s.data.len());
                        }
                    }
                    Err(_) => return out,
                }
            }
        }
        let none = Samples::default();
        let kept = all.back().unwrap_or(&none);
        for (i, y) in out.iter_mut().enumerate() {
            let (a, b) = (edges[i].min(edges[i + 1]), edges[i].max(edges[i + 1]));
            if b <= 0. || a >= media.frames as f64 {
                continue;
            }
            if fine {
                let from = (a.max(low as f64) as u64 - kept.from) as usize;
                // Always reaches the next column, so lines have no gaps.
                let to = (b.ceil() as u64 + 1).min(high).max(low) - kept.from;
                let part = &kept.data[from * 2..(to as usize).max(from) * 2];
                let Some(first) = part.chunks_exact(2).next() else {
                    continue;
                };
                *y = [first[0], first[0], first[1], first[1]];
                for f in part.chunks_exact(2) {
                    y[0] = y[0].min(f[0]);
                    y[1] = y[1].max(f[0]);
                    y[2] = y[2].min(f[1]);
                    y[3] = y[3].max(f[1]);
                }
            } else {
                let last = media.peaks.len();
                let from = (a.max(0.) as usize / session::PEAK).min(last - 1);
                let to = (b as usize / session::PEAK + 1).clamp(from + 1, last);
                let p = media.peaks[from..to].iter().fold(0f32, |m, x| m.max(*x));
                *y = [-p, p, -p, p];
            }
        }
        out
    }
    /// First and last clip time that has audio to show.
    pub fn limits(c: &Audio, w: &Warp, frames: u64) -> (f64, f64) {
        let (a, b) = c.elastic_bounds().unwrap_or((0, frames));
        let shift = c.offset as f64;
        let len = (w.len() as f64).max(b as f64 - shift);
        (a as f64 - shift, len)
    }
    /// Visible part of everything there is, from 0 to 1.
    pub fn thumb(&self, (a, b): (f64, f64)) -> (f64, f64) {
        let all = (b - a).max(1.);
        (
            ((self.start - a) / all).clamp(0., 1.),
            ((self.start + self.span - a) / all).clamp(0., 1.),
        )
    }
    pub(super) fn clamp(&mut self, (a, b): (f64, f64)) {
        let room = (b - a) * 0.02;
        let (a, b) = (a - room, b + room);
        self.span = self.span.clamp(CLOSEST, (b - a).max(CLOSEST));
        self.start = self.start.clamp(a, (b - self.span).max(a));
    }
    pub(super) fn zoom(&mut self, factor: f64, at: f64, limits: (f64, f64)) {
        let share = (at - self.start) / self.span;
        self.span = (self.span * factor).max(CLOSEST);
        self.start = at - share * self.span;
        self.whole = false;
        self.clamp(limits);
    }
    pub(super) fn reveal(&mut self, t: f64, limits: (f64, f64)) {
        if t < self.start || t > self.start + self.span {
            self.start = t - self.span * 0.2;
            self.clamp(limits);
        }
    }
    /// Marker, or else edge of the clip, near a pixel.
    pub fn touch(&self, f: &Frame, w: &Warp, x: f32) -> Option<u64> {
        let near = |m: &&(u64, u64)| (f.x(m.1 as f64) - x).abs() <= REACH;
        let all = w.markers();
        let i = all.partition_point(|m| (m.1 as f64) < f.time(x));
        let around = &all[i.saturating_sub(1)..(i + 1).min(all.len())];
        around
            .iter()
            .filter(near)
            .min_by(|a, b| {
                let d = |m: &(u64, u64)| (f.x(m.1 as f64) - x).abs();
                d(a).total_cmp(&d(b))
            })
            .map(|m| m.0)
    }
    /// Onset near a pixel, as a source frame.
    pub fn near_onset(&self, f: &Frame, w: &Warp, x: f32) -> Option<u64> {
        let s = w.source_at(f.time(x));
        let all = self.onsets(w);
        let i = all.partition_point(|o| (*o as f64) < s);
        let far = |o: &u64| (f.x(w.time_of(*o as f64)) - x).abs();
        all[i.saturating_sub(1)..(i + 1).min(all.len())]
            .iter()
            .copied()
            .filter(|o| far(o) <= REACH)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }
    /// Envelope points as (clip time, value).
    pub fn points(&self, c: &Audio, w: &Warp) -> Vec<(f64, f32)> {
        match self.lane {
            Lane::Warp => vec![],
            Lane::Gain => {
                let of = |p: &(u64, f32)| (p.0 as f64 - c.offset as f64, p.1);
                c.level.envelope.iter().map(of).collect()
            }
            Lane::Pitch => {
                let of = |p: &(u64, i32)| (w.time_of(p.0 as f64), p.1 as f32);
                w.bend().iter().map(of).collect()
            }
        }
    }
    pub fn near_point(&self, f: &Frame, points: &[(f64, f32)], x: f32, y: f32) -> Option<usize> {
        let a = f.area;
        let far = |p: &(f64, f32)| {
            let (px, py) = (f.x(p.0), a.y + a.h * (1. - height(self.lane, p.1)));
            (px - x).hypot(py - y)
        };
        (0..points.len())
            .filter(|i| far(&points[*i]) <= REACH + 2.)
            .min_by(|a, b| far(&points[*a]).total_cmp(&far(&points[*b])))
    }
}

/// Everything about the clip on show that edits need.
struct Scene {
    c: Audio,
    w: Warp,
    limits: (f64, f64),
    region: Option<(f64, f64)>,
}

impl Studio {
    /// Whether the Notes tab shows this editor instead of notes.
    pub fn wave_shown(&self) -> bool {
        self.tab == Tab::Notes && (self.wave_clip().is_some() || self.events_shown())
    }
    /// Whether it takes keys now.
    pub fn wave_ready(&self) -> bool {
        self.wave_shown()
    }
    /// The selected clip, if it plays audio rather than editable notes.
    pub(super) fn wave_clip(&self) -> Option<&Audio> {
        let t = self.now.session.tracks.get(self.now.track)?;
        t.lane.clips.get(self.now.clip).filter(|c| !t.keys(c))
    }
    fn any_clip(&self) -> Result<&Audio> {
        let t = self.now.session.tracks.get(self.now.track);
        t.and_then(|t| t.lane.clips.get(self.now.clip))
            .context("Select a clip")
    }
    pub(super) fn wave_active(&self) -> bool {
        self.wave.running.is_some() || self.wave.listen.is_some()
    }
    fn wave_scene(&self) -> Result<Scene> {
        let c = self.wave_clip().context("Select an audio clip")?.clone();
        let w = self.wave.settled(&c)?;
        let t = &self.now.session.tracks[self.now.track];
        let limits = Wave::limits(&c, &w, t.frames_of(&c));
        let of = |f: u64| f as f64 - c.offset as f64;
        let region = c.brace.map(|(a, b)| (of(a), of(b)));
        Ok(Scene {
            c,
            w,
            limits,
            region,
        })
    }
    pub(super) fn wave_area(&self) -> Area {
        let own = [Wave(Part::Wave), Action::Event(events::Part::Area)];
        let found = |h: &&Hit| own.contains(&h.action);
        self.hits.iter().find(found).map_or(
            Area {
                x: 0.,
                y: 0.,
                w: 960.,
                h: 156.,
            },
            |h| Area {
                x: h.x,
                y: h.y,
                w: h.w,
                h: h.h,
            },
        )
    }
    /// Clip time on the grid, unless the grid is off or Shift or Alt is held.
    fn wave_snap(&self, c: &Audio, t: f64) -> f64 {
        let m = self.midi.roll.mods;
        if !self.snap || m.shift || m.alt {
            return t.round();
        }
        let at = c.start as f64 + t;
        if at < 0. {
            return t.round();
        }
        let line = self.now.session.step_line(at, self.wave_grid());
        let f = self.wave.frame(self.wave_area());
        self.held_in(at, line, f.span / f.area.w.max(1.) as f64) as f64 - c.start as f64
    }
    /// The grid of the editor.
    pub(super) fn wave_grid(&self) -> session::ranges::Step {
        session::ranges::Step::Beats(self.wave.grid_beats())
    }

    // ------------------------------------------------------- background work

    /// Run work away from the window. Short work is done when this returns.
    pub(super) fn wave_submit(&mut self, task: Task) -> Result<()> {
        // What a refused edit was about is not left for the next one.
        let over = self.stretch_over(task.tempo.is_some());
        // Clips that were launched go along with the tempo.
        let along = task.tempo.is_some() && self.tempo_bound().is_none();
        ensure!(
            !self.live.running || along,
            "Stop the performance before editing"
        );
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        self.finish_write();
        if !self.wave.working() {
            self.wave.over.clear();
        }
        self.wave.over.extend(over);
        self.wave.queue.push_back(task);
        if self.wave.running.is_none() {
            self.wave_next()?;
        }
        let until = Instant::now() + self.wave.patience;
        while self.wave.running.is_some() && Instant::now() < until {
            if self.wave.running.as_ref().unwrap().handle.is_finished() {
                self.wave_collect()?;
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    }
    fn wave_next(&mut self) -> Result<()> {
        let Some(task) = self.wave.queue.pop_front() else {
            return Ok(());
        };
        // The sound is written after the edit, and plays while that is done.
        let progress = Arc::new(Progress::later());
        let (session, shared) = (self.now.session.phrased()?, progress.clone());
        let media = session.tracks.iter().map(|t| t.media.clone()).collect();
        let work = task.work;
        let handle = std::thread::Builder::new()
            .name("clip edit".into())
            .spawn(move || work(&session, &shared))?;
        self.wave.running = Some(Running {
            handle,
            progress,
            media,
            doing: task.doing,
            done: task.done,
            shown: task.shown,
            tempo: task.tempo,
        });
        Ok(())
    }
    /// Commit finished work as one undo step and start what waits.
    fn wave_collect(&mut self) -> Result<()> {
        let Some(r) = self.wave.running.take() else {
            return Ok(());
        };
        let stopped = r.progress.cancelled();
        let result = r
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow!("Clip edit stopped")));
        let apply = match result {
            _ if stopped => return self.wave_next(),
            Ok(apply) => apply,
            Err(e) => {
                // What waited was planned on top of this edit.
                self.wave.queue.clear();
                self.stretch_drop();
                return Err(e);
            }
        };
        let base = self.now.clone();
        let mut draft = base.clone();
        draft.session.use_phrases_everywhere()?;
        // Notes that were rendered anew for clips of their own are the same as
        // those the work began with.
        let tracks = draft.session.tracks.iter_mut().zip(&base.session.tracks);
        for ((t, old), new) in tracks.zip(r.media) {
            if !Arc::ptr_eq(&t.media, &old.media) {
                t.media = new;
            }
        }
        if let Err(e) = apply(&mut draft) {
            self.wave.queue.clear();
            self.stretch_drop();
            return Err(e);
        }
        self.now = draft;
        // Clips that more edits wait for are marked as they are now.
        let lanes = base.session.tracks.iter().zip(&self.now.session.tracks);
        for (i, (a, b)) in lanes.enumerate() {
            for (old, new) in a.lane.clips.iter().zip(&b.lane.clips).filter(|c| c.0 != c.1) {
                let own = self.wave.over.iter_mut().filter(|o| o.0 == i && o.1 == *old);
                own.for_each(|o| o.1 = new.clone());
            }
        }
        // Edits that wait were made on the clip as it has just become.
        if let Some((old, _)) = r.shown {
            let lanes = || base.session.tracks.iter().map(|t| &t.lane.clips);
            let place = lanes()
                .enumerate()
                .find_map(|(i, c)| Some((i, c.iter().position(|c| *c == old)?)));
            let new = place.and_then(|(i, j)| self.now.session.tracks.get(i)?.lane.clips.get(j));
            for t in &mut self.wave.queue {
                if let (Some((c, _)), Some(new)) = (&mut t.shown, new) {
                    if *c == old {
                        *c = new.clone();
                    }
                }
            }
        }
        self.first_open(true);
        self.commit(base);
        self.first_open(false);
        self.rebuild()?;
        self.status = r.done.into();
        self.first_say();
        self.wave_next()
    }
    /// Drop work that has not been committed yet. True if there was any.
    pub(super) fn wave_cancel(&mut self) -> bool {
        self.stretch_drop();
        self.wave.queue.clear();
        self.wave.draft = None;
        match &self.wave.running {
            Some(r) if !r.progress.cancelled() => {
                r.progress.cancel();
                true
            }
            _ => false,
        }
    }
    /// Commit a new tempo map once the clips that follow it are ready.
    pub(super) fn wave_refit(&mut self, draft: Revision) -> Result<()> {
        let (id, target) = (self.now.id, draft.clone());
        let bpm = draft.session.bpm_at(self.cursor);
        self.wave_submit(Task {
            work: Box::new(move |_, progress| {
                let mut new = target;
                new.session.refit(progress)?;
                Ok(Box::new(move |r: &mut Revision| {
                    ensure!(
                        r.id == id,
                        "The arrangement changed meanwhile. Repeat the tempo change"
                    );
                    *r = new;
                    Ok(())
                }))
            }),
            doing: FITTING,
            done: told!("{bpm:.2} BPM   •   Audio fitted   •   Ctrl+Z to undo", bpm),
            shown: None,
            tempo: Some(draft),
        })
    }
    /// Change the map of the selected clip.
    pub(super) fn wave_warp(
        &mut self,
        edit: Edit,
        doing: &'static str,
        done: impl lang::Show,
    ) -> Result<()> {
        let done = done.show().into_owned();
        if self.any_clip()?.reel.is_some() || self.events_shown() {
            // How to undo it is said there for every edit.
            let done = match done.rsplit_once("   •   ") {
                Some((done, undo)) if undo == say("Ctrl+Z to undo") => done.into(),
                _ => done,
            };
            return self.events_warp(edit, doing, done);
        }
        if edit != Edit::Reset {
            let (edit, done) = (edit.clone(), done.clone());
            if self.print_first(After::Stays, Tail::None, move |a| a.wave_warp(edit, doing, done))? {
                return Ok(());
            }
        }
        let c = self.any_clip()?;
        let shown = if edit.listens() {
            None
        } else {
            // Edits that cannot work say so before anything runs.
            let now = match (self.wave.settled(c), &edit) {
                // A clip dragged off its audio can still be reset.
                (Err(_), Edit::Reset) => c.elastic.clone().context("Nothing to reset")?,
                (w, _) => w?,
            };
            let new = now.preview(&edit, c.start, &self.now.session)?;
            Some((c.clone(), new))
        };
        let (track, clip) = (self.now.track, self.now.clip);
        self.wave_submit(Task {
            work: Box::new(move |s, progress| {
                let turned = edit == Edit::Reverse;
                let done = s.warped(track, clip, &[edit], progress)?;
                Ok(Box::new(move |r: &mut Revision| {
                    r.session.adopt_along(done, (track, clip), turned)
                }))
            }),
            doing,
            done,
            shown,
            tempo: None,
        })
    }
    /// Look at the clip on show, once, in the background.
    fn wave_listen(&mut self) {
        if self
            .wave
            .listen
            .as_ref()
            .is_some_and(|l| l.handle.is_finished())
        {
            let l = self.wave.listen.take().unwrap();
            match l.handle.join() {
                Ok(Ok((heard, tempo))) => self.wave.heard = Some((l.key, heard, tempo)),
                _ if l.progress.cancelled() => {}
                _ => self.wave.lost = Some(l.key),
            }
        }
        if self.drag.is_some() || self.wave.running.is_some() {
            return;
        }
        let Some((key, media, meter)) = self.wave_clip().and_then(|c| {
            let t = &self.now.session.tracks[self.now.track];
            let region = Warp::of(c).ok()?.region();
            // Beats that are listened for are quarter notes.
            let bar = self.now.session.section(c.start).measure();
            let meter = bar.round().clamp(1., 16.) as u8;
            // Printed audio may replace what a place in the media held.
            let media = t.media_of(c);
            let places = media.places(region.0, region.1);
            let key = (media.origin().to_owned(), places, region, meter);
            Some((key, media.clone(), meter as usize))
        }) else {
            self.wave.heard = None;
            return;
        };
        if self.wave.heard.as_ref().is_some_and(|h| h.0 == key)
            || self.wave.lost.as_ref() == Some(&key)
        {
            return;
        }
        if let Some(l) = &self.wave.listen {
            if l.key != key {
                l.progress.cancel();
            }
            return;
        }
        // A trim keeps what was found until it is looked at again.
        if self.wave.heard.as_ref().is_some_and(|h| h.0 .0 != key.0) {
            self.wave.heard = None;
        }
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let region = key.2;
        let handle = std::thread::Builder::new()
            .name("onsets".into())
            .spawn(move || {
                let heard = analyze(&media, region, &shared)?;
                let tempo = heard.tempo(meter);
                Ok((heard, tempo))
            });
        if let Ok(handle) = handle {
            self.wave.listen = Some(Listen {
                key,
                handle,
                progress,
            });
        }
    }
    /// A hand has hold of something and knows the project as it was. What it
    /// makes of that would be lost, or the audio that has become ready.
    fn wave_held(&self) -> bool {
        self.holding() || self.hands.stroke.is_some() || self.carried_held() || self.touch.busy()
    }
    pub(super) fn wave_tick(&mut self) -> Result<()> {
        let done = |r: &Running| r.handle.is_finished();
        let result = if self.wave.running.as_ref().is_some_and(done) && !self.wave_held() {
            self.wave_collect()
        } else {
            Ok(())
        };
        self.wave.usual = self.now.session.stretching;
        let result = result.and_then(|()| self.stretch_tick(true));
        // Onsets show in the arrangement too, for the selected clip.
        self.wave_listen();
        self.wave_foresee();
        let here = self.wave_clip().map(|_| (self.now.track, self.now.clip));
        if here != self.wave.shown {
            self.wave.shown = here;
            self.wave.marker = None;
            self.wave.point = None;
            self.wave.anchor = None;
            self.wave.cursor = 0.;
            self.wave.whole = true;
            // What was under the pointer left with the clip.
            self.hover = self.hover.filter(|h| !matches!(h, Wave(_)));
        }
        let scene = self.wave_scene().ok().filter(|_| !self.events_shown());
        if let Some(s) = scene {
            let len = s.w.len() as f64;
            if self.wave.whole {
                let room = len * 0.01;
                (self.wave.start, self.wave.span) = (-room, len + 2. * room);
            }
            self.wave.clamp(s.limits);
            let playhead = self.cursor as f64 - s.c.start as f64;
            if self.play.is_some() && self.drag.is_none() && (0. ..len).contains(&playhead) {
                self.wave.reveal(playhead, s.limits);
            }
        }
        result
    }
    /// The part of the arrangement that looping repeats.
    pub(super) fn wave_cycle(&self) -> Option<(u64, u64)> {
        let c = self.wave_clip().filter(|_| self.wave.looping)?;
        let (a, b) = c.brace.unwrap_or((c.offset, c.offset + c.len));
        let place = |f: u64| c.place(f).max(0) as u64;
        Some((place(a.max(c.offset)), place(b.min(c.offset + c.len))))
    }

    // --------------------------------------------------------------- pointer

    pub fn wave_clicks(&mut self, n: u8) {
        self.wave.clicks = n;
    }
    fn wave_edit(&mut self, edit: impl FnOnce(&mut Audio)) {
        let (i, j) = (self.now.track, self.now.clip);
        edit(&mut self.now.session.tracks[i].lane.clips[j]);
    }
    pub(super) fn wave_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        let twice = std::mem::replace(&mut self.wave.clicks, 1) >= 2;
        if let Part::Do(k) = part {
            return self.wave_command(k);
        }
        let s = self.wave_scene()?;
        let f = self.wave.frame(self.wave_area());
        let t = f.time(x);
        let base = self.now.clone();
        let mut changed = false;
        let grab = match part {
            Part::Ruler => {
                self.wave_seek(&s.c, t);
                Grab::Scrub
            }
            Part::Bar => {
                let (a, b) = self.wave.thumb(s.limits);
                let at = ((x - hit.x) / hit.w) as f64;
                let hold = if (a..b).contains(&at) {
                    at - a
                } else {
                    (b - a) / 2.
                };
                self.wave.whole = false;
                Grab::Bar(hold)
            }
            Part::Knob(k) => {
                self.wave.before = self.wave.strength;
                Grab::Knob(k)
            }
            Part::Markers => match self.wave.touch(&f, &s.w, x) {
                Some(m) => {
                    self.wave.marker = Some(m);
                    if twice {
                        return self.wave_remove_marker(m);
                    }
                    Grab::Marker(m, t - s.w.time_of(m as f64))
                }
                None => {
                    let onset = self.wave.near_onset(&f, &s.w, x);
                    if twice {
                        return self.wave_add_marker(&s, t, onset);
                    }
                    // Dragging an onset gives it a marker.
                    let Some(o) = onset else {
                        self.wave.marker = None;
                        return Ok(());
                    };
                    self.wave.marker = None;
                    Grab::Marker(o, t - s.w.time_of(o as f64))
                }
            },
            Part::Brace => match s.region {
                Some(_) if twice => return self.wave_clear_region(),
                Some((a, b)) if (f.x(a) - x).abs() <= REACH => Grab::Region(b),
                Some((a, b)) if (f.x(b) - x).abs() <= REACH => Grab::Region(a),
                Some((a, b)) if (a..b).contains(&t) => Grab::Slide(t - a, b - a),
                _ => Grab::Region(self.wave_snap(&s.c, t)),
            },
            Part::Wave => {
                let points = self.wave.points(&s.c, &s.w);
                if self.wave.lane != Lane::Warp {
                    let i = match self.wave.near_point(&f, &points, x, y) {
                        Some(i) => i,
                        None => {
                            let v = value_at(self.wave.lane, 1. - (y - f.area.y) / f.area.h);
                            let t = self.wave_snap(&s.c, t);
                            changed = true;
                            self.wave_point(&s, None, t, v)?
                        }
                    };
                    self.wave.point = Some(i);
                    Grab::Point(i)
                } else if (f.x(0.) - x).abs() <= REACH && !twice {
                    Grab::Trim(true)
                } else if (f.x(s.c.len as f64) - x).abs() <= REACH && !twice {
                    Grab::Trim(false)
                } else if twice {
                    let onset = self.wave.near_onset(&f, &s.w, x);
                    return self.wave_add_marker(&s, t, onset);
                } else {
                    let at = self.wave_snap(&s.c, t);
                    self.wave.cursor = at.clamp(0., s.w.len() as f64);
                    self.wave.anchor = None;
                    Grab::Region(at)
                }
            }
            Part::Do(_) | Part::Keyboard => return Ok(()),
        };
        self.wave.grab = Some(grab);
        self.drag = Some(Drag {
            hit,
            x,
            y,
            base,
            changed,
        });
        Ok(())
    }
    fn wave_seek(&mut self, c: &Audio, t: f64) {
        let t = self.wave_snap(c, t).clamp(0., c.len as f64 - 1.);
        self.wave.cursor = t;
        self.finish_write();
        self.cursor = c.start + t as u64;
    }
    pub(super) fn wave_motion(&mut self, x: f32, y: f32) {
        let Some(grab) = self.wave.grab else {
            return;
        };
        let Some(d) = &self.drag else {
            return;
        };
        let moved = d.changed || (x - d.x).abs().max((y - d.y).abs()) >= 2.;
        if !moved {
            return;
        }
        let (dy, hit) = (d.y - y, d.hit);
        let base = d.base.session.tracks[d.base.track].lane.clips[d.base.clip].clone();
        let fine = self.midi.roll.mods.shift;
        let result = self.wave_drag(grab, &base, (x, y), dy, hit, fine);
        if let Err(e) = result {
            self.status = said!("{e:#}", e);
        }
    }
    fn wave_drag(
        &mut self,
        grab: Grab,
        base: &Audio,
        (x, y): (f32, f32),
        dy: f32,
        hit: Hit,
        fine: bool,
    ) -> Result<()> {
        let f = self.wave.frame(self.wave_area());
        let t = f.time(x);
        let mut touched = true;
        match grab {
            Grab::Scrub => {
                self.wave_seek(base, t);
                touched = false;
            }
            Grab::Bar(hold) => {
                let s = self.wave_scene()?;
                let (a, b) = s.limits;
                let at = ((x - hit.x) / hit.w) as f64 - hold;
                self.wave.start = a + at * (b - a);
                self.wave.clamp(s.limits);
                touched = false;
            }
            Grab::Marker(source, hold) => {
                let at = self.wave_snap(base, t - hold).max(0.) as u64;
                let edit = Edit::Pin(source, base.start + at);
                let now = self.wave.settled(base)?;
                let new = now.preview(&edit, base.start, &self.now.session)?;
                self.wave.marker = Some(source);
                self.wave.draft = Some((new, edit));
                self.wave.cursor = at as f64;
                touched = false;
            }
            Grab::Region(from) => {
                let to = self.wave_snap(base, t);
                self.wave_region(base, from, to);
            }
            Grab::Slide(hold, len) => {
                let a = self.wave_snap(base, t - hold);
                self.wave_region(base, a, a + len);
            }
            Grab::Trim(start) => {
                let t = self.wave_snap(base, t);
                self.wave_trim(base, start, t)?;
            }
            Grab::Point(i) => {
                let s = self.wave_scene()?;
                let v = value_at(self.wave.lane, 1. - (y - f.area.y) / f.area.h);
                let t = self.wave_snap(base, t);
                self.wave_point(&s, Some(i), t, v)?;
            }
            Grab::Knob(k) => {
                let steps = dy / if fine { 20. } else { 4. };
                self.wave_knob(k, base, steps)?;
            }
        }
        if let Some(d) = &mut self.drag {
            d.changed |= touched;
        }
        Ok(())
    }
    fn wave_region(&mut self, base: &Audio, a: f64, b: f64) {
        let len = base.len as f64;
        let (a, b) = (a.min(b).clamp(0., len), a.max(b).clamp(0., len));
        let at = |t: f64| base.offset + t as u64;
        self.wave_edit(|c| c.brace = (b - a >= 256.).then(|| (at(a), at(b))));
    }
    fn wave_trim(&mut self, base: &Audio, start: bool, t: f64) -> Result<()> {
        let track = &self.now.session.tracks[self.now.track];
        let (lo, hi) = base.elastic_bounds().unwrap_or((0, track.frames_of(base)));
        let (a, len) = (base.offset as f64, base.len as f64);
        let new = if start {
            let least = (lo as f64 - a).max(-(base.start as f64));
            let by = t.clamp(least, len - 1.) as i64;
            Audio {
                start: base.start.saturating_add_signed(by),
                offset: base.offset.saturating_add_signed(by),
                len: base.len.saturating_add_signed(-by),
                ..base.clone()
            }
        } else {
            let most = (hi as f64 - a).min((MAX_FRAMES - base.start) as f64);
            Audio {
                len: t.clamp(1., most.max(1.)) as u64,
                ..base.clone()
            }
        };
        self.wave_edit(|c| *c = new);
        Ok(())
    }
    /// Set, or add, an envelope point on the clip being edited. Returns its
    /// number. Gain changes the clip at once, pitch a draft of its map.
    fn wave_point(&mut self, s: &Scene, i: Option<usize>, t: f64, v: f32) -> Result<usize> {
        let len = s.w.len() as f64;
        let t = t.clamp(0., len - 1.);
        // Points stay in order: a dragged one stops at its neighbours.
        let place = |at: f64, others: (Option<u64>, Option<u64>)| -> u64 {
            let low = others.0.map_or(0, |a| a + 1);
            let high = others.1.map_or(u64::MAX, |b| b.saturating_sub(1));
            (at.round().max(0.) as u64).clamp(low, high.max(low))
        };
        match self.wave.lane {
            Lane::Warp => bail!("Choose the gain or pitch envelope first"),
            Lane::Gain => {
                let v = v.clamp(0., MAX_POINT);
                // Close to unity means unity.
                let v = if (v - 1.).abs() < 0.03 { 1. } else { v };
                let mut points = s.c.level.envelope.clone();
                let at = s.c.offset as f64 + t;
                let i = match i {
                    Some(i) => {
                        ensure!(i < points.len(), "Select a point");
                        let near = |k: Option<usize>| Some(points.get(k?)?.0);
                        let at = place(at, (near(i.checked_sub(1)), near(Some(i + 1))));
                        points[i] = (at, v);
                        i
                    }
                    None => {
                        ensure!(points.len() < MAX_POINTS, "Too many points");
                        let i = points.partition_point(|p| (p.0 as f64) < at);
                        let at = place(at, (None, None));
                        if points.get(i).is_some_and(|p| p.0 == at) {
                            points[i].1 = v;
                        } else {
                            points.insert(i, (at, v));
                        }
                        i
                    }
                };
                self.wave_edit(|c| c.level.envelope = points);
                Ok(i)
            }
            Lane::Pitch => {
                let w = self.wave.drafted(&s.c).unwrap_or(&s.w).clone();
                let mut points = w.bend().to_vec();
                let mut v = v.round() as i32;
                let m = self.midi.roll.mods;
                if !m.shift && !m.alt {
                    v = (v as f32 / 100.).round() as i32 * 100;
                }
                let v = v.clamp(-MAX_CENTS, MAX_CENTS);
                let at = w.source_at(t);
                let i = match i {
                    Some(i) => {
                        ensure!(i < points.len(), "Select a point");
                        let near = |k: Option<usize>| Some(points.get(k?)?.0);
                        let at = place(at, (near(i.checked_sub(1)), near(Some(i + 1))));
                        points[i] = (at, v);
                        i
                    }
                    None => {
                        let i = points.partition_point(|p| (p.0 as f64) < at);
                        let at = place(at, (None, None));
                        if points.get(i).is_some_and(|p| p.0 == at) {
                            points[i].1 = v;
                        } else {
                            points.insert(i, (at, v));
                        }
                        i
                    }
                };
                let edit = Edit::Bend(points);
                let new = w.preview(&edit, s.c.start, &self.now.session)?;
                self.wave.draft = Some((new, edit));
                Ok(i)
            }
        }
    }
    /// Change a value by some steps from what `base` holds.
    fn wave_knob(&mut self, k: Knob, base: &Audio, steps: f32) -> Result<()> {
        match k {
            Knob::Gain => {
                // Steps of half a decibel, from a floor that means silence.
                let now = 20. * base.level.gain.max(1e-4).xlog10();
                let db = ((now + steps * 0.5) * 10.).round() / 10.;
                let gain = if db <= -72. { 0. } else { 10f32.xpowf(db / 20.) };
                self.wave_edit(|c| c.level.gain = gain.min(MAX_GAIN));
                self.status = said!("Clip gain {decibels}", decibels = decibels(gain.min(MAX_GAIN)));
            }
            Knob::Pan => {
                let pan = ((base.level.pan * 100. + steps * 2.).round() / 100.).clamp(-1., 1.);
                self.wave_edit(|c| c.level.pan = pan);
                self.status = said!("Clip pan {pan_name}", pan_name = pan_name(pan));
            }
            Knob::Pitch => {
                let w = self.wave.settled(base)?;
                let step = if self.midi.roll.mods.shift { 10. } else { 100. };
                let by = (steps * 0.5).round() * step;
                let cents = (w.cents() + by as i32).clamp(-MAX_CENTS, MAX_CENTS);
                let edit = Edit::Pitch(cents);
                let new = w.preview(&edit, base.start, &self.now.session)?;
                self.wave.draft = Some((new, edit));
                self.status = said!("Pitch {what:+.2} semitones", what = cents as f32 / 100.);
            }
            Knob::Sense => {
                let w = self.wave.settled(base)?;
                let sense = (w.style().sense as f32 + steps).round().clamp(0., 100.) as u8;
                let edit = Edit::Sense(sense);
                let new = w.preview(&edit, base.start, &self.now.session)?;
                let n = self.wave.onsets(&new).len();
                self.wave.draft = Some((new, edit));
                self.status = said!("Sensitivity {sense}%   •   {n} onsets", sense, n);
            }
            Knob::Strength => {
                let now = self.wave.before as i32 + steps.round() as i32;
                self.wave.strength = now.clamp(0, 100) as u8;
                self.status = said!("Quantize strength {strength}%", strength = self.wave.strength);
            }
        }
        Ok(())
    }
    pub(super) fn wave_release(&mut self, d: Drag) -> Result<()> {
        let grab = self.wave.grab.take();
        if grab == Some(Grab::Scrub) {
            let target = self.cursor;
            if self.play.is_some() {
                self.pause()?;
                self.cursor = target;
                self.start_playing()?;
            }
            return Ok(());
        }
        if let Some((_, edit)) = self.wave.draft.take() {
            let (doing, done) = match &edit {
                Edit::Pin(..) => ("Stretching", "Marker moved"),
                Edit::Bend(_) => ("Bending", "Pitch envelope changed"),
                Edit::Pitch(_) => ("Tuning", "Pitch changed"),
                _ => ("Stretching", "Sensitivity changed"),
            };
            return self.wave_warp(edit, doing, told!("{done}   •   Ctrl+Z to undo", done));
        }
        if d.changed {
            let clip = |r: &Revision| r.session.tracks[r.track].lane.clips[r.clip].clone();
            if clip(&d.base) != clip(&self.now) {
                self.commit(d.base);
                self.rebuild()?;
            }
        }
        Ok(())
    }
    pub(super) fn wave_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        if self.drag.is_some() {
            return Ok(());
        }
        match part {
            Part::Do(k) => {
                let k = match k {
                    Key::Lane(d) => Key::Lane(-d),
                    Key::Mode(d) => Key::Mode(-d),
                    Key::Option(d) => Key::Option(-d),
                    Key::Grid(d) => Key::Grid(-d),
                    Key::Slice(_) => Key::Slice(Slices::Grid),
                    Key::Kit(_) => Key::Kit(Slices::Grid),
                    Key::Normalize(_) => Key::Normalize(true),
                    Key::Follow => Key::Fit,
                    k => k,
                };
                self.wave_command(k)
            }
            Part::Knob(k) => self.wave_command(Key::Knob(k, -1, false)),
            Part::Markers | Part::Wave => {
                let s = self.wave_scene()?;
                let f = self.wave.frame(self.wave_area());
                if part == Part::Wave && self.wave.lane != Lane::Warp {
                    let points = self.wave.points(&s.c, &s.w);
                    return match self.wave.near_point(&f, &points, x, y) {
                        Some(i) => self.wave_remove_point(&s, i),
                        None => Ok(()),
                    };
                }
                match self.wave.touch(&f, &s.w, x) {
                    Some(m) => self.wave_remove_marker(m),
                    None => Ok(()),
                }
            }
            Part::Brace => self.wave_clear_region(),
            _ => Ok(()),
        }
    }
    /// Wheel over the editor. False if the pointer is elsewhere.
    pub fn wave_wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> bool {
        if self.events_wheel(x, y, across, up) {
            return true;
        }
        let part = match self.hit(x, y).map(|h| h.action) {
            Some(Wave(p)) if !matches!(p, Part::Do(_) | Part::Knob(_)) => p,
            _ => return false,
        };
        let Ok(s) = self.wave_scene() else {
            return true;
        };
        let f = self.wave.frame(self.wave_area());
        let m = self.midi.roll.mods;
        if m.shift || part == Part::Bar || across != 0. {
            self.wave.start += self.wave.span * (across - up) as f64 / 12.;
            self.wave.whole = false;
            self.wave.clamp(s.limits);
        } else if up != 0. {
            self.view_keep(tools::Editor::Audio, true);
            self.wave
                .zoom(1.25f64.powf(-up as f64), f.time(x), s.limits);
        }
        true
    }
    /// The pointer lets go of whatever it held here, without an edit.
    pub(super) fn wave_let_go(&mut self) {
        self.wave.grab = None;
    }
    /// So much time, with the clip time `at` at a share of the width.
    pub(super) fn wave_around(&mut self, span: f64, at: f64, share: f64) {
        let limits = match self.events_shown() {
            true => self.events_limits(),
            false => self.wave_scene().ok().map(|s| s.limits),
        };
        if let Some(limits) = limits {
            self.wave.span = span.max(CLOSEST);
            self.wave.start = at - share * self.wave.span;
            self.wave.whole = false;
            self.wave.clamp(limits);
        }
    }
    /// Move what is on show by so many units, and make it wider around `x`.
    pub(super) fn audio_by(&mut self, dx: f32, wider: f32, x: f32) {
        let limits = match self.events_shown() {
            true => self.events_limits(),
            false => self.wave_scene().ok().map(|s| s.limits),
        };
        let Some(limits) = limits else { return };
        let area = self.wave_area();
        self.wave.start -= dx as f64 / area.w.max(1.) as f64 * self.wave.span;
        self.wave.whole = false;
        self.wave.clamp(limits);
        if wider != 1. {
            let at = self.wave.frame(area).time(x);
            self.wave.zoom(1. / wider as f64, at, limits);
        }
    }
    pub(super) fn wave_pinch(&mut self, factor: f64, x: f32) {
        self.view_keep(tools::Editor::Audio, true);
        if let Ok(s) = self.wave_scene() {
            let at = self.wave.frame(self.wave_area()).time(x);
            self.wave.zoom(factor, at, s.limits);
        }
    }
    pub(super) fn wave_region_marked(&self) -> bool {
        self.wave_scene().is_ok_and(|s| s.region.is_some())
    }
    /// Fill the editor with the marked region. False if there is none.
    pub(super) fn wave_show_region(&mut self) -> bool {
        let Ok(s) = self.wave_scene() else {
            return false;
        };
        let Some((a, b)) = s.region else {
            return false;
        };
        let (a, b) = (a.min(b), a.max(b));
        self.wave.span = (b - a) * 1.08;
        self.wave.start = a - (b - a) * 0.04;
        self.wave.whole = false;
        self.wave.clamp(s.limits);
        true
    }
    pub(super) fn wave_hover(&mut self, x: f32) {
        self.wave.hover = match self.hover {
            Some(Wave(Part::Wave | Part::Markers | Part::Brace | Part::Ruler)) => {
                Some(self.wave.frame(self.wave_area()).time(x))
            }
            _ => None,
        };
    }
    /// Cursor shape over, or dragging in, the editor: see `run` in the shell.
    pub fn wave_pointer(&self) -> Option<roll::Pointer> {
        use roll::Pointer::*;
        if let Some(p) = self.carried_pointer().or_else(|| self.events_pointer()) {
            return Some(p);
        }
        let held = self.drag.as_ref().map(|d| d.hit.action);
        let Some(Wave(part)) = held.or(self.hover) else {
            return None;
        };
        if let Some(g) = self.wave.grab {
            return Some(match g {
                Grab::Knob(_) => Level,
                Grab::Point(_) | Grab::Slide(..) => Move,
                Grab::Scrub | Grab::Bar(_) => Hand,
                _ => Resize,
            });
        }
        let near = self.wave.hover.and_then(|t| {
            let s = self.wave_scene().ok()?;
            let f = self.wave.frame(self.wave_area());
            let x = f.x(t);
            Some(match part {
                Part::Markers => {
                    self.wave.touch(&f, &s.w, x).is_some()
                        || self.wave.near_onset(&f, &s.w, x).is_some()
                }
                Part::Brace => s
                    .region
                    .is_some_and(|(a, b)| [a, b].iter().any(|e| (f.x(*e) - x).abs() <= REACH)),
                Part::Wave => {
                    let edges = [0., s.c.len as f64];
                    self.wave.lane == Lane::Warp
                        && edges.iter().any(|e| (f.x(*e) - x).abs() <= REACH)
                }
                _ => false,
            })
        });
        Some(match part {
            Part::Knob(_) => Level,
            Part::Ruler | Part::Wave if near != Some(true) => Draw,
            _ if near == Some(true) => Resize,
            Part::Do(_) | Part::Bar => Hand,
            _ => Arrow,
        })
    }

    // ----------------------------------------------------------------- edits

    fn wave_add_marker(&mut self, s: &Scene, t: f64, onset: Option<u64>) -> Result<()> {
        let source = onset.unwrap_or_else(|| s.w.source_at(t).round() as u64);
        let at = s.w.time_of(source as f64).round().max(0.) as u64;
        self.wave_warp(
            Edit::Pin(source, s.c.start + at),
            "Stretching",
            if onset.is_some() {
                "Marker added on the onset   •   Drag it, or Ctrl+arrows"
            } else {
                "Marker added   •   Drag it, or Ctrl+arrows"
            },
        )?;
        self.wave.marker = Some(source);
        self.wave.cursor = at as f64;
        Ok(())
    }
    fn wave_marker_number(&self, source: u64) -> Result<usize> {
        let s = self.wave_scene()?;
        s.w.markers()
            .iter()
            .position(|m| m.0 == source)
            .context("Select a warp marker")
    }
    fn wave_remove_marker(&mut self, source: u64) -> Result<()> {
        let i = self.wave_marker_number(source)?;
        self.wave.marker = None;
        self.wave_warp(
            Edit::Remove(i),
            "Stretching",
            "Marker removed   •   Ctrl+Z to undo",
        )
    }
    fn wave_remove_point(&mut self, s: &Scene, i: usize) -> Result<()> {
        self.wave.point = None;
        match self.wave.lane {
            Lane::Gain => {
                let base = self.now.clone();
                ensure!(i < s.c.level.envelope.len(), "Select a point");
                self.wave_edit(|c| {
                    c.level.envelope.remove(i);
                });
                self.wave_commit(base, "Point removed")
            }
            _ => {
                let mut points = s.w.bend().to_vec();
                ensure!(i < points.len(), "Select a point");
                points.remove(i);
                self.wave_warp(Edit::Bend(points), "Bending", "Point removed")
            }
        }
    }
    fn wave_clear_region(&mut self) -> Result<()> {
        let base = self.now.clone();
        if self.wave_clip().is_some_and(|c| c.brace.is_some()) {
            self.wave_edit(|c| c.brace = None);
            self.wave_commit(base, "Region cleared")?;
        }
        Ok(())
    }
    fn wave_commit(&mut self, base: Revision, done: &str) -> Result<()> {
        self.commit(base);
        self.rebuild()?;
        self.status = said!("{done}   •   Ctrl+Z to undo", done = known(done));
        Ok(())
    }
    /// The range that consolidating covers: the clips selected together, the
    /// marked region, or the whole clip.
    fn wave_range(&self) -> Result<(u64, u64)> {
        let c = self.any_clip()?;
        if let Some((_, a, b)) = self.wave.extent.filter(|e| e.0 == self.now.track) {
            return Ok((a, b));
        }
        let (a, b) = c.brace.unwrap_or((c.offset, c.offset + c.len));
        let place = |f: u64| (c.place(f).max(0) as u64).clamp(c.start, c.end());
        ensure!(place(a) < place(b), "The region is outside the clip");
        Ok((place(a), place(b)))
    }
    fn wave_cut(&self, how: Slices) -> Cut {
        match how {
            Slices::Onsets => Cut::Onsets,
            Slices::Markers => Cut::Markers,
            Slices::Grid => Cut::Grid(self.wave.grid_beats()),
        }
    }
    pub(super) fn wave_slice(&mut self, how: Slices) -> Result<()> {
        self.any_clip()?;
        if how == Slices::Onsets && self.print_first(After::Stays, Tail::Silent, move |a| a.wave_slice(how))? {
            return Ok(());
        }
        let (track, clip, cut) = (self.now.track, self.now.clip, self.wave_cut(how));
        self.wave_submit(Task {
            work: Box::new(move |s, progress| {
                let cuts = s.cuts(track, clip, cut, progress)?;
                let base = s.tracks[track].lane.clips[clip].clone();
                Ok(Box::new(move |r: &mut Revision| {
                    let now = r.session.tracks.get(track);
                    let now = now.and_then(|t| t.lane.clips.get(clip));
                    ensure!(now == Some(&base), "The clip changed meanwhile");
                    r.session.slice(track, clip, &cuts)
                }))
            }),
            doing: "Slicing",
            done: say("Sliced into clips   •   Ctrl+Z to undo").into(),
            shown: None,
            tempo: None,
        })
    }
    pub(super) fn wave_kit(&mut self, how: Slices) -> Result<()> {
        self.wave_kit_as(how, false)
    }
    /// The same on the sampler, where every key plays a part of one sample.
    pub(super) fn wave_kit_as(&mut self, how: Slices, sampler: bool) -> Result<()> {
        self.wave_kit_of(self.wave_cut(how), sampler)
    }
    /// The same, cut wherever is said.
    pub(super) fn wave_kit_of(&mut self, cut: Cut, sampler: bool) -> Result<()> {
        self.any_clip()?;
        if self.print_first(After::Gone, Tail::Silent, move |a| a.wave_kit_of(cut, sampler))? {
            return Ok(());
        }
        ensure!(
            self.now.session.tracks.len() < session::MAX_TRACKS,
            "Track limit reached"
        );
        let (track, clip) = (self.now.track, self.now.clip);
        self.wave_submit(Task {
            work: Box::new(move |s, progress| {
                let mut s = s.clone();
                // Only the marked region, if there is one.
                let c = &mut s.tracks[track].lane.clips[clip];
                if let Some((a, b)) = c.brace {
                    let at = |f: u64| c.place(f).max(0) as u64;
                    if let Some(part) = c.slice(at(a), at(b)) {
                        *c = part;
                    }
                }
                let cuts = s.cuts(track, clip, cut, progress)?;
                let kit = match sampler {
                    true => s.slice_zones(track, clip, &cuts)?,
                    false => s.slice_pads(track, clip, &cuts)?,
                };
                Ok(Box::new(move |r: &mut Revision| {
                    ensure!(
                        r.session.tracks.len() < session::MAX_TRACKS
                            && track < r.session.tracks.len(),
                        "Track limit reached"
                    );
                    r.session.tracks.insert(track + 1, kit);
                    r.session.tracks[track].lane.mute = true;
                    (r.track, r.clip) = (track + 1, 0);
                    Ok(())
                }))
            }),
            doing: if sampler {
                "Making a sampler"
            } else {
                "Making a kit"
            },
            done: if sampler {
                "Sampler with one key per slice added   •   Original muted   •   Ctrl+Z to undo"
            } else {
                "Kit with one pad per slice added   •   Original muted   •   Ctrl+Z to undo"
            }
            .into(),
            shown: None,
            tempo: None,
        })
    }
    /// Make a track of the clip on show while the program goes on, and put it
    /// below.
    pub(super) fn wave_new_track(
        &mut self,
        doing: &'static str,
        make: impl FnOnce(&Session) -> Result<session::Track> + Send + 'static,
    ) -> Result<()> {
        self.any_clip()?;
        let track = self.now.track;
        self.wave_submit(Task {
            work: Box::new(move |s, _| {
                let new = make(s)?;
                Ok(Box::new(move |r: &mut Revision| {
                    let count = r.session.tracks.len();
                    ensure!(
                        count < session::MAX_TRACKS && track < count,
                        "Track limit reached"
                    );
                    r.session.tracks.insert(track + 1, new);
                    (r.track, r.clip) = (track + 1, 0);
                    Ok(())
                }))
            }),
            doing,
            done: say("Synth with a wavetable of this clip added   •   Ctrl+Z to undo").into(),
            shown: None,
            tempo: None,
        })
    }
    pub(super) fn wave_normalize(&mut self, loudness: bool) -> Result<()> {
        self.any_clip()?;
        if self.print_first(After::Stays, Tail::Silent, move |a| a.wave_normalize(loudness))? {
            return Ok(());
        }
        let (track, clip) = (self.now.track, self.now.clip);
        self.wave_submit(Task {
            work: Box::new(move |s, progress| {
                let (loud, target) = if loudness {
                    (Some(TARGET), TARGET)
                } else {
                    (None, 0.)
                };
                let gain = s.normal_gain(track, clip, loud, target, progress)?;
                let base = s.tracks[track].lane.clips[clip].clone();
                Ok(Box::new(move |r: &mut Revision| {
                    let c = r.session.tracks.get_mut(track);
                    let c = c.and_then(|t| t.lane.clips.get_mut(clip));
                    let c = c
                        .filter(|c| **c == base)
                        .context("The clip changed meanwhile")?;
                    c.level.gain = gain;
                    Ok(())
                }))
            }),
            doing: "Measuring",
            done: if loudness {
                told!("Clip gain set for {TARGET} LUFS   •   Ctrl+Z to undo", TARGET)
            } else {
                say("Clip gain set for a 0 dB peak   •   Ctrl+Z to undo").into()
            },
            shown: None,
            tempo: None,
        })
    }
    pub(super) fn wave_consolidate(&mut self) -> Result<()> {
        let (track, range) = (self.now.track, self.wave_range()?);
        if self.wave.extent.is_some_and(|e| e.0 == track) {
            let clips = self.now.session.tracks[track].lane.clips.iter().enumerate();
            let inside = clips.filter(|(_, c)| c.start < range.1 && c.end() > range.0);
            let inside: Vec<usize> = inside.map(|c| c.0).collect();
            if self.now.session.blends(track, &inside) {
                self.bounce_ready()?;
                let inside: Vec<_> = inside.into_iter().map(|j| (track, j)).collect();
                self.join_blends(&inside)?;
                self.wave.extent = None;
                return Ok(());
            }
        }
        // Notes are joined as notes, however they are played.
        let s = &self.now.session;
        let notes = s.tracks[track].takes_notes() && s.joinable(track).is_ok();
        if !notes && self.print_first(After::Stays, Tail::Silent, Self::wave_consolidate)? {
            return Ok(());
        }
        self.wave.extent = None;
        self.wave_submit(Task {
            work: Box::new(move |s, progress| {
                let joined = s.join(track, &Pieces::Range(range.0, range.1), progress)?;
                Ok(Box::new(move |r: &mut Revision| {
                    r.clip = joined.clip;
                    r.session.place_joined(joined)
                }))
            }),
            doing: "Consolidating",
            done: say("Consolidated into one clip   •   Ctrl+Z to undo").into(),
            shown: None,
            tempo: None,
        })
    }
    /// Select every clip from the present one up to another on its track.
    pub(super) fn wave_extend(&mut self, clip: usize) {
        let i = self.now.track;
        let Some(t) = self.now.session.tracks.get(i) else {
            return;
        };
        let (Some(a), Some(b)) = (t.lane.clips.get(self.now.clip), t.lane.clips.get(clip)) else {
            return;
        };
        let (from, to) = match self.wave.extent.filter(|e| e.0 == i) {
            Some((_, from, to)) => (from.min(b.start), to.max(b.end())),
            None => (a.start.min(b.start), a.end().max(b.end())),
        };
        self.wave.extent = Some((i, from, to));
        let inside = |c: &&Audio| c.start < to && c.end() > from;
        let n = t.lane.clips.iter().filter(inside).count();
        self.status = said!("{n} clips selected   •   X consolidates them into one", n);
    }

    /// Add the following clip to the selection.
    pub(super) fn wave_extend_next(&mut self) -> Result<()> {
        let here = self.any_clip()?.end();
        let clips = &self.now.session.tracks[self.now.track].lane.clips;
        let extent = self.wave.extent.filter(|e| e.0 == self.now.track);
        let from = extent.map_or(here, |e| e.2);
        let next = (0..clips.len())
            .filter(|i| clips[*i].end() > from)
            .min_by_key(|i| clips[*i].start)
            .context("No later clip on this track")?;
        self.wave_extend(next);
        Ok(())
    }
    /// Split a clip at a timeline frame and stretch both sides so that the cut
    /// moves to another. The outer ends stay.
    pub(super) fn wave_cut_and_warp(&mut self, from: u64, to: u64) -> Result<()> {
        self.any_clip()?;
        if self.print_first(After::Stays, Tail::None, move |a| a.wave_cut_and_warp(from, to))? {
            return Ok(());
        }
        let (track, clip) = (self.now.track, self.now.clip);
        self.wave_submit(Task {
            work: Box::new(move |s, _| {
                let mut new = s.clone();
                new.warp(track, clip, from, to)?;
                let (base, next) = (s.tracks[track].clone(), new.tracks[track].clone());
                Ok(Box::new(move |r: &mut Revision| {
                    let now = r.session.tracks.get_mut(track);
                    let now = now.filter(|t| {
                        t.lane.clips == base.lane.clips && t.same_audio(&base)
                    });
                    let now = now.context("The clip changed meanwhile")?;
                    now.take_sound(next);
                    Ok(())
                }))
            }),
            doing: "Stretching",
            done: say("Anchor moved   •   Ctrl+Z to undo").into(),
            shown: None,
            tempo: None,
        })
    }

    // ------------------------------------------------------------------ keys

    /// Why a key cannot do anything now, as the palette tells it.
    pub(super) fn wave_refusal(&self, k: Key) -> Option<&'static str> {
        if !k.views() {
            let live = self.live.running.then_some(commands::LIVE);
            let why = live.or_else(|| self.capturing().then_some(commands::TAKING));
            if why.is_some() {
                return why;
            }
        }
        if self.wave_clip().is_none() {
            return Some(match self.notes_here() {
                true => "This clip has notes. Give keys to events bounces them first",
                false => "Select an audio clip first",
            });
        }
        if k == Key::Escape {
            return None;
        }
        let Ok(s) = self.wave_scene() else {
            return Some("Trim the clip back, or reset its stretch on F3");
        };
        let warp = self.wave.lane == Lane::Warp;
        let markers = s.w.markers().len();
        let points = self.wave.points(&s.c, &s.w).len();
        let picked = if warp {
            self.wave.marker.is_some()
        } else {
            self.wave.point.is_some_and(|i| i < points)
        };
        let full = self.now.session.tracks.len() >= session::MAX_TRACKS;
        match k {
            Key::Pick(_) if warp && markers == 0 => Some("There are no warp markers yet"),
            Key::Pick(_) if !warp && points == 0 => Some("There are no points yet"),
            Key::Onset(_) if self.wave.onsets(&s.w).is_empty() => Some("No onsets were found"),
            Key::Level(..) if warp => Some("Edit the gain or pitch envelope first"),
            Key::Remove | Key::Nudge(..) | Key::Level(..) if !picked => {
                Some("Select a marker or point first")
            }
            Key::Add if warp => {
                let t = self.wave.cursor;
                let near = |o: &u64| (s.w.time_of(*o as f64) - t).abs() <= 1.;
                let onset = self.wave.onsets(&s.w).into_iter().find(near);
                let source = onset.unwrap_or_else(|| s.w.source_at(t).round() as u64);
                let at = s.w.time_of(source as f64).round().max(0.) as u64;
                let edit = Edit::Pin(source, s.c.start + at);
                let new = s.w.preview(&edit, s.c.start, &self.now.session);
                new.is_err()
                    .then_some("Move the cursor inside the clip, away from other markers")
            }
            Key::Option(_) if stretch::Setting::main(s.w.style().mode).is_none() => {
                Some(stretch::NO_OPTION)
            }
            Key::Slice(Slices::Markers) | Key::Kit(Slices::Markers) if markers == 0 => {
                Some("There are no warp markers yet")
            }
            Key::Kit(_) if full => Some("Track limit reached"),
            Key::Slice(how) if !self.wave_cuts(&s, how, None) => Some("Nowhere to cut this clip"),
            Key::Kit(how) if !self.wave_cuts(&s, how, s.region) => {
                Some("Nowhere to cut this clip or region")
            }
            Key::Crop if s.region.is_none() => Some("Mark a region first"),
            Key::Next => {
                let end = match self.wave.extent.filter(|e| e.0 == self.now.track) {
                    Some(e) => e.2,
                    None => s.c.end(),
                };
                let clips = &self.now.session.tracks[self.now.track].lane.clips;
                let later = clips.iter().any(|c| c.end() > end);
                (!later).then_some("There is no later clip")
            }
            _ => None,
        }
    }
    /// Whether a clip, or its region, would come apart. Onsets that nobody has
    /// listened for yet get the benefit of the doubt.
    fn wave_cuts(&self, s: &Scene, how: Slices, region: Option<(f64, f64)>) -> bool {
        const NEAR: f64 = RATE as f64 / 100.;
        let (a, b) = region.unwrap_or((0., s.c.len as f64));
        let inside = |t: f64| a + NEAR <= t && t + NEAR <= b;
        match how {
            Slices::Onsets if !self.wave.listened() => true,
            Slices::Onsets => {
                let all = self.wave.onsets(&s.w);
                all.iter().any(|o| inside(s.w.time_of(*o as f64)))
            }
            Slices::Markers => s.w.markers().iter().any(|m| inside(m.1 as f64)),
            Slices::Grid => {
                let beats = self.wave.grid_beats();
                let from = s.c.start as f64 + a;
                let step = self.now.session.stretch_of(from as u64, beats);
                let line = self.now.session.grid_line(from, beats) as f64 - s.c.start as f64;
                [line, line + step].into_iter().any(inside)
            }
        }
    }
    /// Run a command from a button, as one complete edit.
    pub(super) fn wave_command(&mut self, k: Key) -> Result<()> {
        self.wave_step(k)?;
        self.wave_key_up()
    }
    /// A key went down. Steps repeated while it is held form one edit, which
    /// ends in `wave_key_up`.
    pub fn wave_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        match k {
            // Without points to move, up and down browse tracks as elsewhere.
            Key::Level(d, _) if self.wave.lane == Lane::Warp => {
                self.action(if d > 0 { ScrollUp } else { ScrollDown })
            }
            k => self.wave_step(k),
        }
    }
    pub fn wave_key_up(&mut self) -> Result<()> {
        let held = |d: &Drag| d.hit.action == Wave(Part::Keyboard);
        if self.drag.as_ref().is_some_and(held) {
            self.release()?;
        }
        Ok(())
    }
    fn wave_step(&mut self, k: Key) -> Result<()> {
        if !k.views() {
            ensure!(!self.live.running, "Stop the performance before editing");
            ensure!(
                !self.recording() && !self.midi_recording(),
                "Stop recording first"
            );
        }
        let held = |d: &Drag| d.hit.action == Wave(Part::Keyboard);
        if k == Key::Escape {
            return self.wave_escape();
        }
        // The pointer owns the clip until its drag ends.
        if self.drag.as_ref().is_some_and(|d| !held(d)) {
            return Ok(());
        }
        // Another kind of change is another edit, even with Ctrl still down.
        if !k.held() || self.wave.held.is_some_and(|h| !h.continues(k)) {
            self.wave_key_up()?;
        }
        self.wave.held = k.held().then_some(k);
        let mut s = self.wave_scene()?;
        if let Some((w, _)) = &self.wave.draft {
            s.w = w.clone();
        }
        let len = s.w.len() as f64;
        if k.held() && self.drag.is_none() {
            self.drag = Some(Drag {
                hit: Hit {
                    action: Wave(Part::Keyboard),
                    x: 0.,
                    y: 0.,
                    w: 0.,
                    h: 0.,
                },
                x: 0.,
                y: 0.,
                base: self.now.clone(),
                changed: true,
            });
        }
        let result = self.wave_do(k, &s, len);
        if result.is_err() && k.held() && self.wave.draft.is_none() {
            self.drag = None;
        }
        result
    }
    fn wave_escape(&mut self) -> Result<()> {
        self.wave.anchor = None;
        if let Some(d) = self.drag.take() {
            if matches!(d.hit.action, Wave(_)) {
                self.now = d.base;
                self.wave.draft = None;
                self.wave.grab = None;
                self.status = say("Cancelled. Nothing changed").into();
                return Ok(());
            }
            self.drag = Some(d);
            return Ok(());
        }
        if self.wave_cancel() {
            self.status = say("Cancelled. Nothing changed").into();
        } else if self.wave.help {
            self.wave.help = false;
        } else if self.wave.extent.take().is_some() {
            self.status = say("One clip selected").into();
        } else if self.wave.marker.take().is_some() || self.wave.point.take().is_some() {
            self.status = say("Nothing selected").into();
        } else {
            self.wave_clear_region()?;
        }
        Ok(())
    }
    /// The next grid line from a clip time, or some pixels on without a grid.
    fn wave_line(&self, c: &Audio, t: f64, d: i8) -> f64 {
        if !self.snap {
            return t + d as f64 * self.wave.span / 200.;
        }
        let s = &self.now.session;
        let beats = self.wave.grid_beats();
        let at = c.start as f64 + t;
        let step = s.stretch_of(at.max(0.) as u64, beats);
        let near = s.grid_line(at, beats) as f64;
        let next = if (near - at) * d as f64 > 0.5 {
            near
        } else {
            s.grid_line((near + d as f64 * step).max(0.), beats) as f64
        };
        next - c.start as f64
    }
    fn wave_do(&mut self, k: Key, s: &Scene, len: f64) -> Result<()> {
        match k {
            Key::Cursor(d) | Key::Extend(d) => {
                let from = self.wave.cursor;
                let to = self.wave_line(&s.c, from, d).clamp(0., len);
                self.wave.cursor = to;
                self.wave.reveal(to, s.limits);
                if k == Key::Cursor(d) {
                    self.wave.anchor = None;
                    self.status = self.wave_says(s).into();
                } else {
                    let anchor = *self.wave.anchor.get_or_insert(from);
                    self.wave_region(&s.c, anchor, to);
                    let len = (to - anchor).abs() / RATE as f64;
                    self.status = said!("Region {len:.3} s", len);
                }
            }
            Key::Edge(end) => {
                self.wave.anchor = None;
                self.wave.cursor = if end { len } else { 0. };
                self.wave.reveal(self.wave.cursor, s.limits);
            }
            Key::Pick(d) => {
                let step = |n: usize, now: Option<usize>| -> usize {
                    match now {
                        Some(i) => (i as i64 + d as i64).rem_euclid(n as i64) as usize,
                        None if d > 0 => 0,
                        None => n - 1,
                    }
                };
                if self.wave.lane == Lane::Warp {
                    let all = s.w.markers();
                    ensure!(!all.is_empty(), "No warp markers. Enter adds one");
                    let now = self
                        .wave
                        .marker
                        .and_then(|m| all.iter().position(|a| a.0 == m));
                    let i = step(all.len(), now);
                    self.wave.marker = Some(all[i].0);
                    self.wave.cursor = all[i].1 as f64;
                    self.status = said!("Marker {number} of {all}", number = i + 1, all = all.len());
                } else {
                    let all = self.wave.points(&s.c, &s.w);
                    ensure!(!all.is_empty(), "No points. Enter adds one");
                    let i = step(all.len(), self.wave.point.filter(|i| *i < all.len()));
                    self.wave.point = Some(i);
                    self.wave.cursor = all[i].0.clamp(0., len);
                    self.status = said!("Point {number} of {all}", number = i + 1, all = all.len());
                }
                self.wave.reveal(self.wave.cursor, s.limits);
            }
            Key::Onset(d) => {
                let all: Vec<f64> = self
                    .wave
                    .onsets(&s.w)
                    .iter()
                    .map(|o| s.w.time_of(*o as f64).round())
                    .collect();
                ensure!(!all.is_empty(), "No onsets. Raise the sensitivity");
                let at = self.wave.cursor;
                let i = if d > 0 {
                    all.iter().position(|t| *t > at + 0.5).unwrap_or(0)
                } else {
                    let before = all.iter().rposition(|t| *t < at - 0.5);
                    before.unwrap_or(all.len() - 1)
                };
                self.wave.cursor = all[i].clamp(0., len);
                self.wave.anchor = None;
                self.wave.reveal(all[i], s.limits);
                self.status = said!("Onset {number} of {all}", number = i + 1, all = all.len());
            }
            Key::Add => {
                let t = self.wave.cursor;
                if self.wave.lane == Lane::Warp {
                    // The cursor sits on whole frames, an onset may not.
                    let near = |o: &u64| (s.w.time_of(*o as f64) - t).abs() <= 1.;
                    let onset = self.wave.onsets(&s.w).into_iter().find(near);
                    return self.wave_add_marker(s, t, onset);
                }
                let points = self.wave.points(&s.c, &s.w);
                let before = points.partition_point(|p| p.0 <= t);
                let v = match (before.checked_sub(1).map(|i| points[i]), points.get(before)) {
                    (Some(a), Some(b)) => {
                        a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0).max(1.)) as f32
                    }
                    (Some(a), None) => a.1,
                    (None, Some(b)) => b.1,
                    _ if self.wave.lane == Lane::Gain => 1.,
                    _ => 0.,
                };
                let base = self.now.clone();
                let i = self.wave_point(s, None, t, v)?;
                self.wave.point = Some(i);
                if let Some((_, edit)) = self.wave.draft.take() {
                    return self.wave_warp(edit, "Bending", "Point added");
                }
                self.wave_commit(base, "Point added")?;
            }
            Key::Remove => {
                if self.wave.lane == Lane::Warp {
                    let m = self.wave.marker.context("Tab selects a marker first")?;
                    return self.wave_remove_marker(m);
                }
                let i = self.wave.point.context("Tab selects a point first")?;
                self.wave_remove_point(s, i)?;
            }
            Key::Nudge(d, fine) => {
                let step = d as f64 * if fine { 48. } else { 240. };
                if self.wave.lane == Lane::Warp {
                    let m = self.wave.marker.context("Tab selects a marker first")?;
                    let at = (s.w.time_of(m as f64) + step).round().max(0.);
                    let edit = Edit::Pin(m, s.c.start + at as u64);
                    let new = s.w.preview(&edit, s.c.start, &self.now.session)?;
                    self.wave.draft = Some((new, edit));
                    self.wave.cursor = at;
                    self.status = said!("Marker at {at:.3} s", at = at / RATE as f64);
                } else {
                    let i = self.wave.point.context("Tab selects a point first")?;
                    let points = self.wave.points(&s.c, &s.w);
                    let p = *points.get(i).context("Select a point")?;
                    self.wave_point(s, Some(i), p.0 + step, p.1)?;
                    self.wave.cursor = (p.0 + step).clamp(0., len);
                }
            }
            Key::Level(d, fine) => {
                let i = self.wave.point.context("Tab selects a point first")?;
                let points = self.wave.points(&s.c, &s.w);
                let p = *points.get(i).context("Select a point")?;
                let v = if self.wave.lane == Lane::Gain {
                    let db = d as f32 * if fine { 0.1 } else { 1. };
                    let v = p.1.max(0.004) * 10f32.xpowf(db / 20.);
                    if v <= 0.004 {
                        0.
                    } else {
                        v
                    }
                } else {
                    p.1 + d as f32 * if fine { 10. } else { 100. }
                };
                self.wave_point(s, Some(i), p.0, v)?;
                self.status = if self.wave.lane == Lane::Gain {
                    said!("Point {decibels}", decibels = decibels(v))
                } else {
                    said!("Point {number:+.2} semitones", number = v / 100.)
                };
            }
            Key::Knob(knob, d, fine) => {
                let now = self.wave_clip().context("Select an audio clip")?.clone();
                match knob {
                    Knob::Pitch => {
                        let cents = s.w.cents() + d as i32 * if fine { 10 } else { 100 };
                        let edit = Edit::Pitch(cents.clamp(-MAX_CENTS, MAX_CENTS));
                        let new = s.w.preview(&edit, s.c.start, &self.now.session)?;
                        self.wave.draft = Some((new, edit));
                        self.status = said!("Pitch {what:+.2} semitones", what = cents as f32 / 100.);
                    }
                    Knob::Sense => {
                        let by = d as i32 * if fine { 1 } else { 5 };
                        let sense = (s.w.style().sense as i32 + by).clamp(0, 100) as u8;
                        let edit = Edit::Sense(sense);
                        let new = s.w.preview(&edit, s.c.start, &self.now.session)?;
                        let n = self.wave.onsets(&new).len();
                        self.wave.draft = Some((new, edit));
                        self.status = said!("Sensitivity {sense}%   •   {n} onsets", sense, n);
                    }
                    Knob::Strength => {
                        let by = d as i32 * if fine { 1 } else { 10 };
                        self.wave.strength = (self.wave.strength as i32 + by).clamp(0, 100) as u8;
                        self.status = said!("Quantize strength {strength}%", strength = self.wave.strength);
                    }
                    Knob::Gain => {
                        self.wave_knob(knob, &now, d as f32 * if fine { 0.2 } else { 2. })?
                    }
                    Knob::Pan => {
                        self.wave_knob(knob, &now, d as f32 * if fine { 0.5 } else { 2.5 })?
                    }
                }
            }
            Key::Trim(start, d) => {
                let c = self.wave_clip().context("Select an audio clip")?.clone();
                let edge = if start { 0. } else { c.len as f64 };
                let t = self.wave_line(&c, edge, d);
                self.wave_trim(&c, start, t)?;
            }
            Key::Lane(d) => {
                let all = [Lane::Warp, Lane::Gain, Lane::Pitch];
                let i = all.iter().position(|l| *l == self.wave.lane).unwrap_or(0);
                self.wave.lane = all[(i as i32 + d as i32).rem_euclid(3) as usize];
                self.wave.point = None;
                self.status = match self.wave.lane {
                    Lane::Warp => INTRO,
                    Lane::Gain => "Gain envelope   •   Click adds a point, right-click removes it",
                    Lane::Pitch => {
                        "Pitch envelope   •   Click adds a point, right-click removes it"
                    }
                }
                .into();
            }
            Key::Mode(d) => {
                let mode = s.w.style().mode.step(d as i32);
                let says = told!("{mode}   •   {about}", mode = mode.name(), about = mode.about());
                self.wave_warp(Edit::Mode(mode), "Stretching", says)?;
            }
            Key::Option(d) => {
                let (edit, says) = stretch::option_edit(&s.w, d.into())?;
                self.wave_warp(edit, "Stretching", says)?;
            }
            Key::Grid(d) => {
                self.wave.grid_step(i32::from(d));
                self.snap_follow((self.wave.grid_beats() * session::PPQ as f64).round() as u32);
                self.status = said!("Grid {grid_name}", grid_name = self.wave.grid_name());
            }
            Key::Quantize => {
                let (grid, strength) = (self.wave.grid_beats(), self.wave.strength);
                self.wave_warp(
                    Edit::Quantize { grid, strength },
                    "Quantizing",
                    told!(
                        "Onsets moved {strength}% of the way to {grid_name}   •   Ctrl+Z to undo",
                        strength,
                        grid_name = self.wave.grid_name()
                    ),
                )?;
            }
            Key::Follow => {
                let bpm = self.wave.tempo().map(|t| told!(" from {bpm:.1} BPM", bpm = t.bpm));
                self.wave_warp(
                    Edit::Follow,
                    "Following the tempo",
                    told!(
                        "Fitted to the project tempo{bpm}   •   Ctrl+Z to undo",
                        bpm = bpm.unwrap_or_default()
                    ),
                )?;
            }
            Key::Fit => {
                let beats = match (s.w.beats(), self.wave.tempo()) {
                    (Some(b), _) => b,
                    (_, Some(t)) => s.w.source_len() as f64 * t.bpm / (60. * RATE as f64),
                    _ => {
                        let (from, s) = (s.c.start, &self.now.session);
                        s.quarters(from, from + len as u64).round().max(1.)
                    }
                };
                let says = told!("{beats:.2} beats at the project tempo   •   Ctrl+Z to undo", beats);
                self.wave_warp(Edit::Fit(beats), "Fitting", says)?;
            }
            Key::Slice(how) => self.wave_slice(how)?,
            Key::Kit(how) => self.wave_kit(how)?,
            Key::Reverse => {
                let says = if s.w.reversed() {
                    "Plays forwards"
                } else {
                    "Reversed   •   The source is kept"
                };
                self.wave.marker = None;
                self.wave_warp(Edit::Reverse, "Reversing", says)?;
            }
            Key::Normalize(loud) => self.wave_normalize(loud)?,
            Key::Loop => {
                self.wave.looping ^= true;
                if self.wave.looping {
                    self.looping = true;
                }
                self.rebuild()?;
                self.status = match (self.wave.looping, s.region.is_some()) {
                    (true, true) => "Playback repeats the region",
                    (true, false) => "Playback repeats the clip",
                    _ => "Playback runs through the arrangement",
                }
                .into();
            }
            Key::Locate => {
                let at = s.c.start + self.wave.cursor.min(len - 1.).max(0.) as u64;
                self.finish_write();
                let playing = self.play.is_some();
                if playing {
                    self.pause()?;
                }
                self.cursor = at.min(self.now.session.end());
                if playing {
                    self.start_playing()?;
                }
                self.status = say("Playhead at the cursor").into();
            }
            Key::Consolidate => self.wave_consolidate()?,
            Key::Crop => {
                let (a, b) = s.c.brace.context("Mark a region first")?;
                let at = |f: u64| s.c.place(f).max(0) as u64;
                let mut new = s.c.slice(at(a), at(b)).context("Mark a region first")?;
                new.brace = None;
                let base = self.now.clone();
                self.wave_edit(|c| *c = new);
                self.wave.whole = true;
                self.wave_commit(base, "Cropped to the region")?;
            }
            Key::Next => self.wave_extend_next()?,
            Key::Zoom(d) => {
                self.view_keep(tools::Editor::Audio, true);
                let at = if (self.wave.start..self.wave.start + self.wave.span)
                    .contains(&self.wave.cursor)
                {
                    self.wave.cursor
                } else {
                    self.wave.start + self.wave.span / 2.
                };
                self.wave.zoom(0.6f64.powi(d as i32), at, s.limits);
            }
            Key::Scroll(d) => {
                self.wave.whole = false;
                self.wave.start += self.wave.span * d as f64 / 3.;
                self.wave.clamp(s.limits);
            }
            Key::Whole => {
                self.view_keep(tools::Editor::Audio, false);
                self.wave.whole = true;
            }
            Key::Help => self.wave.help ^= true,
            Key::Escape => {}
        }
        Ok(())
    }
    fn wave_says(&self, s: &Scene) -> String {
        let t = self.wave.cursor;
        told!(
            "{number:.3} s in the clip   •   {what:.3} s in the source",
            number = t / RATE as f64,
            what = s.w.media_frame(s.w.source_at(t)) / RATE as f64
        )
    }
}
pub fn pan_name(p: f32) -> String {
    match (p * 100.).round() as i32 {
        0 => "C".into(),
        n if n < 0 => told!("{what} L", what = -n),
        n => told!("{n} R", n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{create, level::Fade};

    /// Eight seconds with a hit every half second, as the only track.
    fn studio() -> Result<Studio> {
        let track = create("Hits".into(), |w| {
            for i in 0..384_000u64 {
                let t = (i % 24_000) as f32 / RATE as f32;
                let hz = 180. + 40. * (i / 24_000 % 4) as f32;
                let x = (std::f32::consts::TAU * hz * t).sin() * (-9. * t).exp() * 0.7;
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })?;
        let session = Session {
            tracks: vec![track],
            ..Session::default()
        };
        let mut a = Studio::from_session(session, "Test".into());
        a.action(Action::Tab(Tab::Notes))?;
        settle(&mut a)?;
        Ok(a)
    }
    /// Let background work finish, and lay out the editor 1000 pixels wide.
    fn settle(a: &mut Studio) -> Result<()> {
        for _ in 0..20_000 {
            a.tick()?;
            if !a.wave_active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!a.wave_active());
        a.tick()?;
        let at = |part, y, h| Hit {
            action: Wave(part),
            x: 100.,
            y,
            w: 1000.,
            h,
        };
        a.hits = vec![
            at(Part::Ruler, 0., 18.),
            at(Part::Markers, 18., 13.),
            at(Part::Brace, 31., 9.),
            at(Part::Wave, 40., 200.),
            at(Part::Bar, 243., 9.),
            Hit {
                action: Wave(Part::Knob(Knob::Gain)),
                x: 1200.,
                y: 0.,
                w: 100.,
                h: 20.,
            },
        ];
        Ok(())
    }
    fn audio(a: &Studio) -> Audio {
        a.now.session.tracks[a.now.track].lane.clips[a.now.clip].clone()
    }
    fn map(a: &Studio) -> Warp {
        Warp::of(&audio(a)).unwrap()
    }
    fn x(a: &Studio, t: f64) -> f32 {
        a.wave.frame(a.wave_area()).x(t)
    }
    fn drag(a: &mut Studio, from: (f32, f32), to: (f32, f32)) -> Result<()> {
        a.press(from.0, from.1)?;
        a.motion((from.0 + to.0) / 2., (from.1 + to.1) / 2.);
        a.motion(to.0, to.1);
        a.release()?;
        settle(a)
    }
    fn double(a: &mut Studio, x: f32, y: f32) -> Result<()> {
        a.press(x, y)?;
        a.release()?;
        a.wave_clicks(2);
        a.press(x, y)?;
        a.release()?;
        settle(a)
    }
    fn tap(a: &mut Studio, k: Key) -> Result<()> {
        a.wave_key(k, false)?;
        a.wave_key_up()?;
        settle(a)
    }
    fn undo_all(a: &mut Studio) -> Result<()> {
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        settle(a)
    }

    #[test]
    fn markers_by_pointer_and_by_keys_are_the_same_edits() -> Result<()> {
        let mut a = studio()?;
        assert!(a.wave_ready() && !a.roll_ready());
        assert_eq!(a.status, INTRO);
        let original = audio(&a);
        let onsets = a.wave.onsets(&map(&a));
        // One for every hit but the first, which begins with the clip.
        assert!((15..=16).contains(&onsets.len()), "{onsets:?}");
        // A double-click near a hit marks the hit itself.
        let (near, y) = (x(&a, 96_000.) + 3., 24.);
        double(&mut a, near, y)?;
        assert_eq!(a.undo.len(), 1);
        let (source, _) = map(&a).markers()[0];
        assert!(source.abs_diff(96_000) < 60 && onsets.contains(&source));
        assert_eq!(a.wave.marker, Some(source));
        // Dragged, it stops on the grid of sixteenths. One step to undo.
        let from = x(&a, map(&a).markers()[0].1 as f64);
        let to = x(&a, 102_300.);
        drag(&mut a, (from, y), (to, y))?;
        assert_eq!(a.undo.len(), 2);
        assert_eq!(map(&a).markers(), [(source, 102_000)]);
        assert_eq!((audio(&a).start, audio(&a).len), (0, 384_000));
        // Shift ignores the grid.
        a.modifiers(true, false, false);
        let (from, to) = (x(&a, 102_000.), x(&a, 100_300.));
        drag(&mut a, (from, y), (to, y))?;
        a.modifiers(false, false, false);
        assert!(map(&a).markers()[0].1.abs_diff(100_300) <= 2);
        // Right-click removes it.
        let at = x(&a, 100_300.);
        a.secondary(at, y)?;
        settle(&mut a)?;
        assert!(map(&a).markers().is_empty() && a.undo.len() == 4);
        undo_all(&mut a)?;
        assert_eq!(audio(&a), original);

        // The same with keys: go to an onset, mark it, move it, remove it.
        tap(&mut a, Key::Edge(false))?;
        if onsets[0] < 100 {
            tap(&mut a, Key::Onset(1))?;
        }
        for _ in 0..4 {
            tap(&mut a, Key::Onset(1))?;
        }
        tap(&mut a, Key::Add)?;
        assert_eq!(map(&a).markers()[0].0, source);
        let before = map(&a).markers()[0].1;
        // Held down, it is one step however often it repeats.
        a.wave_key(Key::Nudge(1, false), false)?;
        for _ in 0..4 {
            a.wave_key(Key::Nudge(1, false), true)?;
        }
        a.wave_key(Key::Nudge(1, true), false)?;
        assert_eq!(map(&a).markers()[0].1, before);
        a.wave_key_up()?;
        settle(&mut a)?;
        assert_eq!(map(&a).markers()[0].1, before + 5 * 240 + 48);
        assert_eq!(a.undo.len(), 2);
        a.wave.marker = None;
        tap(&mut a, Key::Pick(1))?;
        assert_eq!(a.wave.marker, Some(source));
        // Another kind of step in the same breath is an edit of its own.
        let at = map(&a).markers()[0].1;
        a.wave_key(Key::Nudge(-1, false), false)?;
        a.wave_key(Key::Knob(Knob::Pitch, 2, false), false)?;
        a.wave_key_up()?;
        settle(&mut a)?;
        assert_eq!((map(&a).markers()[0].1, map(&a).cents()), (at - 240, 200));
        assert_eq!(a.undo.len(), 4);
        a.action(Undo)?;
        a.action(Undo)?;
        tap(&mut a, Key::Remove)?;
        assert!(map(&a).markers().is_empty() && a.undo.len() == 3);
        assert!(a.wave_key(Key::Remove, false).is_err());
        // An escape in the middle of a drag leaves everything as it was.
        let from = x(&a, 48_000.);
        a.press(from, y)?;
        a.motion(from + 30., y);
        assert!(a.wave.drafted(&audio(&a)).is_some());
        a.wave_key(Key::Escape, false)?;
        assert!(a.wave.drafted(&audio(&a)).is_none() && a.drag.is_none() && a.undo.len() == 3);
        Ok(())
    }

    #[test]
    fn regions_trims_and_loops_by_pointer_and_keys() -> Result<()> {
        let mut a = studio()?;
        let y = 150.;
        let (from, to) = (x(&a, 48_300.), x(&a, 95_500.));
        drag(&mut a, (from, y), (to, y))?;
        assert_eq!(audio(&a).brace, Some((48_000, 96_000)));
        assert_eq!(a.undo.len(), 1);
        // Its end, then the whole of it.
        let (from, to) = (x(&a, 96_000.), x(&a, 120_000.));
        drag(&mut a, (from, 35.), (to, 35.))?;
        assert_eq!(audio(&a).brace, Some((48_000, 120_000)));
        let (from, to) = (x(&a, 60_000.), x(&a, 84_000.));
        drag(&mut a, (from, 35.), (to, 35.))?;
        assert_eq!(audio(&a).brace, Some((72_000, 144_000)));
        assert_eq!(a.wave_cycle(), None);
        tap(&mut a, Key::Loop)?;
        assert_eq!(a.now.session.cycle, Some((72_000, 144_000)));
        assert_eq!(a.now.session.cycle_range(), (72_000, 144_000));
        // Undo brings the earlier region, and playback follows it.
        a.action(Undo)?;
        assert_eq!(a.now.session.cycle, Some((48_000, 120_000)));
        a.secondary(from, 35.)?;
        assert_eq!(audio(&a).brace, None);
        assert_eq!(a.now.session.cycle, Some((0, 384_000)));
        tap(&mut a, Key::Loop)?;
        assert_eq!(a.now.session.cycle, None);
        // With keys: from the cursor, one undo step for each held key.
        undo_all(&mut a)?;
        tap(&mut a, Key::Edge(false))?;
        for _ in 0..4 {
            tap(&mut a, Key::Cursor(1))?;
        }
        assert_eq!(a.wave.cursor, 24_000.);
        a.wave_key(Key::Extend(1), false)?;
        for _ in 0..7 {
            a.wave_key(Key::Extend(1), true)?;
        }
        a.wave_key_up()?;
        assert_eq!(audio(&a).brace, Some((24_000, 72_000)));
        assert_eq!(a.undo.len(), 1);
        // Trimming the edges on the waveform and with keys.
        let (from, to) = (x(&a, 384_000.), x(&a, 288_000.));
        drag(&mut a, (from, y), (to, y))?;
        assert_eq!(audio(&a).len, 288_000);
        tap(&mut a, Key::Trim(false, -1))?;
        assert_eq!(audio(&a).len, 282_000);
        tap(&mut a, Key::Trim(true, 1))?;
        let c = audio(&a);
        assert_eq!((c.start, c.offset, c.len), (6000, 6000, 276_000));
        assert_eq!(a.undo.len(), 4);
        // The region stays on its sound and crops to it.
        tap(&mut a, Key::Crop)?;
        let c = audio(&a);
        assert_eq!(
            (c.start, c.offset, c.len, c.brace),
            (24_000, 24_000, 48_000, None)
        );
        undo_all(&mut a)?;
        assert_eq!(audio(&a).len, 384_000);
        Ok(())
    }

    #[test]
    fn envelopes_and_values_by_pointer_and_keys() -> Result<()> {
        let mut a = studio()?;
        let top = |lane, v| 40. + 200. * (1. - height(lane, v));
        tap(&mut a, Key::Lane(1))?;
        assert_eq!(a.wave.lane, Lane::Gain);
        // Click and drag in one go adds one point, in one step.
        let (from, to) = (x(&a, 48_000.), x(&a, 96_000.));
        drag(
            &mut a,
            (from, top(Lane::Gain, 1.)),
            (to, top(Lane::Gain, 0.25)),
        )?;
        let e = audio(&a).level.envelope;
        assert!(e.len() == 1 && e[0].0 == 96_000 && (e[0].1 - 0.25).abs() < 0.01);
        assert_eq!(a.undo.len(), 1);
        a.wave.cursor = 192_000.;
        tap(&mut a, Key::Add)?;
        tap(&mut a, Key::Level(1, false))?;
        tap(&mut a, Key::Nudge(1, false))?;
        let e = audio(&a).level.envelope;
        assert_eq!((e.len(), e[1].0), (2, 192_240));
        assert!((e[1].1 / e[0].1 - 10f32.powf(0.05)).abs() < 0.01);
        // A point cannot pass its neighbour.
        let (from, y) = (x(&a, 192_240.), top(Lane::Gain, e[1].1));
        let to = x(&a, 24_000.);
        drag(&mut a, (from, y), (to, y))?;
        assert_eq!(audio(&a).level.envelope[1].0, 96_001);
        let n = a.undo.len();
        let at = x(&a, 96_000.);
        a.secondary(at, top(Lane::Gain, 0.25))?;
        assert_eq!(audio(&a).level.envelope.len(), 1);
        assert_eq!(a.undo.len(), n + 1);

        // Pitch, drawn on the same clip.
        tap(&mut a, Key::Lane(1))?;
        for (t, cents) in [(0., 0.), (192_000., 700.)] {
            let (at, y) = (x(&a, t), top(Lane::Pitch, cents) + 0.4);
            a.press(at, y)?;
            a.release()?;
            settle(&mut a)?;
        }
        assert_eq!(map(&a).bend(), [(0, 0), (192_000, 700)]);
        assert_eq!(a.undo.len(), n + 3);
        a.wave.point = Some(1);
        tap(&mut a, Key::Level(-1, false))?;
        assert_eq!(map(&a).bend()[1].1, 600);
        tap(&mut a, Key::Remove)?;
        assert_eq!(map(&a).bend(), [(0, 0)]);

        // Values beside the waveform.
        let n = a.undo.len();
        drag(&mut a, (1250., 10.), (1250., -14.))?;
        assert!((audio(&a).level.gain - 10f32.powf(3. / 20.)).abs() < 1e-3);
        assert_eq!(a.undo.len(), n + 1);
        tap(&mut a, Key::Knob(Knob::Gain, -1, false))?;
        assert!((audio(&a).level.gain - 10f32.powf(2. / 20.)).abs() < 1e-3);
        tap(&mut a, Key::Knob(Knob::Pan, -1, false))?;
        assert_eq!(audio(&a).level.pan, -0.05);
        tap(&mut a, Key::Knob(Knob::Pitch, 1, false))?;
        tap(&mut a, Key::Knob(Knob::Pitch, 1, true))?;
        assert_eq!(map(&a).cents(), 110);
        assert_eq!(a.undo.len(), n + 5);
        tap(&mut a, Key::Normalize(false))?;
        let peak = a
            .now
            .session
            .normal_gain(0, 0, None, 0., &Progress::default())?;
        assert_eq!(audio(&a).level.gain, peak);
        undo_all(&mut a)?;
        assert_eq!(audio(&a).level, Default::default());
        Ok(())
    }

    #[test]
    fn long_edits_run_behind_the_window_queue_and_cancel() -> Result<()> {
        let mut a = studio()?;
        a.wave.patience = Duration::ZERO;
        let original = audio(&a);
        a.wave_warp(Edit::Length(480_000), "Stretching", "One")?;
        assert!(a.wave_active() && a.animating());
        // The new map shows at once. The clip changes once it can be heard.
        assert_eq!(a.wave.map(&original).unwrap().len(), 480_000);
        assert_eq!(audio(&a), original);
        // Another edit builds on it, each its own step.
        a.wave_warp(Edit::Add(240_000), "Stretching", "Two")?;
        a.wave_warp(Edit::Move(0, 250_000), "Stretching", "Three")?;
        for _ in 0..20_000 {
            // What is shown never falls back on the way.
            let map = a.wave.map(&audio(&a)).unwrap();
            assert_eq!(map.markers(), [(192_000, 250_000)]);
            a.tick()?;
            if !a.wave_active() {
                break;
            }
        }
        settle(&mut a)?;
        assert_eq!(a.undo.len(), 3);
        assert_eq!(map(&a).markers(), [(192_000, 250_000)]);
        assert_eq!(a.status, "Three");
        a.action(Undo)?;
        assert_eq!(map(&a).markers(), [(192_000, 240_000)]);
        // Escape, and undo, drop what is not done yet.
        for how in [Undo, Redo] {
            let (id, steps) = (a.now.id, a.undo.len());
            let redo = a.redo.len();
            a.wave_warp(Edit::Mode(Mode::Grain), "Stretching", "No")?;
            a.wave_warp(Edit::Length(700_000), "Stretching", "No")?;
            a.wave_warp(Edit::Length(900_000), "Stretching", "No")?;
            if how == Undo {
                a.action(Undo)?;
            } else {
                a.wave_key(Key::Escape, false)?;
            }
            settle(&mut a)?;
            assert_eq!((a.now.id, a.undo.len(), a.redo.len()), (id, steps, redo));
            assert!(a.wave.drafted(&audio(&a)).is_none());
        }
        // Another clip is not shown or edited as if the change were its own.
        a.action(Duplicate)?;
        a.now.clip = 0;
        a.wave_warp(Edit::Length(500_000), "Stretching", "First")?;
        a.now.clip = 1;
        let second = audio(&a);
        assert_eq!(a.wave.map(&second).unwrap(), map(&a));
        a.wave_warp(Edit::Add(second.start + 100_000), "Stretching", "Second")?;
        settle(&mut a)?;
        assert_eq!((audio(&a).len, map(&a).markers().len()), (second.len, 2));
        a.now.clip = 0;
        assert_eq!((audio(&a).len, map(&a).markers().len()), (500_000, 1));
        for _ in 0..3 {
            a.action(Undo)?;
        }
        // Mixing goes on meanwhile and is kept.
        a.wave_warp(Edit::Length(700_000), "Stretching", "Four")?;
        a.now.session.tracks[0].lane.volume = 0.3;
        settle(&mut a)?;
        assert_eq!(audio(&a).len, 700_000);
        assert_eq!(a.now.session.tracks[0].lane.volume, 0.3);
        // A clip that moved on is not overwritten.
        a.wave_warp(Edit::Length(500_000), "Stretching", "Five")?;
        a.now.session.tracks[0].lane.clips[0].start = 100;
        let mut failed = false;
        for _ in 0..20_000 {
            failed |= a.tick().is_err();
            if !a.wave_active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(failed && audio(&a).len == 700_000);
        // What cannot work says so without running.
        assert!(a.wave_warp(Edit::Length(10), "Stretching", "Six").is_err());
        assert!(a.wave.running.is_none());
        Ok(())
    }

    #[test]
    fn tempo_steps_add_up_while_audio_follows() -> Result<()> {
        let mut a = studio()?;
        tap(&mut a, Key::Follow)?;
        assert!(map(&a).beats().is_some());
        let steps = a.undo.len();
        a.wave.patience = Duration::ZERO;
        let faster = |s: &mut Session, _: usize, _: usize| {
            s.bpm = Bpm::whole(s.bpm.round() + 1);
            Ok(())
        };
        for _ in 0..5 {
            a.change(faster)?;
        }
        settle(&mut a)?;
        assert_eq!(a.now.session.bpm, 125);
        // Sixteen beats, wherever the steps were interrupted.
        assert!(audio(&a).len.abs_diff(16 * 48_000 * 60 / 125) < 3);
        assert!(a.undo.len() > steps && a.undo.len() <= steps + 5);
        // A change in between starts over from the arrangement as it is.
        let bpm = |a: &Studio| (a.now.session.bpm, a.now.session.tracks[0].lane.mute);
        a.change(faster)?;
        a.action(Mute(0))?;
        a.change(faster)?;
        for _ in 0..20_000 {
            let _ = a.tick();
            if !a.wave_active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(bpm(&a).0 >= 126.into() && bpm(&a).1, "{:?}", bpm(&a));
        while a.undo.len() > steps {
            a.action(Undo)?;
        }
        assert_eq!((a.now.session.bpm, audio(&a).len), (120.into(), 384_000));
        Ok(())
    }

    #[test]
    fn slices_kits_selections_and_fades_in_the_arrangement() -> Result<()> {
        let mut a = studio()?;
        tap(&mut a, Key::Slice(Slices::Onsets))?;
        let clips = |a: &Studio| a.now.session.tracks[0].lane.clips.len();
        assert_eq!((clips(&a), a.undo.len()), (16, 1));
        // Shift and a click select up to another clip. X prints them as one.
        let hit = |action| Hit {
            action,
            x: 0.,
            y: 400.,
            w: 50.,
            h: 50.,
        };
        a.hits.push(hit(Clip(0, 3)));
        a.modifiers(true, false, false);
        a.press(10., 410.)?;
        a.release()?;
        a.modifiers(false, false, false);
        let (_, from, to) = a.wave.extent.context("Nothing selected")?;
        assert_eq!(from, 0);
        assert!(to.abs_diff(96_000) < 60);
        assert_eq!(a.now.clip, 0);
        tap(&mut a, Key::Next)?;
        assert!(a.wave.extent.unwrap().2.abs_diff(120_000) < 60);
        tap(&mut a, Key::Consolidate)?;
        assert_eq!((clips(&a), a.undo.len()), (12, 2));
        assert!(audio(&a).len.abs_diff(120_000) < 60);
        assert_eq!(a.wave.extent, None);
        a.action(Undo)?;
        a.action(Undo)?;
        // A kit on a new track, with the original muted.
        tap(&mut a, Key::Kit(Slices::Grid))?;
        assert_eq!((a.now.session.tracks.len(), a.now.track), (2, 1));
        assert!(a.now.session.tracks[0].lane.mute);
        assert!(!a.wave_shown() && a.roll_ready());
        a.action(Undo)?;
        settle(&mut a)?;
        assert_eq!(a.now.session.tracks.len(), 1);

        // Handles on the clip set its fades, right-click bends them.
        a.span = 384_000;
        a.hits = vec![
            Hit {
                action: Seek,
                x: 0.,
                y: 0.,
                w: 800.,
                h: 20.,
            },
            hit(FadeIn(0, 0)),
        ];
        a.hits[1].w = 12.;
        a.press(6., 410.)?;
        a.motion(56., 410.);
        a.release()?;
        assert_eq!(audio(&a).fade_in, Some((0, 56 * 480)));
        assert_eq!(a.undo.len(), 1);
        a.secondary(6., 410.)?;
        assert_eq!(audio(&a).level.shape, (Fade::Power, Fade::Linear));
        a.press(6., 410.)?;
        a.motion(-60., 410.);
        a.release()?;
        assert_eq!(audio(&a).fade_in, None);
        a.hits[1].action = FadeOut(0, 0);
        a.press(6., 410.)?;
        a.motion(-34., 410.);
        a.release()?;
        assert_eq!(audio(&a).fade_out, Some((384_000 - 46 * 480, 384_000)));
        a.secondary(6., 410.)?;
        assert_eq!(audio(&a).level.shape.1, Fade::Power);
        Ok(())
    }

    #[test]
    fn every_key_is_safe_in_every_state() -> Result<()> {
        let keys = |d: i8| {
            [
                Key::Cursor(d),
                Key::Extend(d),
                Key::Edge(d > 0),
                Key::Pick(d),
                Key::Onset(d),
                Key::Add,
                Key::Nudge(d, d > 0),
                Key::Level(d, d < 0),
                Key::Knob(Knob::Gain, d, false),
                Key::Knob(Knob::Pan, d, false),
                Key::Knob(Knob::Pitch, d, false),
                Key::Knob(Knob::Sense, d, false),
                Key::Knob(Knob::Strength, d, true),
                Key::Trim(d > 0, d),
                Key::Lane(d),
                Key::Mode(d),
                Key::Option(d),
                Key::Grid(d),
                Key::Quantize,
                Key::Follow,
                Key::Fit,
                Key::Reverse,
                Key::Normalize(d > 0),
                Key::Loop,
                Key::Locate,
                Key::Next,
                Key::Zoom(d),
                Key::Scroll(d),
                Key::Whole,
                Key::Help,
                Key::Remove,
                Key::Crop,
                Key::Consolidate,
                Key::Slice(Slices::Markers),
                Key::Slice(Slices::Grid),
                Key::Escape,
            ]
        };
        let dir = tempfile::tempdir()?;
        let mut a = studio()?;
        let mut done = 0;
        for round in 0..6 {
            for k in keys(if round % 2 == 0 { 1 } else { -1 }) {
                // Refusals are fine, broken sessions are not.
                done += usize::from(a.wave_key(k, false).is_ok());
                a.wave_key_up()?;
                settle(&mut a)?;
                assert!(a.wave.span >= CLOSEST && a.wave.start.is_finite());
            }
            let path = dir.path().join(format!("{round}.tcs"));
            a.now.session.save(&path, false)?;
            let again = Session::open(&path)?;
            assert_eq!(again.tracks[0].lane, a.now.session.tracks[0].lane);
        }
        assert!(done > 150, "{done}");
        // Nothing to edit: every key says so and nothing breaks.
        a.now.session.tracks.clear();
        assert!(!a.wave_ready());
        for k in keys(1) {
            let _ = a.wave_key(k, false);
            a.wave_key_up()?;
        }
        // A track with notes keeps its piano roll.
        let mut a = Studio::new(None)?;
        a.action(Action::Tab(Tab::Notes))?;
        a.tick()?;
        assert!(!a.wave_ready() && a.roll_ready());
        a.action(Select(1))?;
        a.tick()?;
        assert!(a.wave_ready() && !a.roll_ready());
        Ok(())
    }

    #[test]
    fn wheel_scroll_bar_and_playhead() -> Result<()> {
        let mut a = studio()?;
        let whole = a.wave.span;
        assert!(a.wave_wheel(600., 100., 0., 1.));
        assert!((a.wave.span / whole - 0.8).abs() < 1e-6);
        // Zooming keeps the time under the pointer.
        let t = a.wave.frame(a.wave_area()).time(600.);
        for _ in 0..6 {
            a.wave_wheel(600., 100., 0., 1.);
        }
        assert!((a.wave.frame(a.wave_area()).time(600.) - t).abs() < 1.);
        let start = a.wave.start;
        a.modifiers(true, false, false);
        a.wave_wheel(600., 100., 0., -1.);
        a.modifiers(false, false, false);
        assert!(a.wave.start > start);
        a.press(100., 246.)?;
        a.motion(1100., 246.);
        a.release()?;
        let end = a.wave.start + a.wave.span;
        assert!(end >= 384_000.);
        assert!(!a.wave_wheel(5., 500., 0., 1.));
        tap(&mut a, Key::Whole)?;
        assert_eq!(a.wave.span, whole);
        // The ruler moves the playhead and never makes an undo step.
        let at = x(&a, 100_000.);
        a.press(at, 5.)?;
        assert_eq!(a.cursor, 102_000);
        a.motion(at + 40., 5.);
        a.release()?;
        assert!(a.cursor > 102_000 && a.undo.is_empty());
        a.wave.cursor = 48_000.;
        tap(&mut a, Key::Locate)?;
        assert_eq!(a.cursor, 48_000);
        Ok(())
    }
}
