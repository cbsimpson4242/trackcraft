// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that go somewhere else: copies, linked ones, other tracks, and the way
//! between the arrangement and slots.
//!
//! A clip in a slot keeps its loop with its launch settings, in frames from its
//! start, and is launched somewhere inside. A clip in the arrangement begins
//! where it is heard, keeps its loop in its view, and may be longer than that.
//! Launch settings stay with it there, unused, so that it is the same clip when
//! it comes back to a slot.
use super::{
    laid::{straightened, swung, Path},
    *,
};
use crate::session::{launcher::Motion, takes::Place};
use std::collections::HashMap;

/// What has been brought to other tracks in one go. Linked clips that come
/// along together stay linked to each other.
#[derive(Default)]
pub struct Carry {
    known: HashMap<Origin, Landed>,
}
impl Carry {
    /// The link here of a linked clip of audio that came along before.
    pub(in crate::session) fn reel(&self, from: &Track, link: u32, to: usize) -> Option<u32> {
        let key = (Arc::as_ptr(&from.media) as usize, u32::MAX, link, to);
        self.known.get(&key).map(|k| k.1)
    }
    pub(in crate::session) fn bring_reel(&mut self, from: &Track, link: u32, to: usize, new: u32) {
        let key = (Arc::as_ptr(&from.media) as usize, u32::MAX, link, to);
        self.known.insert(key, (u32::MAX, new, 0));
    }
}
/// The audio, phrase and link of a source, and the track it went to.
type Origin = (usize, u32, u32, usize);
/// Its phrase and link there, and how many bars later it is.
type Landed = (u32, u32, i64);

