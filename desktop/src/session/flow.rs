// SPDX-License-Identifier: GPL-3.0-or-later
//! Music that keeps its beats while the tempo changes.
//!
//! Everything on the timeline is kept in frames. Where a project has one tempo,
//! the notes of a clip lie in its source at that same tempo, and nothing here is
//! needed. Where the tempo changes under a clip of notes, its source runs along
//! the tempo map instead: the clip has a `Flow`, which gives the frame of every
//! tick. One frame of the clip is still one frame of the timeline, so moves,
//! trims, splits, fades and curves work as they do everywhere else.
//!
//! What stays where, when tempo or meter change (see `Session::retimed`):
//! notes, clips, automation, markers and the loop stay on their beats. Audio
//! that follows the tempo is stretched to its beats. All other audio starts on
//! its beat and keeps its length in seconds.
use super::{
    tempo::{at, beat, frame, place, snapped, Meter, Point, QUARTER},
    *,
};
use crate::audio::automation::{self as auto, Curve};

pub const FIRST_TEMPO: &str = "The tempo at the start stays. Change it instead";
pub const LAST_TEMPO: &str = "There is no later tempo to go to";
pub const FIRST_METER: &str = "The meter at the start stays. Change it instead";

const PPQ: f64 = sequence::PPQ as f64;
/// Pace of notes that follow the project beat for beat.
const EVEN: u64 = 1_000_000_000;
fn even() -> u64 {
    EVEN
}
fn is_even(x: &u64) -> bool {
    *x == EVEN
}

/// Writes the changed parts of a comp.
type Write = fn(&mut Track, takes::Place, &[(u64, u64)]) -> Result<()>;

/// How the notes of a clip run along the tempo map. The clip's source frames
/// count from the first tick of its notes, as they do without one.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    /// The place of the first tick in the project, in parts of a quarter note.
    /// It may lie before the start.
    beat: i64,
    /// Quarter notes of the project in one of the notes, in billionths. Other
    /// than one for notes that had a tempo of their own.
    #[serde(default = "even", skip_serializing_if = "is_even")]
    pace: u64,
    #[serde(skip)]
    map: Arc<[Section]>,
    /// Frame of the first tick.
    #[serde(skip)]
    origin: i64,
    /// How the engine counts the frames of the source at a rate of its own. The
    /// map and the first tick stay as the project has them, so that every place
    /// is first the same frame of the project at each rate.
    #[serde(skip)]
    grid: Grid,
}
impl PartialEq for Flow {
    fn eq(&self, x: &Self) -> bool {
        (self.beat, self.pace, self.grid) == (x.beat, x.pace, x.grid)
            && (Arc::ptr_eq(&self.map, &x.map) || self.map == x.map)
    }
}
impl Flow {
    /// Notes that count from the start of the project, beat for beat.
    pub fn along(map: &[Section]) -> Self {
        Self::new(0., EVEN, map.into())
    }
    fn new(zero: f64, pace: u64, map: Arc<[Section]>) -> Self {
        let mut out = Self {
            beat: (zero * QUARTER as f64).round() as i64,
            pace,
            map,
            origin: 0,
            grid: Grid::default(),
        };
        out.settle();
        out
    }
    /// The same for the engine at a rate.
    pub(super) fn cast(&self, rate: Rate) -> Self {
        Self {
            grid: Grid::new(rate, self.origin),
            ..self.clone()
        }
    }
    /// That of notes that come at any time, from the start of the project on.
    /// None at one tempo all along.
    pub(super) fn whole(map: &Arc<[Section]>) -> Option<Self> {
        (!even_map(map)).then(|| Self::new(0., EVEN, map.clone()))
    }
    /// The rate that it counts frames at.
    pub(super) fn rate(&self) -> Rate {
        match self.grid.rate() {
            Rate::FILE => self.map.first().map_or(Rate::FILE, |s| s.rate),
            rate => rate,
        }
    }
    fn settle(&mut self) {
        self.origin = place(&self.map, self.zero()).round() as i64;
    }
    fn zero(&self) -> f64 {
        self.beat as f64 / QUARTER as f64
    }
    /// Quarter notes of the project in one tick.
    fn step(&self) -> f64 {
        self.pace as f64 / EVEN as f64 / PPQ
    }
    /// The same notes so many of their ticks later in the project.
    pub(super) fn later(&self, ticks: f64) -> Self {
        let zero = self.zero() + ticks * self.step();
        let new = Self::new(zero, self.pace, self.map.clone());
        match self.grid.rate() {
            Rate::FILE => new,
            rate => new.cast(rate),
        }
    }
    /// Timeline frame of the first tick, which may lie before the start.
    pub(super) fn origin(&self) -> i64 {
        self.grid.rate().signed(self.origin)
    }
    /// The source frame of a tick.
    pub fn frame(&self, tick: f64) -> u64 {
        let at = place(&self.map, self.zero() + tick * self.step());
        self.grid.to((at.round() as i64 - self.origin).max(0) as u64)
    }
    /// The same between frames, and before the first tick, too.
    pub(super) fn place(&self, tick: f64) -> f64 {
        let at = place(&self.map, self.zero() + tick * self.step()) - self.origin as f64;
        self.grid.place(at)
    }
    /// The tempo map as the notes have it: in source frames from the first tick
    /// on, in their own quarter notes, and with bars of four of them.
    pub(super) fn own(&self) -> Vec<Section> {
        let by = EVEN as f64 / self.pace as f64;
        let zero = self.zero();
        let first = self.map.partition_point(|s| s.beats <= zero).max(1) - 1;
        let origin = self.origin as f64;
        let cut = |s: &Section| {
            // The rest of a ramp is a ramp.
            let beats = s.beats.max(zero);
            let exact = s.frame_at(beats);
            let own = (beats - zero) * by;
            let frame = (exact - origin).max(0.);
            Section {
                beats: own,
                frame: frame.round() as u64,
                end: (s.end as i64 - self.origin).max(0) as u64,
                bpm: Bpm::from(s.speed(exact) * by),
                to: Bpm::from(
                    if s.steady() {
                        s.speed(exact)
                    } else {
                        s.to.f64()
                    } * by,
                ),
                exact: frame,
                span: (s.span - (beats - s.beats)) * by,
                lead: own,
                bar: 1,
                meter: 4,
                under: 4,
                rate: s.rate,
            }
        };
        let mut out: Vec<_> = self.map[first..].iter().map(cut).collect();
        out[0].frame = 0;
        if self.grid.rate() != Rate::FILE {
            out.iter_mut().for_each(|s| s.recount(self.grid));
        }
        out
    }
    /// Quarter notes of the project from the first tick to a source frame.
    pub fn beats(&self, frame: f64) -> f64 {
        beat(&self.map, self.origin as f64 + self.grid.back(frame)) - self.zero()
    }
    /// The same to one of its ticks, with the swing of the notes.
    pub fn beats_to(&self, tick: u32, swing: u8) -> f64 {
        self.tick_of(tick, swing) * self.step()
    }
    /// Where the swing of the notes puts a tick, in ticks.
    pub fn tick_of(&self, tick: u32, swing: u8) -> f64 {
        let (half, by) = (sequence::STEP as f64, swing as f64 / 100.);
        notefx::stretch(tick as f64, half, by)
    }
    /// The tick at a source frame, between ticks.
    pub fn tick(&self, frame: f64) -> f64 {
        self.beats(frame) / self.step()
    }
    /// Tempo of the notes at one of their ticks.
    pub fn speed(&self, tick: f64) -> f64 {
        let b = self.zero() + tick * self.step();
        let s = &self.map[self.map.partition_point(|s| s.beats <= b).max(1) - 1];
        s.speed(s.frame_at(b).max(s.exact)) * EVEN as f64 / self.pace as f64
    }
    /// The slowest and the fastest tempo its notes can come to.
    pub fn range(&self) -> (f64, f64) {
        let all = || self.map.iter().flat_map(|s| [s.bpm.f64(), s.to.f64()]);
        let by = EVEN as f64 / self.pace as f64;
        (
            all().fold(f64::MAX, f64::min) * by,
            all().fold(0., f64::max) * by,
        )
    }
}

