// SPDX-License-Identifier: GPL-3.0-or-later
//! The patterns of a project: what its clips play, each told once.
//!
//! Clips that look at the same notes, or that are linked, play one pattern. It
//! has no place of its own: it is there as long as a clip plays it. Putting a
//! pattern into a clip exchanges what the clip plays and leaves everything else
//! that it has: its place, its length in the arrangement, its launch settings,
//! its fades, its level and its automation. On the track of the pattern the
//! clip is linked with it afterwards. Another track gets the content for itself,
//! since links do not reach across tracks, and one that has the same notes
//! already takes those. A pattern keeps its kind: an empty slot of any track
//! takes notes or audio, and a clip only what is of its own kind.
//!
//! Clips are equal when they would play the same with the other's content. What
//! lies hidden beyond their edges does not count, and is gone where a clip takes
//! the content of another one.
//!
//! A new clip gets a name from its track, its kind and a count, if the editor
//! wants that: "Bass notes 2".
use super::{
    laid::{straightened, swung, Path},
    *,
};
use crate::session::{
    launcher::{Rail, Sweep},
    mixed::Kind,
    takes::Place,
};
use std::collections::HashMap;

/// A clip by its track and its place there.
pub type Spot = (usize, Place);

/// What one or more clips play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pattern {
    /// The first clip that plays it.
    pub at: Spot,
    /// How many do.
    pub clips: usize,
    /// Notes, or events of a clip of audio.
    pub parts: usize,
    /// Frames until it is over or starts again.
    pub len: u64,
}

/// What tells patterns of one track apart.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// Phrase, first tick there, and the ticks that are played once or in
    /// rounds.
    Notes(u32, i64, (u32, u32)),
    /// Link and first frame.
    Link(u32, u64),
    /// Content and first frame, and the end of a clip without events.
    Audio(usize, u64, u64),
}

/// One note as a clip plays it, wherever that is: when, for how long, and what.
type Heard = (i64, i64, Note);