impl Track {
    /// A number for clips that will be linked.
    pub(in crate::session) fn new_link(&self) -> u32 {
        self.lane.all_clips().map(Clip::link).max().unwrap_or(0) + 1
    }
    /// Bring a clip of notes with its content onto this track. It gets a phrase
    /// of its own, unless this track has the same one already.
    pub(in crate::session) fn graft_phrase(
        &mut self,
        from: &Track,
        c: &Clip,
        (to, carry): (usize, &mut Carry),
    ) -> Result<Clip> {
        self.adopt()?;
        if !from.lane.phrased() {
            // A state of before the first edit. This clip is there, too, and
            // has the same notes and links as on the track itself.
            let here = from.lane.all_clips().position(|x| x == c);
            let mut own = from.clone();
            own.adopt()?;
            let c = here.and_then(|k| own.lane.all_clips().nth(k).cloned());
            if let Some(c) = c.filter(|c| c.notes.is_some()) {
                return self.graft_phrase(&own, &c, (to, carry));
            }
        }
        let old = from.sequence()?;
        let loose;
        let c = match c.flow.is_some() && !Arc::ptr_eq(&self.media, &from.media) {
            true => {
                loose = c.loose(old.bpm, from.lane.swing);
                &loose
            }
            false => c,
        };
        let mut clip = c.clone().unprinted();
        let mut seq = self.sequence()?;
        let link = c.notes.as_ref().map_or(0, |v| v.link);
        let source = c.notes.as_ref().and_then(|v| old.phrase(v.phrase)).copied();
        let alike = from.lane.swing == self.lane.swing && old.bpm == seq.bpm;
        if let Some(p) = &source {
            let here = seq.phrase(p.id);
            if alike && here == Some(p) && seq.notes_in(p) == old.notes_in(p) {
                return Ok(clip);
            }
        }
        let key = |p: &Phrase| (Arc::as_ptr(&from.media) as usize, p.id, link, to);
        let known = source.as_ref().filter(|_| link != 0);
        let known = known.and_then(|p| carry.known.get(&key(p))).copied();
        let (id, link, by) = match known {
            Some(known) => known,
            None => {
                // Clips of an older track look at all of it.
                let whole = Phrase {
                    id: 1,
                    at: 0,
                    bars: old.bars,
                    base: 0,
                };
                let p = source.unwrap_or(whole);
                let probe = Clip {
                    notes: Some(Box::new(View {
                        phrase: p.id,
                        ..c.notes.as_deref().copied().unwrap_or_default()
                    })),
                    ..c.clone()
                };
                let mut view = old.clone();
                if source.is_none() {
                    view.phrases = vec![whole];
                }
                let span = from
                    .needed(&view, &probe)
                    .context("Missing notes of a clip")?;
                let (a, b) = match (source.is_some(), link) {
                    (true, 0) => (
                        span.0.saturating_sub(OWN_BARS).max(p.at),
                        (span.1 + OWN_BARS).min(p.at + p.bars),
                    ),
                    // Another linked clip may show any of it.
                    (true, _) => (p.at, p.at + p.bars),
                    (false, _) => span,
                };
                let notes = old.part(a * BAR, b * BAR);
                seq.holds(notes.len())?;
                let base = p.base + ((a - p.at) * BAR) as i32;
                let new = self.add_phrase(&mut seq, b - a, base, notes)?;
                let fresh = if link == 0 { 0 } else { self.new_link() };
                let by = new.at as i64 - a as i64;
                let link = match link {
                    0 => 0,
                    _ => {
                        carry.known.insert(key(&p), (new.id, fresh, by));
                        fresh
                    }
                };
                self.retape(seq.clone())?;
                (new.id, link, by)
            }
        };
        let (was, now) = (from.lane.swing, self.lane.swing);
        let shift = (by * BAR as i64) as f64;
        if alike {
            clip = clip.shifted(by * BAR as i64, seq.bpm, now);
        } else {
            let axis = Axis::of(old.bpm, clip.flow.as_ref());
            let there = Axis::of(seq.bpm, None);
            let place = |x: u64| {
                let tick = straightened(axis.whole(x, was), was) + shift;
                there.frame(swung(tick.max(0.), now))
            };
            let mut new = clip.recast(place);
            new.flow = None;
            clip = new;
        }
        let mut v = clip.notes.take().unwrap_or_default();
        if let (Some(r), Some(p)) = (&mut v.repeat, &source) {
            // Bars ahead of what it needs may have stayed behind.
            let at = seq.phrase(id).map_or(0, |p| p.at) as i64;
            let gone = at - by - p.at as i64;
            r.from = (r.from as i64 - gone * BAR as i64).max(0) as u32;
        }
        (v.phrase, v.link) = (id, link);
        clip.notes = Some(v);
        Ok(clip)
    }
}
impl Clip {
    /// Whether all it does in a slot can be said with one clip of audio.
    pub(in crate::session) fn whole_loop(&self) -> bool {
        let cue = self.cue();
        !cue.looped || cue.entry <= self.loop_range().0
    }
}
impl Lane {
    /// A clip of the arrangement as a slot keeps it.
    pub fn for_slot(&self, c: &Clip) -> Clip {
        if let Some(r) = &c.reel {
            return r.for_slot(c);
        }
        let Some((seq, v)) = self.sequence.as_ref().zip(c.notes.as_deref()) else {
            let mut c = c.clone().unprinted();
            // It was launched from here once.
            let entry = c.cue().entry;
            if entry > 0 && c.offset >= entry && c.notes.is_none() && self.slots.is_some() {
                (c.offset, c.len) = (c.offset - entry, c.len + entry);
            }
            return c;
        };
        let Some(p) = seq.phrase(v.phrase) else {
            return c.clone();
        };
        let swing = self.swing;
        let mut c = c.loose(seq.bpm, swing).unprinted();
        let axis = Axis::of(seq.bpm, None);
        let path = Path::of(seq, swing, &c);
        let back = path.first - path.fold(path.first).0;
        if back > 0. {
            let by = -(back.round() as i64);
            c = c.shifted_back(by, by, seq.bpm, swing);
        }
        let first = axis.whole(c.offset, swing);
        let lead = |from: f64| {
            let to = straightened(from, swing) - v.lead as f64;
            swung(to.max(p.start() as f64), swing)
        };
        let offset = c.offset;
        match v.repeat {
            Some(r) => {
                let from = axis.frame(swung((p.start() + r.from) as f64, swing));
                let end = axis.frame(swung((p.start() + r.end()) as f64, swing));
                c.offset = offset.min(from).min(axis.frame(lead(first)));
                c.len = end.saturating_sub(c.offset).max(1);
                let zero = c.offset;
                c.set_cue(|cue| {
                    cue.looped = true;
                    let exact = cue.loop_len > 0;
                    cue.loop_start = from - zero;
                    cue.loop_len = if exact { end - from } else { 0 };
                    cue.entry = offset - zero;
                });
            }
            None => {
                c.offset = offset.min(axis.frame(lead(first)));
                c.len += offset - c.offset;
                let zero = c.offset;
                c.set_cue(|cue| {
                    if cue.looped {
                        (cue.loop_start, cue.loop_len) = (0, 0);
                    }
                    cue.entry = offset - zero;
                });
            }
        }
        if let Some(v) = &mut c.notes {
            (v.repeat, v.lead, v.over) = (None, 0, false);
        }
        c
    }
    /// A clip of a slot as it sounds in the arrangement: from where it is
    /// launched on, once through its loop, which it can be drawn out to repeat.
    pub fn for_lane(&self, c: &Clip) -> Clip {
        if c.reel.is_some() {
            return events::Reel::for_lane(c);
        }
        let mut out = c.clone().unprinted();
        let motion = Motion::new(c, 0u32, Rate::FILE);
        let entry = motion.entry();
        let (a, b) = c.loop_range();
        out.offset += entry;
        out.len = match c.cue().looped {
            true => a.saturating_sub(entry) + b - a,
            false => c.len - entry,
        };
        let Some((seq, v)) = self.sequence.as_ref().zip(out.notes.as_mut()) else {
            if c.cue().looped {
                // Audio plays to the end of its loop.
                out.len = b.saturating_sub(entry).max(1);
            }
            return out;
        };
        let Some(p) = seq.phrase(v.phrase) else {
            return out;
        };
        let swing = self.swing;
        let axis = Axis::of(seq.bpm, None);
        let tick = |x: u64| straightened(axis.whole(x, swing), swing) - p.start() as f64;
        v.lead = (tick(c.offset + entry) - tick(c.offset)).round().max(0.) as u32;
        v.repeat = c.cue().looped.then(|| {
            let from = (tick(c.offset + a).round().max(0.) as u32).min(p.ticks() - LEAST);
            let to = (tick(c.offset + b).round() as u32).clamp(from + LEAST, p.ticks());
            Repeat {
                from,
                len: to - from,
            }
        });
        v.over = false;
        out
    }
}

