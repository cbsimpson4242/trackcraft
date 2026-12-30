// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with events that go somewhere else: slots, other tracks, another
//! tempo, and audio of theirs that nothing needs any more.
use super::*;
use crate::session::{
    clips::{Carry, Cycle, Looping},
    elastic::{used, Edit, Warp},
    launcher::Motion,
    stretch::Progress,
    takes::Place,
};
use std::collections::HashMap;

impl Turn {
    /// The same place in the first round.
    pub fn fold_round(&self, at: u64) -> u64 {
        at - (self.begins(self.round(at)) - self.from)
    }
}

impl Reel {
    /// A clip of the arrangement with this reel as a slot keeps it: with its
    /// loop among its launch settings.
    pub(in crate::session) fn for_slot(&self, c: &Clip) -> Clip {
        let mut c = c.clone().unprinted();
        let Some(t) = self.repeat else {
            // It was launched from here once.
            let entry = c.cue().entry;
            if entry > 0 && c.offset >= entry {
                (c.offset, c.len) = (c.offset - entry, c.len + entry);
            }
            return c;
        };
        c.rewound(t);
        let offset = c.offset;
        c.offset = offset.min(t.from);
        c.len = t.end() - c.offset;
        let zero = c.offset;
        c.set_cue(|cue| {
            cue.looped = true;
            cue.loop_start = t.from - zero;
            cue.loop_len = 0;
            cue.entry = offset - zero;
        });
        if let Some(r) = &mut c.reel {
            r.repeat = None;
        }
        c
    }
    /// A clip of a slot in the arrangement: from where it is launched on, once
    /// through its loop, which it can be drawn out to repeat.
    pub(in crate::session) fn for_lane(c: &Clip) -> Clip {
        let mut out = c.clone().unprinted();
        let entry = Motion::new(c, 0u32).entry();
        let (a, b) = c.loop_range();
        out.offset += entry;
        out.len = match c.cue().looped {
            true => b.saturating_sub(entry).max(1),
            false => c.len - entry,
        };
        if let Some(r) = out.reel.as_mut().filter(|_| c.cue().looped) {
            r.repeat = (b - a >= LEAST).then_some(Turn {
                from: c.offset + a,
                len: b - a,
                part: 0,
            });
            if r.repeat.is_some() {
                out.len = (a.saturating_sub(entry) + b - a).max(1);
            }
        }
        out
    }
}

impl Track {
    /// Make room for so many frames of content ahead of a clip.
    pub(in crate::session) fn lead_in(&mut self, p: Place, frames: u64) -> Result<()> {
        let c = self.lane.at_place(p).context("Select a clip")?;
        if c.offset >= frames || c.reel.is_none() {
            return Ok(());
        }
        let by = (frames - c.offset).next_multiple_of(LEAD);
        let mut next = c.clone();
        let events = c.events().unwrap_or_default().to_vec();
        let list = List::new(
            events
                .into_iter()
                .map(|mut e| {
                    e.start += by;
                    e
                })
                .collect(),
        );
        let link = c.link();
        let shift = |c: &mut Clip| {
            c.moved(by as i64);
            if let Some(t) = &mut c.takes {
                t.at += by;
            }
            if let Some(r) = &mut c.reel {
                r.set(list.clone());
                if let Some(t) = &mut r.repeat {
                    t.from += by;
                }
            }
        };
        if link != 0 {
            let all = self.lane.all_clips_mut();
            all.filter(|c| c.reel.is_some() && c.link() == link)
                .for_each(shift);
            return Ok(());
        }
        shift(&mut next);
        *self.lane.at_place_mut(p).context("Select a clip")? = next;
        Ok(())
    }