/// Source frames of a clip of notes against ticks, without swing.
pub(super) struct Axis<'a> {
    pub(super) scale: f64,
    pub(super) flow: Option<&'a Flow>,
    pub(super) grid: Grid,
}
impl Axis<'_> {
    pub fn of<'a>(seq: Bpm, flow: Option<&'a Flow>) -> Axis<'a> {
        Axis {
            scale: seq.beat() / PPQ,
            flow,
            grid: Grid::default(),
        }
    }
    /// Those of one clip, which may be the engine's.
    pub fn on(seq: Bpm, c: &Clip) -> Axis<'_> {
        Axis {
            grid: c.grid,
            ..Axis::of(seq, c.flow.as_ref())
        }
    }
    pub fn frame(&self, tick: f64) -> u64 {
        match self.flow {
            Some(f) => f.frame(tick),
            None => self.grid.to((tick * self.scale).round().max(0.) as u64),
        }
    }
    fn tick(&self, frame: u64) -> f64 {
        match self.flow {
            Some(f) => f.tick(frame as f64),
            None => self.grid.back(frame as f64) / self.scale,
        }
    }
    /// The tick that a source frame stands for: a whole one if that falls on the
    /// frame, with the swing of the notes or without.
    pub fn whole(&self, frame: u64, swing: u8) -> f64 {
        let t = self.tick(frame);
        let on = |x: &f64| *x >= 0. && self.frame(*x) == frame;
        let swung = || {
            let (half, by) = (sequence::STEP as f64, swing as f64 / 100.);
            let x = notefx::unstretch(t, half, by).round();
            Some(notefx::stretch(x, half, by)).filter(on)
        };
        Some(t.round()).filter(on).or_else(swung).unwrap_or(t)
    }
}
/// One tempo from start to end.
pub(super) fn even_map(map: &[Section]) -> bool {
    map.iter().all(|s| s.steady() && s.bpm == map[0].bpm)
}
/// Whether notes at one tempo lie on the beats between two frames.
fn fits(map: &[Section], seq: Bpm, pace: u64, (a, b): (u64, u64)) -> bool {
    let i = map.partition_point(|s| s.frame <= a).max(1) - 1;
    let here = map[i..].iter().take_while(|s| s.frame < b.max(a + 1));
    let own = |s: &Section| match pace == EVEN {
        true => s.bpm,
        false => s.bpm.scaled(EVEN as f64 / pace as f64),
    };
    here.clone().all(|s| s.steady() && own(s) == seq)
}

