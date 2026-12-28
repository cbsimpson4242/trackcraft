// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies on the piano roll: the notes of one clip, or those of all clips of
//! the track along the timeline.
//!
//! The ticks of one clip count from the start of its content, whatever comes
//! before that on the track. Notes of the clips beside it are shown faintly
//! where the timeline has them and cannot be touched. In the view of all clips
//! ticks count from the start of the song. An edit there goes to the clip under
//! each note. What a loop repeats is faint there, as its first round stands for
//! all of them.
//!
//! A note that is drawn where its clip does not show it draws the clip out to
//! the end of that bar, as far as the clips beside it leave room. Clips that
//! loop stay as they are. In the view of all clips, a note between two clips
//! draws out the one that ends in the same bar or begins in it, and is a clip of
//! that bar otherwise.
use super::super::roll::tools::Ghost;
use super::*;
use crate::session::{clips::Repeat, flow::Flow, takes::Place, Clip, Note, Track};
use std::collections::{BTreeMap, HashSet};

/// Notes of other clips that are drawn at most.
const MOST: usize = 20_000;

/// What is open: a clip of the arrangement or of a slot, a clip that is not
/// there yet, or all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Clip(Place),
    New,
    All,
}
/// The same for the title of the roll. A clip has a name and may be linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    All,
    New,
    Clip(String, bool),
}
/// Where a clip lies in the view of all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub clip: usize,
    pub from: f64,
    pub to: f64,
    /// The tick of its content at `from`, and ticks of the song in one of them.
    first: f64,
    rate: f64,
    repeat: Option<Repeat>,
}
impl Stretch {
    /// The tick of its content at one of the song.
    fn own(&self, tick: u32) -> u32 {
        let t = self.first + (tick as f64 - self.from) / self.rate;
        let t = t.round().max(0.) as u32;
        match self.repeat {
            Some(r) if t >= r.end() => r.from + (t - r.from) % r.len,
            _ => t,
        }
    }
    fn holds(&self, tick: u32) -> bool {
        (self.from - 0.5..self.to - 0.5).contains(&(tick as f64))
    }
}

type Known = (u64, usize, Look);
#[derive(Default)]
pub struct Sheet {
    /// All clips instead of one.
    pub all: bool,
    /// A slot of the launcher instead of the selected clip, and the track.
    pub slot: Option<(usize, usize)>,
    /// A track of an older project as it is once it is edited.
    own: Option<((u64, usize), Track)>,
    known: Option<Known>,
    /// The clip on ticks of the roll.
    pub clip: Option<Clip>,
    /// In the view of all: where they are, and the clip and the note of its
    /// content behind each note of the roll.
    pub parts: Vec<Stretch>,
    origins: Vec<(usize, Note)>,
    /// What the status line said about which clip.
    said: Option<(Known, String)>,
}