    /// Bring a clip with events onto this track, with its audio.
    pub(in crate::session) fn graft_events(
        &mut self,
        from: &Track,
        c: &Clip,
        (to, carry): (usize, &mut Carry),
    ) -> Result<Clip> {
        ensure!(
            !self.takes_notes(),
            "{} plays notes. Choose an audio track for this clip",
            self.lane.name
        );
        let mut clip = c.clone().unprinted();
        let link = c.link();
        let list = c.reel.as_ref().map(|r| r.shared()).unwrap_or_default();
        let same = Arc::ptr_eq(&self.media, &from.media)
            || self.continues(from) && transfer::equal(&self.media, &from.media, 0, used(c));
        if link != 0 {
            let here = |x: &Clip, link: u32| x.reel.is_some() && x.link() == link;
            let mut all = self.lane.all_clips();
            let twin = all.find(|x| here(x, link) && x.events() == c.events());
            if same && twin.is_some() {
                return Ok(clip);
            }
            let new = match carry.reel(from, link, to) {
                Some(new) => {
                    // The others brought the audio along already.
                    let twin = self.lane.all_clips().find(|x| here(x, new));
                    if let Some(events) = twin.and_then(|x| x.reel.as_ref()).map(|r| r.shared()) {
                        if let Some(r) = &mut clip.reel {
                            r.set(events);
                        }
                        clip.set_link(new);
                        if !same {
                            clip.takes = None;
                        }
                        return Ok(clip);
                    }
                    new
                }
                None => {
                    let new = self.new_link();
                    carry.bring_reel(from, link, to, new);
                    new
                }
            };
            clip.set_link(new);
        }
        if same {
            return Ok(clip);
        }
        // Every stretch of audio that is needed, once.
        let mut wanted: Vec<(u64, u64)> =
            list.iter().map(|e| (e.offset, e.offset + e.len)).collect();
        if let Some(t) = &c.takes {
            wanted.extend(t.ranges());
        }
        let wanted = merged(wanted);
        let len: u64 = wanted.iter().map(|w| w.1 - w.0).sum();
        ensure!(
            self.media.frames + len <= MAX_MEDIA,
            "A track holds up to 24 hours of audio"
        );
        let mut out = media::Build::new(&self.media, self.media.frames);
        let mut reader = from.media.reader()?;
        let mut block = vec![0f32; 1 << 15];
        let mut places = vec![];
        for &(a, b) in &wanted {
            places.push((a, b, out.frames()));
            let slot = out.reserve(b - a)?;
            for at in (0..b - a).step_by(block.len() / 2) {
                let n = (b - a - at).min(block.len() as u64 / 2) as usize * 2;
                reader.read(a + at, &mut block[..n])?;
                slot.write(at, &block[..n])?;
            }
        }
        let place = |x: u64| {
            let i = places.partition_point(|p| p.0 <= x).max(1) - 1;
            let (a, b, at) = places[i];
            at + x.clamp(a, b) - a
        };
        let mut events = list.to_vec();
        for e in &mut events {
            let (a, b) = (e.offset, e.offset + e.len);
            let inside = |x: u64| place(x.clamp(a, b - 1)) + (x >= b) as u64;
            let fade = |f: Option<(u64, u64)>| {
                f.map(|f| (inside(f.0), inside(f.1)))
                    .filter(|f| f.0 < f.1)
            };
            let old = e.clone();
            (e.fade_in, e.fade_out) = (fade(e.fade_in), fade(e.fade_out));
            e.offset = place(a);
            let new = e.offset;
            e.follow(&old, |at| inside(a + at));
            e.offset = new;
            e.elastic = None;
            if let Some(o) = e.tag.as_mut().and_then(|t| t.onsets.as_mut()) {
                // Places in the original audio, which stayed behind.
                match old.elastic {
                    Some(_) => (o.added, o.removed) = (vec![], vec![]),
                    None => {
                        for list in [&mut o.added, &mut o.removed] {
                            list.retain(|x| (a..b).contains(x));
                            list.iter_mut().for_each(|x| *x = place(*x));
                        }
                    }
                }
            }
        }
        if let Some(t) = &mut clip.takes {
            t.relocate(&place);
        }
        if let Some(r) = &mut clip.reel {
            r.set(List::new(events));
        }
        self.media = Arc::new(out.finish()?);
        self.lane.has_appended_audio = true;
        Ok(clip)
    }