impl Track {
    fn pattern_key(&self, c: &Clip, slot: bool) -> Option<Key> {
        if c.is_blank() {
            return None;
        }
        let Some(v) = &c.notes else {
            return Some(match (&c.reel, c.link()) {
                (_, link) if link != 0 => Key::Link(link, c.offset),
                (Some(r), _) => Key::Audio(r.list().as_ptr() as usize, c.offset, 0),
                _ => Key::Audio(0, c.offset, c.offset + c.len),
            });
        };
        let seq = self.lane.sequence.as_ref()?;
        let path = Path::of(seq, self.lane.swing, c);
        let first = path.fold(path.first).0.round() as i64;
        Some(Key::Notes(v.phrase, first, self.round_of(c, slot)?))
    }
    /// The ticks of its phrase that a clip plays once or in rounds.
    fn round_of(&self, c: &Clip, slot: bool) -> Option<(u32, u32)> {
        match c.notes.as_ref()?.repeat {
            _ if slot && c.cue().looped => {
                let (from, end) = c.loop_range();
                let (offset, len) = (from, end - from);
                self.ticks_of(&Clip { offset, len, ..c.clone() })
            }
            Some(r) => Some((r.from, r.end())),
            None => self.ticks_of(c),
        }
    }
    /// Whether one round of two clips is as long, in ticks if they have notes.
    fn rounds_alike(&self, (a, pa): (&Clip, Place), (b, pb): (&Clip, Place)) -> bool {
        let slot = |p: Place| matches!(p, Place::Slot(_));
        let rounds = self.round_of(a, slot(pa)).zip(self.round_of(b, slot(pb)));
        match rounds {
            Some((a, b)) => (a.1 - a.0).abs_diff(b.1 - b.0) <= 1,
            None => {
                let len = |c, p| self.pattern_len(c, slot(p));
                len(a, pa).abs_diff(len(b, pb)) <= 2
            }
        }
    }
    /// How long a clip plays before it is over or starts again.
    fn pattern_len(&self, c: &Clip, slot: bool) -> u64 {
        if slot && c.cue().looped {
            let (a, b) = c.loop_range();
            return b - a;
        }
        if let Some(t) = c.reel.as_ref().and_then(|r| r.repeat) {
            return t.len;
        }
        let turn = || {
            let r = c.repeat()?;
            let seq = self.lane.sequence.as_ref()?;
            let p = seq.phrase(c.notes.as_ref()?.phrase)?;
            let at = |tick: u32| seq.frame(p.start() + tick, 0);
            Some(at(r.end()) - at(r.from))
        };
        turn().unwrap_or(c.len)
    }
    /// The ticks of its phrase that a clip of notes shows, in whole ones.
    fn ticks_of(&self, c: &Clip) -> Option<(u32, u32)> {
        let seq = self.lane.sequence.as_ref()?;
        let p = seq.phrase(c.notes.as_ref()?.phrase)?;
        let swing = self.lane.swing;
        let path = Path::of(seq, swing, c);
        let first = path.fold(path.first).0;
        let at = |x: f64| (straightened(x, swing) - p.start() as f64).round().max(0.) as u32;
        Some((at(first), at(first + path.last - path.first)))
    }
    /// The notes of a clip as it plays them once, so that two can be compared.
    fn heard_notes(&self, c: &Clip) -> Vec<Heard> {
        let Ok(bpm) = self.sequence().map(|s| s.bpm) else {
            return vec![];
        };
        let near = |x: f64| (x * 8.).round() as i64;
        let mut out = vec![];
        self.each_note(c, c.end(), |x| {
            let note = Note {
                tick: 0,
                len: 1,
                ..x.heard(bpm)
            };
            out.push((near(x.at), near(x.to), note));
        });
        out.sort_by_key(|x| (x.0, x.2.key, x.1));
        out
    }
    /// A clip with the content of another one of this track, linked to it as
    /// `link`. `keep` leaves the loop that it has, moved along; otherwise it
    /// takes the other one's.
    fn with_notes_of(&self, c: &Clip, new: &Clip, link: u32, keep: bool) -> Result<Clip> {
        let gone = "Missing notes of a clip";
        let seq = self.lane.sequence.as_ref().context(gone)?;
        let swing = self.lane.swing;
        let from = c.notes.as_deref().copied().context(gone)?;
        let to = new.notes.as_deref().copied().context(gone)?;
        let old_start = seq.phrase(from.phrase).context(gone)?.start();
        let there = *seq.phrase(to.phrase).context(gone)?;
        // From its first round on.
        let path = Path::of(seq, swing, c);
        let back = (path.fold(path.first).0 - path.first).round() as i64;
        let c = c.shifted_back(back, back, seq.bpm, swing);
        let first = Axis::of(seq.bpm, c.flow.as_ref()).whole(c.offset, swing);
        let path = Path::of(seq, swing, new);
        let goal = path.fold(path.first).0;
        let by = straightened(goal, swing) - straightened(first, swing);
        let mut out = match &c.flow {
            Some(f) => {
                let flow = f.later(first - goal);
                let delta = f.origin() - flow.origin();
                let mut out = c.recast(|x| (x as i64 + delta).max(0) as u64);
                out.flow = Some(flow);
                out
            }
            None => {
                let axis = Axis::of(seq.bpm, None);
                let mut out = c.recast(|x| {
                    let tick = straightened(axis.whole(x, swing), swing) + by;
                    axis.frame(swung(tick.max(0.), swing))
                });
                out.len = c.len;
                out
            }
        };
        let mut v = from;
        (v.phrase, v.link) = (to.phrase, link);
        v.repeat = match keep {
            false => to.repeat,
            true => match from.repeat {
                None => None,
                Some(r) => {
                    let at = (old_start + r.from) as f64 + by - there.start() as f64;
                    ensure!(
                        at >= 0. && at.fract() == 0. && at as u32 + r.len <= there.ticks(),
                        "No room"
                    );
                    Some(Repeat {
                        from: at as u32,
                        ..r
                    })
                }
            },
        };
        out.notes = Some(Box::new(v));
        out.turn = None;
        Ok(out)
    }
    /// Whether two clips of this track are equal, and how the second one looks
    /// with the content of the first.
    fn equal(&self, (a, pa): (&Clip, Place), (b, pb): (&Clip, Place), link: u32) -> Option<Clip> {
        if b.takes.is_some() || a.takes.is_some() {
            return None;
        }
        if a.notes.is_none() || b.notes.is_none() {
            let differ = a.notes.is_some() != b.notes.is_some() || a.past != b.past;
            if differ || a.is_blank() || b.is_blank() {
                return None;
            }
            let (a, mut b) = (a.opened(), b.opened());
            let same = a.events() == b.events() && !a.events()?.is_empty();
            if !same {
                return None;
            }
            let from = a.reel?;
            let own = b.reel.as_mut()?;
            (own.link, own.seed) = (link, from.seed);
            own.set(from.shared());
            return Some(b);
        }
        let whole = self.heard_notes(b);
        if whole.is_empty() {
            return None;
        }
        let shown = |c| self.ticks_of(c).map(|(from, to)| to - from);
        if !self.rounds_alike((a, pa), (b, pb)) && shown(a)?.abs_diff(shown(b)?) > 1 {
            return None;
        }
        [true, false].into_iter().find_map(|keep| {
            let c = self.with_notes_of(b, a, link, keep).ok()?;
            (self.heard_notes(&c) == whole).then_some(c)
        })
    }
    /// The first of these places that has a number for links, or a new one.
    fn link_for(&self, places: &[Place]) -> u32 {
        let links = places.iter().filter_map(|p| self.lane.at_place(*p));
        let mut links = links.map(Clip::link).filter(|l| *l != 0);
        links.next().unwrap_or_else(|| self.new_link())
    }
    /// Put a clip that shares notes where it belongs.
    fn seat(&mut self, p: Place, c: Clip) -> Result<()> {
        let notes = c.notes.is_some();
        *self.lane.at_place_mut(p).context("Select a clip")? = c;
        match notes {
            true => self.cover(p),
            false => Ok(()),
        }
    }
    fn places(&self) -> Vec<Place> {
        let clips = self.lane.clips.iter().enumerate();
        let clips = clips.filter(|(_, c)| !c.is_blank()).map(|(j, _)| Place::Clip(j));
        let slots = self.lane.slots.iter().flatten().enumerate();
        let slots = slots.filter(|(_, c)| c.is_some()).map(|(j, _)| Place::Slot(j));
        clips.chain(slots).collect()
    }
}

