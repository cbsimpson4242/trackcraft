// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips and slots that are bounced in place by themselves.
//!
//! Each becomes a clip of audio where it was, and everything else on the track
//! stays as it is: the other clips, the instrument and the devices. Ahead of
//! the devices the new clip goes on through them like any other. Behind them it
//! has been through them already, and says so with `Clip::past`: it comes in
//! behind the devices and ahead of the dynamics, the pan and the fader. Behind
//! the fader there is no such way in, so that still prints the whole track.
use super::*;
use crate::session::{mixed::Kind as Holds, takes::Place};

/// Clips that sound together only if they are alike in this.
type Way = (Holds, bool);

impl Order {
    /// Whether this leaves everything alone that was not chosen, in place.
    pub fn alone(&self) -> bool {
        self.point != Point::Strip && !matches!(self.what, What::Spots(..))
    }
    /// Clips and slots that were chosen, in order.
    fn places(&self) -> Vec<(usize, Place)> {
        let mut all: Vec<_> = match &self.what {
            What::Clips(all) => all.iter().map(|c| (c.0, Place::Clip(c.1))).collect(),
            What::Slots(all) => all.iter().map(|c| (c.0, Place::Slot(c.1))).collect(),
            What::Spots(..) => vec![],
        };
        let key = |p: &(usize, Place)| match p.1 {
            Place::Clip(j) | Place::Slot(j) => (p.0, j),
        };
        all.sort_unstable_by_key(key);
        all.dedup();
        all
    }
}