    /// Take audio that was rendered for something out of the media where nothing
    /// needs it any more.
    pub(in crate::session) fn forget(&mut self, gone: Vec<(u64, u64)>) -> Result<()> {
        if gone.is_empty() {
            return Ok(());
        }
        let mut wanted = vec![];
        for c in self.lane.pieces() {
            wanted.push((c.offset, c.offset + c.len));
            wanted.extend([c.fade_in, c.fade_out].into_iter().flatten());
            if let Some(w) = &c.elastic {
                wanted.push(w.region());
                wanted.extend(w.cached());
            }
        }
        for c in self.lane.all_clips() {
            if let Some(t) = &c.takes {
                wanted.extend(t.ranges());
                if c.reel.is_none() {
                    wanted.push((t.at, t.at + t.len));
                }
            }
        }
        let wanted = merged(wanted);
        let frames = self.media.frames;
        let free = |&(a, b): &(u64, u64)| {
            let i = wanted.partition_point(|w| w.1 <= a);
            a < b && b <= frames && wanted.get(i).is_none_or(|w| w.0 >= b)
        };
        let gone: Vec<_> = merged(gone.into_iter().filter(free).collect());
        let count: u64 = gone.iter().map(|g| g.1 - g.0).sum();
        if count == 0 || count >= frames {
            return Ok(());
        }
        let mut out = media::Build::new(&self.media, gone[0].0);
        // How much is gone ahead of the end of each.
        let mut less = vec![];
        let mut sum = 0;
        for (i, g) in gone.iter().enumerate() {
            let next = gone.get(i + 1).map_or(frames, |n| n.0);
            out.reuse(g.1, next - g.1);
            sum += g.1 - g.0;
            less.push((g.1, sum));
        }
        self.media = Arc::new(out.finish()?);
        self.relaid(&|x| match less.partition_point(|l| l.0 <= x) {
            0 => x,
            i => x - less[i - 1].1,
        });
        Ok(())
    }
}
/// Ranges that touch or overlap as one, in order.
pub(in crate::session) fn merged(mut all: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    all.retain(|r| r.0 < r.1);
    all.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for r in all {
        match out.last_mut() {
            Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
            _ => out.push(r),
        }
    }
    out
}
/// Rendered audio of some events.
pub(in crate::session) fn renders(events: &[Clip]) -> Vec<(u64, u64)> {
    let all = events.iter().filter_map(|e| {
        let (a, b) = e.elastic.as_ref()?.cached()?;
        let ends = [e.fade_in, e.fade_out].into_iter().flatten();
        Some((a, ends.map(|f| f.1).fold(b, u64::max)))
    });
    all.collect()
}

