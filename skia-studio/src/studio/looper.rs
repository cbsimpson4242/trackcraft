// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording into slots while clips play, and adding notes to a clip as it
//! loops round.
//!
//! A take begins and ends on launch points. Shortly before its end the engine
//! gets what is recorded so far, so the loop starts on time. Once the last
//! moments have arrived, the finished take replaces it without a seam and
//! joins the project as one undo step.
use super::{
    midi::notetools::Bent,
    record::{input_picks, struck, GRIDS},
    *,
};
use crate::session::key::Pull;
use crate::session::{LiveMidi, Note, Recorder, PPQ};
use audio::{
    performance::Clock,
    takes::{journal, Lane, Reel, Tap, Watch},
    Launch,
};
use session::{
    launcher::{Motion, Quantum},
    mixed::Kind as Holds,
    notefx::{Song, Spot, Timing},
    takes::{Input, Pass as Shot, Place},
    Clip as Region, Track,
};
use std::time::Duration;

#[path = "looper/rounds.rs"]
pub(super) mod rounds;

/// Frames before the end of a take at which the engine is told. It renders
/// about a tenth of a second ahead of the speakers.
const LEAD: u64 = RATE as u64 * 35 / 100;
/// Head start for a launch point that must be prepared first.
const AHEAD: u64 = RATE as u64 / 10;
/// How long after the end the last input may still arrive.
const TRAIL: u64 = RATE as u64 / 8;

/// A track, a slot and what is recorded into it.
type Aim = (usize, usize, Holds);