impl Session {
    /// Copy clips as `move_clips` does. Copies have their content to themselves,
    /// or are linked to what they were made from. Links do not reach across
    /// tracks.
    pub fn copy_clips(
        &mut self,
        clips: Picks,
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        for &(i, j) in clips {
            let own = to(i) == Some(i);
            let t = self.tracks.get_mut(i).context("Select a clip first")?;
            t.adopt()?;
            let link = t.new_link();
            let c = t.lane.clips.get_mut(j).context("Select a clip first")?;
            if linked && own && c.link() == 0 {
                if c.notes.is_none() && !c.is_blank() {
                    // Linked audio shares its events.
                    *c = c.opened();
                }
                c.set_link(link);
            }
        }
        let out = self.move_clips(clips, dt, &to, true)?;
        if linked {
            return Ok(out);
        }
        // Those that were linked to each other are still, but to nobody else.
        let mut known: HashMap<(usize, u32, u32), Vec<usize>> = HashMap::new();
        for &(i, j) in &out {
            let c = &self.tracks[i].lane.clips[j];
            if c.linked() {
                let phrase = c.notes.as_ref().map_or(0, |v| v.phrase);
                known.entry((i, phrase, c.link())).or_default().push(j);
            }
        }
        let mut groups: Vec<_> = known.into_iter().collect();
        groups.sort_unstable();
        for ((i, ..), all) in groups {
            let t = &mut self.tracks[i];
            let link = if all.len() > 1 { t.new_link() } else { 0 };
            for j in all {
                t.lane.clips[j].set_link(link);
            }
        }
        Ok(out)
    }
    /// Copy clips right behind all of them.
    pub fn duplicate_clips(&mut self, clips: Picks, linked: bool) -> Result<Vec<(usize, usize)>> {
        let (from, to) = self.clip_span(clips).context("Select a clip first")?;
        self.copy_clips(clips, (to - from) as i64, Some, linked)
    }