impl Studio {
    /// The selected track with clips that have notes of their own, which it may
    /// not have before the first edit.
    pub(in crate::studio) fn sheet_track(&self) -> Option<&Track> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let source = (self.now.id, self.now.track);
        let own = self.midi.sheet.own.as_ref().filter(|o| o.0 == source);
        match t.lane.phrased() {
            true => Some(t),
            false => own.map(|o| &o.1),
        }
    }
    fn sheet_ready(&mut self) {
        let source = (self.now.id, self.now.track);
        let Some(t) = self.now.session.tracks.get(self.now.track) else {
            return self.midi.sheet.own = None;
        };
        // Same preconditions the session enforces before rendering notes.
        let long = t.lane.sequence.is_none() && t.media.frames > RATE as u64 * 8;
        if t.lane.phrased() || long || t.sequence().is_err() {
            return self.midi.sheet.own = None;
        }
        if self.midi.sheet.own.as_ref().is_none_or(|o| o.0 != source) {
            let mut own = t.clone();
            self.midi.sheet.own = own.adopt().is_ok().then_some((source, own));
        }
    }
    /// What the roll shows now.
    pub(in crate::studio) fn sheet_look(&self) -> Look {
        let sheet = &self.midi.sheet;
        let Some(t) = self.sheet_track() else {
            return Look::New;
        };
        if sheet.all {
            return Look::All;
        }
        let slot = sheet.slot.filter(|s| s.0 == self.now.track);
        let places = slot.map(|s| Place::Slot(s.1)).into_iter();
        let mut places = places.chain([Place::Clip(self.now.clip)]);
        let found = places.find(|p| t.lane.at_place(*p).is_some_and(|c| c.notes.is_some()));
        found.map_or(Look::New, Look::Clip)
    }
    /// The clip that the note tools are about.
    pub(in crate::studio) fn sheet_place(&self) -> Option<Place> {
        let t = self.sheet_track()?;
        let own = Place::Clip(self.now.clip);
        match self.sheet_look() {
            Look::Clip(p) => Some(p),
            Look::All => t.lane.at_place(own)?.notes.as_ref().map(|_| own),
            Look::New => None,
        }
    }
    /// The notes of that clip, with the settings of the track's sound. Without
    /// a clip there are only the latter.
    pub(in crate::studio) fn sheet_notes(&mut self) -> Result<Sequence> {
        self.sheet_ready();
        let t = self
            .sheet_track()
            .context("Select a synth, drum or sampler track")?;
        match self.sheet_place() {
            Some(p) => t.content(p),
            None => {
                let mut seq = t.sequence()?;
                seq.clear_notes();
                seq.bars = self.prefs.set.bars;
                Ok(seq)
            }
        }
    }
    /// The notes of the open clip, for whoever only looks at them.
    pub(in crate::studio) fn sheet_own(&self) -> Option<Sequence> {
        let own;
        let t = match self.sheet_track() {
            Some(t) => t,
            None => {
                let mut t = self.now.session.tracks.get(self.now.track)?.clone();
                t.adopt().ok()?;
                own = t;
                &own
            }
        };
        let place = self.sheet_place().unwrap_or(Place::Clip(self.now.clip));
        t.content(place).ok()
    }

    /// Bring the roll up to date with the selected track, clip and playhead.
    pub(in crate::studio) fn roll_sync(&mut self) {
        self.sheet_ready();
        self.midi.roll.snap = self.snap;
        let look = self.sheet_look();
        let source = (self.now.id, self.sheet_number(look));
        let known = (self.now.id, self.now.track, look);
        let ready = self.sheet_track().is_some();
        if !ready {
            self.midi.roll.unload();
            self.midi.sheet.clip = None;
        } else if self.midi.roll.source() != Some(source) || !self.midi.roll.ready() {
            self.sheet_load(look, source);
        }
        let m = &mut self.midi;
        m.roll.grid = m.step.unwrap_or(GRIDS[m.grid].0);
        m.roll.len = LENGTHS[m.length].0;
        m.roll.velocity = m.velocity;
        // Words about a clip follow to the next one.
        let said = self.midi.sheet.said.as_ref();
        if said.is_some_and(|s| s.0 != known && s.1 == self.status) {
            self.sheet_tell();
        }
        if !ready {
            return;
        }
        let clip = self.sheet_clip(look);
        self.midi.sheet.clip = clip;
        let Some(t) = self.sheet_track() else { return };
        let Some(c) = &self.midi.sheet.clip else {
            return;
        };
        let ticks = self.midi.roll.ticks();
        let play = &self.now.session.play;
        let groove = play.groove_of(t, c);
        let time = Clock::new(t, u32::MAX).with(groove, c);
        let arranged = !matches!(look, Look::Clip(Place::Slot(_)));
        let fold = |tick: f64| match c.repeat() {
            Some(r) if tick >= r.end() as f64 => {
                r.from as f64 + (tick - r.from as f64) % r.len as f64
            }
            _ => tick,
        };
        let here = c.start <= self.cursor && self.cursor < c.end() && arranged;
        let playhead = here.then(|| fold(time.tick(c.offset + self.cursor - c.start)));
        let (first, last) = (time.tick(c.offset), time.tick(c.offset + c.len));
        let turn = match look {
            Look::Clip(Place::Slot(_)) if c.cue().looped => {
                let (a, b) = c.loop_range();
                Some((time.tick(c.offset + a), time.tick(c.offset + b)))
            }
            _ => c.repeat().map(|r| (r.from as f64, r.end() as f64)),
        };
        let window = match (look, turn) {
            (Look::All, _) => None,
            (_, Some((_, end))) => Some((first, last.min(end).max(first))),
            _ => Some((first, last.min(ticks as f64))),
        };
        let map = self.now.session.sections();
        let tick = |frame: u64| time.tick(c.offset + frame - c.start);
        let meters = roll::meters::Meters::under(&map, (c.start, c.end()), tick);
        let within = |at: &u64| arranged && (c.start..=c.end()).contains(at);
        let cues = self.now.session.cues.iter().map(|f| f.frame);
        let marks = cues.filter(within).map(|at| fold(tick(at))).collect();
        let a = &self.arrange;
        let lanes = a.lanes.as_ref().is_none_or(|l| l.contains(&self.now.track));
        let range = a
            .range
            .filter(|r| lanes && arranged && r.0 < c.end() && r.1 > c.start);
        let range = range.map(|(a, b)| (tick(a.max(c.start)), tick(b.min(c.end()))));
        let around = (self.midi.sheet.known != Some(known)).then(|| self.sheet_beside(look));
        let roll = &mut self.midi.roll;
        (roll.playhead, roll.window, roll.turn) = (playhead, window, turn);
        (roll.meters, roll.groove) = (meters, groove);
        (roll.hold.marks, roll.range) = (marks, range);
        if let Some(around) = around {
            let before = around.iter().any(|g| g.tick < 0.);
            let behind = around.iter().any(|g| g.tick >= ticks as f64);
            let bar = |on: bool| if on { BAR as f64 } else { 0. };
            roll.sides = (
                bar(before && look != Look::All),
                bar(behind && look != Look::All),
            );
            roll.around = around;
            let parts = self.midi.sheet.parts.iter();
            self.midi.roll.parts = parts.map(|p| (p.from, p.to)).collect();
            self.midi.sheet.known = Some(known);
        }
        self.tools_sync();
    }
    /// What the roll knows a clip by. It is still the same one after others
    /// have come before it.
    fn sheet_number(&self, look: Look) -> usize {
        let t = self.sheet_track();
        let content = |p: Place| Some(t?.lane.at_place(p)?.notes.as_ref()?.phrase as usize);
        let code = match look {
            Look::New => 0,
            Look::All => 1,
            Look::Clip(p) => content(p).unwrap_or(0) + 2,
        };
        self.now.track + (code << 16)
    }
    fn sheet_load(&mut self, look: Look, source: (u64, usize)) {
        let mut parts = vec![];
        let mut origins = vec![];
        let (notes, ticks) = match look {
            Look::All => {
                parts = self.stretches();
                let (all, end) = self.all_notes(&parts);
                let mut notes = vec![];
                for (n, clip, own) in all {
                    notes.push(n);
                    origins.push((clip, own));
                }
                (notes, end)
            }
            _ => match self.sheet_notes() {
                Ok(s) => (s.notes, s.bars * BAR),
                Err(_) => return self.midi.roll.unload(),
            },
        };
        self.midi.roll.load(source, notes, ticks);
        (self.midi.sheet.parts, self.midi.sheet.origins) = (parts, origins);
        self.midi.sheet.known = None;
    }
    /// The clip with its source on ticks of the roll.
    fn sheet_clip(&self, look: Look) -> Option<Clip> {
        let t = self.sheet_track()?;
        let map = self.now.session.sections();
        match look {
            Look::Clip(p) => t.on_content(t.lane.at_place(p)?),
            // It would lie on the bar of the playhead.
            Look::New => {
                let bar = session::tempo::at(&map, self.cursor).count(self.cursor).0;
                let start = session::tempo::bar(&map, bar);
                let len = Sequence::new(t.sequence().ok()?.bpm, 1).frames();
                Some(Clip {
                    start: start.min(self.cursor),
                    len: len * u64::from(self.midi.roll.ticks() / BAR).max(1),
                    ..Clip::default()
                })
            }
            Look::All => Some(Clip {
                len: session::MAX_FRAMES - 1,
                straight: true,
                flow: Some(Flow::along(&map)),
                ..Clip::default()
            }),
        }
    }
    /// Notes of other clips, on ticks of the roll.
    fn sheet_beside(&self, look: Look) -> Vec<Ghost> {
        let mut out = vec![];
        let (Some(t), Some(c)) = (self.sheet_track(), &self.midi.sheet.clip) else {
            return out;
        };
        let track = self.now.track;
        if look == Look::All {
            let ends = t.clip_ends();
            for p in &self.midi.sheet.parts {
                let c = &t.lane.clips[p.clip];
                let mut seen = HashSet::new();
                t.each_note(c, ends[p.clip], |x| {
                    // Those can be edited, as `all_notes` has it.
                    let first = x.share.0 == 0. && seen.insert(x.index);
                    if first || out.len() == MOST {
                        return;
                    }
                    out.push(Ghost {
                        track,
                        key: x.note.key,
                        tick: p.from + x.at * p.rate,
                        len: (x.to - x.at) * p.rate,
                    });
                });
            }
            return out;
        }
        let Look::Clip(Place::Clip(own)) = look else {
            return out;
        };
        // Beats beside the clip go on as they would if it went on.
        let time = Clock::new(t, u32::MAX).with(None, c);
        let at = |frame: u64| {
            let by = frame as i64 - c.start as i64;
            match by + c.offset as i64 {
                x if x >= 0 => time.tick(x as u64),
                x => time.tick(0) + x as f64 / time.rate(),
            }
        };
        let far = |frame: u64| (at(frame), frame);
        for (j, end) in t.clip_ends().into_iter().enumerate() {
            let other = &t.lane.clips[j];
            if j == own || other.is_blank() || out.len() == MOST {
                continue;
            }
            let bar = BAR as f64;
            let near =
                far(end).0 > -bar && far(other.start).0 < self.midi.roll.ticks() as f64 + bar;
            if !near {
                continue;
            }
            t.each_note(other, end, |x| {
                let (from, to) = (at(x.start), at(x.end.min(end)));
                let covered = x.start >= c.start && x.start < c.end() && !other.linked_to(c);
                if to > from && !covered && out.len() < MOST {
                    out.push(Ghost {
                        track,
                        key: x.note.key,
                        tick: from,
                        len: to - from,
                    });
                }
            });
        }
        out
    }

    // --------------------------------------------------------- all of them

    fn stretches(&self) -> Vec<Stretch> {
        let Some(t) = self.sheet_track() else {
            return vec![];
        };
        let map = self.now.session.sections();
        let beat = |frame: u64| session::tempo::beat(&map, frame as f64) * session::PPQ as f64;
        let mut out = vec![];
        for (clip, end) in t.clip_ends().into_iter().enumerate() {
            let c = &t.lane.clips[clip];
            let place = Place::Clip(clip);
            let shown = t
                .shown(place)
                .filter(|_| c.notes.is_some() && end > c.start);
            let Some((first, last)) = shown else { continue };
            let (from, whole) = (beat(c.start), beat(c.end()));
            let rate = (whole - from) / (last - first).max(1e-6);
            // Where notes keep to the tempo of the song, ticks are the same.
            let rate = if (rate - 1.).abs() < 1e-3 { 1. } else { rate };
            let repeat = c.repeat();
            let first = match repeat {
                Some(r) if first >= r.end() as f64 => {
                    r.from as f64 + (first - r.from as f64) % r.len as f64
                }
                _ => first,
            };
            let near = from.round();
            let from = if (from - near).abs() < 0.02 {
                near
            } else {
                from
            };
            out.push(Stretch {
                clip,
                from,
                to: beat(end),
                first,
                rate,
                repeat,
            });
        }
        out
    }
    /// Notes on ticks of the song, with their clips and what they are there,
    /// and the ticks that all of it takes.
    fn all_notes(&self, parts: &[Stretch]) -> (Vec<(Note, usize, Note)>, u32) {
        let mut out = vec![];
        let Some(t) = self.sheet_track() else {
            return (out, BAR);
        };
        let ends = t.clip_ends();
        for p in parts {
            let zero = t.content_start(Place::Clip(p.clip));
            let mut seen = HashSet::new();
            t.each_note(&t.lane.clips[p.clip], ends[p.clip], |x| {
                if x.share.0 > 0. || !seen.insert(x.index) {
                    return;
                }
                let own = Note {
                    tick: x.note.tick - zero,
                    ..x.note
                };
                let tick = (p.from + x.at * p.rate).round().max(0.) as u32;
                let len = (x.note.len as f64 * p.rate).round().max(1.) as u32;
                out.push((
                    Note {
                        tick,
                        len,
                        ..x.note
                    },
                    p.clip,
                    own,
                ));
            });
        }
        out.sort_by_key(|x| (x.0.tick, x.0.key));
        out.dedup_by_key(|x| (x.0.tick, x.0.key));
        let end = parts.iter().map(|p| p.to).fold(0., f64::max);
        let last = out.iter().map(|x| x.0.tick + x.0.len).max().unwrap_or(0);
        let bars = (end.ceil() as u32).max(last).div_ceil(BAR) + 1;
        (out, bars.max(4) * BAR)
    }

    // --------------------------------------------------------------- edits

    /// Render one finished edit and commit it as one undo step.
    pub(in crate::studio) fn roll_apply(&mut self, edit: Edit) -> Result<()> {
        self.finish_write();
        ensure!(edit.notes.len() <= MAX_NOTES, "This sequence is full");
        let look = self.sheet_look();
        if edit.notes == self.midi.roll.notes() {
            let source = (self.now.id, self.sheet_number(look));
            self.midi.roll.accept(source, edit);
            self.status = "Nothing to change".into();
            return Ok(());
        }
        let added = edit.notes.len() == self.midi.roll.notes().len() + 1;
        self.midi.last = None;
        if look == Look::All {
            return self.all_apply(edit);
        }
        let mut seq = self.sheet_notes()?;
        let new = fresh(&seq.notes, &edit.notes);
        seq.notes.clone_from(&edit.notes);
        seq.bars = edit.bars;
        let chance = seq.notes.iter().any(|n| !n.ops.is_default());
        if seq.seed == 0 && chance {
            seq.seed = self.fresh_seed();
        }
        let label = edit.label.clone();
        let front = self.sheet_set(&label, seq, &new)?;
        let mut edit = edit;
        if front > 0 {
            // Bars far ahead of the clip stayed with those it was copied from.
            let by = front * BAR;
            let keep: Vec<bool> = edit.notes.iter().map(|n| n.tick >= by).collect();
            let mut kept = keep.iter();
            edit.notes.retain(|_| *kept.next().unwrap_or(&false));
            let mut kept = keep.iter();
            edit.picked.retain(|_| *kept.next().unwrap_or(&false));
            edit.notes.iter_mut().for_each(|n| n.tick -= by);
            edit.cursor.0 = edit.cursor.0.saturating_sub(by);
            self.midi.roll.shift(by);
        }
        self.midi.last = added.then_some(edit.cursor);
        let look = self.sheet_look();
        let source = (self.now.id, self.sheet_number(look));
        if let Some(Ok(own)) = self
            .sheet_place()
            .zip(self.sheet_track())
            .map(|(p, t)| t.content(p))
        {
            edit.bars = own.bars;
            if own.notes == edit.notes {
                self.midi.roll.accept(source, edit);
                self.midi.sheet.known = None;
            }
        }
        self.roll_sync();
        Ok(())
    }
    /// Put other notes and settings into the clip that the note tools are about,
    /// or into a new one. `new` are ticks of notes that it should show. Returns
    /// how many bars of its content stayed behind.
    pub(in crate::studio) fn sheet_set(
        &mut self,
        status: &str,
        seq: Sequence,
        new: &[(u32, u32)],
    ) -> Result<u32> {
        self.sheet_ready();
        let place = self.sheet_place();
        let t = self
            .sheet_track()
            .context("Select a synth, drum or sampler track")?;
        let (voice, swing) = (t.lane.voice, t.lane.swing);
        let start = self
            .midi
            .sheet
            .clip
            .as_ref()
            .map_or(self.cursor, |c| c.start);
        let mut front = 0;
        let mut laid = None;
        let map = self.now.session.sections();
        self.midi_apply(status, |s, i| match place {
            Some(p) => {
                front = put(s, i, p, seq, voice, swing, new)?;
                Ok(())
            }
            None => {
                let mut whole = s.tracks[i].sequence()?;
                let notes = seq.notes.clone();
                let bars = seq.bars;
                whole = Sequence {
                    notes: std::mem::take(&mut whole.notes),
                    phrases: std::mem::take(&mut whole.phrases),
                    bars: whole.bars,
                    ..seq
                };
                s.resequence(i, whole, voice, swing)?;
                if !notes.is_empty() {
                    let beat = session::tempo::beat(&map, start as f64);
                    let end = session::tempo::frame(&map, beat + f64::from(bars) * 4.);
                    laid = Some(s.lay_notes(i, start, end, notes)?);
                }
                Ok(())
            }
        })?;
        if let Some(clip) = laid {
            self.now.clip = clip;
        }
        Ok(front)
    }
    fn all_apply(&mut self, edit: Edit) -> Result<()> {
        let parts = self.midi.sheet.parts.clone();
        let origins = self.midi.sheet.origins.clone();
        let old: Vec<Note> = self.midi.roll.notes().to_vec();
        let (gone, new) = differ(&old, &edit.notes);
        // What goes and what comes, for each clip.
        let mut jobs: BTreeMap<usize, (Vec<Note>, Vec<Note>)> = BTreeMap::new();
        for k in gone {
            let (clip, own) = origins[k];
            jobs.entry(clip).or_default().0.push(own);
        }
        let mut open = vec![];
        for n in new {
            match parts.iter().rfind(|p| p.holds(n.tick)) {
                Some(p) => {
                    let own = Note {
                        tick: p.own(n.tick),
                        len: ((n.len as f64 / p.rate).round() as u32).max(1),
                        ..n
                    };
                    jobs.entry(p.clip).or_default().1.push(own);
                }
                None => open.push(n),
            }
        }
        let meters = self.midi.roll.meters.clone();
        let map = self.now.session.sections();
        let seed = self.fresh_seed();
        let frame = |tick: f64| session::tempo::frame(&map, tick / session::PPQ as f64);
        let mut selected = self.now.clip;
        self.midi_apply(&edit.label.clone(), |s, i| {
            // Clips that are linked change once.
            let mut done: Vec<(Place, Vec<Note>, Vec<Note>)> = vec![];
            for (clip, (gone, new)) in jobs {
                let l = &s.tracks[i].lane;
                let c = l.clips.get(clip).context("The clip is gone")?;
                let same = |d: &&mut (Place, Vec<Note>, Vec<Note>)| {
                    l.at_place(d.0).is_some_and(|x| x.linked_to(c))
                };
                match done.iter_mut().find(same) {
                    Some(d) => {
                        d.1.extend(gone);
                        d.2.extend(new);
                    }
                    None => done.push((Place::Clip(clip), gone, new)),
                }
            }
            for (place, gone, new) in done {
                let l = &s.tracks[i].lane;
                let (voice, swing) = (l.voice, l.swing);
                let mut seq = s.content(i, place)?;
                seq.notes.retain(|n| !gone.contains(n));
                let end = new.iter().map(|n| n.tick + n.len).max().unwrap_or(0);
                seq.bars = seq.bars.max(end.div_ceil(BAR));
                seq.notes.extend(new);
                seq.tidy();
                if seq.seed == 0 && seq.notes.iter().any(|n| !n.ops.is_default()) {
                    seq.seed = seed;
                }
                s.set_content(i, place, seq, voice, swing)?;
            }
            // Notes outside of all clips, a bar at a time.
            while let Some(n) = open.first().copied() {
                let size = meters.sizes(n.tick).0;
                let from = meters.floor(n.tick, size);
                let to = from + size;
                let (here, rest) = open.into_iter().partition(|n| (from..to).contains(&n.tick));
                open = rest;
                selected = fill_gap(s, i, here, (from, to), &frame)?;
            }
            Ok(())
        })?;
        self.now.clip = selected.min(self.now.session.tracks[self.now.track].lane.clips.len() - 1);
        self.midi.roll.cursor = edit.cursor;
        self.roll_sync();
        Ok(())
    }

    // ----------------------------------------------------- from clip to clip

    fn no_clip(by: i32) -> &'static str {
        match by > 0 {
            true => "This is the last clip",
            false => "This is the first clip",
        }
    }
    /// Why there is no such clip to go to.
    pub(in crate::studio) fn roll_clip_refusal(&self, by: i32) -> Option<&'static str> {
        match self.sheet_track() {
            None => Some("Select a synth, drum or sampler track"),
            Some(_) => self
                .roll_clip_next(by)
                .is_none()
                .then_some(Self::no_clip(by)),
        }
    }
    fn roll_clip_next(&self, by: i32) -> Option<Place> {
        let t = self.sheet_track()?;
        match self.sheet_look() {
            Look::Clip(Place::Slot(own)) => {
                let filled = |j: &usize| t.lane.slot(*j).is_some_and(|c| c.notes.is_some());
                let count = self.now.session.scene_count();
                let next = match by > 0 {
                    true => (own + 1..count).find(filled),
                    false => (0..own).rev().find(filled),
                };
                next.map(Place::Slot)
            }
            _ => {
                let mut all: Vec<_> = t.lane.clips.iter().enumerate().collect();
                all.retain(|(_, c)| c.notes.is_some());
                all.sort_by_key(|(j, c)| (c.start, *j));
                let now = all.iter().position(|(j, _)| *j == self.now.clip);
                let next = match (now, by > 0) {
                    (Some(k), true) => all.get(k + 1),
                    (Some(k), false) => k.checked_sub(1).map(|k| &all[k]),
                    (None, _) => all.first(),
                };
                next.map(|(j, _)| Place::Clip(*j))
            }
        }
    }
    /// Open the next clip of the track in time, or the next filled slot.
    pub(in crate::studio) fn roll_clip_step(&mut self, by: i32) -> Result<()> {
        self.release()?;
        self.roll_sync();
        ensure!(
            self.midi.roll.ready(),
            "Select a synth, drum or sampler track"
        );
        let place = self.roll_clip_next(by);
        let place = place.context(Self::no_clip(by))?;
        match place {
            Place::Clip(j) => {
                self.midi.sheet.slot = None;
                self.now.clip = j;
                self.pick_clips(vec![(self.now.track, j)]);
            }
            Place::Slot(j) => self.midi.sheet.slot = Some((self.now.track, j)),
        }
        self.roll_sync();
        self.midi.roll.show_clip();
        self.sheet_tell();
        Ok(())
    }
    pub(in crate::studio) fn roll_all_clips(&mut self) -> Result<()> {
        self.release()?;
        self.roll_sync();
        ensure!(
            self.midi.roll.ready(),
            "Select a synth, drum or sampler track"
        );
        let clip = self.midi.sheet.clip.as_ref().map(|c| c.start);
        self.midi.sheet.all ^= true;
        self.roll_sync();
        if let (true, Some(start)) = (self.midi.sheet.all, clip) {
            // It begins where the clip does.
            let map = self.now.session.sections();
            let tick = session::tempo::beat(&map, start as f64) * session::PPQ as f64;
            self.midi.roll.go_to(tick);
        }
        self.sheet_tell();
        Ok(())
    }
    /// What the title of the roll says, and whether the clip is linked.
    pub fn sheet_title(&self) -> Title {
        if self.sheet_look() == Look::All {
            return Title::All;
        }
        let clip = self.sheet_track().zip(self.sheet_place());
        match clip.and_then(|(t, p)| t.lane.at_place(p)) {
            Some(c) => {
                let name = match self.sheet_look() {
                    Look::Clip(Place::Slot(j)) => self.slot_name(self.now.track, j),
                    _ => c.name().into(),
                };
                Title::Clip(name, c.linked())
            }
            None => Title::New,
        }
    }
    /// Say in the status line what is open.
    fn sheet_tell(&mut self) {
        self.status = self.sheet_says();
        let known = (self.now.id, self.now.track, self.sheet_look());
        self.midi.sheet.said = Some((known, self.status.clone()));
    }
    /// What is open in words.
    fn sheet_says(&self) -> String {
        if self.sheet_look() == Look::All {
            return "All clips of the track   •   Edits go to the clip under each note".into();
        }
        let Some((t, p)) = self.sheet_track().zip(self.sheet_place()) else {
            return "No clip here   •   Draw a note to make one".into();
        };
        let Some(c) = t.lane.at_place(p) else {
            return String::new();
        };
        let mut out = match p {
            Place::Clip(j) => format!("Clip {}", j + 1),
            Place::Slot(j) => format!("Clip in scene {}", j + 1),
        };
        if !c.name().is_empty() {
            out += &format!("   •   {}", c.name());
        }
        match t.lane.links(p) {
            0 => {}
            1 => out += "   •   Linked to 1 other clip",
            n => out += &format!("   •   Linked to {n} other clips"),
        }
        if c.repeat().is_some() {
            out += "   •   Loops";
        }
        out
    }
}
/// Change a clip's content and let it show these ticks. Returns how many bars
/// stayed behind.
pub(in crate::studio) fn put(
    s: &mut Session,
    i: usize,
    p: Place,
    seq: Sequence,
    voice: Voice,
    swing: u8,
    new: &[(u32, u32)],
) -> Result<u32> {
    let old = s.content(i, p)?;
    let shown = s.tracks[i].shown(p).context("Select a clip of notes")?;
    let (ticks, bars) = (seq.ticks(), seq.bars);
    let front = s.set_content(i, p, seq, voice, swing)?;
    let mut want = (u32::MAX, 0);
    // One that showed all there was goes on doing so.
    if bars > old.bars && shown.1 >= old.ticks() as f64 - 1. {
        want = (shown.0.max(0.) as u32, ticks);
    }
    for (from, to) in new {
        let hidden = f64::from(*to) <= shown.0 || f64::from(*from) >= shown.1;
        if hidden {
            want.0 = want.0.min(from / BAR * BAR);
            want.1 = want.1.max((from / BAR + 1) * BAR);
        }
    }
    if want.0 < want.1 {
        let by = front * BAR;
        s.reach(i, p, (want.0.saturating_sub(by), want.1.saturating_sub(by)))?;
    }
    Ok(front)
}
/// Notes between clips: in the one that ends or begins in the same bar, or in a
/// new one. Returns the clip.
fn fill_gap(
    s: &mut Session,
    i: usize,
    notes: Vec<Note>,
    (from, to): (u32, u32),
    frame: &impl Fn(f64) -> u64,
) -> Result<usize> {
    let t = &s.tracks[i];
    let ends = t.clip_ends();
    let first = notes.iter().map(|n| n.tick).min().context("No notes")?;
    let at = frame(first.into());
    let (a, b) = (frame(from.into()), frame(to.into()));
    let real = |c: &Clip| c.notes.is_some();
    let clips = || {
        t.lane
            .clips
            .iter()
            .zip(&ends)
            .enumerate()
            .filter(|(_, (c, _))| real(c))
    };
    let before = clips()
        .filter(|(_, (_, end))| **end <= at)
        .max_by_key(|(_, (_, end))| **end);
    let behind = clips()
        .filter(|(_, (c, _))| c.start > at)
        .min_by_key(|(_, (c, _))| c.start);
    let before = before.map(|(j, (c, end))| (j, *end, c.repeat().is_none()));
    let behind = behind.map(|(j, (c, _))| (j, c.start, c.repeat().is_none()));
    let a = before.map_or(a, |x| a.max(x.1));
    let b = behind.map_or(b, |x| b.min(x.1));
    let near = [
        before.filter(|x| x.2 && x.1 >= a && x.1 <= at && x.1 > frame(from.into())),
        behind.filter(|x| x.2 && x.1 <= b && x.1 < frame(to.into())),
    ];
    if let Some((j, edge, _)) = near.into_iter().flatten().next() {
        // Draw it out over the bar, and lay the notes on what that shows.
        let left = edge > at;
        let by = if left {
            a as i64 - edge as i64
        } else {
            b as i64 - edge as i64
        };
        s.resize_clips(&[(i, j)], left, by)?;
        let p = Place::Clip(j);
        let c = s.tracks[i].on_content(&s.tracks[i].lane.clips[j]);
        let c = c.context("The clip is gone")?;
        let time = Clock::new(&s.tracks[i], u32::MAX).with(None, &c);
        let own = |tick: u32| {
            let at = frame(tick.into()).max(c.start);
            time.tick(c.offset + at - c.start).round() as u32
        };
        let l = &s.tracks[i].lane;
        let (voice, swing) = (l.voice, l.swing);
        let mut seq = s.content(i, p)?;
        let end = seq.ticks();
        seq.notes.extend(notes.iter().map(|n| {
            let tick = own(n.tick).min(end - 1);
            Note {
                tick,
                len: own(n.tick + n.len).clamp(tick + 1, end) - tick,
                ..*n
            }
        }));
        seq.tidy();
        s.set_content(i, p, seq, voice, swing)?;
        return Ok(j);
    }
    // Its notes count from the start of the clip.
    let zero = match a > frame(from.into()) {
        true => first,
        false => from,
    };
    let start = frame(zero.into()).max(a);
    let notes = notes.iter().map(|n| Note {
        tick: n.tick - zero,
        len: n.len,
        ..*n
    });
    s.lay_notes(i, start, b.max(start + 1), notes.collect())
}

/// Ticks of notes that one list has and the other has not, if nothing went.
fn fresh(old: &[Note], new: &[Note]) -> Vec<(u32, u32)> {
    let (gone, new) = differ(old, new);
    match gone.is_empty() {
        true => new.iter().map(|n| (n.tick, n.tick + n.len)).collect(),
        false => vec![],
    }
}
/// The places of notes that are gone from an ordered list, and those that are
/// new in another.
fn differ(old: &[Note], new: &[Note]) -> (Vec<usize>, Vec<Note>) {
    let (mut gone, mut fresh) = (vec![], vec![]);
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        match (old.get(i), new.get(j)) {
            (Some(a), Some(b)) if a == b => (i, j) = (i + 1, j + 1),
            (Some(a), b) if b.is_none_or(|b| (a.tick, a.key) <= (b.tick, b.key)) => {
                gone.push(i);
                i += 1;
            }
            (_, Some(b)) => {
                fresh.push(*b);
                j += 1;
            }
            _ => break,
        }
    }
    (gone, fresh)
}
