// SPDX-License-Identifier: GPL-3.0-or-later
//! The selected clips together on the piano roll, one layer for each.
//!
//! They lie along the timeline as all clips of a track do, and `sheet.rs` lays
//! them out and takes their edits. Here is which clips those are, which one is
//! active, and which are hidden or locked. The active one is the clip that the
//! arrangement has the focus on: new notes go there, and its track is heard.
//!
//! The roll has notes and what belongs to single notes. Curves with automation
//! that clips have of their own are not drawn on it, of no layer: the
//! automation page shows those of the active one. An edit of notes, in one
//! layer or over all of them, leaves every such curve and every lane as it is.
//! Curves go along with clips and with marked time, never with notes.
//!
//! What is hidden or locked is no part of the project. It is kept for a clip as
//! long as that is found again by its notes and its place.
use super::*;
use crate::studio::roll::deck::{Card, Deck, Lane as Pad, MOST_LANES};
use std::hash::{Hash, Hasher};

/// Clips together at most.
pub const MOST: usize = 64;

/// What the list of clips is made from: a revision and the selection.
type Made = (u64, Vec<(usize, usize)>);
/// What the rows are made from: what is shown, the active clip and whether
/// drums have names.
type Rows = (Known, usize, bool);

/// A clip on the roll.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub track: usize,
    pub clip: usize,
    pub hidden: bool,
    pub locked: bool,
    /// A clip of sound, which is only there to be seen.
    pub sound: bool,
    pub drums: bool,
}
/// What is known about a clip that has been hidden or locked.
#[derive(Clone, Debug)]
struct Mark {
    track: usize,
    phrase: u32,
    start: u64,
    hidden: bool,
    locked: bool,
}
/// A switch of a layer, or the layer itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Active,
    Eye,
    Lock,
}
impl Switch {
    /// The command that does the same to the active layer, or changes it.
    pub fn command(self) -> &'static str {
        match self {
            Self::Active => "layers.next",
            Self::Eye => "layers.hide",
            Self::Lock => "layers.lock",
        }
    }
}
#[derive(Default)]
pub struct Layers {
    /// Show the selected clips together.
    pub on: bool,
    /// Choosing a note of another clip leaves the active one as it is.
    pub keep: bool,
    /// The sound of selected audio clips is left out above the notes.
    pub mute: bool,
    pub list: Vec<Layer>,
    marks: Vec<Mark>,
    /// Tracks of an older project as they are once they are edited.
    pub(super) own: Vec<((u64, usize), Track)>,
    /// What the list was made from.
    made: Option<Made>,
    rows: Option<Rows>,
    /// The clips that the roll has the notes of.
    loaded: Option<u64>,
}