/// One slot that is recorded into.
struct Item {
    track: usize,
    slot: usize,
    /// Which recording its audio is in, and which file of that. None for notes.
    file: Option<(usize, usize)>,
    /// There was a clip, which gets another take.
    over: bool,
}
pub(super) struct Take {
    items: Vec<Item>,
    reels: Vec<Reel>,
    /// The first of them comes from a device.
    device: bool,
    watch: Watch,
    /// Delay of the output, as it tells.
    output: f64,
    /// Where each take starts in its file, once that had to be decided.
    skips: Option<Vec<i64>>,
    events: Vec<(Instant, LiveMidi, usize, Option<Pull>)>,
    /// What plug-ins have sent, if a track records that.
    notes: Vec<audio::Sent>,
    pub start: u64,
    end: Option<u64>,
    /// Goes round again and again, each time as another take.
    round: rounds::Round,
    /// Play it from its end on. Otherwise something else is launched there.
    again: bool,
    /// The engine has a first version, with this round of it.
    sent: Option<usize>,
    /// Finds the files again if the program dies, and whether it knows yet
    /// where they belong.
    journal: Option<journal::Open>,
    noted: bool,
}
impl Take {
    pub fn is(&self, track: usize, slot: usize) -> bool {
        self.items
            .iter()
            .any(|i| (i.track, i.slot) == (track, slot))
    }
    /// The tracks and slots that it goes to.
    pub fn slots(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.items.iter().map(|i| (i.track, i.slot))
    }
    fn on(&self, track: usize) -> bool {
        self.items.iter().any(|i| i.track == track)
    }
    #[cfg(test)]
    pub fn received(&self) -> usize {
        self.events.len()
    }
    #[cfg(test)]
    pub fn reels(&self) -> &[Reel] {
        &self.reels
    }
}
/// When the notes of a launched clip sound.
fn timing(s: &Session, t: &Track, clip: &Region, (from, spot): (u64, Spot)) -> Result<Timing> {
    let bpm = t.sequence()?.bpm;
    let lean = s.lean(t, clip).map(|g| g.on(from, spot, session::rate::Grid::default()));
    Ok(Timing::new(bpm, t.lane.swing, lean, s.rate))
}
/// Swing and groove delay offbeats when notes are played. Move recorded ones
/// the other way first, so they sound where they were played.
fn unswing(notes: &mut [Note], t: &Track, s: &Session, spot: Spot) -> Result<()> {
    if t.sequence().is_err() {
        // It has no notes yet, so there is nothing that they would swing with.
        return Ok(());
    }
    let per = 60. * RATE as f64 / (t.sequence()?.bpm.f64() * PPQ as f64);
    let clip = Region::default();
    if t.lane.swing > 0 || s.lean(t, &clip).is_some() {
        let timing = timing(s, t, &clip, (0, spot))?;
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
    /// Held keys that were brought into the key of the project.
    bent: Vec<Bent>,
    /// The moment tick zero of the recorder stands for.
    since: Instant,
    /// The last transitions of its track.
    played: Vec<Launch>,
    /// The revision that holds this overdub's notes already.
    merged: Option<u64>,
}
impl Dub {
    /// Ticks here are fine enough to stand in for time.
    const RATE: f64 = session::RATE as f64;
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
    /// The same for notes that begin somewhere on the timeline. Pairs of
    /// sixteenths are counted from the bar.
    pub(super) fn unswing(&self, notes: &mut [Note], t: &Track, start: u64) -> Result<()> {
        if t.sequence().is_err() {
            return Ok(());
        }
        let map = self.now.session.sections();
        let line = tempo::last_line(&map, start, Section::measure);
        let count = self.now.session.counter(t.sequence()?.bpm, line);
        let phase = count.ticks((start - line) as f64).round() as u32 % (session::STEP * 2);
        notes.iter_mut().for_each(|n| n.tick += phase);
        // Where tick zero lies now, for a groove that moves along curves.
        let before = -f64::from(phase) / f64::from(PPQ);
        let zero = self.now.session.ahead(start, before) as i64;
        unswing(notes, t, &self.now.session, Spot::at(zero))?;
        notes
            .iter_mut()
            .for_each(|n| n.tick = n.tick.saturating_sub(phase));
        Ok(())
    }
    pub(super) fn taking(&self, track: usize) -> bool {
        self.live.take.as_ref().is_some_and(|t| t.on(track))
    }
    /// Record into a slot from the next launch point on.
    pub(super) fn take_begin(&mut self, i: usize, j: usize) -> Result<()> {
        ensure!(i < self.now.session.tracks.len(), "Choose a track");
        ensure!(self.now.session.slot_free(i, j), "Choose an empty slot");
        ensure!(self.live.armed(i), "Arm this track first with A");
        let all = self.take_slots(i, j, false)?;
        ensure!(!all.is_empty(), "Choose an input for this track first");
        self.take_start(all)
    }
    /// Which slots a recording on a track goes into that begins at one: a slot
    /// holds one clip, so the audio goes into the next free one if notes are
    /// recorded at the same time. A track without an input has none for audio.
    /// `over` puts another take on what is there, whatever kind that is.
    fn take_slots(&self, i: usize, j: usize, over: bool) -> Result<Vec<Aim>> {
        let s = &self.now.session;
        let lane = &s.tracks.get(i).context("Choose a track")?.lane;
        let mut kinds: Vec<Holds> = Holds::ALL.into();
        kinds.retain(|k| lane.records(*k));
        if let Some(c) = lane.slot(j).filter(|_| over) {
            kinds = vec![lane.kind(c)];
        }
        kinds.retain(|k| *k == Holds::Notes || lane.record.input != Input::None);
        let mut free = (j..session::launcher::MAX_SCENES)
            .filter(|&k| s.slot_free(i, k) && !(over && k == j));
        let mut out = vec![];
        for kind in kinds {
            let slot = if over && out.is_empty() { Some(j) } else { free.next() };
            let full = || told!("{name} has no free slot after scene {j}", name = lane.name, j);
            out.push((i, slot.with_context(full)?, kind));
        }
        Ok(out)
    }
    /// Record into every armed track at once: the focused scene, or the next
    /// one that is free on that track. `over` puts another take on what is in
    /// the focused scene.
    pub(super) fn take_all(&mut self, over: bool) -> Result<()> {
        if self.live.take.is_some() {
            return self.take_finish(true);
        }
        let j = self.live.slot;
        let s = &self.now.session;
        let count = s.scene_count();
        let mut armed = self.armed_tracks();
        if armed.is_empty() && over {
            armed.push(self.now.track);
        }
        ensure!(!armed.is_empty(), "Arm a track first with A");
        let mut all = vec![];
        for i in armed {
            let lane = &s.tracks[i].lane;
            let free = (j..count).any(|k| s.slot_free(i, k));
            ensure!(
                over || free,
                "{name} has no free slot after scene {j}",
                name = lane.name,
                j
            );
            all.extend(self.take_slots(i, j, over)?);
        }
        // Without an input there is nothing to put in a slot.
        ensure!(
            !all.is_empty(),
            "Choose an input for the armed tracks first"
        );
        self.take_start(all)
    }
    fn take_start(&mut self, slots: Vec<Aim>) -> Result<()> {
        ensure!(
            self.live.take.is_none(),
            "Slots are being recorded. Finish them first"
        );
        let mut tracks = slots.iter().map(|x| x.0);
        tracks.try_for_each(|i| self.recordable(i))?;
        let s = &self.now.session;
        let swept = |x: &Aim| s.sweep(session::launcher::Rail::Track(x.0), x.1).is_some();
        ensure!(
            !slots.iter().any(swept),
            "This slot has an automation clip. Choose another one"
        );
        let input = |x: &Aim| {
            let input = s.tracks[x.0].lane.record.input;
            (x.2 == Holds::Audio).then_some(input)
        };
        let inputs: Vec<_> = slots.iter().map(input).collect();
        ensure!(
            !inputs.contains(&Some(Input::None)),
            "Choose an input for this track first"
        );
        let notes: Vec<usize> = slots
            .iter()
            .zip(&inputs)
            .filter(|x| x.1.is_none())
            .map(|x| x.0 .0)
            .collect();
        let sends = notes.iter().any(|i| self.notes_from(*i).is_some());
        if notes.iter().any(|i| self.notes_from(*i).is_none()) {
            self.notes_ready()?;
        }
        let channels = inputs.iter().flatten().map(|i| i.channels()).max();
        let channels = channels.unwrap_or(0);
        let keep = self.keep()?;
        let (mut reels, mut taps, mut files) = (vec![], vec![], vec![]);
        if channels > 0 {
            self.line_ready(channels)?;
            let line = self.tape.line_mut()?;
            let mut lanes = vec![];
            for (&(i, ..), input) in slots.iter().zip(&inputs) {
                if let Some(input) = input.filter(|i| !i.inside()) {
                    lanes.push(Lane {
                        name: self.now.session.tracks[i].lane.name.clone(),
                        picks: input_picks(input, line.channels),
                    });
                }
            }
            reels.push(line.record(&keep, &lanes, self.now.session.chosen)?);
        }
        let mut outside = 0;
        for (&(i, ..), input) in slots.iter().zip(&inputs) {
            files.push(match input {
                None => None,
                Some(x) if x.inside() => {
                    let s = &self.now.session;
                    let (tap, reel) = Tap::new(s, *x, &keep, &s.tracks[i].lane.name)?;
                    taps.push(tap);
                    reels.push(reel);
                    Some((reels.len() - 1, 0))
                }
                Some(_) => {
                    outside += 1;
                    Some((0, outside - 1))
                }
            });
        }
        self.dub_end();
        self.live_start(None)?;
        let q = self.now.session.launch_quantum();
        let p = self.play.as_ref().context("Start the transport first")?;
        if !taps.is_empty() {
            p.record_from(taps);
        }
        if sends {
            p.sent();
            p.note_down(true);
        }
        let start = p.next_boundary(q, AHEAD);
        let mut items = vec![];
        for (&(track, slot, _), file) in slots.iter().zip(files) {
            // Whatever plays on this track makes room.
            p.plan(track, None, true, start)?;
            let over = self.now.session.tracks[track].lane.slot(slot).is_some();
            items.push(Item {
                track,
                slot,
                file,
                over,
            });
        }
        let bars = self.now.session.launcher.take_bars;
        // Another take of a clip lasts as long as the clip does.
        let same = items.iter().filter(|i| i.over).filter_map(|i| {
            let c = self.now.session.tracks[i.track].lane.launched(i.slot)?;
            Some(c.len)
        });
        let same = same.max();
        let end = match (same, bars) {
            (Some(len), _) => Some(start + len),
            (_, 0) => None,
            _ => Some(p.bars_after(start, bars)),
        };
        ensure!(end.unwrap_or(start) < MAX_FRAMES, "At the timeline limit");
        let mut round = self.take_round(&items)?;
        let end = end.map(|end| round.set(start, end));
        let output = p.latency();
        let named = items.iter().filter_map(|i: &Item| {
            let (reel, file) = i.file?;
            Some(journal::Entry {
                name: self.now.session.tracks[i.track].lane.name.clone(),
                file: reels[reel].files[file].original.clone(),
                place: start as i64,
            })
        });
        let lanes: Vec<_> = named.collect();
        let journal = match lanes.is_empty() {
            true => None,
            false => Some(journal::Open::new(
                &keep.dir,
                journal::Journal {
                    title: self.title.clone(),
                    file: self.file.clone(),
                    lanes,
                    start,
                    ..Default::default()
                },
            )?),
        };
        self.live.take = Some(Take {
            items,
            reels,
            device: channels > 0,
            watch: Watch::default(),
            output,
            skips: None,
            events: vec![],
            notes: vec![],
            start,
            end,
            round,
            again: true,
            sent: None,
            journal,
            noted: false,
        });
        self.status = match (same, bars) {
            (Some(_), _) => say("Recording another take from the next launch point").into(),
            (_, 0) => {
                say("Recording from the next launch point • press the slot again to loop it").into()
            }
            (_, 1) => say("Recording one bar from the next launch point, then looping").into(),
            (_, n) => said!("Recording {n} bars from the next launch point, then looping", n),
        };
        if let Some(take) = self.live.take.as_ref().filter(|t| t.round.many()) {
            self.status = take.round.says(bars == 0 && same.is_none()).into();
        }
        Ok(())
    }
    /// End an open take at the next launch point. `again` loops it from there.
    pub(super) fn take_finish(&mut self, again: bool) -> Result<()> {
        let q = self.now.session.launch_quantum();
        let (Some(take), Some(p)) = (&mut self.live.take, &self.play) else {
            return Ok(());
        };
        if take.sent.is_some() {
            return Ok(());
        }
        let next = p.next_boundary(q, AHEAD);
        if next <= take.start {
            // Not begun yet: there is nothing to keep.
            let items: Vec<_> = take.items.iter().map(|i| (i.track, i.slot)).collect();
            items.iter().try_for_each(|i| p.cancel(i.0))?;
            if let Some(take) = self.live.take.take() {
                self.take_drop(take, false);
            }
            self.status = match items[..] {
                [(_, slot)] => said!("Recording into slot {slot} cancelled", slot = slot + 1),
                _ => say("Recording cancelled").into(),
            };
            return Ok(());
        }
        // Without quantization a loop still needs some length.
        let end = next.max(take.start + RATE as u64 / 4);
        if again && take.round.many() {
            let soon = p.next_boundary(Quantum::Off, AHEAD);
            if let Some((end, says)) = take.round.finish(take.start, take.end, (soon, end)) {
                take.end = Some(end);
                self.status = says.into();
                return self.take_tick();
            }
        }
        take.end = Some(take.end.map_or(end, |e| e.min(end)));
        take.again = again;
        self.status = say("Take ends at the next launch point").into();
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
        // A scene without a clip here leaves the recording alone.
        let hit = take.items.iter().any(|i| {
            let lane = &self.now.session.tracks[i.track].lane;
            track.is_none_or(|t| t == i.track) && slot.is_none_or(|j| lane.slot(j).is_some())
        });
        if hit {
            self.take_finish(false)?;
        }
        Ok(())
    }

    /// What was played into one slot in one round, as a pass over its clip. The
    /// round is given by its first frame and its length.
    fn take_shot(
        &self,
        take: &Take,
        k: usize,
        (from, len): (u64, u64),
        clock: &Clock,
    ) -> Result<Shot> {
        let item = &take.items[k];
        let t = &self.now.session.tracks[item.track];
        let start = take.start + from;
        let mut made = session::takes::Take::default();
        if let Some((reel, file)) = item.file {
            let name = take.reels[reel].files[file].original.file_name();
            made.file = name.unwrap_or_default().to_string_lossy().into_owned();
            made.rate = take.reels[reel].rate;
        } else {
            let (bpm, bend) = self.keys_like(t);
            let frame = |at| clock.count_at(at).unwrap_or(take.start as f64) - take.output;
            let mine: Vec<_> = match self.notes_from(item.track) {
                Some(from) => self.sent_notes(item.track, from, &take.notes),
                None => {
                    let own = take.events.iter();
                    let own = own.filter(|e| self.hears(item.track, e.2, e.1));
                    let own = own.map(|e| (frame(e.0), e.1, e.3));
                    self.corrected(item.track, own, |f| {
                        clock.timeline(f.round().max(0.) as u64)
                    })
                }
            };
            made.notes = struck(
                mine.into_iter(),
                (start, start + len),
                &self.now.session.counter(bpm, take.start),
                bend,
                // What is held over into another round is not struck there.
                from == 0,
            )?;
            let lap = self.play.as_ref().and_then(|p| p.lap());
            let spot = Spot {
                song: Song::new(start as i64, lap),
                ahead: 0,
            };
            unswing(&mut made.notes, t, &self.now.session, spot)?;
        }
        Ok(Shot {
            start: 0,
            len,
            take: made,
            over: item.over && !self.recorder().replace,
        })
    }
    /// Its slot, or the next free one if another clip was put there since.
    fn take_place(&self, take: &Take, k: usize) -> usize {
        let item = &take.items[k];
        if item.over {
            return item.slot;
        }
        // The other kind that is recorded with it has one, too.
        let others = take.items[..k].iter().enumerate();
        let others = others.filter(|x| x.1.track == item.track);
        let theirs: Vec<usize> = others.map(|x| self.take_place(take, x.0)).collect();
        let s = &self.now.session;
        (item.slot..session::launcher::MAX_SCENES)
            .find(|&j| s.slot_free(item.track, j) && !theirs.contains(&j))
            .unwrap_or(item.slot)
    }
    /// Whether this is what goes on playing on its track once it is recorded.
    /// A track plays one slot at a time, so audio beside notes waits.
    fn take_first(take: &Take, k: usize) -> bool {
        let track = take.items[k].track;
        take.items[..k].iter().all(|i| i.track != track)
    }
    /// Where in its file each take begins.
    fn take_skips(&self, take: &Take) -> Option<Vec<i64>> {
        if take.skips.is_some() {
            return take.skips.clone();
        }
        let offset = self.recorder().offset;
        let each = take.reels.iter().enumerate();
        each.map(|(k, r)| {
            let began = r.began()?;
            let place = match k > 0 || !take.device {
                true => began as i64,
                false => {
                    let line = self.tape.line_ref()?;
                    take.watch.place(line, take.output, offset, began)?
                }
            };
            Some(take.start as i64 - place)
        })
        .collect()
    }
    pub(super) fn take_tick(&mut self) -> Result<()> {
        self.dub_tick()?;
        let Some(mut take) = self.live.take.take() else {
            return Ok(());
        };
        match self.take_step(&mut take) {
            Ok(true) => Ok(()),
            Ok(false) => {
                self.live.take = Some(take);
                Ok(())
            }
            Err(e) => {
                // The tracks are silent now, not stuck in a take.
                if let Some(p) = &self.play {
                    for i in &take.items {
                        let _ = p.halt(Some(i.track));
                    }
                }
                let kept = self.take_drop(take, true);
                Err(match kept {
                    Some(path) => e.context(told!("Partial take kept at {path}", path)),
                    None => e,
                })
            }
        }
    }
    /// Close the files of a take that has no place. Returns where one is.
    fn take_drop(&mut self, mut take: Take, keep: bool) -> Option<String> {
        self.take_close(&mut take);
        if let Some(j) = take.journal.take() {
            match keep {
                true => self.takes_unsaved(j),
                false => j.close(),
            }
        }
        let mut out = None;
        for f in take.reels.iter().flat_map(|r| &r.files) {
            if keep {
                out = Some(f.original.display().to_string());
            } else {
                let _ = std::fs::remove_file(&f.original);
            }
        }
        out
    }
    fn take_close(&mut self, take: &mut Take) {
        if take.device {
            if let Ok(line) = self.tape.line_mut() {
                line.finish();
            }
        }
        if let Some(p) = self.play.as_ref().filter(|p| !p.done()) {
            p.note_down(false);
            p.record_from(vec![]);
        }
        for r in &mut take.reels {
            let _ = r.stop();
        }
    }
    /// One refresh of a running take. True once it is part of the project.
    fn take_step(&mut self, take: &mut Take) -> Result<bool> {
        let Some(p) = &self.play else {
            return Ok(false);
        };
        let clock = p.clock();
        let now = self.moment();
        let at = clock.frame_at(now).unwrap_or(p.performed() as f64);
        take.output = p.latency();
        take.notes.extend(p.sent());
        if take.device {
            let line = self.tape.line_ref().context("The input was lost")?;
            take.watch.look(&clock, line, now);
            take.watch.lag(line, take.output);
            ensure!(!line.failed(), "Input interrupted while recording a slot");
        }
        ensure!(
            !take.reels.iter().any(Reel::failed),
            "The take cannot be written"
        );
        let lost: u64 = take.reels.iter().map(|r| r.lost().0).sum();
        if lost > 0 {
            self.status = said!("{lost} frames were lost   •   Silence stands in their place", lost);
        }
        if !take.noted {
            if let Some(skips) = self.take_skips(take) {
                take.noted = true;
                if let Some(j) = &mut take.journal {
                    let files = take.items.iter().filter_map(|i| i.file);
                    for (e, (reel, _)) in j.now.lanes.iter_mut().zip(files) {
                        e.place = take.start as i64 - skips[reel];
                    }
                    j.write()?;
                }
            }
        }
        let Some(end) = take.end else {
            return Ok(false);
        };
        let ready = self.take_skips(take).is_some();
        if take.sent.is_none() && ready && at + LEAD as f64 >= end as f64 {
            // The engine asks for the start of the loop before the take is
            // over. That part is recorded, since a take is longer than this.
            self.take_send(take, end, &clock)?;
        }
        if at < (end + TRAIL) as f64 {
            return Ok(false);
        }
        let skips = self.take_skips(take).context("The input never started")?;
        // Wait for the last frames, but not for a device that is gone.
        let len = (end - take.start) as i64;
        let mut all = take.reels.iter().zip(&skips);
        let missing = all.any(|(r, skip)| (r.received() as i64) < skip + len);
        if missing && at < (end + 4 * TRAIL) as f64 {
            return Ok(false);
        }
        self.take_keep(take, end, &clock, skips)?;
        Ok(true)
    }
    /// Let the engine have the take before it is complete.
    fn take_send(&mut self, take: &mut Take, end: u64, clock: &Clock) -> Result<()> {
        let skips = self.take_skips(take).context("The input never started")?;
        take.skips = Some(skips.clone());
        let p = self.play.as_ref().context("Start the transport first")?;
        let plan = self.now.session.launcher.plays;
        let (plays, (from, len)) = take.round.plays(end - take.start, plan);
        for (k, item) in take.items.iter().enumerate() {
            if !Self::take_first(take, k) {
                continue;
            }
            let old = &self.now.session.tracks[item.track];
            let shot = self.take_shot(take, k, (from, len), clock)?;
            let slot = self.take_place(take, k);
            match item.file {
                // Nothing plays them yet.
                None if !old.takes_notes() => continue,
                None => {
                    let mut s = self.now.session.phrased()?;
                    s.lay_in_slot(item.track, slot, &[shot], false)?;
                    p.bank(item.track, old, &s.tracks[item.track], &self.now.session)?;
                    // What comes next is compared with what the engine has.
                    if let Some(base) = &mut self.live.base {
                        base.tracks[item.track] = s.tracks[item.track].clone();
                    }
                }
                Some((reel, file)) => {
                    let mut t = old.clone();
                    let count = self.now.session.scene_count().max(slot + 1);
                    let clip = Region {
                        offset: old.media_for(Holds::Audio).frames + from,
                        len,
                        audio: old.takes_notes(),
                        launch: old.lane.slot(slot).and_then(|c| c.launch.clone()),
                        ..Region::default()
                    };
                    let all = (0..count)
                        .map(|j| old.lane.launched(j).map(std::borrow::Cow::into_owned))
                        .collect();
                    t.lane.slots.insert(all)[slot] = Some(clip);
                    let tape = &take.reels[reel].files[file].tape;
                    let s = &self.now.session;
                    p.bank_tape(item.track, &t, slot, tape, skips[reel] + from as i64, s)?;
                }
            }
            if take.again {
                p.plan(item.track, Some(slot), false, end)?;
            }
        }
        take.sent = Some(plays);
        Ok(())
    }
    /// Make the finished take part of the project.
    fn take_keep(
        &mut self,
        take: &mut Take,
        end: u64,
        clock: &Clock,
        skips: Vec<i64>,
    ) -> Result<()> {
        self.take_close(take);
        let mut jobs = vec![];
        let mut keys = vec![];
        let mut count = 0;
        let named = self.names_clips();
        let long = end - take.start;
        let cuts = take.round.cuts(long);
        // The one that is heard already, if the engine has one.
        let plan = self.now.session.launcher.plays;
        let plays = take.sent.unwrap_or(take.round.plays(long, plan).0);
        for (k, item) in take.items.iter().enumerate() {
            let shots = cuts.iter().enumerate().map(|(n, cut)| {
                let mut shot = self.take_shot(take, k, *cut, clock)?;
                shot.take.mark = take.round.mark(n);
                Ok(shot)
            });
            let shots = shots.collect::<Result<Vec<_>>>()?;
            let notes: usize = shots.iter().map(|s| s.take.notes.len()).sum();
            count += notes + usize::from(item.file.is_some());
            let tape = item
                .file
                .map(|(r, f)| (take.reels[r].files[f].tape.clone(), skips[r]));
            if item.file.is_none() && notes > 0 {
                keys.push((item.track, self.take_place(take, k)));
            }
            let place = self.take_place(take, k);
            jobs.push((item.track, place, shots, tape, !item.over && named));
        }
        let status = match (cuts.len(), take.items.len()) {
            (1, 1) => say("Take kept in its slot").into(),
            (1, _) => say("Takes kept in their slots").into(),
            (n, _) => told!("{n} takes kept   •   Number {plays} of them plays on", n, plays = plays + 1),
        };
        self.grid_change(&status, |s| {
            for (i, slot, mut shots, tape, named) in jobs {
                if let Some((tape, skip)) = tape {
                    let t = s.tracks.get_mut(i).context("Track removed")?;
                    for (shot, cut) in shots.iter_mut().zip(&cuts) {
                        let from = t.append_tape(&tape, skip + cut.0 as i64, shot.len)?;
                        shot.take.from = Some(from);
                    }
                }
                s.lay_rounds(i, slot, &shots, Some(plays), false)?;
                if named {
                    s.name_new(&[(i, session::takes::Place::Slot(slot))]);
                }
            }
            Ok(())
        })?;
        match take.journal.take() {
            Some(j) => self.takes_unsaved(j),
            // Nothing but this program has the notes, so a copy is made soon.
            None => self.panel.soon(),
        }
        if count == 0 {
            self.status = say("No notes received. The slot loops in silence").into();
            return Ok(());
        }
        // A step of its own, so that one undo gives back how it was played.
        let (grid, name) = GRIDS[self.recorder().grid as usize % GRIDS.len()];
        if grid > 0 && !keys.is_empty() {
            self.grid_change(&told!("Take moved to {name}", name), |s| {
                keys.into_iter().try_for_each(|(i, slot)| {
                    s.quantize_last(i, session::takes::Place::Slot(slot), grid, cuts.len())
                })
            })?;
        }
        Ok(())
    }
    /// The transport has stopped at a performance frame. Keep what is there.
    pub(super) fn take_stop(&mut self, end: u64, clock: &Clock) -> Result<()> {
        self.dub_end();
        let Some(mut take) = self.live.take.take() else {
            return Ok(());
        };
        if end <= take.start {
            self.status = say("Stopped before the take began. Nothing recorded").into();
            self.take_drop(take, false);
            return Ok(());
        }
        if take.round.over(end - take.start) {
            take.end = Some(take.end.map_or(end, |e| e.min(end)));
        } else if take.end.is_none_or(|e| e > end) {
            // Whole bars, or the first one with a silent rest.
            let map = self.now.session.sections();
            let next = |at: u64| tempo::next_line(&map, at, Section::measure);
            let mut last = next(take.start);
            while next(last) <= end {
                last = next(last);
            }
            take.end = Some(last);
        }
        let end = take.end.unwrap_or(end);
        let notes = take.items.iter().all(|i| i.file.is_none());
        if notes && take.events.is_empty() && take.notes.is_empty() {
            self.status = say("No notes received").into();
            return Ok(());
        }
        let kept = match self.take_skips(&take) {
            Some(skips) => self.take_keep(&mut take, end, clock, skips),
            None => Err(anyhow!("The input never started")),
        };
        if let Err(e) = kept {
            let path = self.take_drop(take, true);
            return Err(e.context(match path {
                Some(path) => told!("Take kept at {path}", path),
                None => say("The notes were not kept").into(),
            }));
        }
        Ok(())
    }

    // ------------------------------------------------------------- overdub

    pub(super) fn dub_toggle(&mut self) -> Result<()> {
        if self.live.dub.is_some() {
            self.dub_end();
            self.status = say("Overdub off").into();
            return Ok(());
        }
        ensure!(self.live.take.is_none(), "Finish the take first");
        // The clip that plays has to be one of notes.
        let fits = |i: usize| {
            let t = self.now.session.tracks.get(i);
            let slot = self.live.sounding(i);
            slot.is_some_and(|j| t.is_some_and(|t| t.lane.keys_at(Place::Slot(j))))
        };
        let selected = self.now.track;
        let i = std::iter::once(selected)
            .chain((0..self.live.armed.len()).filter(|&i| self.live.armed(i)))
            .find(|&i| fits(i))
            .context("Launch a note clip on this track first")?;
        self.notes_ready()?;
        self.live.dub = Some(Dub {
            track: i,
            recorder: Recorder::default(),
            bent: vec![],
            since: self.moment(),
            played: self.live.heard.get(&i).cloned().into_iter().collect(),
            merged: None,
        });
        self.status = said!(
            "Overdub on {name} • play along, O ends it",
            name = self.now.session.tracks[i].lane.name
        );
        Ok(())
    }
    pub(super) fn dub_end(&mut self) {
        if self.live.dub.is_some() {
            if let Err(e) = self.dub_merge(true) {
                self.status = said!("{e:#}", e);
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
        let seq = t.sequence()?;
        let lap = self.play.as_ref().and_then(|p| p.lap());
        let mut added: Vec<(usize, Vec<Note>)> = vec![];
        for (_, n) in played {
            let time = |tick: u32| since + Duration::from_secs_f64(tick as f64 / Dub::RATE);
            let from = clock.frame_at(time(n.tick)).unwrap_or(0.).round() as u64;
            let e = dub.played.iter().rev().find(|e| e.frame <= from);
            let known = e.and_then(|e| Some((e, e.clip.as_ref()?, e.slot?)));
            let Some((e, clip, slot)) = known else {
                continue;
            };
            let motion = Motion::new(clip, e.bpm, e.rate);
            let Some(step) = motion.at(e.from, from - e.frame) else {
                continue;
            };
            // Held over the loop point, a note ends there.
            let last = clip.offset + step.bounds.1;
            let source = clip.offset + step.pos;
            let len = (n.len as f64 / Dub::RATE * RATE as f64).round() as u64;
            // Effects are not in the way: they play what is written.
            let round = motion.turn((e.from, e.from, 0), from - e.frame);
            let spot = Spot {
                song: Song::new(from as i64 - round.since as i64, lap),
                ahead: 0,
            };
            let place = (clip.offset + round.from, spot);
            let timing = timing(&self.now.session, t, clip, place)?;
            let tick = timing.tick(source).round() as u32;
            let stop = timing.tick((source + len).min(last)).round() as u32;
            if tick < seq.ticks() {
                let n = Note {
                    tick,
                    len: stop.min(seq.ticks()).saturating_sub(tick).max(1),
                    ..n
                };
                match added.iter_mut().find(|a| a.0 == slot) {
                    Some(a) => a.1.push(n),
                    None => added.push((slot, vec![n])),
                }
            }
        }
        if added.is_empty() {
            return Ok(());
        }
        // One overdub is one undo step, however often the clip goes round.
        let whole = dub.merged == Some(self.now.id) && self.saved != self.now.id;
        let mut next = self.now.clone();
        next.session.use_phrases_everywhere()?;
        for (slot, notes) in &added {
            next.session.overdub(i, Place::Slot(*slot), notes)?;
        }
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
        let n: usize = added.iter().map(|a| a.1.len()).sum();
        self.status = counted!(n, "{n} note added", "{n} notes added").into();
        Ok(())
    }

    // --------------------------------------------------------------- input

    /// One message from a controller while clips play.
    pub(super) fn live_midi(&mut self, at: Instant, message: LiveMidi, slot: usize) {
        let dub = self.live.dub.as_ref().map(|d| d.track);
        if let Some(i) = dub {
            if !self.hears(i, slot, message) {
                return;
            }
        }
        let pull = self.midi.roll.tools.correct;
        if let Some(mut dub) = self.live.dub.take() {
            let tick = dub.tick(at);
            let message = self.corrects(dub.track, &mut dub.bent, self.cursor, message);
            // A full recorder keeps what it has.
            let _ = dub.recorder.event(tick, message);
            self.live.dub = Some(dub);
        } else if let Some(take) = &mut self.live.take {
            let notes = take.items.iter().any(|i| i.file.is_none());
            if notes && take.events.len() < 200_000 {
                take.events.push((at, message, slot, pull));
            }
        }
    }
}