impl Session {
    pub(super) fn alone_jobs(&self, order: &Order) -> Result<Vec<Job>> {
        let Order { point, tail, .. } = *order;
        let slots = matches!(order.what, What::Slots(_));
        let places = order.places();
        ensure!(
            !places.is_empty(),
            if slots { "Select a filled slot" } else { "Select a clip" }
        );
        let mut parts: Vec<((usize, Way), Vec<Place>)> = vec![];
        for (i, p) in places {
            let t = self.tracks.get(i).context("Choose a track")?;
            let c = t.lane.at_place(p);
            let c = c.context(if slots { "Select a filled slot" } else { "Select a clip" })?;
            ensure!(c.heard(), "Select clips that are not silenced");
            let key = (i, (t.kind(c), c.past));
            match parts.iter_mut().find(|x| x.0 == key) {
                Some(x) => x.1.push(p),
                None => parts.push((key, vec![p])),
            }
        }
        let mut out = vec![];
        for ((i, (kind, _)), own) in parts {
            self.playable(i, kind == Holds::Notes)?;
            self.stands_in(i, kind, &own, point)?;
            let clip = |p: &Place| match *p {
                Place::Clip(j) => Some(j),
                Place::Slot(_) => None,
            };
            let clips: Vec<usize> = own.iter().filter_map(clip).collect();
            if clips.is_empty() {
                let slot = |p: &Place| match *p {
                    Place::Slot(j) => Some(Job::Slot(i, j, point, tail)),
                    Place::Clip(_) => None,
                };
                out.extend(own.iter().filter_map(slot));
                continue;
            }
            let mut s = self.copied();
            s.tracks[i].cut_covered((0, MAX_FRAMES));
            for (j, c) in s.tracks[i].lane.clips.iter_mut().enumerate() {
                c.silent |= !clips.contains(&j);
            }
            let parts = stretches(&s.tracks[i], &clips);
            let tap = Tap {
                spot: Spot::Track(i),
                point,
                returns: false,
                alone: true,
                trim: self.trim_ahead(Spot::Track(i)),
                cuts: self.cuts_of(&parts, tail),
            };
            out.push(Job::Song(s.into(), vec![(tap, clips)]));
        }
        Ok(out)
    }
    /// Refuse to put the sound of these clips in their place if that would
    /// sound different, or make something else sound different.
    fn stands_in(&self, i: usize, kind: Holds, own: &[Place], point: Point) -> Result<()> {
        // The track as if it had nothing but them.
        let mut t = self.tracks[i].clone();
        for (j, c) in t.lane.clips.iter_mut().enumerate() {
            if !own.contains(&Place::Clip(j)) {
                *c = Clip::blank();
            }
        }
        for (j, c) in t.lane.slots.iter_mut().flatten().enumerate() {
            if !own.contains(&Place::Slot(j)) {
                *c = None;
            }
        }
        if t.takes_notes() {
            t.adopt()?;
            t = match kind {
                Holds::Notes => t.half(kind, self.pace())?,
                Holds::Audio => t.heard_alone(self.pace())?,
            };
        }
        t.lane.settle_clips();
        t.tidy_phrases()?;
        let mut s = self.clone();
        s.tracks[i] = t;
        s.replaceable(i, point)
    }
    /// Put the sound of chosen clips in their place, as clips of audio beside
    /// everything that is there. With `keep` those that they were made of stay
    /// behind them, switched off. Returns where the new clips are.
    pub(super) fn put_alone(&mut self, i: usize, own: &[&Take], keep: bool) -> Result<Vec<Place>> {
        let bpm = self.pace();
        let t = self.tracks.get_mut(i).context("Choose a track")?;
        if t.takes_notes() {
            t.adopt()?;
            t.make_room(Holds::Audio, bpm)?;
        }
        let notes = t.takes_notes();
        let t = &self.tracks[i];
        let count = own.iter().flat_map(|t| &t.printed.prints).map(Print::len);
        let old = t.media_for(Holds::Audio);
        ensure!(
            old.frames + count.sum::<u64>() <= MAX_MEDIA,
            "A track holds up to 24 hours of audio"
        );
        let mut build = Build::new(old, old.frames);
        // By the first of the clips that each was made of.
        let (mut made, mut filled) = (vec![], vec![]);
        for take in own {
            let point = take.point;
            let raw = |p: &Param| match point {
                Point::Raw => !bounce::printed_with(p, notes),
                _ => ahead(point, p),
            };
            for print in &take.printed.prints {
                let offset = build.frames();
                attach(&mut build, &take.printed, print)?;
                let mut c = self.printed_clip(i, take, print, offset)?;
                c.curves.retain(|x| raw(&x.param));
                let first = match take.slot {
                    Some(slot) => t.lane.slot(slot),
                    None => take.clips.first().and_then(|j| t.lane.clips.get(*j)),
                };
                let first = first.context("This clip is gone")?;
                (c.audio, c.past) = (notes, point != Point::Raw || first.past);
                if let Some(slot) = take.slot {
                    filled.push((slot, c));
                    continue;
                }
                let within = |j: &&usize| {
                    let at = t.lane.clips.get(**j).map(|c| c.start);
                    at.is_some_and(|at| at >= print.from && at < print.from + print.len())
                };
                let at = take.clips.iter().find(within).or(take.clips.first());
                made.push((*at.context("This clip is gone")?, c));
            }
        }
        let media = Arc::new(build.finish()?);
        let chosen: Vec<usize> = own.iter().flat_map(|t| &t.clips).copied().collect();
        let t = &mut self.tracks[i];
        // What lies under a clip stays unheard once that is gone.
        for &j in &chosen {
            let c = t.lane.clips.get(j).context("This clip is gone")?;
            let span = (c.start, c.end());
            t.cut_covered(span);
        }
        match notes {
            true => t.tape = Some(media),
            false => (t.media, t.lane.has_appended_audio) = (media, true),
        }
        let mut places = vec![];
        let mut clips = vec![];
        for (j, c) in std::mem::take(&mut t.lane.clips).into_iter().enumerate() {
            for (_, new) in made.iter().filter(|m| m.0 == j) {
                places.push(Place::Clip(clips.len()));
                clips.push(new.clone());
            }
            match chosen.contains(&j) {
                true if keep => clips.push(Clip { off: true, ..c }),
                true => {}
                false => clips.push(c),
            }
        }
        t.lane.clips = clips;
        t.lane.settle_clips();
        for (slot, c) in filled {
            let old = self.tracks[i].lane.launched(slot);
            let old = old.context("This slot is empty")?.into_owned();
            if keep {
                let to = self.free_slot(i, slot)?;
                self.put_slot(i, to, Some(Clip { off: true, ..old }))?;
            }
            self.put_slot(i, slot, Some(c))?;
            places.push(Place::Slot(slot));
        }
        self.tracks[i].tidy_phrases()?;
        Ok(places)
    }
    /// The next empty slot of a track below one, in a new scene if need be.
    fn free_slot(&mut self, i: usize, slot: usize) -> Result<usize> {
        let count = self.scene_count();
        if let Some(j) = (slot + 1..count).find(|j| self.slot_free(i, *j)) {
            return Ok(j);
        }
        self.insert_scene(count)?;
        Ok(count)
    }
    /// The clip that plays a print, launched like the one it was made of.
    pub(super) fn printed_clip(
        &self,
        i: usize,
        take: &Take,
        print: &Print,
        offset: u64,
    ) -> Result<Clip> {
        let l = &self.tracks[i].lane;
        let mut c = Clip {
            start: print.from,
            offset,
            len: print.len(),
            ..Clip::default()
        };
        if let Some(slot) = take.slot {
            let old = &*l.launched(slot).context("This slot is empty")?;
            c.start = old.start;
            let place = |at: u64| offset + (at - old.offset).min(c.len - 1);
            c.curves = automation::remap(old, place);
            launch_like(&mut c, old);
            return Ok(c);
        }
        let mine = |j: usize| take.clips.is_empty() || take.clips.contains(&j);
        let inside = |x: &(usize, &Clip)| {
            mine(x.0) && x.1.heard() && x.1.start >= c.start && x.1.start < c.end()
        };
        let mut old = l.clips.iter().enumerate().filter(inside).map(|x| x.1);
        if let (Some(x), None) = (old.next(), old.next()) {
            if x.start == c.start + print.lead {
                launch_like(&mut c, x);
                if print.lead > 0 {
                    // What came before it is no part of the loop, nor of
                    // where it begins.
                    let (a, b) = x.loop_range();
                    c.set_cue(|q| {
                        (q.loop_start, q.loop_len) = (a + print.lead, b - a);
                        q.entry += print.lead;
                    });
                }
            }
        }
        c.curves = automation::gathered(self, i, (c.start, c.end()), offset);
        Ok(c)
    }
}