/// The first two notes of a clip, which equal ones have in common.
fn start_of(all: &[Heard]) -> Vec<(i64, u8, u8)> {
    let first = all.iter().take(2);
    first.map(|x| (x.0, x.2.key, x.2.velocity)).collect()
}

impl Session {
    /// Every pattern of the project, by track, in the order of the first clip
    /// that plays each.
    pub fn patterns(&self) -> Result<Vec<Pattern>> {
        // An older project has none before its first edit.
        let old = |t: &Track| {
            let notes = |c: &Clip| t.keys(c) && !c.is_blank();
            !t.lane.phrased() && t.lane.all_clips().any(notes)
        };
        let whole = match !self.tracks.iter().any(old) {
            true => std::borrow::Cow::Borrowed(self),
            false => std::borrow::Cow::Owned(self.phrased()?),
        };
        let mut out = vec![];
        for (i, t) in whole.tracks.iter().enumerate() {
            let mut known: HashMap<Key, usize> = HashMap::new();
            for p in t.places() {
                let Some(c) = t.lane.at_place(p) else { continue };
                let slot = matches!(p, Place::Slot(_));
                let Some(key) = t.pattern_key(c, slot) else { continue };
                if let Some(&k) = known.get(&key) {
                    let old: &mut Pattern = &mut out[k];
                    old.clips += 1;
                    continue;
                }
                let len = t.pattern_len(c, slot);
                let parts = match c.notes {
                    Some(_) => {
                        let once = Clip {
                            len: len.min(c.len).max(1),
                            ..c.clone()
                        };
                        let mut n = 0;
                        t.each_note(&once, once.end(), |_| n += 1);
                        n
                    }
                    None => c.pieces().len(),
                };
                known.insert(key, out.len());
                out.push(Pattern {
                    at: (i, p),
                    clips: 1,
                    parts,
                    len,
                });
            }
        }
        Ok(out)
    }
    /// The clip at a place, where slots that follow the arrangement count too.
    fn at_spot(&self, (i, p): Spot) -> Option<&Clip> {
        let lane = &self.tracks.get(i)?.lane;
        match p {
            Place::Slot(j) => lane.slot(j),
            p => lane.at_place(p),
        }
    }
    /// Whether two clips play the same pattern.
    pub fn same_pattern(&self, a: Spot, b: Spot) -> bool {
        let slot = |x: Spot| matches!(x.1, Place::Slot(_));
        let key = |x: Spot| self.tracks[x.0].pattern_key(self.at_spot(x)?, slot(x));
        a == b || a.0 == b.0 && key(a).is_some_and(|k| key(b) == Some(k))
    }
    /// Whether a clip plays a pattern already, and is linked with it.
    pub fn plays_pattern(&self, from: Spot, to: Spot) -> bool {
        let (Some(a), Some(b)) = (self.at_spot(from), self.at_spot(to)) else {
            return false;
        };
        from == to || a.linked_to(b) && self.same_pattern(from, to)
    }
    /// Why a pattern cannot go into a clip or an empty slot.
    pub fn pattern_refusal(&self, from: Spot, to: Spot) -> Option<&'static str> {
        let (Some(a), Some(b)) = (self.tracks.get(from.0), self.tracks.get(to.0)) else {
            return Some("Choose a track");
        };
        if let Place::Slot(j) = to.1 {
            if self.sweep(Rail::Track(to.0), j).is_some() {
                return Some("This slot holds automation");
            }
        }
        let c = self.at_spot(to).filter(|c| !c.is_blank());
        if matches!(to.1, Place::Clip(_)) && c.is_none() {
            return Some("Select a clip first");
        }
        // An empty slot takes either kind, a clip only its own.
        if let Some((x, c)) = self.at_spot(from).zip(c) {
            match (a.kind(x), b.kind(c)) {
                (Kind::Notes, Kind::Audio) => return Some("This clip plays audio"),
                (Kind::Audio, Kind::Notes) => return Some("This clip plays notes"),
                _ => {}
            }
        }
        if c.is_some_and(|c| c.takes.is_some()) {
            return Some("Flatten the takes of this clip first");
        }
        self.plays_pattern(from, to)
            .then_some("This clip plays it already")
    }
    /// Let a clip play what another one plays, or an empty slot. True if they
    /// are linked now, false if it got the content for itself.
    pub fn put_pattern(&mut self, from: Spot, to: Spot) -> Result<bool> {
        if let Some(why) = self.pattern_refusal(from, to) {
            bail!("{why}");
        }
        for i in [from.0, to.0] {
            if self.tracks[i].takes_notes() {
                self.use_phrases(i)?;
            }
        }
        let slot = |p: Place| matches!(p, Place::Slot(_));
        for x in [from, to].iter().filter(|x| slot(x.1)) {
            self.bank(x.0)?;
        }
        let source = self.tracks[from.0].clone();
        let c = source.lane.at_place(from.1).context("This clip is gone")?;
        let shape = match (slot(from.1), slot(to.1)) {
            (true, false) => source.lane.for_lane(c),
            (false, true) => source.lane.for_slot(c),
            _ => c.clone().unprinted(),
        };
        // The one here that it will be linked to.
        let model = match from.0 == to.0 {
            true => Some(from.1),
            false => None,
        };
        let new = match model {
            Some(p) => {
                let t = &mut self.tracks[to.0];
                let link = t.link_for(&[p]);
                let c = t.lane.at_place_mut(p).context("This clip is gone")?;
                let mut new = shape;
                if c.notes.is_none() {
                    *c = c.opened();
                    new = new.opened();
                }
                c.set_link(link);
                new.set_link(link);
                new
            }
            None => {
                let bare = shape.unlinked();
                let new = self.graft(to.0, &source, &bare)?;
                match self.twin(to.0, &new, slot(to.1)) {
                    Some((p, mut twin)) => {
                        let t = &mut self.tracks[to.0];
                        let link = t.link_for(&[p]);
                        t.lane.at_place_mut(p).context("This clip is gone")?.set_link(link);
                        twin.set_link(link);
                        twin
                    }
                    None => new,
                }
            }
        };
        let linked = new.linked();
        let old = self.clip_at(to.0, to.1).cloned();
        let Some(old) = old else {
            let Place::Slot(j) = to.1 else {
                bail!("Select a clip first");
            };
            let mut new = new;
            // Settings of the slot that it comes from stay there.
            let cue = new.cue().clone();
            new.launch = None;
            new.set_cue(|x| {
                (x.name, x.color) = (cue.name, cue.color);
                (x.looped, x.loop_start, x.loop_len, x.entry) =
                    (cue.looped, cue.loop_start, cue.loop_len, cue.entry);
            });
            (new.start, new.off, new.comment) = (0, false, String::new());
            self.put_slot(to.0, j, Some(new))?;
            self.tracks[to.0].settle_kinds();
            return Ok(linked);
        };
        let mut out = match new.notes.is_some() {
            true => self.tracks[to.0].with_notes_of(&old, &new, new.link(), false)?,
            false => {
                let mut out = old.opened();
                out.moved(new.offset as i64 - out.offset as i64);
                out.offset = new.offset;
                out.reel = new.reel.clone();
                // Its sound has been through the devices, or it has not.
                out.past = new.past;
                out
            }
        };
        out.takes = new.takes.clone();
        out.called_like(&new);
        let whole = self.tracks[to.0].pattern_len(&new, slot(to.1));
        match to.1 {
            Place::Slot(_) => {
                let cue = new.cue().clone();
                (out.offset, out.len) = (new.offset, new.len);
                out.set_cue(|x| {
                    (x.loop_start, x.loop_len, x.entry) =
                        (cue.loop_start, cue.loop_len, cue.entry);
                });
                self.tracks[to.0].seat(to.1, out)?;
            }
            Place::Clip(j) => {
                // A shorter one goes round until the clip is over.
                let t = &mut self.tracks[to.0];
                let ticks = t.ticks_of(&new).zip(t.ticks_of(&out));
                let round = ticks.filter(|(a, b)| !new.loops() && a.1 - a.0 < b.1 - b.0);
                let short = ticks.is_none() && !new.loops() && whole < out.len;
                let len = out.len;
                if short {
                    out.len = whole.max(1);
                }
                t.seat(to.1, out)?;
                if let Some(((from, end), _)) = round {
                    self.loop_clips(&[(to.0, j)], Looping::Ticks(from, end))?;
                }
                if short {
                    self.loop_clips(&[(to.0, j)], Looping::Shown)?;
                    self.tracks[to.0].lane.clips[j].len = len;
                }
                self.rounds_fit(&[(to.0, j)])?;
            }
        }
        Ok(linked)
    }
    /// A clip of a track that has the content of a new one already, and how the
    /// new one looks with that.
    fn twin(&self, track: usize, new: &Clip, slot: bool) -> Option<(Place, Clip)> {
        let t = &self.tracks[track];
        let as_new = match slot {
            true => Place::Slot(0),
            false => Place::Clip(0),
        };
        let start = start_of(&t.heard_notes(new));
        t.places().into_iter().find_map(|p| {
            let c = t.lane.at_place(p)?;
            if new.notes.is_some() && start_of(&t.heard_notes(c)) != start {
                return None;
            }
            let same = t.rounds_alike((c, p), (new, as_new));
            let twin = t.equal((c, p), (new, as_new), 0).filter(|_| same)?;
            Some((p, twin))
        })
    }
    /// Link clips that are equal. With one clip, all clips of its track are
    /// compared with it. Returns how many are linked now that were not before.
    pub fn link_equal(&mut self, spots: &[Spot]) -> Result<usize> {
        let mut tracks: Vec<usize> = spots.iter().map(|x| x.0).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let mut count = 0;
        for i in tracks {
            let here = |x: &&Spot| x.0 == i;
            let mut places: Vec<Place> = spots.iter().filter(here).map(|x| x.1).collect();
            ensure!(i < self.tracks.len(), "Select a clip first");
            if self.tracks[i].takes_notes() {
                self.use_phrases(i)?;
            }
            if places.iter().any(|p| matches!(p, Place::Slot(_))) {
                self.bank(i)?;
            }
            let t = &mut self.tracks[i];
            if spots.len() == 1 {
                let all = t.places();
                places.extend(all.into_iter().filter(|p| *p != spots[0].1));
            }
            count += t.link_places(&places, spots.len() == 1)?;
        }
        Ok(count)
    }
}