impl Clip {
    /// Write its repeats out as events of their own.
    pub(in crate::session) fn unroll(&mut self) {
        let Some(r) = self.reel.as_mut().filter(|r| r.repeat.is_some()) else {
            return;
        };
        let mut events = vec![];
        let all = r.each((self.offset, self.offset + self.len), |p| {
            let old = &r.list()[p.event];
            let e = Clip {
                start: p.at,
                offset: p.offset,
                len: p.len,
                ..old.clone()
            };
            events.push(e.settled());
            Ok::<(), ()>(())
        });
        debug_assert!(all.is_ok());
        self.unrolled(events);
    }
    /// Give it these events in place of all the rounds that it plays.
    pub(super) fn unrolled(&mut self, events: Vec<Clip>) {
        let Some(r) = &mut self.reel else { return };
        r.set(List::new(events));
        let turn = r.repeat.take();
        r.link = 0;
        if !r.acting() {
            r.seed = 0;
        }
        if let Some(t) = turn {
            let cycle = Cycle::Events(t);
            let mut curves = std::mem::take(&mut self.curves);
            for c in curves.iter_mut().filter(|c| !c.points.is_empty()) {
                c.points = cycle.lay(self, &c.points);
            }
            self.curves = curves;
        }
    }
    /// The same clip begun in the first round of its loop. Its curves have
    /// their points there already.
    pub(super) fn rewound(&mut self, t: Turn) {
        let curves = std::mem::take(&mut self.curves);
        if let Some(turn) = &mut self.turn {
            // Its first round is another one now, but still that pass.
            let gone = t.round(self.offset).saturating_sub(t.round(turn.from));
            turn.cycle += gone as u32;
            if let Some(song) = &mut turn.song {
                song.at += self.offset as i64 - turn.from as i64;
            }
            turn.from = self.offset;
        }
        self.moved(t.fold_round(self.offset) as i64 - self.offset as i64);
        self.curves = curves;
    }
    /// Make room for so many frames of content ahead of it.
    pub(in crate::session) fn lead_in(&mut self, by: u64) {
        let by = by.next_multiple_of(LEAD);
        self.moved(by as i64);
        if let Some(t) = &mut self.takes {
            t.at += by;
        }
        if let Some(r) = &mut self.reel {
            let mut events = r.list().to_vec();
            events.iter_mut().for_each(|e| e.start += by);
            r.set(List::new(events));
            r.link = 0;
            if let Some(t) = &mut r.repeat {
                t.from += by;
            }
        }
    }
    /// Whether it is a clip as it was before its first edit, whose one event
    /// goes along with it and keeps its time.
    fn rigid(&self) -> bool {
        let Some(r) = &self.reel else { return true };
        // The takes of a comp were played together.
        if self.takes.as_ref().is_some_and(|t| !t.flat) {
            return true;
        }
        match r.list() {
            [e] => {
                r.repeat.is_none()
                    && e.elastic.as_ref().and_then(Warp::beats).is_none()
                    && e.start <= self.offset
                    && e.end() >= self.offset + self.len
            }
            _ => false,
        }
    }
    /// Its content after a change of tempo that puts frame `x` of the timeline
    /// at `to(x)`: events start on their beats, and so do its own fades and
    /// lines. How long an event lasts is up to its stretch. `known` is the list
    /// that a linked clip has got already.
    fn carry_events(&mut self, to: &dyn Fn(u64) -> u64, known: Option<List>) {
        if self.rigid() {
            return;
        }
        let Some(mut reel) = self.reel.take() else {
            return;
        };
        if let Some(t) = reel.repeat {
            self.rewound(t);
        }
        let (start, zero) = (self.start as i64, self.offset as i64);
        let base = to(self.start) as i64;
        let song = |x: u64| start + x as i64 - zero;
        let place = |x: u64| {
            let p = song(x);
            let q = match p >= 0 {
                true => to(p as u64) as i64,
                false => to(0) as i64 + p,
            };
            (zero + q - base).max(0) as u64
        };
        let end = self.offset + self.len;
        let list = known.unwrap_or_else(|| {
            let mut events = reel.list().to_vec();
            events.iter_mut().for_each(|e| e.start = place(e.start));
            List::new(events)
        });
        let mut last = place(end);
        // What was heard to its end still is.
        if reel.repeat.is_none() {
            let loose = |e: &&Clip| e.elastic.as_ref().and_then(Warp::beats).is_none();
            let heard = reel.list().iter().filter(loose);
            let heard = heard.filter(|e| e.start < end && e.end() <= end && e.end() > self.offset);
            last = heard.fold(last, |l, e| l.max(place(e.start) + e.len));
        }
        if let Some(t) = &mut reel.repeat {
            let rounds = (self.len as f64 / t.frames()).ceil().max(1.) as u64;
            let (a, b) = (place(t.from), place(t.begins(rounds)));
            *t = Turn::of(a, (b.saturating_sub(a) as f64 / rounds as f64).max(LEAST as f64));
        }
        let late = last - place(end);
        self.reframe(&place);
        self.fade_out = self.fade_out.map(|f| (f.0 + late, f.1 + late));
        if let Some(t) = &mut self.takes {
            let first = place(t.at);
            let at = t.at;
            t.recast(first, |x| place(at + x).saturating_sub(first));
        }
        self.len = last.saturating_sub(self.offset).max(1);
        reel.set(list);
        self.reel = Some(reel);
    }
}
impl Lane {
    /// See `Clip::carry_events`. Only what lies in slots, or only the others.
    pub(in crate::session) fn carry_events(&mut self, to: &dyn Fn(u64) -> u64, slots: bool) {
        // Linked clips keep one list. The first of them says how it goes.
        let mut known: HashMap<u32, List> = HashMap::new();
        let clips = self.clips.iter_mut().map(|c| (false, c));
        let banks = self.slots.iter_mut().flatten().flatten().map(|c| (true, c));
        for (slot, c) in clips.chain(banks) {
            let link = c.link();
            if c.reel.is_none() {
                continue;
            }
            if slot == slots {
                c.carry_events(to, known.get(&link).filter(|_| link != 0).cloned());
            }
            if let Some(r) = c.reel.as_ref().filter(|_| link != 0) {
                known.entry(link).or_insert_with(|| r.shared());
            }
        }
        // Those that were not looked at have to follow as well.
        for c in self.all_clips_mut() {
            let link = c.link();
            if let (Some(r), Some(list)) = (&mut c.reel, known.get(&link)) {
                if link != 0 {
                    r.set(list.clone());
                }
            }
        }
    }
}

