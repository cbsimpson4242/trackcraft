// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording into slots while clips play, and adding notes to a clip as it
//! loops round.
//!
//! A take begins and ends on launch points. Shortly before its end the engine
//! gets what is recorded so far, so the loop starts on time. Once the last
//! moments have arrived, the finished take replaces it without a seam and
//! joins the project as one undo step.
use super::*;
use crate::session::{LiveMidi, Note, Recorder, PPQ};
use audio::{performance::Clock, Launch};
use session::{
    launcher::{Motion, Quantum},
    notefx::{Play, Timing},
    Clip as Region, Track,
};
use std::time::Duration;

/// Frames before the end of a take at which the engine is told. It renders
/// about a tenth of a second ahead of the speakers.
const LEAD: u64 = RATE as u64 * 35 / 100;
/// Head start for a launch point that must be prepared first.
const AHEAD: u64 = RATE as u64 / 10;
/// How long after the end the last input may still arrive.
const TRAIL: u64 = RATE as u64 / 8;
/// Notes this early still mean the first beat: a thirty-second note.
const EARLY: u32 = PPQ / 8;

#[allow(clippy::large_enum_variant)] // There is only ever one.
enum Source {
    Audio {
        input: audio::Recording,
        /// Performance frame of the first recorded one, as seen again and
        /// again. The median drops moments when a callback came late.
        gaps: Vec<f64>,
        /// Where the take starts in the file, once that had to be decided.
        skip: Option<i64>,
    },
    Notes(Vec<(Instant, LiveMidi)>),
}
pub(super) struct Take {
    track: usize,
    slot: usize,
    pub start: u64,
    end: Option<u64>,
    /// Play it from its end on. Otherwise something else is launched there.
    again: bool,
    /// The engine has a first version.
    sent: bool,
    source: Source,
    /// The track with the finished recording, being written.
    job: Option<JoinHandle<Result<Track>>>,
}
impl Take {
    pub fn is(&self, track: usize, slot: usize) -> bool {
        (self.track, self.slot) == (track, slot)
    }
    #[cfg(test)]
    pub fn received(&self) -> usize {
        match &self.source {
            Source::Notes(events) => events.len(),
            _ => 0,
        }
    }
}
fn median(x: &[f64]) -> Option<f64> {
    let mut x = x.to_vec();
    x.sort_by(f64::total_cmp);
    x.get(x.len() / 2).copied()
}
/// Notes played between two frames, in ticks from the first one.
fn notes(
    events: &[(Instant, LiveMidi)],
    clock: &Clock,
    (start, end): (u64, u64),
    bpm: u32,
) -> Result<Vec<Note>> {
    let per = bpm as f64 * PPQ as f64 / (60. * RATE as f64);
    let last = ((end - start) as f64 * per).round() as u32;
    // Everything counts from a little before the start.
    let tick = |at: Instant| {
        let frame = clock.frame_at(at).unwrap_or(start as f64);
        let ticks = ((frame - start as f64) * per).round() + EARLY as f64;
        ticks.max(0.) as u32
    };
    let mut recorder = Recorder::default();
    for (at, message) in events {
        recorder.event(tick(*at), *message)?;
    }
    let played = recorder.finish(last + EARLY).into_iter().map(|n| n.1);
    Ok(played
        .filter(|n| n.tick < last + EARLY && n.tick + n.len > EARLY)
        .map(|n| {
            let tick = n.tick.saturating_sub(EARLY);
            let len = (n.tick + n.len - EARLY).min(last) - tick;
            Note {
                tick,
                len: len.max(1),
                ..n
            }
        })
        .filter(|n| n.tick < last)
        .collect())
}
/// When the notes of a launched clip sound.
fn timing(t: &Track, clip: &Region, play: &Play) -> Result<Timing> {
    let bpm = t.sequence()?.bpm;
    Ok(Timing::new(bpm, t.lane.swing, play.groove_of(t, clip)))
}
/// Swing and groove delay offbeats when notes are played. Move recorded ones
/// the other way first, so they sound where they were played.
fn unswing(notes: &mut [Note], t: &Track, play: &Play) -> Result<()> {
    let per = 60. * RATE as f64 / (t.sequence()?.bpm as f64 * PPQ as f64);
    let clip = Region::default();
    if t.lane.swing > 0 || play.groove_of(t, &clip).is_some() {
        let timing = timing(t, &clip, play)?;
        let at = |tick: u32| timing.tick((tick as f64 * per).round() as u64);
        for n in notes {
            let end = at(n.tick + n.len).round() as u32;
            n.tick = at(n.tick).round() as u32;
            n.len = end.saturating_sub(n.tick).max(1);
        }
    }
    Ok(())
}