impl Track {
    /// Link those of these clips that are equal, or only those that are equal
    /// to the first one.
    fn link_places(&mut self, places: &[Place], only: bool) -> Result<usize> {
        let mut groups: Vec<Vec<Place>> = vec![];
        let mut starts: HashMap<Vec<(i64, u8, u8)>, Vec<usize>> = HashMap::new();
        for &p in places {
            let c = self.lane.at_place(p).context("Select a clip first")?;
            let start = start_of(&self.heard_notes(c));
            let near = starts.entry(start).or_default();
            let same = near.iter().copied().find(|k| {
                let q = groups[*k][0];
                let first = self.lane.at_place(q);
                first.is_some_and(|a| self.equal((a, q), (c, p), 0).is_some())
            });
            match same {
                Some(k) => groups[k].push(p),
                None if only && !groups.is_empty() => {}
                None => {
                    near.push(groups.len());
                    groups.push(vec![p]);
                }
            }
        }
        let mut count = 0;
        for group in groups.into_iter().filter(|g| g.len() > 1) {
            count += self.link_group(&group)?;
        }
        Ok(count)
    }
    fn link_group(&mut self, group: &[Place]) -> Result<usize> {
        // The first one that is linked already takes the others in.
        let first = |p: &&Place| self.lane.at_place(**p).is_some_and(Clip::linked);
        let model = *group.iter().find(first).unwrap_or(&group[0]);
        let link = self.link_for(&[model]);
        let c = self.lane.at_place_mut(model).context("Select a clip first")?;
        if c.notes.is_none() {
            *c = c.opened();
        }
        c.set_link(link);
        let a = c.clone();
        let mut count = 0;
        for &p in group.iter().filter(|p| **p != model) {
            let b = self.lane.at_place(p).context("Select a clip first")?.clone();
            if b.linked_to(&a) {
                continue;
            }
            // Those that it was linked to stay with it, if they can.
            let others = |q: &Place| {
                let c = self.lane.at_place(*q);
                *q == p || b.linked() && c.is_some_and(|c| c.linked_to(&b))
            };
            let all: Vec<Place> = self.places().into_iter().filter(others).collect();
            for q in all {
                let c = self.lane.at_place(q).context("Select a clip first")?;
                let Some(mut new) = self.along(&a, &b, c, link) else {
                    continue;
                };
                if new.name().is_empty() {
                    new.called_like(&a);
                }
                self.seat(q, new)?;
                count += 1;
            }
        }
        // It is linked to somebody now, even if only to the others.
        Ok(count + usize::from(count > 0 && self.lane.links(model) == count))
    }
    /// `c`, which is `b` or linked to it, with the content of `a`.
    fn along(&self, a: &Clip, b: &Clip, c: &Clip, link: u32) -> Option<Clip> {
        if a.notes.is_none() {
            return self.equal((a, Place::Clip(0)), (c, Place::Clip(0)), link);
        }
        if c == b {
            let whole = self.heard_notes(b);
            return [true, false].into_iter().find_map(|keep| {
                let c = self.with_notes_of(b, a, link, keep).ok()?;
                (self.heard_notes(&c) == whole).then_some(c)
            });
        }
        // As far along in the content as it is from `b` now.
        let seq = self.lane.sequence.as_ref()?;
        let swing = self.lane.swing;
        let first = |c: &Clip| {
            let path = Path::of(seq, swing, c);
            straightened(path.fold(path.first).0, swing)
        };
        let far = first(c) - first(b);
        let axis = Axis::of(seq.bpm, a.flow.as_ref());
        let mut from = a.clone();
        let at = first(a) + far;
        let p = seq.phrase(a.notes.as_ref()?.phrase)?;
        if at < p.start() as f64 {
            return None;
        }
        from.offset = axis.frame(swung(at, swing));
        let new = self.with_notes_of(c, &from, link, true).ok()?;
        (self.heard_notes(&new) == self.heard_notes(c)).then_some(new)
    }
}

