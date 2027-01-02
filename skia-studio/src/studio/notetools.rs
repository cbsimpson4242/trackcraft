// SPDX-License-Identifier: GPL-3.0-or-later
//! What the note tools need beyond the notes of one sequence: the key of the
//! project and its changes, keyboards for step input, the sound of what lies
//! under the playhead, notes of other tracks, and the names of drum pads.
//! `roll/tools.rs` works on the notes themselves.
use super::*;
use crate::{
    session::key::{self, Pull, Spelling, SCALES},
    studio::{
        lists::Scope,
        palette::{Entry, Pick},
        roll::{
            fold::Fold,
            tools::{
                desk::{self, Look},
                Act, Ghost,
            },
        },
    },
};
use std::sync::Arc;

#[cfg(test)]
#[path = "notetools_tests.rs"]
mod tests;

type ProjectKey = key::Key;
/// Notes of other tracks that are drawn at most.
const GHOSTS: usize = 20_000;
/// The channel of notes heard together.
const CHANNEL: u8 = 14;

/// What was worked out for the roll, and the notes it sounds.
#[derive(Default)]
pub(in crate::studio) struct Desk {
    /// Revision, track, clip and tracks that the ghosts are for.
    ghosts: Option<(u64, usize, super::sheet::Look, Vec<usize>)>,
    pub(super) pads: Option<(u64, usize)>,
    ring: Vec<u8>,
    until: Option<Instant>,
    /// Keys that are down, by channel, and the notes they became.
    bent: Vec<(u8, u8, u8)>,
}
impl Desk {
    pub(super) fn sounding(&self) -> bool {
        self.until.is_some()
    }
}

/// Every key there is to choose, after none at all.
fn all_keys() -> impl Iterator<Item = Option<ProjectKey>> {
    let keys = (0..12u8).flat_map(|r| (0..SCALES.len() as u8).map(move |s| ProjectKey::new(r, s)));
    [None].into_iter().chain(keys.map(Some))
}
fn name_of(key: Option<ProjectKey>) -> String {
    key.map_or("No key".into(), |k| k.label())
}

impl Studio {
    // ------------------------------------------------- the key of the project