impl Studio {
    /// The clips on the roll, if there are several.
    pub fn layer_list(&self) -> &[Layer] {
        match self.midi.sheet.layers.on {
            true => &self.midi.sheet.layers.list,
            false => &[],
        }
    }
    /// The number of the active clip among them.
    pub fn layer_active(&self) -> Option<usize> {
        let here = (self.now.track, self.now.clip);
        self.layer_list()
            .iter()
            .position(|l| (l.track, l.clip) == here)
    }
    /// Whether the roll shows them now, rather than one clip.
    pub(in crate::studio) fn layered(&self) -> bool {
        let all = self.layer_list();
        let own = self.layer_active();
        all.len() > 1 && own.is_some_and(|i| !all[i].sound)
    }
    /// A track with clips that have notes of their own.
    pub(super) fn layer_track(&self, i: usize) -> Option<&Track> {
        let t = self.now.session.tracks.get(i)?;
        if t.lane.phrased() {
            return Some(t);
        }
        if i == self.now.track {
            return self.sheet_track();
        }
        let own = self.midi.sheet.layers.own.iter();
        own.clone().find(|o| o.0 == (self.now.id, i)).map(|o| &o.1)
    }
    /// What tells one set of layers from another.
    pub(super) fn layers_code(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for l in self.layer_list() {
            (l.track, l.clip, l.hidden, l.locked, l.sound).hash(&mut h);
        }
        h.finish()
    }
    /// Find the clips again after the selection or the project has changed.
    pub(super) fn layers_ready(&mut self) {
        if !self.midi.sheet.layers.on {
            return;
        }
        let chosen = self.picked();
        let made = Some((self.now.id, chosen.clone()));
        if self.midi.sheet.layers.made == made {
            return;
        }
        let here = (self.now.track, self.now.clip);
        let mut chosen = chosen;
        if chosen.len() > MOST {
            // The active one stays among them.
            let i = chosen.iter().position(|c| *c == here).unwrap_or(0);
            let from = i.saturating_sub(MOST / 2).min(chosen.len() - MOST);
            chosen = chosen[from..from + MOST].to_vec();
        }
        let s = &self.now.session;
        let layers = &mut self.midi.sheet.layers;
        layers.own.retain(|o| o.0 .0 == self.now.id);
        let mut list = vec![];
        for (i, j) in chosen {
            let t = &s.tracks[i];
            let sound = t.sound_at(j);
            if !sound && !t.lane.phrased() && !layers.own.iter().any(|o| o.0 .1 == i) {
                let mut own = t.clone();
                if own.adopt().is_err() {
                    continue;
                }
                layers.own.push(((self.now.id, i), own));
            }
            let drums = t.lane.sequence.as_ref().is_some_and(|s| s.percussive());
            list.push(Layer {
                track: i,
                clip: j,
                hidden: false,
                locked: false,
                sound,
                drums: drums && !sound,
            });
        }
        // Clips of one track lie together, in time.
        list.sort_by_key(|l| (l.track, s.tracks[l.track].lane.clips[l.clip].start, l.clip));
        layers.made = made;
        for l in &mut list {
            let c = &s.tracks[l.track].lane.clips[l.clip];
            let id = c.notes.as_ref().map_or(0, |v| v.phrase);
            let same = |m: &&mut Mark| (m.track, m.phrase) == (l.track, id);
            let there = |start: u64| {
                let clips = s.tracks[l.track].lane.clips.iter();
                clips
                    .filter(|c| c.notes.as_ref().map_or(0, |v| v.phrase) == id)
                    .any(|c| c.start == start)
            };
            let mut marks: Vec<_> = layers.marks.iter_mut().filter(same).collect();
            // One that has moved is still the same.
            let i = marks.iter().position(|m| m.start == c.start);
            let i = i.or_else(|| marks.iter().position(|m| !there(m.start)));
            if let Some(m) = i.map(|i| &mut marks[i]) {
                m.start = c.start;
                (l.hidden, l.locked) = (m.hidden, m.locked);
            }
        }
        layers.list = list;
    }
    /// Tell the roll which clips there are, and which rows. True if it has the
    /// notes of others.
    pub(super) fn layers_deck(&mut self, look: Look) -> bool {
        let Look::Layers(code) = look else {
            self.midi.sheet.layers.loaded = None;
            self.midi.roll.set_deck(Deck::default());
            return false;
        };
        let fresh = self.midi.sheet.layers.loaded.replace(code) != Some(code);
        let known = (self.now.id, self.now.track, look);
        let rows = Some((known, self.now.clip, self.midi.roll.tools.drums));
        if self.midi.sheet.layers.rows == rows && self.midi.roll.layered() {
            return fresh;
        }
        let all = self.layer_list();
        let own = self.layer_active().map_or(0, |i| i as u16 + 1);
        let card = |l: &Layer| Card {
            track: l.track,
            clip: l.clip,
            open: !l.hidden && !l.locked && !l.sound,
        };
        let mut deck = Deck {
            own,
            cards: all.iter().map(card).collect(),
            ..Deck::default()
        };
        let seen = || all.iter().filter(|l| !l.hidden && !l.sound);
        let several = seen().any(|l| l.track != self.now.track);
        if several && self.midi.roll.tools.drums {
            deck.drums = seen().all(|l| l.drums);
            let mut tracks: Vec<usize> = seen().filter(|l| l.drums).map(|l| l.track).collect();
            tracks.dedup();
            for track in tracks {
                deck.lanes.extend(self.lanes_of(track));
            }
            deck.lanes.truncate(MOST_LANES);
        }
        if *self.midi.roll.deck() != deck {
            self.midi.roll.set_deck(deck);
            // What is only shown lies on the same rows.
            self.midi.sheet.known = None;
        }
        self.midi.sheet.layers.rows = rows;
        fresh
    }
    /// Lanes for a drum track: the pads of its kit, and whatever else is hit.
    fn lanes_of(&self, track: usize) -> Vec<Pad> {
        let used = self.used_keys(track);
        let t = &self.now.session.tracks[track];
        let lane = |key: u8| {
            let name = crate::workspace::hit_name(t, key);
            let plain = || session::key::note_name(key, None);
            (name.is_some() || used[usize::from(key)]).then(|| Pad {
                track,
                key,
                name: name.map_or_else(plain, |n| n.to_string()),
            })
        };
        (0..128).filter_map(lane).collect()
    }
    /// Keys that the clips of a track on the roll use.
    fn used_keys(&self, track: usize) -> [bool; 128] {
        let mut out = [false; 128];
        let Some(t) = self.layer_track(track) else {
            return out;
        };
        let ends = t.clip_ends();
        for l in self
            .layer_list()
            .iter()
            .filter(|l| l.track == track && !l.hidden)
        {
            t.each_note(&t.lane.clips[l.clip], ends[l.clip], |x| {
                out[usize::from(x.note.key.min(127))] = true;
            });
        }
        out
    }
    /// Make the clip active whose note was chosen, unless that is to stay.
    pub(in crate::studio) fn layers_follow(&mut self) {
        let Some(layer) = self.midi.roll.take_wanted() else {
            return;
        };
        if self.midi.sheet.layers.keep || !self.layered() {
            return;
        }
        self.layer_focus(usize::from(layer) - 1);
    }
    fn layer_focus(&mut self, i: usize) {
        let Some(l) = self.layer_list().get(i).filter(|l| !l.sound) else {
            return;
        };
        let (track, clip) = (l.track, l.clip);
        if track != self.now.track {
            self.finish_write();
        }
        (self.now.track, self.now.clip) = (track, clip);
        self.midi.sheet.slot = None;
        self.roll_sync();
    }
    /// Hide or show a clip, or lock it or free it.
    fn layer_mark(&mut self, i: usize, eye: bool) -> Result<()> {
        let l = self.layer_list().get(i).cloned().context("No such layer")?;
        let c = &self.now.session.tracks[l.track].lane.clips[l.clip];
        let (phrase, start) = (c.notes.as_ref().map_or(0, |v| v.phrase), c.start);
        let marks = &mut self.midi.sheet.layers.marks;
        marks.retain(|m| (m.track, m.phrase, m.start) != (l.track, phrase, start));
        let (hidden, locked) = match eye {
            true => (!l.hidden, l.locked),
            false => (l.hidden, !l.locked),
        };
        if hidden || locked {
            marks.push(Mark {
                track: l.track,
                phrase,
                start,
                hidden,
                locked,
            });
        }
        self.midi.sheet.layers.made = None;
        self.roll_sync();
        let what = match (eye, hidden, locked) {
            (true, true, _) => "hidden",
            (true, ..) => "shown",
            (_, _, true) => "locked   •   Its notes are seen and stay as they are",
            _ => "unlocked",
        };
        self.status = format!("{} is {what}", self.layer_name(i));
        Ok(())
    }
    /// The track and the clip in words.
    pub fn layer_name(&self, i: usize) -> String {
        let Some(l) = self.layer_list().get(i) else {
            return String::new();
        };
        let t = &self.now.session.tracks[l.track];
        match t.lane.clips.get(l.clip).map_or("", |c| c.name()) {
            "" => format!("{} {}", t.lane.name, l.clip + 1),
            name => format!("{}, {name}", t.lane.name),
        }
    }