/// Notes on their way into a clip that keeps playing.
pub(super) struct Dub {
    track: usize,
    recorder: Recorder,
    /// The moment tick zero of the recorder stands for.
    since: Instant,
    /// The last transitions of its track.
    played: Vec<Launch>,
    /// The revision that holds this overdub's notes already.
    merged: Option<u64>,
}
impl Dub {
    /// Ticks here are fine enough to stand in for time.
    const RATE: f64 = 48_000.;
    fn tick(&self, at: Instant) -> u32 {
        (at.saturating_duration_since(self.since).as_secs_f64() * Self::RATE) as u32
    }
    pub fn follow(&mut self, e: &Launch) {
        if e.track == self.track {
            if self.played.len() > 7 {
                self.played.remove(0);
            }
            self.played.push(e.clone());
        }
    }
}

impl Studio {
    pub(super) fn taking(&self, track: usize) -> bool {
        self.live.take.as_ref().is_some_and(|t| t.track == track)
    }
    /// Record into an empty slot from the next launch point on.
    pub(super) fn take_begin(&mut self, i: usize, j: usize) -> Result<()> {
        ensure!(
            self.live.take.is_none(),
            "One slot records at a time. Finish it first"
        );
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        ensure!(t.lane.slot(j).is_none(), "Choose an empty slot");
        ensure!(self.live.armed(i), "Arm this track first with A");
        let source = if t.takes_notes() {
            self.midi_ready()?;
            Source::Notes(vec![])
        } else {
            let io = audio::AudioConfig {
                channels: 0,
                ..self.panel.io.clone()
            };
            let dir = folder("Takes")?;
            Source::Audio {
                input: audio::Recording::configured(&dir, 0, self.panel.listen, &io)?,
                gaps: vec![],
                skip: None,
            }
        };
        self.take_start(i, j, source)
    }
    #[cfg(test)]
    pub(super) fn take_audio(&mut self, i: usize, j: usize, input: audio::Recording) -> Result<()> {
        let source = Source::Audio {
            input,
            gaps: vec![],
            skip: None,
        };
        self.take_start(i, j, source)
    }
    fn take_start(&mut self, i: usize, j: usize, source: Source) -> Result<()> {
        self.dub_end();
        self.live_start(None)?;
        let q = self.now.session.launch_quantum();
        let p = self.play.as_ref().context("Start the transport first")?;
        let start = p.next_boundary(q, AHEAD);
        // Whatever plays on this track makes room.
        p.plan(i, None, true, start)?;
        let bars = self.now.session.launcher.take_bars;
        let end = (bars > 0).then(|| {
            // Bars of the grid, so that a new tempo on the way counts too.
            (0..bars).fold(start, |at, _| p.boundary_after(at, Quantum::Bar))
        });
        ensure!(end.unwrap_or(start) < MAX_FRAMES, "At the timeline limit");
        self.live.take = Some(Take {
            track: i,
            slot: j,
            start,
            end,
            again: true,
            sent: false,
            source,
            job: None,
        });
        self.status = match bars {
            0 => "Recording from the next launch point • press the slot again to loop it".into(),
            1 => "Recording one bar from the next launch point, then looping".into(),
            n => format!("Recording {n} bars from the next launch point, then looping"),
        };
        Ok(())
    }
    /// End an open take at the next launch point. `again` loops it from there.
    pub(super) fn take_finish(&mut self, again: bool) -> Result<()> {
        let q = self.now.session.launch_quantum();
        let (Some(take), Some(p)) = (&mut self.live.take, &self.play) else {
            return Ok(());
        };
        if take.sent || take.job.is_some() {
            return Ok(());
        }
        let next = p.next_boundary(q, AHEAD);
        if next <= take.start {
            // Not begun yet: there is nothing to keep.
            let (track, slot) = (take.track, take.slot);
            self.live.take = None;
            p.cancel(track)?;
            self.status = format!("Recording into slot {} cancelled", slot + 1);
            return Ok(());
        }
        // Without quantization a loop still needs some length.
        let end = next.max(take.start + RATE as u64 / 4);
        take.end = Some(take.end.map_or(end, |e| e.min(end)));
        take.again = again;
        self.status = "Take ends at the next launch point".into();
        self.take_tick()
    }
    /// Something else is about to start or stop on these tracks.
    pub(super) fn take_make_way(
        &mut self,
        track: Option<usize>,
        slot: Option<usize>,
    ) -> Result<()> {
        let Some(take) = &self.live.take else {
            return Ok(());
        };
        let i = take.track;
        let lane = &self.now.session.tracks[i].lane;
        // A scene without a clip here leaves the recording alone.
        let hit = track.is_none_or(|t| t == i) && slot.is_none_or(|j| lane.slot(j).is_some());
        if hit {
            self.take_finish(false)?;
        }
        Ok(())
    }