    /// The key in force at the playhead.
    pub fn key_here(&self) -> Option<ProjectKey> {
        self.now.session.tonal.at(self.cursor)
    }
    /// Change the key at the playhead, from where it began.
    fn key_set(&mut self, key: Option<ProjectKey>) -> Result<()> {
        let at = self.cursor;
        let label = match key {
            Some(k) => format!("Key {}", k.label()),
            None => "No key".into(),
        };
        if key == self.key_here() {
            self.status = format!("{label} already");
            return Ok(());
        }
        self.arrange_change(&label, |s| {
            s.tonal.set(at, key);
            Ok(())
        })
    }
    /// The same for controllers, which have no pointer to let go of.
    pub(in crate::studio) fn key_put(&mut self, key: Option<ProjectKey>) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        self.key_set(key)
    }
    /// Begin a key at the playhead.
    fn key_begin(&mut self, key: Option<ProjectKey>) -> Result<()> {
        let at = self.cursor;
        let label = format!("{} from {}", name_of(key), self.now.session.position(at));
        self.arrange_change(&label, |s| s.tonal.change(at, key))
    }
    pub(super) fn key_scope(&mut self, change: bool) -> Result<()> {
        self.editable()?;
        self.show_list(if change { Scope::KeyHere } else { Scope::Keys })
    }
    pub(in crate::studio) fn key_choose(&mut self) -> Result<()> {
        self.key_scope(false)
    }
    pub(in crate::studio) fn key_change(&mut self) -> Result<()> {
        self.key_scope(true)
    }
    /// Change one part of the key at the playhead.
    pub(in crate::studio) fn key_turn(&mut self, act: Act, d: i32) -> Result<()> {
        self.editable()?;
        let Some(mut k) = self.key_here() else {
            // From no key, the first turn gives one.
            let mut k = ProjectKey::new(0, 0);
            match act {
                Act::Root => {
                    let name = |i: usize| choices::Row::new(k.letter(i as i32));
                    k.root = choices::choose(None, 12, name, || Ok(0))? as u8;
                }
                Act::Scale => {
                    let name = |i: usize| choices::Row::new(SCALES[i].name);
                    k.scale = choices::choose(None, SCALES.len(), name, || Ok(0))? as u8;
                }
                _ => {}
            }
            return self.key_set(Some(k));
        };
        match act {
            Act::Root => {
                let name = |i: usize| k.letter(i as i32);
                k.root = choices::pick(k.root.into(), d, 12, name)? as u8;
            }
            Act::Scale => {
                let name = |i: usize| SCALES[i].name;
                k.scale = choices::pick(k.scale.into(), d, SCALES.len(), name)? as u8;
            }
            _ => {
                let all = [Spelling::Auto, Spelling::Sharps, Spelling::Flats];
                let name = |s: &Spelling| match s {
                    Spelling::Auto => "Automatic",
                    Spelling::Sharps => "Sharps",
                    Spelling::Flats => "Flats",
                };
                k.spelling = choices::turn(&all, &k.spelling, d, name)?;
            }
        }
        self.key_set(Some(k))
    }
    /// Why there is nothing to remove at the playhead.
    pub(in crate::studio) fn no_key_here(&self) -> Option<&'static str> {
        let t = &self.now.session.tonal;
        let none = t.part(self.cursor).is_none() && t.key.is_none();
        none.then_some("There is no key here")
    }
    /// Take the change before the playhead away, or the key of the start.
    pub(in crate::studio) fn key_remove(&mut self) -> Result<()> {
        if let Some(why) = self.no_key_here() {
            anyhow::bail!(why);
        }
        let at = self.cursor;
        self.arrange_change("Key removed", |s| {
            match s.tonal.part(at) {
                Some(i) => drop(s.tonal.marks.remove(i)),
                None => s.tonal.key = None,
            }
            Ok(())
        })
    }
    /// The change after the playhead, or the one before.
    pub(in crate::studio) fn key_beside(&self, d: i32) -> Option<u64> {
        let t = &self.now.session.tonal;
        match d > 0 {
            true => t.next(self.cursor),
            false => {
                let before = t.marks.iter().rev().map(|m| m.frame);
                let start = [0]
                    .into_iter()
                    .filter(|_| self.cursor > 0 && !t.is_default());
                before.filter(|f| *f < self.cursor).chain(start).next()
            }
        }
    }
    pub(in crate::studio) fn key_step(&mut self, d: i32) -> Result<()> {
        let at = self.key_beside(d).context(match d > 0 {
            true => "No later key change",
            false => "No earlier key change",
        })?;
        self.locate(at)?;
        let last = self.song().saturating_sub(self.span);
        if !(self.start..self.start + self.span).contains(&at) {
            self.start = at.saturating_sub(self.span / 8).min(last);
        }
        self.status = name_of(self.key_here());
        Ok(())
    }
    /// Where the change in force would go, a grid step away.
    pub(in crate::studio) fn key_place(
        &self,
        d: i32,
    ) -> std::result::Result<(usize, u64), &'static str> {
        let t = &self.now.session.tonal;
        let i = t.part(self.cursor).ok_or("Go to a key change first")?;
        let from = t.marks[i].frame;
        // By sixteenths, along whatever the tempo does on the way.
        let to = self.now.session.ahead(from, d as f64 / 4.).max(1);
        let low = i.checked_sub(1).map_or(0, |i| t.marks[i].frame);
        let high = t.marks.get(i + 1).map_or(MAX_FRAMES, |m| m.frame);
        match low < to && to < high {
            true => Ok((i, to)),
            false => Err("Another key change is in the way"),
        }
    }
    /// Move the change in force by a grid step, and the playhead with it.
    pub(in crate::studio) fn key_nudge(&mut self, d: i32) -> Result<()> {
        let (i, to) = self.key_place(d).map_err(|why| anyhow::anyhow!(why))?;
        self.arrange_change("Move key change", |s| {
            s.tonal.marks[i].frame = to;
            Ok(())
        })?;
        self.cursor = to.min(self.now.session.end());
        Ok(())
    }
    /// Rows of the lists that belong to the note tools.
    pub(in crate::studio) fn note_entries(
        &self,
        scope: Scope,
        why: Option<&'static str>,
    ) -> Vec<Entry> {
        let entry = |n: usize, name: String, category: String, about: String| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why,
            pick: Pick::Listed(scope, n),
        };
        if scope == Scope::Behind {
            return self.behind_entries(why);
        }
        if scope == Scope::Ghosts {
            let t = &self.midi.roll.tools;
            let line = |(n, i): (usize, usize)| {
                let l = &self.now.session.tracks[i].lane;
                let on = t.others.contains(&i);
                let about = if on { "Shown behind" } else { "Not shown" };
                let mark = if on { "✓ " } else { "" };
                entry(
                    n,
                    format!("{mark}{}", l.name),
                    format!("Track {}", i + 1),
                    about.into(),
                )
            };
            return self
                .note_tracks()
                .into_iter()
                .enumerate()
                .map(line)
                .collect();
        }
        let line = |(n, key): (usize, Option<ProjectKey>)| match key {
            None => entry(
                n,
                "No key".into(),
                "Key".into(),
                "Every note belongs".into(),
            ),
            Some(k) => {
                let root = i32::from(k.root);
                let notes: Vec<_> = (0..k.count()).map(|i| k.letter(k.nth(i))).collect();
                entry(
                    n,
                    k.label(),
                    format!("Key of {}", k.letter(root)),
                    notes.join("  "),
                )
            }
        };
        all_keys().enumerate().map(line).collect()
    }
    pub(in crate::studio) fn note_entry_start(&self) -> usize {
        let here = self.key_here().map(|k| (k.root, k.scale));
        let all = &mut all_keys();
        all.position(|k| k.map(|k| (k.root, k.scale)) == here)
            .unwrap_or(0)
    }
    pub(in crate::studio) fn note_entry_run(&mut self, scope: Scope, n: usize) -> Result<()> {
        if scope == Scope::Behind {
            return self.behind_run(n);
        }
        if scope == Scope::Ghosts {
            let all = self.note_tracks();
            let i = *all.get(n).context("This is no longer available")?;
            let t = &mut self.midi.roll.tools;
            match t.others.iter().position(|o| *o == i) {
                Some(at) => drop(t.others.remove(at)),
                None => t.others.push(i),
            }
            t.ghosted = !t.others.is_empty();
            // More of them can be chosen until Esc closes the list.
            self.show_list(Scope::Ghosts)?;
            if let Some(p) = &mut self.desk.palette {
                p.at = n;
            }
            return Ok(());
        }
        let key = all_keys().nth(n).context("This is no longer available")?;
        match scope {
            Scope::KeyHere => self.key_begin(key),
            _ => self.key_set(key),
        }
    }

    // ------------------------------------------------------------- the page

    /// Tools that reach beyond the notes. None for those that do not.
    pub(super) fn desk_do(&mut self, act: Act, d: i8) -> Option<Result<()>> {
        Some(match act {
            Act::Open => {
                let t = &mut self.midi.roll.tools;
                (t.open, t.focus) = (true, !(t.open && t.focus));
                self.status = match t.focus {
                    true => "Note tools   •   Arrows, Enter and the letters shown belong to them",
                    false => "The keys belong to the notes again",
                }
                .into();
                Ok(())
            }
            Act::Close => {
                let t = &mut self.midi.roll.tools;
                (t.open, t.focus) = (false, false);
                Ok(())
            }
            Act::Row | Act::Page => {
                self.midi.roll.desk_walk(act, d);
                Ok(())
            }
            Act::Turn | Act::Use => {
                let item = self.midi.roll.desk_row()?;
                let way = match item.look {
                    Look::Do if act == Act::Turn => return Some(Ok(())),
                    Look::Do => item.way,
                    _ => d,
                };
                self.roll_step(Key::Desk(item.act, way))
            }
            Act::Choose => self.key_choose(),
            Act::Change => self.key_change(),
            Act::Unchange => self.key_remove(),
            Act::Root | Act::Scale | Act::Spell => self.key_turn(act, d.into()),
            Act::Steps => {
                let s = &mut self.midi.roll.tools.steps;
                s.on = !s.on;
                let on = s.on;
                self.midi.roll.step_drop();
                self.status = match on {
                    true => format!(
                        "Step input   •   Steps of {}   •   {}",
                        self.midi.roll.desk_value(Act::StepLength),
                        match self.control.ports.listening() {
                            Some(name) => format!("Listening to {name}"),
                            None => format!(
                                "{} lets the letters play, or choose a MIDI input on F4",
                                self.key_text("keys.piano")
                            ),
                        }
                    ),
                    false => "Step input off".into(),
                };
                Ok(())
            }
            Act::Hear => self.roll_step(Key::Audition),
            Act::Sound => {
                let tick = self.scrub_from();
                self.scrub_sound(tick);
                Ok(())
            }
            Act::Scrub => self.scrub(d),
            Act::Ghosts => {
                let on = !self.midi.roll.tools.ghosted;
                if on && self.ghost_tracks().is_empty() {
                    // Nothing was chosen yet, so that is all there is.
                    self.midi.roll.tools.others = self.note_tracks();
                }
                self.midi.roll.tools.ghosted = on;
                self.status = match (on, self.ghost_tracks().len()) {
                    (false, _) => "Ghost notes off".into(),
                    (_, 0) => "No other track has notes".into(),
                    (_, n) => format!("Ghost notes of {}", arrange::count(n, "track")),
                };
                Ok(())
            }
            Act::GhostTracks => match self.note_tracks().is_empty() {
                true => Err(anyhow::anyhow!("No other track has notes")),
                false => self.show_list(Scope::Ghosts),
            },
            Act::Tint => self.note_tint(d.into()),
            Act::Legend => self.note_legend(),
            Act::Behind => self.behind_turn(d.into()),
            Act::BehindTrack => self.behind_list(),
            Act::RowHear => {
                let velocity = self.midi.velocity;
                self.tools_ring(&[(self.midi.roll.cursor.1, velocity)]);
                Ok(())
            }
            _ => return None,
        })
    }
    /// A press on the page itself, or on the mute of a row. False for others.
    pub(super) fn desk_press(&mut self, part: Part) -> Result<bool> {
        match part {
            Part::Tools(page) => {
                let t = &mut self.midi.roll.tools;
                (t.page, t.row, t.top) = (page.into(), 0, 0);
                t.focus = true;
            }
            Part::Panel => self.midi.roll.tools.focus = true,
            Part::RowMute(key) => {
                self.roll_sync();
                self.midi.roll.cursor.1 = key;
                self.roll_command(Key::Desk(Act::RowMute, 1))?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    /// The right button lowers settings. Anything else it leaves alone.
    pub(super) fn desk_secondary(&mut self, act: Act, way: i8) -> Result<()> {
        match desk::item_of(act, way).map(|i| i.look) {
            Some(Look::Value) => self.roll_command(Key::Desk(act, -way)),
            _ => Ok(()),
        }
    }
    /// The wheel over the page goes along its rows.
    pub(super) fn desk_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let inside = |h: &&Hit| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
        let over = self.hits.iter().filter(inside);
        let mine = over.into_iter().any(|h| h.action == Roll(Part::Panel));
        if mine && up != 0. {
            let count = desk::rows(self.midi.roll.tools.page).count();
            let t = &mut self.midi.roll.tools;
            t.row = (t.row as i32 - up.signum() as i32).clamp(0, count as i32 - 1) as usize;
        }
        mine
    }
    /// The arrangement or the inspector has the keys.
    pub fn away_from_panel(&self) -> bool {
        self.arrange.focus || self.inspector.focus
    }
    /// What a tool leaves in the status line and lets be heard.
    pub(super) fn desk_done(&mut self, act: Act, d: i8) {
        let item = desk::item_of(act, d).filter(|i| i.look != Look::Do);
        if let Some(item) = item {
            self.status = format!("{}   •   {}", item.name, self.midi.roll.desk_value(act));
        }
        let roll = &self.midi.roll;
        match act {
            Act::Stamp => {
                let on = |i: &usize| roll.picked(*i);
                let all = (0..roll.notes().len()).filter(on).map(|i| roll.notes()[i]);
                let chord: Vec<_> = all.map(|n| (n.key, n.velocity)).collect();
                self.tools_ring(&chord);
            }
            Act::Fold if roll.tools.fold == Fold::Key && !roll.keyed() => {
                self.status = "Every row belongs   •   Choose a key for the project first".into();
            }
            Act::InKey if roll.tools.in_key && !roll.keyed() => {
                self.status = "Steps are semitones until the project has a key".into();
            }
            Act::Rest | Act::Tie | Act::Back => {
                if act == Act::Tie {
                    self.midi.roll.step_on();
                }
                let grid = self.roll_grid();
                self.midi.roll.step_show(grid);
                let roll = &self.midi.roll;
                let at = roll.meters.place(roll.step_at());
                self.status = format!("{}   •   Next step at {at}", item_name(act));
            }
            _ => {}
        }
    }
    /// Why a tool cannot do anything now.
    pub(in crate::studio) fn desk_refusal(&self, act: Act, way: i8) -> Option<&'static str> {
        match act {
            Act::Unchange => self.no_key_here(),
            Act::GhostTracks => {
                let none = self.note_tracks().is_empty();
                none.then_some("No other track has notes")
            }
            Act::Use | Act::Turn => {
                let item = self.midi.roll.desk_row()?;
                if act == Act::Turn && item.look == Look::Do {
                    return None;
                }
                self.refusal_note(Key::Desk(item.act, item.way))
            }
            act => self.midi.roll.desk_refusal(act, way),
        }
    }
    /// Take what the project and the track say to the roll.
    pub(super) fn tools_sync(&mut self) {
        let s = &self.now.session;
        let Some(t) = s.tracks.get(self.now.track) else {
            return;
        };
        let source = (self.now.id, self.now.track);
        let clip = self.midi.sheet.clip.as_ref();
        let clock = |t, c| Clock::new(t, u32::MAX).with(s.lean(t, c), c);
        // Keys by the ticks where the selected clip plays them.
        let mut keys: Vec<(u32, Option<ProjectKey>)> = vec![];
        if !s.tonal.is_default() {
            let from = clip.map_or(self.cursor, |c| c.start);
            keys.push((0, s.tonal.at(from)));
            if let Some(c) = clip {
                let time = clock(t, c);
                let inside = |m: &&key::Mark| c.start < m.frame && m.frame < c.end();
                for m in s.tonal.marks.iter().filter(inside) {
                    let tick = time.tick(c.offset + m.frame - c.start).round() as u32;
                    keys.retain(|k| k.0 < tick);
                    keys.push((tick, m.key));
                }
            }
        }
        let pads = (self.midi.desk.pads != Some(source)).then(|| {
            let drums = t.lane.sequence.as_ref().is_some_and(|s| s.percussive());
            let name = |k: u8| Some((k, crate::workspace::hit_name(t, k)?));
            (0..128).filter_map(name).filter(|_| drums).collect()
        });
        let others = self.ghost_tracks();
        let wanted = (self.now.id, self.now.track, self.sheet_look(), others);
        let ghosts = (self.midi.desk.ghosts.as_ref() != Some(&wanted)).then(|| {
            let mut out = vec![];
            let Some(c) = clip else { return out };
            let mine = clock(t, c);
            for &i in &wanted.3 {
                // Every note where it is heard, within this clip.
                for (_, x) in s.tracks[i].notes_between((c.start, c.end())) {
                    if out.len() == GHOSTS {
                        break;
                    }
                    let (on, off) = (x.start.max(c.start), x.end.min(c.end()));
                    if on >= off || x.note.ops.mute {
                        continue;
                    }
                    let tick = mine.tick(c.offset + on - c.start);
                    out.push(Ghost {
                        track: i,
                        key: x.note.key,
                        tick,
                        len: mine.tick(c.offset + off - c.start) - tick,
                    });
                }
            }
            out
        });
        let here = self.key_here();
        let m = &mut self.midi;
        let tools = &mut m.roll.tools;
        tools.here = here;
        let mut fresh = tools.keys != keys;
        tools.keys = keys;
        if let Some(pads) = pads {
            (tools.pads, m.desk.pads) = (pads, Some(source));
            fresh = true;
        }
        if let Some(ghosts) = ghosts {
            tools.ghosts = Arc::new(ghosts);
            m.desk.ghosts = Some(wanted);
        }
        if fresh {
            m.roll.refold();
        }
    }
    /// Other tracks with notes.
    fn note_tracks(&self) -> Vec<usize> {
        let all = self.now.session.tracks.iter().enumerate();
        let notes = |t: &session::Track| {
            let l = &t.lane;
            let held = l.sequence.as_ref().is_some_and(|s| !s.notes.is_empty());
            held || l.sequence.is_none() && !l.notes.is_empty()
        };
        all.filter(|(i, t)| *i != self.now.track && notes(t))
            .map(|p| p.0)
            .collect()
    }
    /// Those of them that are shown behind the notes.
    fn ghost_tracks(&self) -> Vec<usize> {
        let t = &self.midi.roll.tools;
        let mut all = self.note_tracks();
        // Layers are there already.
        let layered = |i: &usize| self.layered() && self.layer_list().iter().any(|l| l.track == *i);
        all.retain(|i| t.ghosted && t.others.contains(i) && !layered(i));
        all
    }

    // ---------------------------------------------------------------- sound

    /// Hear several notes together for a moment, as the preview of one note is
    /// heard. The monitor never reaches a take or an export.
    fn tools_ring(&mut self, notes: &[(u8, u8)]) {
        self.tools_hush();
        if notes.is_empty() || !self.midi.roll.audition || !self.tools_ready() {
            return;
        }
        self.tools_strike(notes);
        self.midi.desk.until = Some(Instant::now() + Duration::from_millis(350));
    }
    /// Let notes sound until `tools_change` says otherwise, and end others.
    pub(in crate::studio) fn tools_change(&mut self, gone: &[u8], new: &[(u8, u8)]) {
        self.midi.desk.until = None;
        let ends = |k: u8| gone.contains(&k) || new.iter().any(|n| n.0 == k);
        let (off, kept) = std::mem::take(&mut self.midi.desk.ring)
            .into_iter()
            .partition(|k| ends(*k));
        self.midi.desk.ring = kept;
        let off: Vec<u8> = off;
        for key in off {
            self.tools_send(LiveMidi::Off {
                channel: CHANNEL,
                key,
            });
        }
        if !new.is_empty() && self.tools_ready() {
            self.tools_strike(new);
        }
    }
    /// Notes go on, so the output that they are heard from stays open.
    pub(in crate::studio) fn tools_awake(&mut self) {
        self.midi.heard = Some(Instant::now());
    }
    /// How many notes sound that the note tools or the audition tool struck.
    #[cfg(test)]
    pub(in crate::studio) fn tools_rings(&self) -> usize {
        self.midi.desk.ring.len()
    }
    /// The output for a preview is there, and the instrument of the track.
    fn tools_ready(&mut self) -> bool {
        self.tools_awake();
        if self.hand_answers_here() {
            return true;
        }
        if self.cue().is_none() {
            match audio::audition::Cue::through(&self.rig(), self.now.session.chosen) {
                Ok(cue) => self.midi.idle_cue = Some(cue),
                Err(e) => {
                    self.midi.roll.audition = false;
                    self.status = format!("Note preview off   •   {e}");
                    return false;
                }
            }
        }
        let own = self.midi_arm();
        let track = self.now.session.tracks.get(self.now.track);
        let drums = track.and_then(|t| t.lane.sequence.as_ref());
        own || !drums.is_some_and(|s| s.percussive())
    }
    fn tools_strike(&mut self, notes: &[(u8, u8)]) {
        for &(key, velocity) in notes.iter().take(16) {
            let channel = CHANNEL;
            self.tools_send(LiveMidi::On {
                channel,
                key,
                velocity,
            });
            self.midi.desk.ring.push(key);
        }
        self.midi.heard = Some(Instant::now());
    }
    fn tools_send(&mut self, m: LiveMidi) {
        if self.hand_sample(m) {
            return;
        }
        if let Some(cue) = self.cue() {
            if let Err(e) = cue.send(m) {
                self.status = e.to_string();
            }
        }
    }
    fn tools_hush(&mut self) {
        self.midi.desk.until = None;
        for key in std::mem::take(&mut self.midi.desk.ring) {
            self.tools_send(LiveMidi::Off {
                channel: CHANNEL,
                key,
            });
        }
    }
    pub(super) fn tools_tick(&mut self) {
        if self.midi.desk.until.is_some_and(|t| Instant::now() >= t) {
            self.tools_hush();
        }
    }
    /// The tick under the playhead, or the note cursor where no clip plays.
    fn scrub_from(&self) -> f64 {
        let roll = &self.midi.roll;
        roll.playhead.unwrap_or(roll.cursor.0 as f64)
    }
    fn scrub_sound(&mut self, tick: f64) {
        let here = self.midi.roll.sounding_at(tick.max(0.) as u32);
        // Of several layers, those of the instrument that plays now.
        let deck = self.midi.roll.deck();
        let own = |n: &&session::Note| {
            let card = deck.card(n.ops.layer);
            card.is_none_or(|c| c.track == self.now.track)
        };
        let own = here.iter().filter(own);
        let notes: Vec<_> = own.map(|n| (deck.real(n.key), n.velocity)).collect();
        self.tools_ring(&notes);
        let named = self.midi.roll.key_at(tick as u32);
        let keys: Vec<u8> = notes.iter().map(|n| n.0).collect();
        let what = match (key::chord(&keys, named), keys.first()) {
            (Some(chord), _) => chord,
            (None, Some(_)) => {
                let all = keys.iter().map(|k| key::note_name(*k, named));
                all.collect::<Vec<_>>().join(" ")
            }
            _ => "No notes".into(),
        };
        self.status = format!("{what} at {}", self.midi.roll.meters.place(tick as u32));
    }
    /// Move the playhead along the grid and hear the notes there.
    fn scrub(&mut self, d: i8) -> Result<()> {
        if self.play.is_some() {
            self.pause()?;
        }
        let step = self.midi.roll.grid.max(1) as f64;
        let at = self.scrub_from() / step;
        // A frame is finer than a tick, so a line is met within some of them.
        let to = match d > 0 {
            true => (at + 0.02).floor() + 1.,
            false => (at - 0.02).ceil() - 1.,
        };
        let last = ((self.midi.roll.ticks() as f64 - 1.) / step).floor();
        let tick = to.clamp(0., last) * step;
        self.midi.roll.cursor.0 = tick as u32;
        if self.roll_locate(tick).is_err() {
            // Nothing plays there, but it can be heard all the same.
            self.midi.roll.playhead = None;
        }
        let grid = self.roll_grid();
        self.midi.roll.step_show(grid);
        self.scrub_sound(tick);
        Ok(())
    }

    // ------------------------------------------------------- live keyboards

    /// Bring a note that is being played into the key, if that is wanted. What
    /// follows about the same key goes to the note it became. This is what the
    /// selected track hears. Recordings keep what was played, and bring it into
    /// the key for each track by itself.
    pub(super) fn live_correct(&mut self, frame: u64, m: LiveMidi) -> LiveMidi {
        let pull = self.midi.roll.tools.correct;
        let mut bent = std::mem::take(&mut self.midi.desk.bent);
        let m = bring(&mut bent, m, |k| self.fits(self.now.track, frame, pull, k));
        self.midi.desk.bent = bent;
        m
    }
    /// The key that a played one becomes on a track.
    fn fits(&self, track: usize, frame: u64, pull: Option<Pull>, key: u8) -> u8 {
        let s = &self.now.session;
        let seq = s.tracks.get(track).and_then(|t| t.lane.sequence.as_ref());
        // Drums are no part of a key.
        let pull = pull.filter(|_| !seq.is_some_and(|s| s.percussive()));
        let of = s.tonal.at(frame);
        pull.zip(of).map_or(key, |(pull, of)| of.snap(key, pull))
    }
    /// The same for what was played while a track was recorded, in order: when,
    /// in frames of any clock, and which way notes went to the key then. `at`
    /// says where in the song that is.
    pub(in crate::studio) fn corrected(
        &self,
        track: usize,
        played: impl Iterator<Item = (f64, LiveMidi, Option<Pull>)>,
        at: impl Fn(f64) -> u64,
    ) -> Vec<(f64, LiveMidi)> {
        let mut bent = vec![];
        let one = |(f, m, pull)| {
            let to = |k| self.fits(track, at(f), pull, k);
            (f, bring(&mut bent, m, to))
        };
        played.map(one).collect()
    }
    /// One message for an overdub, which writes it down at once.
    pub(in crate::studio) fn corrects(
        &self,
        track: usize,
        bent: &mut Vec<Bent>,
        frame: u64,
        m: LiveMidi,
    ) -> LiveMidi {
        let pull = self.midi.roll.tools.correct;
        bring(bent, m, |k| self.fits(track, frame, pull, k))
    }
    /// A note from any keyboard that the selected track listens to: a MIDI
    /// port or one on the screen. It names chords and writes steps.
    pub(in crate::studio) fn live_note(&mut self, m: LiveMidi) -> Result<()> {
        let (key, velocity) = match m {
            LiveMidi::On { key, velocity, .. } => (key, velocity),
            LiveMidi::Off { key, .. } => (key, 0),
            LiveMidi::Control {
                control: 120 | 123, ..
            } => {
                self.live_drop();
                return Ok(());
            }
            _ => return Ok(()),
        };
        let live = &mut self.midi.roll.tools.live;
        live.retain(|k| *k != key);
        if velocity > 0 {
            live.push(key);
        }
        if self.fx_hear(key, velocity > 0)? {
            return Ok(());
        }
        if !self.stepping() {
            return Ok(());
        }
        if velocity > 0 {
            self.recordable(self.now.track)?;
        }
        self.roll_sync();
        if velocity > 0 {
            self.midi.roll.step_down(key, velocity);
            return Ok(());
        }
        if let Some(edit) = self.midi.roll.step_up(key)? {
            self.roll_apply(edit)?;
            let grid = self.roll_grid();
            self.midi.roll.step_on();
            self.midi.roll.step_show(grid);
        }
        Ok(())
    }
    /// Played notes become steps now. A recording and its count-in take them
    /// for themselves, and a track that is only armed leaves them to the steps.
    pub(in crate::studio) fn stepping(&self) -> bool {
        let busy = self.live.running || self.capturing() || self.drag.is_some();
        self.midi.roll.tools.steps.on && !busy && self.roll_ready()
    }
    /// The keyboard has gone, and nothing is held any more.
    pub(super) fn live_drop(&mut self) {
        self.midi.desk.bent.clear();
        self.midi.roll.tools.live.clear();
        self.midi.roll.step_drop();
    }
}
/// A held key that sounds as another one: its channel, itself and that one.
pub(in crate::studio) type Bent = (u8, u8, u8);
/// Give an attack another key, and all that follows it the same.
fn bring(bent: &mut Vec<Bent>, m: LiveMidi, to: impl Fn(u8) -> u8) -> LiveMidi {
    let find = |bent: &[Bent], c: u8, k: u8| {
        let mine = bent.iter().find(|b| (b.0, b.1) == (c, k));
        mine.map_or(k, |b| b.2)
    };
    match m {
        LiveMidi::On {
            channel,
            key,
            velocity: velocity @ 1..,
        } => {
            bent.retain(|b| (b.0, b.1) != (channel, key));
            let to = to(key);
            if to != key {
                bent.push((channel, key, to));
            }
            LiveMidi::On {
                channel,
                key: to,
                velocity,
            }
        }
        LiveMidi::On { channel, key, .. } | LiveMidi::Off { channel, key } => {
            let to = find(bent, channel, key);
            bent.retain(|b| (b.0, b.1) != (channel, key));
            LiveMidi::Off { channel, key: to }
        }
        LiveMidi::Lift {
            channel,
            key,
            velocity,
        } => LiveMidi::Lift {
            channel,
            key: find(bent, channel, key),
            velocity,
        },
        LiveMidi::Pressure {
            channel,
            key: Some(key),
            value,
        } => LiveMidi::Pressure {
            channel,
            key: Some(find(bent, channel, key)),
            value,
        },
        LiveMidi::Express {
            channel,
            key,
            lane,
            value,
        } => LiveMidi::Express {
            channel,
            key: find(bent, channel, key),
            lane,
            value,
        },
        m => m,
    }
}
fn item_name(act: Act) -> &'static str {
    desk::item_of(act, 1).map_or("", |i| i.label)
}