impl Clip {
    /// Read its flow against the map, after a project was read.
    pub(super) fn attach(&mut self, map: &Arc<[Section]>) {
        if let Some(f) = &mut self.flow {
            f.map = map.clone();
            f.settle();
        }
    }
    /// This clip after its source has been laid out anew. `f` gives the new
    /// place of every source frame.
    pub(super) fn recast(&self, f: impl Fn(u64) -> u64) -> Self {
        let mut c = self.clone();
        let (zero, first) = (self.offset, f(self.offset));
        // Lengths within the clip.
        let part = |x: u64| f(zero + x).saturating_sub(first);
        let pair = |r: Option<(u64, u64)>| r.map(|(a, b)| (f(a), f(b))).filter(|r| r.0 < r.1);
        c.offset = first;
        c.len = part(self.len).max(1);
        (c.fade_in, c.fade_out, c.brace) =
            (pair(self.fade_in), pair(self.fade_out), pair(self.brace));
        c.tail = self.tail.map(&f);
        c.level.envelope.iter_mut().for_each(|p| p.0 = f(p.0));
        auto::unmet_line(&mut c.level.envelope);
        for line in &mut c.curves {
            line.points.iter_mut().for_each(|p| p.at = f(p.at));
            auto::unmet(&mut line.points);
        }
        for e in &mut c.blend {
            let before = e.at.min(0);
            e.at = f((e.at - before) as u64) as i64 + before;
        }
        if let Some(t) = &mut c.turn {
            let from = t.from;
            (t.from, t.to) = (f(t.from), f(t.to));
            t.to = t.to.max(t.from + 1);
            t.hush = t.hush.map(|h| f(from + h).saturating_sub(t.from));
        }
        if let Some(cue) = &mut c.launch {
            let end = cue.loop_start + cue.loop_len;
            let looped = cue.loop_len > 0;
            cue.loop_start = part(cue.loop_start);
            cue.loop_len = match looped {
                true => part(end).saturating_sub(cue.loop_start).max(1),
                false => 0,
            };
            cue.entry = part(cue.entry);
        }
        if let Some(t) = &mut c.takes {
            let (at, first) = (t.at, f(t.at));
            t.recast(first, |x| f(at + x).saturating_sub(first));
        }
        c
    }
    /// The project's beat at the first tick, and how fast the notes go, for a
    /// clip whose notes lie at the tempo `seq`.
    fn pace(&self, seq: Bpm, map: &[Section]) -> u64 {
        match &self.flow {
            Some(f) => f.pace,
            None => {
                let here = at(map, self.start).bpm_at(self.start);
                match here == seq {
                    true => EVEN,
                    false => {
                        let by = EVEN as f64 * here.f64() / seq.f64();
                        (by.round() as u64).max(1)
                    }
                }
            }
        }
    }
    /// The same notes from beat `b` of a map on. `was` and `now` are the tempos
    /// that they are kept at, before and after.
    fn laid(&self, b: f64, pace: u64, was: Bpm, now: Bpm, swing: u8, map: &Arc<[Section]>) -> Self {
        let old = Axis::on(was, self);
        let first = old.whole(self.offset, swing);
        let last = old.whole(self.offset + self.len, swing);
        let quarter = pace as f64 / EVEN as f64 / PPQ;
        let start = frame(map, b);
        let end = frame(map, b + (last - first) * quarter).max(start + 1);
        let flow = (!fits(map, now, pace, (start, end)))
            .then(|| Flow::new(b - first * quarter, pace, map.clone()));
        let new = Axis::of(now, flow.as_ref());
        // Whole ticks stay whole ones, so that notes at a cut stay on its side.
        let mut out = self.recast(|x| new.frame(old.whole(x, swing)));
        out.start = start;
        if let Some(f) = &flow {
            out.offset = (start as i64 - f.origin).max(0) as u64;
        }
        out.len = match &flow {
            Some(_) => end - start,
            None => new.frame(last).saturating_sub(out.offset).max(1),
        };
        out.flow = flow;
        out
    }
    /// Lay it on the beats where it starts, unless it is on them.
    fn lie_down(&mut self, seq: Bpm, swing: u8, one: bool, map: &Arc<[Section]>) {
        self.lie_at(seq, None, swing, one, map);
    }
    fn lie_at(&mut self, seq: Bpm, pace: Option<u64>, swing: u8, one: bool, map: &Arc<[Section]>) {
        let still = match &mut self.flow {
            Some(f) if f.map == *map => {
                f.map = map.clone();
                f.origin == self.start as i64 - self.offset as i64
            }
            Some(_) => false,
            None => one || fits(map, seq, pace.unwrap_or(EVEN), (self.start, self.end())),
        };
        if !still {
            let own = self.flow.as_ref().map(|f| f.pace);
            let pace = own.or(pace).unwrap_or(EVEN);
            let b = snapped(map, self.start as i64);
            *self = self.laid(b, pace, seq, seq, swing, map);
        }
    }
    /// The same for a new clip whose notes lie at the tempo `seq`, where one of
    /// their quarter notes is as many of the project as `pace` says.
    pub(super) fn settle(&mut self, seq: Bpm, pace: f64, swing: u8, map: &Arc<[Section]>) {
        let pace = (pace * EVEN as f64).round() as u64;
        self.lie_at(seq, Some(pace.max(1)), swing, even_map(map), map);
    }
    /// Take the exact places of a clip that it was read from, if it lies along
    /// the curve in the same way but for a frame.
    pub(super) fn agree(&mut self, x: &Clip) {
        let (Some(own), Some(theirs)) = (&self.flow, &x.flow) else {
            return;
        };
        let mut flow = theirs.clone();
        flow.map = own.map.clone();
        flow.settle();
        let close = own.pace.abs_diff(flow.pace) < 1_000
            && own.origin.abs_diff(flow.origin) <= 1
            && self.offset.abs_diff(x.offset) <= 1
            && self.len.abs_diff(x.len) <= 1;
        if close && flow.origin + x.offset as i64 == self.start as i64 {
            (self.offset, self.len, self.flow) = (x.offset, x.len, Some(flow));
        }
    }
    /// Quarter notes of the project in one of its notes.
    pub(super) fn beats_in_one(&self, seq: Bpm, map: &[Section]) -> f64 {
        self.pace(seq, map) as f64 / EVEN as f64
    }
    /// The place of a tick in a comp that begins at source frame `at`, counted
    /// in frames from there.
    pub fn comp_frame(&self, seq: Bpm, swing: u8, at: u64, tick: u32) -> u64 {
        let axis = Axis::on(seq, self);
        axis.frame(axis.whole(at, swing) + tick as f64)
            .saturating_sub(at)
    }
    /// Frames of the source at one tempo for frames of it as it lies.
    fn loosely(&self, seq: Bpm, swing: u8) -> impl Fn(u64) -> u64 + '_ {
        let (old, new) = (Axis::on(seq, self), Axis::of(seq, None));
        move |x| new.frame(old.whole(x, swing))
    }
    /// The same notes at one tempo, for a place outside of the arrangement or a
    /// track of its own. Its start stays.
    pub(super) fn loose(&self, seq: Bpm, swing: u8) -> Self {
        if self.flow.is_none() {
            return self.clone();
        }
        Self {
            flow: None,
            ..self.recast(self.loosely(seq, swing))
        }
    }
}