    /// The slot with what has been played until now, on its own track.
    fn take_notes(&self, take: &Take, end: u64, clock: &Clock) -> Result<(Track, usize)> {
        let Source::Notes(events) = &take.source else {
            anyhow::bail!("Not a note take");
        };
        let mut t = self.now.session.tracks[take.track].clone();
        let mut played = notes(events, clock, (take.start, end), t.sequence()?.bpm)?;
        unswing(&mut played, &t, &self.now.session.play)?;
        let count = played.len();
        let clip = t.append_notes(played, end - take.start)?;
        self.take_slot(&mut t, self.take_place(take), clip);
        Ok((t, count))
    }
    /// Its slot, or the next free one if another clip was put there since.
    fn take_place(&self, take: &Take) -> usize {
        let lane = &self.now.session.tracks[take.track].lane;
        (take.slot..session::launcher::MAX_SCENES)
            .find(|&j| lane.slot(j).is_none())
            .unwrap_or(take.slot)
    }
    fn take_slot(&self, t: &mut Track, slot: usize, clip: Region) {
        let count = self.now.session.scene_count();
        let lane = &mut t.lane;
        let bank = lane.slots.get_or_insert_with(|| {
            let old = lane.clips.iter().take(count);
            old.cloned().map(Some).collect()
        });
        bank.resize(count.max(slot + 1), None);
        bank[slot] = Some(clip);
    }
    fn take_skip(&self, take: &Take) -> Option<i64> {
        match &take.source {
            Source::Audio { gaps, skip, .. } => skip.or_else(|| {
                let first = median(gaps)?;
                let late = self.panel.compensation as i64;
                Some((take.start as f64 - first).round() as i64 + late)
            }),
            _ => None,
        }
    }
    pub(super) fn take_tick(&mut self) -> Result<()> {
        self.dub_tick()?;
        let Some(mut take) = self.live.take.take() else {
            return Ok(());
        };
        let result = self.take_step(&mut take);
        if !matches!(result, Ok(false)) {
            self.panel.peak = 0.;
        }
        match result {
            Ok(true) => Ok(()),
            Ok(false) => {
                self.live.take = Some(take);
                Ok(())
            }
            Err(e) => {
                // The track is silent now, not stuck in a take.
                self.take_abandon(take);
                Err(e)
            }
        }
    }
    fn take_abandon(&mut self, take: Take) {
        if let Some(p) = &self.play {
            let _ = p.halt(Some(take.track));
        }
        if let Source::Audio { mut input, .. } = take.source {
            let _ = input.stop();
            self.status = format!("Partial take kept at {}", input.path.display());
        }
    }
    /// One refresh of a running take. True once it is part of the project.
    fn take_step(&mut self, take: &mut Take) -> Result<bool> {
        if let Some(job) = &take.job {
            if !job.is_finished() {
                return Ok(false);
            }
            let job = take.job.take().unwrap().join();
            let t = job.map_err(|_| anyhow::anyhow!("Take writer stopped"))??;
            self.take_keep(take, t)?;
            return Ok(true);
        }
        let Some(p) = &self.play else {
            return Ok(false);
        };
        let clock = p.clock();
        let now = self.moment();
        let at = clock.frame_at(now).unwrap_or(p.performed() as f64);
        if let Source::Audio { input, gaps, .. } = &mut take.source {
            if let (Some(taken), Some((_, last))) = (input.taken_at(now), clock.read()) {
                let quiet = now.saturating_duration_since(last);
                let running = quiet < Duration::from_millis(250);
                if running && gaps.len() < 4096 {
                    gaps.push(at - taken);
                }
            }
            self.panel.peak = input.peak();
            ensure!(!input.failed(), "Input interrupted while recording a slot");
        }
        let Some(end) = take.end else {
            return Ok(false);
        };
        let ready = matches!(take.source, Source::Notes(_)) || self.take_skip(take).is_some();
        if !take.sent && ready && at + LEAD as f64 >= end as f64 {
            // The engine asks for the start of the loop before the take is
            // over. That part is recorded, since a take is longer than this.
            self.take_send(take, end, &clock)?;
        }
        if at < (end + TRAIL) as f64 {
            return Ok(false);
        }
        let skip = self.take_skip(take);
        let len = end - take.start;
        match &mut take.source {
            Source::Notes(_) => {
                let (t, count) = self.take_notes(take, end, &clock)?;
                self.take_keep(take, t)?;
                if count == 0 {
                    self.status = "No notes received. The slot loops in silence".into();
                }
                Ok(true)
            }
            Source::Audio { input, .. } => {
                let skip = skip.context("The input never started")?;
                // Wait for the last frames, but not for a device that is gone.
                let missing = input.position() < (skip + len as i64).max(0) as u64;
                if missing && at < (end + 4 * TRAIL) as f64 {
                    return Ok(false);
                }
                let result = input.stop();
                let path = input.path.clone();
                result.with_context(|| format!("Check partial take {}", path.display()))?;
                let t = self.now.session.tracks[take.track].clone();
                take.job = Some(std::thread::spawn(move || t.append_take(&path, skip, len)));
                Ok(false)
            }
        }
    }
    /// Let the engine have the take before it is complete.
    fn take_send(&mut self, take: &mut Take, end: u64, clock: &Clock) -> Result<()> {
        let skip = self.take_skip(take);
        let old = &self.now.session.tracks[take.track];
        let p = self.play.as_ref().context("Start the transport first")?;
        match &mut take.source {
            Source::Notes(_) => {
                let (t, _) = self.take_notes(take, end, clock)?;
                p.bank(take.track, old, &t, &self.now.session)?;
            }
            Source::Audio {
                input, skip: fixed, ..
            } => {
                let at = skip.context("The input never started")?;
                *fixed = Some(at);
                let mut t = old.clone();
                let clip = Region {
                    offset: old.media.frames,
                    len: end - take.start,
                    ..Region::default()
                };
                self.take_slot(&mut t, take.slot, clip);
                let s = &self.now.session;
                p.bank_take(take.track, &t, take.slot, &input.path, at, s)?;
            }
        }
        if take.again {
            p.plan(take.track, Some(take.slot), false, end)?;
        }
        take.sent = true;
        Ok(())
    }
    /// Make the finished take part of the project.
    fn take_keep(&mut self, take: &Take, mut t: Track) -> Result<()> {
        let i = take.track;
        let current = self.now.session.tracks.get(i).context("Track removed")?;
        if let Source::Audio { input, skip, .. } = &take.source {
            let len = take.end.unwrap_or(take.start) - take.start;
            if !(t.continues(current) && t.media.frames == current.media.frames + len) {
                // The track got other audio in the meantime. Go behind that.
                t = current.append_take(&input.path, skip.unwrap_or(0), len)?;
            }
            let clip = Region {
                offset: t.media.frames - len,
                len,
                ..Region::default()
            };
            // Slots may have changed while the file was written.
            t.lane = session::Lane {
                has_appended_audio: true,
                ..current.lane.clone()
            };
            self.take_slot(&mut t, self.take_place(take), clip);
        }
        self.grid_change("Take kept in its slot", |s| {
            s.tracks[i] = t;
            Ok(())
        })
    }
    /// The transport has stopped at a performance frame. Keep what is there.
    pub(super) fn take_stop(&mut self, end: u64, clock: &Clock) -> Result<()> {
        self.dub_end();
        let Some(mut take) = self.live.take.take() else {
            return Ok(());
        };
        if end <= take.start {
            self.status = "Stopped before the take began. Nothing recorded".into();
            if let Source::Audio { input, .. } = &mut take.source {
                let _ = input.stop();
                let _ = std::fs::remove_file(&input.path);
            }
            return Ok(());
        }
        if take.end.is_none_or(|e| e > end) {
            // Whole bars, or the first one with a silent rest.
            let s = self.now.session.section(take.start);
            let bar = RATE as f64 * 60. * s.meter as f64 / s.bpm as f64;
            let bars = ((end - take.start) as f64 / bar).floor().max(1.);
            take.end = Some(take.start + (bars * bar).round() as u64);
        }
        let end = take.end.unwrap();
        if let Some(job) = take.job.take() {
            let t = job.join();
            let t = t.map_err(|_| anyhow::anyhow!("Take writer stopped"))??;
            return self.take_keep(&take, t);
        }
        let skip = self.take_skip(&take);
        let t = match &mut take.source {
            Source::Notes(_) => {
                let (t, count) = self.take_notes(&take, end, clock)?;
                if count == 0 {
                    self.status = "No notes received".into();
                    return Ok(());
                }
                t
            }
            Source::Audio { input, .. } => {
                let result = input.stop();
                let kept = || format!("Take kept at {}", input.path.display());
                result.with_context(kept)?;
                let skip = skip.with_context(kept)?;
                let t = &self.now.session.tracks[take.track];
                t.append_take(&input.path, skip, end - take.start)?
            }
        };
        self.take_keep(&take, t)
    }