impl Session {
    /// A project with one track in the time of this one.
    pub(super) fn desk(&self, t: Track) -> Session {
        Session {
            tracks: vec![t],
            tempo: self.tempo.clone(),
            markers: self.markers.clone(),
            meter: self.meter,
            bpm: self.bpm,
            ..Session::default()
        }
    }
    /// Stretch events that follow the tempo to the beats they had.
    pub(in crate::session) fn refit_events(&mut self, i: usize, progress: &Progress) -> Result<()> {
        let follows = |e: &Clip| e.elastic.as_ref().and_then(Warp::beats).is_some();
        let lane = &self.tracks[i].lane;
        let count = lane.slots.as_ref().map_or(0, Vec::len);
        let clips = (0..lane.clips.len()).map(Place::Clip);
        let places: Vec<Place> = clips.chain((0..count).map(Place::Slot)).collect();
        let mut done: Vec<(List, List)> = vec![];
        for p in places {
            let t = &self.tracks[i];
            let Some(c) = t.lane.at_place(p) else { continue };
            let Some(r) = c.reel.as_ref().filter(|r| r.list().iter().any(follows)) else {
                continue;
            };
            let old = r.shared();
            // Copies that are not linked only share their audio, too.
            let new = match done.iter().find(|d| d.0.is(&old) || d.1.is(&old)) {
                Some(d) => d.1.clone(),
                None => {
                    let picks: Vec<usize> = (0..old.len()).filter(|&k| follows(&old[k])).collect();
                    let zero = c.start as i64 - c.offset as i64;
                    let mut events = old.to_vec();
                    let mut t = t.clone();
                    self.warp_on(&mut t, &mut events, &picks, zero, progress, |w| {
                        Ok(w.beats().map(Edit::Fit).into_iter().collect())
                    })?;
                    self.tracks[i] = t;
                    let new = List::new(events);
                    done.push((old.clone(), new.clone()));
                    new
                }
            };
            let lane = &mut self.tracks[i].lane;
            let link = lane.at_place(p).map_or(0, Clip::link);
            if link != 0 {
                for c in lane.all_clips_mut().filter(|c| c.link() == link) {
                    if let Some(r) = &mut c.reel {
                        r.set(new.clone());
                    }
                }
            } else if let Some(r) = lane.at_place_mut(p).and_then(|c| c.reel.as_mut()) {
                r.set(new);
            }
        }
        let gone = done.iter().flat_map(|d| renders(&d.0)).collect();
        self.tracks[i].forget(gone)
    }
    /// Let clips of audio repeat what they show, or stop that. False if there is
    /// nothing to do for this one.
    pub(in crate::session) fn loop_events(
        &mut self,
        i: usize,
        j: usize,
        what: Looping,
    ) -> Result<bool> {
        let map = self.sections();
        let t = self.tracks.get_mut(i).context("Select a clip first")?;
        let c = t.lane.clips.get(j).context("Select a clip first")?;
        let turn = c.reel.as_ref().and_then(|r| r.repeat);
        let mut next = match what {
            #[cfg(test)]
            Looping::Ticks(..) => return Ok(false),
            Looping::Off if turn.is_none() => return Ok(true),
            Looping::Shown if turn.is_some() => return Ok(true),
            _ => c.opened(),
        };
        if c.is_blank() {
            return Ok(false);
        }
        let repeat = match (what, turn) {
            (Looping::Off, Some(t)) => {
                // Its first round stays, and only what there is after it.
                next.rewound(t);
                None
            }
            _ => {
                ensure!(c.len >= LEAST, "This loop would be too short");
                // On the beats, where those are no whole frames.
                let here = tempo::at(&map, c.start);
                let span = tempo::snapped(&map, c.end() as i64)
                    - tempo::snapped(&map, c.start as i64);
                let exact = span * here.bpm_at(c.start).beat();
                let near = (exact - c.len as f64).abs() < 1.;
                Some(match near {
                    true => Turn::of(next.offset, exact),
                    false => Turn::of(next.offset, c.len as f64),
                })
            }
        };
        if let Some(r) = &mut next.reel {
            r.repeat = repeat;
        }
        t.lane.clips[j] = next;
        Ok(true)
    }
}