impl takes::Takes {
    /// The comp begins at `at` now, and `f` moves every frame counted from it.
    pub(super) fn recast(&mut self, at: u64, f: impl Fn(u64) -> u64) {
        self.at = at;
        self.len = f(self.len).max(1);
        for t in &mut self.takes {
            let end = f(t.start + t.len);
            t.start = f(t.start).min(self.len - 1);
            t.len = end.min(self.len).saturating_sub(t.start).max(1);
            for line in &mut t.lines {
                line.points.iter_mut().for_each(|p| p.at = f(p.at));
                auto::unmet(&mut line.points);
            }
        }
        for r in &mut self.comp {
            r.from = f(r.from).min(self.len - 1);
        }
        self.comp.dedup_by_key(|r| r.from);
    }
}

impl Track {
    /// Source frames that a clip of this track can show.
    pub fn room(&self, c: &Clip) -> u64 {
        if c.repeat().is_some() || c.reel.is_some() {
            return MAX_FRAMES * 2;
        }
        if c.audio {
            return self.media_of(c).frames;
        }
        match (&c.flow, &self.lane.sequence) {
            (Some(f), Some(seq)) => f.frame(seq.ticks() as f64),
            _ => self.source_frames(),
        }
    }
    /// Whether notes of this track run along a changing tempo.
    pub fn flows(&self) -> bool {
        self.lane.clips.iter().any(|c| c.flow.is_some())
    }
    /// A classic pattern of one bar has no notes that could run along a map. It
    /// becomes a sequence, which sounds the same.
    fn modern(&mut self) -> Result<()> {
        if self.lane.sequence.is_none() && self.flows() {
            let seq = self.sequence()?;
            self.lane.sequence = Some(seq);
            self.lane.notes.clear();
            self.stale = Some(0);
            self.refresh()?;
        }
        Ok(())
    }
    /// Render notes again whose tempo has changed.
    fn refresh(&mut self) -> Result<()> {
        let Some(old) = self.stale.take() else {
            return Ok(());
        };
        let seq = self.sequence()?;
        let source = match seq.sample {
            Some(s) => self.media.samples(old, s.len)?,
            None => vec![],
        };
        let l = &self.lane;
        let next = sequence::rendered(seq, l.voice, l.swing, &source, self.bank.clone())?;
        self.media = next;
        Ok(())
    }
}

/// What `retimed` moves by itself, and everyone else that keeps frames has to
/// move along.
#[derive(Clone)]
pub struct Moved {
    before: Arc<[Section]>,
    after: Arc<[Section]>,
}
impl Moved {
    /// Between two states of a project.
    pub fn between(old: &Session, new: &Session) -> Self {
        Self {
            before: old.sections().into(),
            after: new.sections().into(),
        }
    }
    /// Where the beat at a frame is now.
    pub fn to(&self, x: u64) -> u64 {
        match self.before == self.after {
            true => x,
            false => frame(&self.after, snapped(&self.before, x as i64)),
        }
    }
    pub fn changed(&self) -> bool {
        self.before != self.after
    }
}