    // ----------------------------------------------------------- launcher

    /// Put a copy of a clip of the arrangement into a slot of any track that
    /// can play it.
    pub fn slot_clip(&mut self, (i, j): (usize, usize), track: usize, slot: usize) -> Result<()> {
        self.tracks.get_mut(i).context("Select a clip")?.adopt()?;
        let from = self.tracks[i].clone();
        let c = from.lane.clips.get(j).filter(|c| !c.is_blank());
        let c = c.context("Select a clip")?;
        let heard = from.clip_ends()[j].max(c.start + 1);
        // Nothing lies above a slot. What did here goes into it.
        let mut own = c.clone();
        own.curves = self.clad(i, &c.slice(0, heard).unwrap_or_else(|| c.clone()), track).curves;
        let c = from.lane.for_slot(&own).unlinked();
        self.paste_slot(&from, &c, track, slot)
    }
    /// All clips of a scene in the arrangement from `at` on, over what is there.
    /// Returns where the longest of them ends.
    pub fn arrange_scene(&mut self, scene: usize, at: u64) -> Result<u64> {
        let filled = |t: &Track| t.lane.slot(scene).is_some();
        let tracks: Vec<usize> = {
            let all = self.tracks.iter().enumerate();
            all.filter(|(_, t)| filled(t)).map(|(i, _)| i).collect()
        };
        let moves = |r: &launcher::Rail| {
            let sweep = self.sweep(*r, scene);
            sweep.is_some_and(|x| !x.curves.is_empty())
        };
        let rails: Vec<_> = self.rails().filter(moves).collect();
        let none = tracks.is_empty() && rails.is_empty();
        ensure!(!none, "This scene is empty");
        let mut end = at;
        for i in tracks {
            end = end.max(self.arrange_slot(i, scene, at)?);
        }
        for rail in rails {
            end = end.max(self.arrange_sweep(rail, scene, at)?);
        }
        Ok(end)
    }
    /// What the arrangement plays between two frames as a new scene behind the
    /// others. Each track gets one clip that lasts as long, and none if it has
    /// nothing there. Returns the scene.
    pub fn scene_from(
        &mut self,
        (a, b): (u64, u64),
        scope: range::Scope<'_>,
        progress: &stretch::Progress,
    ) -> Result<usize> {
        ensure!(a < b, "Select a range of time first");
        let mut made: Vec<(usize, Clip)> = vec![];
        for i in 0..self.tracks.len() {
            if scope.is_some_and(|s| !s.contains(&i)) {
                continue;
            }
            self.tracks[i].adopt()?;
            let t = &self.tracks[i];
            let ends = t.clip_ends();
            let all = t.lane.clips.iter().zip(ends);
            let heard: Vec<Clip> = all
                .filter(|(c, end)| c.heard() && !c.is_blank() && c.start < b && *end > a)
                .map(|(c, _)| c.clone())
                .collect();
            let whole = |c: &Clip| c.start <= a && c.end() >= b;
            let c = match &heard[..] {
                [] => continue,
                [c] if whole(c) => {
                    let mut c = c.slice(a, b).context("Nothing plays here")?;
                    if c.start != heard[0].start {
                        // Its launch settings are about another start.
                        c.set_cue(|cue| (cue.loop_start, cue.loop_len, cue.entry) = (0, 0, 0));
                    }
                    let c = self.clad(i, &c, i);
                    self.tracks[i].lane.for_slot(&c).unlinked()
                }
                _ => {
                    let old = t.lane.clips.clone();
                    let both = heard.iter().any(|c| t.keys(c) != t.keys(&heard[0]));
                    let k = match both {
                        // A slot holds one clip, which plays what both do.
                        true => {
                            let printed = self.consolidate(i, (a, b), progress)?;
                            let k = printed.clip;
                            self.place(printed)?;
                            k
                        }
                        false => {
                            let what = join::Pieces::Range(a, b);
                            let joined = self.join(i, &what, progress)?;
                            let k = joined.clip;
                            self.place_joined(joined)?;
                            k
                        }
                    };
                    let c = self.tracks[i].lane.clips[k].clone();
                    let c = self.clad(i, &c, i);
                    let t = &mut self.tracks[i];
                    let c = t.lane.for_slot(&c);
                    // Only the slot wanted it.
                    t.lane.clips = old;
                    c
                }
            };
            made.push((i, c));
        }
        ensure!(!made.is_empty(), "Nothing plays in this range");
        let at = self.scene_count();
        self.insert_scene(at)?;
        for (i, mut c) in made {
            c.start = 0;
            self.put_slot(i, at, Some(c))?;
        }
        Ok(at)
    }
    /// A clip of a slot in the arrangement from `at` on, over what is there.
    /// Returns where it ends.
    pub(in crate::session) fn arrange_clip(
        &mut self,
        track: usize,
        c: &Clip,
        at: u64,
    ) -> Result<u64> {
        let scenes = self.scene_count();
        let map: Arc<[Section]> = self.sections().into();
        let plain = self.tempo.is_default();
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        let mut c = t.lane.for_lane(c).unlinked();
        c.start = at;
        if let (Ok(seq), false) = (t.sequence(), plain || !t.keys(&c)) {
            // On the beats from the start, so that it is as long as it will be.
            c.settle(seq.bpm, 1., t.lane.swing, &map);
        }
        ensure!(c.end() <= MAX_FRAMES, "Timeline limit reached");
        let end = c.end();
        if t.lane.slots.is_none() {
            t.lane.slots = Some(t.lane.stand_ins(scenes));
        }
        t.cut_covered((at, end));
        let around = |c: &Clip| [c.slice(0, at), c.slice(end, MAX_FRAMES)];
        let clips = t.lane.clips.iter().filter(|c| !c.is_blank());
        let mut clips: Vec<Clip> = clips.flat_map(around).flatten().collect();
        clips.push(c);
        clips.sort_by_key(|c| c.start);
        t.lane.clips = clips;
        Ok(end)
    }
    /// A copy of a slot in another one of its track that shares its notes.
    pub fn link_slot(&mut self, track: usize, from: usize, to: usize) -> Result<()> {
        self.bank(track)?;
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        t.adopt()?;
        let link = t.new_link();
        let c = t.lane.at_place_mut(Place::Slot(from));
        let c = c.context("This slot is empty")?;
        if c.link() == 0 {
            if c.notes.is_none() {
                *c = c.opened();
            }
            c.set_link(link);
        }
        let c = c.clone();
        self.put_slot(track, to, Some(c))
    }
    /// Take the clip of a slot out of its link. False if it has none.
    pub fn unlink_slot(&mut self, track: usize, slot: usize) -> Result<bool> {
        self.bank(track)?;
        self.tracks[track].unlink(Place::Slot(slot))
    }
    /// Move a clip between slots and the arrangement: the original goes.
    pub fn clear_slot(&mut self, track: usize, slot: usize) -> Result<()> {
        self.put_slot(track, slot, None)
    }
    /// The clip a place on a track names.
    pub fn clip_at(&self, track: usize, p: Place) -> Option<&Clip> {
        self.tracks.get(track)?.lane.at_place(p)
    }
}