// ------------------------------------------------------------------- names

/// What a new clip is, for its name.
fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Notes => "notes",
        Kind::Audio => "audio",
    }
}

impl Session {
    /// The next name for something new: what it belongs to, its kind, and one
    /// more than the highest count in use.
    fn next_name(&self, owner: &str, kind: &str) -> String {
        const MOST: usize = 60;
        let owner: String = owner.trim().chars().take(MOST).collect();
        let head = match owner.is_empty() {
            true => {
                let mut kind: Vec<char> = kind.chars().collect();
                kind[0] = kind[0].to_ascii_uppercase();
                kind.into_iter().collect()
            }
            false => format!("{} {kind}", owner.trim_end()),
        };
        let number = |name: &str| {
            let rest = name.strip_prefix(head.as_str())?.strip_prefix(' ')?;
            let plain = rest.bytes().all(|b| b.is_ascii_digit());
            rest.parse::<u32>().ok().filter(|_| plain)
        };
        let clips = self.tracks.iter().flat_map(|t| t.lane.all_clips());
        let clips = clips.filter_map(|c| number(&c.launch.as_ref()?.name));
        let sweeps = self.rails().flat_map(|r| self.sweeps(r).iter().flatten());
        let sweeps = sweeps.filter_map(|x| number(&x.cue().name));
        let last = clips.chain(sweeps).max().unwrap_or(0);
        format!("{head} {}", last.saturating_add(1))
    }
    /// Give new clips names. Those that have one keep it.
    pub fn name_new(&mut self, spots: &[Spot]) {
        for &(i, p) in spots {
            let Some(t) = self.tracks.get(i) else { continue };
            let bare = |c: &&Clip| !c.is_blank() && c.name().is_empty();
            let Some(c) = t.lane.at_place(p).filter(bare) else {
                continue;
            };
            let name = self.next_name(&t.lane.name, word(t.kind(c)));
            if let Some(c) = self.tracks[i].lane.at_place_mut(p) {
                c.set_cue(|x| x.name = name);
            }
        }
    }
    /// The same for a new automation clip of a slot.
    pub fn name_sweep(&self, rail: Rail, x: &mut Sweep) {
        if x.cue().name.is_empty() {
            let name = self.next_name(&self.owner_name(rail), "automation");
            x.set_cue(|c| c.name = name);
        }
    }
    fn owner_name(&self, rail: Rail) -> String {
        match rail {
            Rail::Track(i) => self.tracks.get(i).map(|t| t.lane.name.clone()),
            Rail::Bus(id) => {
                let folder = self.folders.iter().find(|f| f.bus == id);
                let bus = self.routing.buses.iter().find(|b| b.id == id);
                folder.map(|f| f.name.clone()).or(bus.map(|b| b.name.clone()))
            }
        }
        .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "pattern_tests.rs"]
mod tests;