impl Session {
    /// Lay clips of notes that were put somewhere else on the beats there. This
    /// ends every edit. A project in the older form keeps its clips as they are.
    pub fn conform(&mut self) -> Result<()> {
        let flows = |t: &Track| t.flows() || t.lane.slots.iter().flatten().flatten().any(flowing);
        let plain = self.tempo.is_default();
        if plain && !self.tracks.iter().any(flows) {
            return Ok(());
        }
        let map: Arc<[Section]> = self.sections().into();
        let one = even_map(&map);
        for t in &mut self.tracks {
            let Ok(seq) = t.sequence() else {
                // Printed to audio, which has no beats.
                t.lane.clips.iter_mut().for_each(|c| c.flow = None);
                continue;
            };
            let swing = t.lane.swing;
            let notes = |c: &&mut Clip| !c.is_blank() && !c.audio;
            for c in t.lane.clips.iter_mut().filter(notes) {
                c.lie_down(seq.bpm, swing, one, &map);
            }
            for c in t.lane.slots.iter_mut().flatten().flatten() {
                if flowing(c) {
                    *c = c.loose(seq.bpm, swing);
                }
            }
            t.modern()?;
        }
        Ok(())
    }

    /// Change tempo or meter and move everything along with its beats. Audio
    /// still has to be rendered with `refit`, which may take a while. The caller
    /// works on a copy, since an error leaves things half done.
    pub fn retimed(&mut self, change: impl FnOnce(&mut Self) -> Result<()>) -> Result<Moved> {
        let before: Arc<[Section]> = self.sections().into();
        change(self)?;
        let moved = Moved {
            before,
            after: self.sections().into(),
        };
        if moved.changed() {
            self.carry_notes(&moved)?;
            self.carry(&|x| moved.to(x), None)?;
            for t in &mut self.tracks {
                t.lane.carry_events(&|x| moved.to(x), true);
            }
            self.check_times()?;
        }
        Ok(moved)
    }
    fn check_times(&self) -> Result<()> {
        let all = self.tracks.iter().flat_map(|t| &t.lane.clips);
        ensure!(
            all.map(Clip::end).all(|e| e <= MAX_FRAMES)
                && self.cues.iter().all(|f| f.frame <= MAX_FRAMES),
            "The arrangement would not fit the timeline at that tempo"
        );
        Ok(())
    }
    /// Lay all notes along another map. Where that has a single tempo, notes are
    /// kept at it from now on.
    fn carry_notes(&mut self, moved: &Moved) -> Result<()> {
        let (before, after) = (&moved.before, &moved.after);
        let one = even_map(after);
        for t in &mut self.tracks {
            let Ok(mut seq) = t.sequence() else { continue };
            let (was, swing) = (seq.bpm, t.lane.swing);
            let paces: Vec<u64> = t.lane.clips.iter().map(|c| c.pace(was, before)).collect();
            if one {
                // Most of its music decides, for a track with several tempos.
                let mut heard: std::collections::BTreeMap<u64, u64> = Default::default();
                let all = t.lane.clips.iter().zip(&paces);
                for (c, pace) in all.filter(|c| !c.0.audio) {
                    *heard.entry(*pace).or_default() += c.len;
                }
                let most = heard.iter().max_by_key(|h| (*h.1, *h.0 == EVEN));
                let pace = most.map_or(EVEN, |h| *h.0);
                let next = match pace == EVEN {
                    true => after[0].bpm,
                    false => after[0].bpm.scaled(EVEN as f64 / pace as f64),
                };
                if next != was {
                    let old = seq.frames();
                    seq.bpm = next;
                    ensure!(
                        next.playable() && seq.valid(),
                        "{name} is too long for that tempo",
                        name = t.lane.name
                    );
                    t.stale.get_or_insert(old);
                    t.lane.sequence = Some(seq.clone());
                    t.lane.notes.clear();
                }
            }
            let now = seq.bpm;
            for (c, pace) in t.lane.clips.iter_mut().zip(paces) {
                if c.audio {
                    // It goes along with everything that is no notes.
                    continue;
                }
                let b = snapped(before, c.start as i64);
                if c.is_blank() {
                    c.start = frame(after, b);
                    continue;
                }
                *c = c.laid(b, pace, was, now, swing, after);
            }
            if now != was {
                let (old, new) = (Axis::of(was, None), Axis::of(now, None));
                let slots = t.lane.slots.iter_mut().flatten().flatten();
                for c in slots.filter(|c| !c.audio) {
                    *c = c.recast(|x| new.frame(old.whole(x, swing)));
                }
            }
            // Rounding may leave the last bar a frame short.
            let whole = seq.frames();
            let slots = t.lane.slots.iter_mut().flatten().flatten();
            for c in t.lane.clips.iter_mut().chain(slots) {
                if c.flow.is_none() && c.repeat().is_none() && !c.audio {
                    c.offset = c.offset.min(whole - 1);
                    c.len = c.len.min(whole - c.offset);
                }
            }
        }
        Ok(())
    }
    /// Move everything on the timeline but clips of notes. `scope` limits it to
    /// some tracks.
    pub(super) fn carry(&mut self, to: &dyn Fn(u64) -> u64, scope: range::Scope<'_>) -> Result<()> {
        let line = |points: &mut Vec<(u64, f32)>| {
            points.iter_mut().for_each(|p| p.0 = to(p.0));
            auto::unmet_line(points);
            points.retain(|p| p.0 <= MAX_FRAMES);
        };
        let curves = |list: &mut Vec<Curve>| {
            for c in list {
                c.points.iter_mut().for_each(|p| p.at = to(p.at));
                auto::unmet(&mut c.points);
                c.points.retain(|p| p.at <= MAX_FRAMES);
            }
        };
        let all = 0..self.tracks.len();
        for i in all.filter(|i| scope.is_none_or(|s| s.contains(i))) {
            let t = &mut self.tracks[i];
            let notes = t.takes_notes();
            let lane = &mut t.lane;
            // Notes have no events of audio.
            lane.carry_events(to, false);
            for c in &mut lane.clips {
                if let Some(song) = c.turn.as_mut().and_then(|t| t.song.as_mut()) {
                    song.at = to(song.at.max(0) as u64) as i64 + song.at.min(0);
                }
                if !notes || c.audio {
                    c.start = to(c.start);
                }
            }
            line(&mut lane.automation);
            line(&mut lane.pan_curve);
            curves(&mut lane.curves);
            lane.strands.clips.iter_mut().for_each(|c| c.carry(to));
        }
        let mut blocks: Vec<_> = (0..self.tracks.len()).map(auto::Owner::Track).collect();
        if let Some(s) = scope {
            blocks.retain(|o| matches!(o, auto::Owner::Track(i) if s.contains(i)));
            return self.bake_all(&blocks);
        }
        for (_, shelf) in &mut self.strands.buses {
            shelf.clips.iter_mut().for_each(|c| c.carry(to));
        }
        self.routing
            .buses
            .iter_mut()
            .for_each(|b| curves(&mut b.curves));
        curves(&mut self.routing.master.curves);
        curves(&mut self.globals.curves);
        self.tonal
            .marks
            .iter_mut()
            .for_each(|m| m.frame = to(m.frame));
        self.tonal.marks.dedup_by(|b, a| {
            let same = a.frame == b.frame;
            if same {
                a.key = b.key;
            }
            same
        });
        self.cues.iter_mut().for_each(|f| f.frame = to(f.frame));
        self.cues.dedup_by_key(|f| f.frame);
        self.cycle = self
            .cycle
            .map(|(a, b)| (to(a), to(b)))
            .filter(|c| c.0 < c.1);
        self.bake_all(&self.owners())
    }