    // ---------------------------------------------------------- commands

    /// Why nothing can be done with layers now.
    pub(in crate::studio) fn sheet_layers_refusal(&self) -> Option<&'static str> {
        (!self.layered()).then_some("Show several clips together first")
    }
    pub(in crate::studio) fn layers_turn_refusal(&self) -> Option<&'static str> {
        let on = self.midi.sheet.layers.on;
        let s = &self.now.session;
        let clips = self.picked();
        let notes = clips.iter().any(|c| !s.tracks[c.0].sound_at(c.1));
        (!on && (clips.len() < 2 || !notes)).then_some("Select two or more clips first")
    }
    /// Show the selected clips together, or only the one with the focus.
    pub(in crate::studio) fn layers_turn(&mut self) -> Result<()> {
        self.release()?;
        if self.midi.sheet.layers.on {
            self.midi.sheet.layers.on = false;
            self.roll_sync();
            self.status = "One clip at a time".into();
            return Ok(());
        }
        if let Some(why) = self.layers_turn_refusal() {
            anyhow::bail!(why);
        }
        self.midi.sheet.layers.on = true;
        self.midi.sheet.layers.made = None;
        (self.midi.sheet.all, self.midi.sheet.slot) = (false, None);
        self.layers_ready();
        let here = self.layer_active();
        if here.is_none_or(|i| self.layer_list()[i].sound) {
            let first = self.layer_list().iter().position(|l| !l.sound);
            self.layer_focus(first.context("Select a clip of notes, too")?);
        }
        self.action(Tab(Tab::Notes))?;
        self.roll_sync();
        self.layers_show();
        self.status = self.layers_say();
        Ok(())
    }
    pub(super) fn layers_say(&self) -> String {
        let n = self.layer_list().len();
        let more = match self.picked().len() > n {
            true => format!("The first {n} clips together"),
            false => format!("{n} clips together"),
        };
        more + "   •   Each note stays in its own clip"
    }
    /// All of the clips in view.
    fn layers_show(&mut self) {
        let parts = || self.midi.sheet.parts.iter();
        let from = parts().map(|p| p.from).fold(f64::MAX, f64::min);
        let to = parts().map(|p| p.to).fold(0., f64::max);
        if from < to {
            self.midi.roll.show_ticks(from, to);
        }
        let grid = self.roll_grid();
        self.midi.roll.fit_rows(grid);
    }
    pub(in crate::studio) fn layers_step(&mut self, by: i32) -> Result<()> {
        if let Some(why) = self.sheet_layers_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        let all = self.layer_list();
        let own = self.layer_active().unwrap_or(0);
        let step = || {
            let next = choices::pass(own, by, all.len(), |i| !all[i].sound);
            next.context("There is no other clip of notes")
        };
        let row = |i: usize| {
            let why = all[i].sound.then_some("This clip holds audio");
            choices::Row::new(self.layer_name(i)).id(i as u64).refused(why)
        };
        let next = choices::choose(Some(own), all.len(), row, step)?;
        self.layer_focus(next);
        let grid = self.roll_grid();
        self.midi.roll.bring(true, grid);
        self.status = format!("{} gets new notes", self.layer_name(next));
        Ok(())
    }
    /// A switch of the active layer.
    pub(in crate::studio) fn layers_own(&mut self, eye: bool) -> Result<()> {
        if let Some(why) = self.sheet_layers_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        let own = self.layer_active().context("Choose a layer first")?;
        self.layer_mark(own, eye)
    }
    /// Lock all but the active layer, or free them all.
    pub(in crate::studio) fn layers_alone(&mut self) -> Result<()> {
        if let Some(why) = self.sheet_layers_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        let own = self.layer_active().context("Choose a layer first")?;
        let all = self.layer_list().to_vec();
        let others = || {
            all.iter()
                .enumerate()
                .filter(|(i, l)| *i != own && !l.sound)
        };
        let lock = others().any(|l| !l.1.locked);
        let todo: Vec<usize> = others()
            .filter(|l| l.1.locked != lock)
            .map(|l| l.0)
            .collect();
        for i in todo.into_iter().chain(all[own].locked.then_some(own)) {
            self.layer_mark(i, false)?;
        }
        self.status = match lock {
            true => format!("Only {} can be edited", self.layer_name(own)),
            false => "All layers can be edited".into(),
        };
        Ok(())
    }
    pub(in crate::studio) fn layers_keep(&mut self) -> Result<()> {
        let layers = &mut self.midi.sheet.layers;
        layers.keep ^= true;
        self.status = match layers.keep {
            true => "The active layer stays when a note of another one is chosen",
            false => "The layer of a chosen note becomes active",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn layers_sound(&mut self) -> Result<()> {
        let layers = &mut self.midi.sheet.layers;
        layers.mute ^= true;
        self.status = match layers.mute {
            true => "Sound above the notes hidden",
            false => "Selected audio clips are shown above the notes",
        }
        .into();
        Ok(())
    }
    /// A click in the list of layers.
    pub(in crate::studio) fn layer_press(&mut self, i: usize, what: Switch) -> Result<()> {
        self.release()?;
        match what {
            Switch::Active => {
                ensure!(
                    self.layer_list().get(i).is_some_and(|l| !l.sound),
                    "Audio is shown for reference"
                );
                self.layer_focus(i);
                self.status = format!("{} gets new notes", self.layer_name(i));
                Ok(())
            }
            Switch::Eye => self.layer_mark(i, true),
            Switch::Lock => self.layer_mark(i, false),
        }
    }
    /// Sound on the roll: the clip and where its frames lie, in ticks.
    pub fn layer_sounds(&self) -> Vec<(usize, usize)> {
        if self.midi.sheet.layers.mute || !self.layered() {
            return vec![];
        }
        let sounds = self.layer_list().iter().filter(|l| l.sound && !l.hidden);
        sounds.map(|l| (l.track, l.clip)).collect()
    }

    // -------------------------------------------------------------- edits

    /// Put notes into the clips that they belong to, as one step. A clip is
    /// drawn out where a note comes to lie beside it.
    pub(super) fn layers_apply(
        &mut self,
        edit: Edit,
        gone: BTreeMap<(usize, usize), (Vec<Note>, Vec<Note>)>,
        new: Vec<Note>,
    ) -> Result<()> {
        let deck = self.midi.roll.deck().clone();
        let mut jobs = gone;
        for n in new {
            let card = deck.card(n.ops.layer).filter(|c| c.open);
            let card = card.context("Its layer is locked or hidden")?;
            let job = jobs.entry((card.track, card.clip)).or_default();
            job.1.push(plain(&n, &deck));
        }
        let parts = self.midi.sheet.parts.clone();
        let part = |track: usize, clip: usize| {
            let found = parts.iter().find(|p| (p.track, p.clip) == (track, clip));
            found.copied().context("The clip is gone")
        };
        let meters = self.midi.roll.meters.clone();
        let map = self.now.session.sections();
        let seed = self.fresh_seed();
        self.midi_apply(&edit.label.clone(), |s, _| {
            // Room ahead of the clips first, as that gives their ticks new
            // numbers, for all that are linked.
            for (&(track, clip), (_, new)) in &jobs {
                let p = part(track, clip)?;
                let Some(first) = new.iter().map(|n| n.tick).min() else {
                    continue;
                };
                if p.raw(first) > -0.5 {
                    continue;
                }
                ensure!(
                    p.repeat.is_none(),
                    "A clip that loops has no room ahead of it"
                );
                let bar = meters.floor(first, meters.sizes(first).0);
                let to = session::tempo::frame(&map, bar as f64 / session::PPQ as f64);
                let clips = &s.tracks[track].lane.clips;
                let from = clips[clip].start;
                let ends = clips.iter().filter(|c| !c.is_blank() && c.start < from);
                ensure!(
                    ends.map(Clip::end).max().unwrap_or(0) <= to,
                    "There is no room ahead of the clip"
                );
                s.resize_clips(&[(track, clip)], true, to as i64 - from as i64)?;
            }
            let mut own = BTreeMap::new();
            for ((track, clip), (mut gone, mut new)) in jobs {
                let before = part(track, clip)?;
                let t = &s.tracks[track];
                let now = stretch(t, &map, clip, before.end).context("The clip is gone")?;
                let by = now.raw(0) - before.raw(0);
                let by = if before.repeat.is_some() { 0. } else { by };
                for n in &mut gone {
                    n.tick = (n.tick as f64 + by).round() as u32;
                }
                for n in &mut new {
                    let ahead = before.repeat.is_some() && (n.tick as f64) < before.from - 0.5;
                    ensure!(!ahead, "A clip that loops has no room ahead of it");
                    n.tick = now.own(n.tick);
                    n.len = ((n.len as f64 / now.rate).round() as u32).max(1);
                }
                own.insert((track, clip), (gone, new));
            }
            for ((track, clip), (gone, new)) in linked_once(s, own)? {
                let place = Place::Clip(clip);
                let ticks: Vec<_> = new.iter().map(|n| (n.tick, n.tick + n.len)).collect();
                let seq = changed(s, (track, place), gone, new, seed)?;
                let l = &s.tracks[track].lane;
                let (voice, swing) = (l.voice, l.swing);
                let front = put(s, track, place, seq, voice, swing, &ticks)? * BAR;
                let shown = s.tracks[track].shown(place).context("The clip is gone")?;
                let loops = s.tracks[track].lane.clips[clip].repeat().is_some();
                let seen = ticks
                    .iter()
                    .all(|t| f64::from(t.0 - front.min(t.0)) < shown.1 - 0.5);
                ensure!(loops || seen, "There is no room behind the clip");
            }
            Ok(())
        })?;
        self.midi.roll.cursor = edit.cursor;
        self.roll_sync();
        Ok(())
    }
}