    // ------------------------------------------------------------- overdub

    pub(super) fn dub_toggle(&mut self) -> Result<()> {
        if self.live.dub.is_some() {
            self.dub_end();
            self.status = "Overdub off".into();
            return Ok(());
        }
        ensure!(self.live.take.is_none(), "Finish the take first");
        let fits = |i: usize| {
            self.live.sounding(i).is_some()
                && self
                    .now
                    .session
                    .tracks
                    .get(i)
                    .is_some_and(Track::takes_notes)
        };
        let selected = self.now.track;
        let i = std::iter::once(selected)
            .chain((0..self.live.armed.len()).filter(|&i| self.live.armed(i)))
            .find(|&i| fits(i))
            .context("Launch a note clip on this track first")?;
        self.midi_ready()?;
        self.live.dub = Some(Dub {
            track: i,
            recorder: Recorder::default(),
            since: self.moment(),
            played: vec![self.live.heard[i].clone()],
            merged: None,
        });
        self.status = format!(
            "Overdub on {} • play along, O ends it",
            self.now.session.tracks[i].lane.name
        );
        Ok(())
    }
    pub(super) fn dub_end(&mut self) {
        if self.live.dub.is_some() {
            if let Err(e) = self.dub_merge(true) {
                self.status = format!("{e:#}");
            }
            self.live.dub = None;
        }
    }
    fn dub_tick(&mut self) -> Result<()> {
        self.dub_merge(false)
    }
    /// Write finished phrases into the clip. `force` ends held notes.
    fn dub_merge(&mut self, force: bool) -> Result<()> {
        let now = self.moment();
        let Some(dub) = &mut self.live.dub else {
            return Ok(());
        };
        if dub.recorder.is_empty() || !(force || dub.recorder.idle()) {
            return Ok(());
        }
        let Some(clock) = self.play.as_ref().map(Playback::clock) else {
            return Ok(());
        };
        let end = dub.tick(now);
        let played = std::mem::take(&mut dub.recorder).finish(end);
        let (i, since) = (dub.track, dub.since);
        let t = &self.now.session.tracks[i];
        let (seq, play) = (t.sequence()?, self.now.session.play);
        let mut added = vec![];
        for (_, n) in played {
            let time = |tick: u32| since + Duration::from_secs_f64(tick as f64 / Dub::RATE);
            let from = clock.frame_at(time(n.tick)).unwrap_or(0.).round() as u64;
            let e = dub.played.iter().rev().find(|e| e.frame <= from);
            let Some((e, clip)) = e.and_then(|e| Some((e, e.clip.as_ref()?))) else {
                continue;
            };
            let motion = Motion::new(clip, e.bpm);
            let Some(step) = motion.at(e.from, from - e.frame) else {
                continue;
            };
            // Held over the loop point, a note ends there.
            let last = clip.offset + step.bounds.1;
            let source = clip.offset + step.pos;
            let len = (n.len as f64 / Dub::RATE * RATE as f64).round() as u64;
            // Effects are not in the way: they play what is written.
            let timing = timing(t, clip, &play)?;
            let tick = timing.tick(source).round() as u32;
            let stop = timing.tick((source + len).min(last)).round() as u32;
            if tick < seq.ticks() {
                added.push(Note {
                    tick,
                    len: stop.min(seq.ticks()).saturating_sub(tick).max(1),
                    ..n
                });
            }
        }
        if added.is_empty() {
            return Ok(());
        }
        // One overdub is one undo step, however often the clip goes round.
        let whole = dub.merged == Some(self.now.id) && self.saved != self.now.id;
        let mut next = self.now.clone();
        next.session.add_notes(i, &added)?;
        let base = std::mem::replace(&mut self.now, next);
        if whole {
            self.serial += 1;
            self.now.id = self.serial;
            self.redo.clear();
        } else {
            self.commit(base);
        }
        if let Some(dub) = &mut self.live.dub {
            dub.merged = Some(self.now.id);
        }
        self.rebuild()?;
        let n = added.len();
        self.status = format!("{n} note{} added", if n == 1 { "" } else { "s" });
        Ok(())
    }

    // --------------------------------------------------------------- input

    /// The track that a take or an overdub is on, or the selected one.
    pub(super) fn live_listener(&self) -> usize {
        let dub = self.live.dub.as_ref().map(|d| d.track);
        let take = self.live.take.as_ref().map(|t| t.track);
        dub.or(take).unwrap_or(self.now.track)
    }
    /// One message from the controller while clips play.
    pub(super) fn live_midi(&mut self, at: Instant, message: LiveMidi) {
        if let Some(dub) = &mut self.live.dub {
            let tick = dub.tick(at);
            // A full recorder keeps what it has.
            let _ = dub.recorder.event(tick, message);
        } else if let Some(Take {
            source: Source::Notes(events),
            ..
        }) = &mut self.live.take
        {
            if events.len() < 200_000 {
                events.push((at, message));
            }
        }
    }
}