    // ----------------------------------------------------------- tempo edits

    /// Put a whole curve and all meters in place, with everything on its beats.
    pub fn retime(&mut self, points: &[Point], meters: &[Meter]) -> Result<Moved> {
        self.retimed(|s| s.set_tempo_map(points, meters))
    }
    /// The tempo point that is in force at a frame, or that a ramp there comes
    /// from.
    pub fn point_at(&self, frame: u64) -> usize {
        let map = self.sections();
        let points = self.points();
        let b = tempo::parts(snapped(&map, frame as i64));
        points.partition_point(|p| p.at <= b).max(1) - 1
    }
    /// Set the tempo that is in force at a frame. On a ramp, that is the one it
    /// starts from.
    pub fn set_bpm(&mut self, frame: u64, bpm: Bpm) -> Result<Moved> {
        ensure!(bpm.valid(), "Choose a tempo from 20 to 666 BPM");
        let i = self.point_at(frame);
        let mut points = self.points();
        points[i].bpm = bpm;
        self.retime(&points, &self.meters())
    }
    /// Set the meter that is in force at a frame.
    pub fn set_meter(&mut self, frame: u64, over: u8, under: u8) -> Result<Moved> {
        let i = self.meter_at(frame);
        let mut meters = self.meters();
        (meters[i].over, meters[i].under) = (over, under);
        self.retime(&self.points(), &meters)
    }
    /// Set the meter of the section around a frame, from where it begins.
    pub fn section_meter(&mut self, frame: u64, over: u8, under: u8) -> Result<Moved> {
        let start = self.section(frame).beats;
        let mut meters = self.meters();
        meters.retain(|m| m.at != tempo::parts(start));
        meters.push(Meter {
            at: tempo::parts(start),
            over,
            under,
        });
        self.retime(&self.points(), &meters)
    }
    /// Change the meter from the bar line at or before a frame on. Returns the
    /// frame of that line.
    pub fn add_meter(&mut self, frame: u64, over: u8, under: u8) -> Result<u64> {
        let map = self.sections();
        let line = tempo::last_line(&map, frame, Section::measure);
        let b = tempo::parts(snapped(&map, line as i64));
        let mut meters = self.meters();
        meters.retain(|m| m.at != b);
        meters.push(Meter { at: b, over, under });
        // One that repeats the meter before it is still wanted by its place.
        let moved = self.retime(&self.points(), &meters)?;
        Ok(moved.to(line))
    }
    /// A tempo point at a frame that changes nothing yet: on a ramp it has the
    /// tempo the ramp has there. Returns its position in the list.
    pub fn add_point(&mut self, frame: u64) -> Result<usize> {
        let map = self.sections();
        let at = tempo::parts(snapped(&map, frame as i64));
        let mut points = self.points();
        let i = points.partition_point(|p| p.at <= at).max(1) - 1;
        if points[i].at == at {
            return Ok(i);
        }
        let from = points[i];
        let bpm = match points.get(i + 1).filter(|_| from.ramp) {
            Some(to) => {
                let k = (at - from.at) as f64 / (to.at - from.at) as f64;
                Bpm::from(from.bpm.f64() + (to.bpm.f64() - from.bpm.f64()) * k)
            }
            None => from.bpm,
        };
        points.insert(i + 1, Point { at, bpm, ..from });
        self.retime(&points, &self.meters())?;
        Ok(i + 1)
    }
    /// Take the tempo point away that is in force at a frame. The one at the
    /// start stays.
    pub fn remove_point(&mut self, frame: u64) -> Result<Moved> {
        let i = self.point_at(frame);
        ensure!(i > 0, "{FIRST_TEMPO}", FIRST_TEMPO);
        let mut points = self.points();
        points.remove(i);
        self.retime(&points, &self.meters())
    }
    /// A tempo point at a frame with a meter of its own, both the same as
    /// before.
    pub fn add_section(&mut self, frame: u64) -> Result<()> {
        ensure!(frame > 0, "A section begins at the start already");
        let old = self.section(frame);
        if self.tempo.is_default() {
            return self.timing(Marker {
                frame,
                bpm: old.bpm,
                meter: old.meter,
            });
        }
        self.add_point(frame)?;
        let at = tempo::parts(snapped(&self.sections(), frame as i64));
        let mut meters = self.meters();
        meters.retain(|m| m.at != at);
        meters.push(Meter {
            at,
            over: old.meter,
            under: old.under,
        });
        self.set_tempo_map(&self.points(), &meters)
    }
    /// Take away what changes at the start of the section around a frame.
    pub fn remove_section(&mut self, frame: u64) -> Result<()> {
        let map = self.sections();
        let i = map.partition_point(|s| s.frame <= frame).max(1) - 1;
        ensure!(i > 0, "Keep the first section");
        let (from, last) = (&map[i], &map[i - 1]);
        if self.tempo.is_default() && (from.bpm, from.meter) == (last.bpm, last.meter) {
            // Nothing moves, and the project keeps its form.
            self.markers.retain(|m| m.frame != from.frame);
            return Ok(());
        }
        let at = tempo::parts(from.beats);
        let (mut points, mut meters) = (self.points(), self.meters());
        let near = |x: u64| x.abs_diff(at) <= tempo::QUARTER / 1000;
        points.retain(|p| p.at == 0 || !near(p.at));
        meters.retain(|m| m.at == 0 || !near(m.at));
        self.retime(&points, &meters)?;
        Ok(())
    }
    /// Let the tempo in force at a frame move to the next point, or stand still
    /// until there.
    pub fn set_ramp(&mut self, frame: u64, ramp: bool) -> Result<Moved> {
        let i = self.point_at(frame);
        let mut points = self.points();
        ensure!(i + 1 < points.len(), "{LAST_TEMPO}", LAST_TEMPO);
        points[i].ramp = ramp;
        self.retime(&points, &self.meters())
    }
    /// The meter change that is in force at a frame, by position. The first is
    /// the meter at the start.
    pub fn meter_at(&self, frame: u64) -> usize {
        let map = self.sections();
        let b = tempo::parts(snapped(&map, frame as i64));
        self.meters().partition_point(|m| m.at <= b).max(1) - 1
    }
    /// The bar line of the meter before, closest to a frame, where the `i`th
    /// meter change can go: behind that one and ahead of the next.
    pub fn meter_place(&self, i: usize, frame: u64) -> Result<u64> {
        let meters = self.meters();
        ensure!(i > 0, "{FIRST_METER}", FIRST_METER);
        let own = meters.get(i).context("This meter is gone")?;
        let before = meters[i - 1];
        let bar = tempo::parts(f64::from(before.over) * 4. / f64::from(before.under)).max(1);
        let beat = tempo::parts(snapped(&self.sections(), frame as i64));
        let line = |at: u64| at.saturating_sub(before.at).saturating_add(bar / 2) / bar;
        let last = meters.get(i + 1).map(|m| (m.at - before.at - 1) / bar);
        let to = line(beat).max(1).min(last.unwrap_or(u64::MAX));
        // Between two that are closer than a bar it has nowhere else to go.
        Ok(match to {
            0 => own.at,
            n => before.at + n * bar,
        })
    }
    /// Begin the `i`th meter somewhere else, in parts of a beat. What plays
    /// stays where it is, as the tempo is the same.
    pub fn move_meter(&mut self, i: usize, at: u64) -> Result<Moved> {
        ensure!(i > 0, "{FIRST_METER}", FIRST_METER);
        let mut meters = self.meters();
        meters.get_mut(i).context("This meter is gone")?.at = at;
        self.retime(&self.points(), &meters)
    }
    /// Take the meter change away that is in force at a frame.
    pub fn remove_meter(&mut self, frame: u64) -> Result<Moved> {
        let i = self.meter_at(frame);
        ensure!(i > 0, "{FIRST_METER}", FIRST_METER);
        let mut meters = self.meters();
        meters.remove(i);
        self.retime(&self.points(), &meters)
    }
    /// Render what a change of tempo or meter left behind: notes at their new
    /// tempo and audio that follows.
    pub fn refit(&mut self, progress: &stretch::Progress) -> Result<()> {
        for t in &mut self.tracks {
            if t.stale.is_some() {
                progress.step(0)?;
                t.refresh()?;
            }
        }
        self.refit_followers(progress)?;
        self.conform()
    }
    /// Frames of notes that wait for their audio.
    pub fn stale_frames(&self) -> u64 {
        let all = self.tracks.iter().filter(|t| t.stale.is_some());
        let notes = |t: &Track| t.sequence().map_or(0, |s| s.frames());
        all.map(notes).sum()
    }

    // ---------------------------------------------------------- takes of notes

    /// Whether takes of a track have to be edited with `straight`.
    pub(super) fn winds(&self, track: usize) -> bool {
        let t = self.tracks.get(track);
        !self.tempo.is_default() && t.is_some_and(Track::takes_notes) && !even_map(&self.sections())
    }
    /// `edit` changes the takes of a clip in the frames of the timeline. Then
    /// the comp is written at one tempo.
    pub(super) fn straight_takes(
        &mut self,
        track: usize,
        p: takes::Place,
        edit: impl FnOnce(&mut takes::Takes) -> Result<Vec<(u64, u64)>>,
        stack: fn(&mut Track, takes::Place) -> Result<()>,
        write: Write,
    ) -> Result<()> {
        let mut desk = Self {
            tracks: vec![self.tracks[track].clone()],
            ..self.clone()
        };
        desk.straight(0, |s, _| stack(&mut s.tracks[0], p))?;
        let t = &mut desk.tracks[0];
        let (seq, swing) = (t.sequence()?.bpm, t.lane.swing);
        let c = t.lane.at_place_mut(p).context("Select a clip")?;
        let takes = c.takes.as_mut().context("This clip has no takes")?;
        let changed = edit(takes)?;
        let at = takes.at;
        let loosely = c.loosely(seq, swing);
        let place = |x: u64| loosely(at + x.min(MAX_FRAMES)) - loosely(at);
        let changed: Vec<_> = changed.iter().map(|r| (place(r.0), place(r.1))).collect();
        drop(loosely);
        desk.straight(0, |s, _| write(&mut s.tracks[0], p, &changed))?;
        self.tracks[track] = desk.tracks.pop().context("Missing track")?;
        Ok(())
    }
    /// The project at the tempo and meter that it begins with, where everything
    /// keeps its beat. Notes stay at the tempo they are written in, so clips in
    /// slots are what they were.
    pub fn at_one_tempo(&self) -> Result<Self> {
        let mut s = self.clone();
        let before: Arc<[Section]> = self.sections().into();
        if before.len() == 1 && before[0].steady() {
            return Ok(s);
        }
        for t in &mut s.tracks {
            if let Ok(seq) = t.sequence() {
                let swing = t.lane.swing;
                for c in t.lane.clips.iter_mut().filter(|c| !c.audio) {
                    *c = c.loose(seq.bpm, swing);
                }
            }
        }
        let first = Point {
            at: 0,
            bpm: before[0].bpm,
            ramp: false,
        };
        s.set_tempo_map(&[first], &self.meters()[..1])?;
        let moved = Moved {
            before,
            after: s.sections().into(),
        };
        for t in &mut s.tracks {
            if t.sequence().is_ok() {
                let clips = t.lane.clips.iter_mut().filter(|c| !c.audio);
                clips.for_each(|c| c.start = moved.to(c.start));
            }
        }
        s.carry(&|x| moved.to(x), None)?;
        Ok(s)
    }
    /// Refuse to edit notes along a changing tempo as one part if they do not
    /// keep to it.
    pub fn joinable(&self, track: usize) -> Result<()> {
        if !self.winds(track) {
            return Ok(());
        }
        let t = &self.tracks[track];
        let seq = t.sequence()?.bpm;
        let own = |c: &Clip| c.flow.as_ref().is_some_and(|f| f.pace != EVEN);
        if Bpm::near(seq.f64()) != seq || t.lane.clips.iter().any(own) {
            bail!(notefx::Unplayed(
                told!("this track"),
                "Its notes have a tempo of their own"
            ));
        }
        Ok(())
    }
    /// Work on a track of notes as if the project had one tempo, the one its
    /// notes are kept at. `f` gets that project, where the track is the only
    /// one, and what turns a place of the timeline into one there.
    pub(super) fn straight<T>(
        &mut self,
        track: usize,
        f: impl FnOnce(&mut Session, &dyn Fn(u64) -> u64) -> Result<T>,
    ) -> Result<T> {
        let map: Arc<[Section]> = self.sections().into();
        let t = self.tracks.get(track).context("Choose a track")?;
        let (seq, swing) = (t.sequence()?.bpm, t.lane.swing);
        let bpm = Bpm::near(seq.f64());
        self.joinable(track)?;
        let quarter = seq.beat();
        let there = |x: u64| (snapped(&map, x as i64) * quarter).round() as u64;
        let mut t = t.clone();
        let before = t.lane.clips.clone();
        for c in &mut t.lane.clips {
            *c = Clip {
                start: there(c.start),
                ..c.loose(seq, swing)
            };
        }
        let loose = t.lane.clips.clone();
        let mut desk = Session {
            tracks: vec![t],
            ..self.clone()
        };
        desk.set_tempo_map(
            &[Point {
                at: 0,
                bpm,
                ramp: false,
            }],
            &self.meters(),
        )?;
        let out = f(&mut desk, &there)?;
        let mut t = desk.tracks.pop().context("Missing track")?;
        for c in &mut t.lane.clips {
            // Those that nothing was done to are the same to the frame.
            if let Some(i) = loose.iter().position(|x| x == c) {
                *c = before[i].clone();
                continue;
            }
            let steady: Arc<[Section]> = desk.sections().into();
            let b = snapped(&steady, c.start as i64);
            *c = c.laid(b, EVEN, seq, seq, swing, &map);
        }
        self.tracks[track] = t;
        Ok(out)
    }
}
fn flowing(c: &Clip) -> bool {
    c.flow.is_some()
}
