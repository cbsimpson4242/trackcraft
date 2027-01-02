// SPDX-License-Identifier: GPL-3.0-or-later
//! Comps of audio are events of their clip: every region with a take is one,
//! which plays the recording itself, and two that meet cross over. Nothing is
//! written out. An edit of the comp only makes the events of the regions that
//! it changes, so everything that was done to the others stays. The other way
//! around, events that are moved, cut or removed change the regions.
use crate::lang::say;
use super::*;
use crate::session::{
    elastic::{Edit, Warp},
    events::{List, Reel, Sheet, Tag, LEAD},
    level::Fade,
};

/// The regions before an edit.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Was {
    comp: Vec<Region>,
    end: u64,
    fade: u32,
}
/// A region with what decides about its edges: the takes beside it, unless it
/// is the first or last, and half the length of each join.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    a: u64,
    b: u64,
    take: Option<u16>,
    before: Option<Option<u16>>,
    after: Option<Option<u16>>,
    left: u64,
    right: u64,
}
fn parts(comp: &[Region], end: u64, fade: u32) -> Vec<Part> {
    let stop = |i: usize| comp.get(i + 1).map_or(end, |r| r.from);
    let room = |i: usize| (stop(i) - comp[i].from) / 2;
    // Two joins never overlap, however short a region is.
    let half = |i: usize| match comp[i - 1].take == comp[i].take {
        true => 0,
        false => (fade as u64 / 2).min(room(i - 1)).min(room(i)),
    };
    let last = comp.len() - 1;
    (0..comp.len())
        .map(|i| Part {
            a: comp[i].from,
            b: stop(i),
            take: comp[i].take,
            before: (i > 0).then(|| comp[i - 1].take),
            after: (i < last).then(|| comp[i + 1].take),
            left: if i > 0 { half(i) } else { 0 },
            right: if i < last { half(i + 1) } else { 0 },
        })
        .collect()
}

impl Takes {
    /// Keep the regions as they are now, for the events that are made of them.
    pub(super) fn remember(&mut self) {
        if self.was.is_none() {
            self.was = Some(Was {
                comp: self.comp.clone(),
                end: self.len,
                fade: self.fade,
            });
        }
    }
    /// The comp has grown at its front.
    pub(super) fn slid(&mut self, by: u64) {
        if let Some(w) = &mut self.was {
            w.comp.iter_mut().for_each(|r| r.from += by);
            w.end += by;
        }
    }
    /// Take `k` is gone, and the ones above it moved down.
    pub(super) fn renumbered(&mut self, k: usize) {
        for r in self.was.iter_mut().flat_map(|w| &mut w.comp) {
            // No take has the last number, so this is another one than now.
            r.take = r.take.map(|t| lower(t, k).unwrap_or(u16::MAX));
        }
    }

    /// The event of a region, made from one of the same take if there is one.
    /// Also returns how much further it should reach than its stretched audio
    /// does, and its fades as content frames.
    fn event(&self, n: &Part, donor: Option<(&Clip, bool, bool)>) -> Option<Made> {
        let k = n.take?;
        let take = self.takes.get(k as usize)?;
        let from = take.from?;
        let fresh = Clip {
            start: self.at + take.start,
            offset: from,
            len: take.len,
            tag: Some(Box::new(Tag {
                take: Some(k),
                ..Tag::default()
            })),
            ..Clip::default()
        };
        let (mut e, left, right) = match donor {
            Some((d, left, right)) => (d.clone(), left, right),
            None => (fresh, false, false),
        };
        let by = e.offset as i64 - e.start as i64;
        let place = |media: u64| (media as i64 - by).max(0) as u64;
        let mut start = match left {
            true => e.start,
            false => (self.at + n.a).saturating_sub(n.left),
        };
        let mut end = match right {
            true => e.end(),
            false => self.at + n.b + n.right,
        };
        // As far as the take goes. What was slid away from it keeps its audio.
        let mut wide = (0, 0);
        match e.elastic_bounds() {
            Some((a, b)) => {
                let (a, b) = (place(a), place(b));
                wide = (a.saturating_sub(start), end.saturating_sub(b));
                (start, end) = (start.max(a), end.min(b));
            }
            None => {
                start = start.max(place(from.min(e.offset)));
                end = end.min(place((from + take.len).max(e.offset + e.len)));
            }
        }
        if start >= end {
            return None;
        }
        (e.start, e.len) = (start, end - start);
        e.offset = (start as i64 + by) as u64;
        let around = |at: u64, half: u64| (self.at + at - half, self.at + at + half);
        let mut fades = [None, None];
        if !left {
            e.fade_in = None;
            fades[0] = (n.left > 0).then(|| around(n.a, n.left));
        }
        if !right {
            e.fade_out = None;
            fades[1] = (n.right > 0).then(|| around(n.b, n.right));
        }
        Some(Made {
            range: (from, from + take.len),
            event: e.settled(),
            wide,
            fades,
        })
    }

    /// The events of a clip after its comp was changed.
    fn conduct(&self, old: &[Clip]) -> (Vec<Clip>, Vec<Made>) {
        let now = parts(&self.comp, self.len, self.fade);
        let Some(was) = &self.was else {
            return (vec![], now.iter().filter_map(|n| self.event(n, None)).collect());
        };
        let then = parts(&was.comp, was.end, was.fade);
        let same = |o: &Part| {
            let j = now.binary_search_by_key(&o.a, |n| n.a).ok()?;
            (now[j] == *o).then_some(j)
        };
        let mut clean: Vec<bool> = then.iter().map(|o| same(o).is_some()).collect();
        // The regions that every event stands for.
        let owns: Vec<Vec<usize>> = old
            .iter()
            .map(|e| {
                let Some(k) = e.tag.as_ref().and_then(|t| t.take) else {
                    return vec![];
                };
                let (a, b) = (e.start as i64 - self.at as i64, e.end() as i64 - self.at as i64);
                let first = then.partition_point(|o| o.b as i64 <= a);
                let near = (first..then.len()).take_while(|&i| (then[i].a as i64) < b);
                near.filter(|&i| then[i].take == Some(k)).collect()
            })
            .collect();
        // One that stands for several regions is kept or made again in full.
        loop {
            let mut again = false;
            for all in &owns {
                if all.iter().any(|&i| !clean[i]) && all.iter().any(|&i| clean[i]) {
                    all.iter().for_each(|&i| clean[i] = false);
                    again = true;
                }
            }
            if !again {
                break;
            }
        }
        let mut sheet = Sheet {
            events: vec![],
            picked: vec![],
            bpm: None,
        };
        for (e, all) in old.iter().zip(&owns) {
            let keep = all.iter().all(|&i| clean[i]);
            if keep {
                sheet.events.push(e.clone());
                sheet.picked.push(!all.is_empty());
            }
        }
        // Others give way where something else was chosen.
        for (a, b) in changes(&then, &now) {
            sheet.clear((self.at + a, self.at + b));
        }
        let kept: Vec<usize> = (0..then.len()).filter(|&i| clean[i]).filter_map(|i| same(&then[i])).collect();
        let mut made = vec![];
        for (j, n) in now.iter().enumerate() {
            if kept.binary_search(&j).is_ok() {
                continue;
            }
            let (a, b) = (self.at + n.a, self.at + n.b);
            let shared = |e: &Clip| e.end().min(b).saturating_sub(e.start.max(a));
            let twin = |e: &Clip| e.tag.as_ref().and_then(|t| t.take) == n.take;
            let donor = (0..old.len())
                .filter(|&x| !owns[x].is_empty() && twin(&old[x]) && shared(&old[x]) > 0)
                .max_by_key(|&x| (shared(&old[x]), std::cmp::Reverse(x)));
            let donor = donor.map(|x| {
                let (first, last) = (&then[owns[x][0]], &then[owns[x][owns[x].len() - 1]]);
                let left = (first.a, first.before, first.left) == (n.a, n.before, n.left);
                let right = (last.b, last.after, last.right) == (n.b, n.after, n.right);
                (&old[x], left, right)
            });
            made.extend(self.event(n, donor));
        }
        (sheet.events, made)
    }

    /// Which take sounds where, by the events.
    fn sketch(&self, events: &[Clip]) -> Vec<(u64, u64, Option<u16>)> {
        let mut out: Vec<(u64, u64, Option<u16>)> = vec![];
        let mut lay = |a: u64, b: u64, k: u16| {
            let last = out.last().copied().unwrap_or((0, 0, None));
            if a > last.1 {
                out.push((last.1, a, None));
                out.push((a, b, Some(k)));
            } else if a == last.1 {
                out.push((a, b, Some(k)));
            } else if b < last.1 {
                // It lies over the middle of a longer one.
                out.pop();
                let all = [(last.0, a, last.2), (a, b, Some(k)), (b, last.1, last.2)];
                out.extend(all.into_iter().filter(|x| x.0 < x.1));
            } else {
                let middle = (a + last.1) / 2;
                if let Some(x) = out.last_mut() {
                    x.1 = middle;
                }
                out.push((middle, b, Some(k)));
            }
            out.retain(|x| x.0 < x.1);
        };
        for e in events {
            let take = e.tag.as_ref().and_then(|t| t.take);
            let Some(k) = take.filter(|k| (*k as usize) < self.takes.len()) else {
                continue;
            };
            let by = e.start as i64 - e.offset as i64 - self.at as i64;
            let place = |media: u64| (media as i64 + by).clamp(0, self.len as i64) as u64;
            let (mut a, mut b) = (place(e.offset), place(e.offset + e.len));
            // A join lies half on either side of where the regions meet.
            let join = |f: Option<(u64, u64)>, shape: Fade| {
                let f = f.filter(|f| shape == Fade::Power && f.1 - f.0 <= self.fade as u64)?;
                Some(place((f.0 + f.1) / 2)).filter(|x| *x > 0 && *x < self.len)
            };
            let ends = (
                join(e.fade_in, e.level.shape.0),
                join(e.fade_out, e.level.shape.1),
            );
            a = ends.0.filter(|x| (a..b).contains(x)).unwrap_or(a);
            b = ends.1.filter(|x| *x > a && *x <= b).unwrap_or(b);
            if a < b {
                lay(a, b, k);
            }
        }
        let end = out.last().map_or(0, |x| x.1);
        if end < self.len {
            out.push((end, self.len, None));
        }
        out
    }
    /// Follow an edit of the events. Regions whose events are as they were stay.
    pub(in crate::session) fn follow_events(&mut self, old: &[Clip], new: &[Clip]) -> Result<()> {
        let was = self.sketch(old);
        let known: std::collections::HashSet<_> = was.into_iter().collect();
        for (a, b, take) in self.sketch(new) {
            if known.contains(&(a, b, take)) {
                continue;
            }
            let after = self.comp[self.region_at(b.min(self.len - 1))].take;
            let stays = b == self.len || self.comp.iter().any(|r| r.from == b);
            self.comp.retain(|r| r.from < a || r.from >= b);
            self.comp.push(Region { from: a, take });
            if !stays {
                self.comp.push(Region { from: b, take: after });
            }
            self.comp.sort_unstable_by_key(|r| r.from);
        }
        ensure!(
            self.comp.len() <= MAX_REGIONS,
            "The comp would have too many regions. Flatten the takes first"
        );
        Ok(())
    }
}
/// The number of a take after take `k` was removed, unless it is that one.
pub(super) fn lower(t: u16, k: usize) -> Option<u16> {
    match (t as usize).cmp(&k) {
        std::cmp::Ordering::Less => Some(t),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(t - 1),
    }
}
/// Stretches over which another take, or none, is chosen now.
fn changes(then: &[Part], now: &[Part]) -> Vec<(u64, u64)> {
    let end = now.last().map_or(0, |n| n.b);
    let mut at: Vec<u64> = then.iter().chain(now).flat_map(|p| [p.a, p.b]).collect();
    at.retain(|x| *x <= end);
    at.sort_unstable();
    at.dedup();
    let take = |all: &[Part], x: u64| {
        let i = all.partition_point(|p| p.b <= x);
        all.get(i).filter(|p| p.a <= x).and_then(|p| p.take)
    };
    let ranges = at.windows(2).map(|w| (w[0], w[1]));
    let other = ranges.filter(|r| take(then, r.0) != take(now, r.0));
    crate::session::events::merged(other.collect())
}

/// An event of a region that is not finished yet.
struct Made {
    event: Clip,
    /// The audio of its take.
    range: (u64, u64),
    wide: (u64, u64),
    fades: [Option<(u64, u64)>; 2],
}
impl Made {
    fn finish(self, t: &mut Track) -> Result<Clip> {
        let mut e = self.event;
        if self.wide != (0, 0) {
            let edit = Edit::Widen(self.wide.0, self.wide.1, self.range);
            let desk = Session::default();
            let all = std::slice::from_mut(&mut e);
            desk.warp_on(t, all, &[0], 0, &Progress::default(), |_: &Warp| {
                Ok(vec![edit.clone()])
            })?;
        }
        let by = e.offset as i64 - e.start as i64;
        let media = |x: u64| (x as i64 + by).max(0) as u64;
        let fade = |f: (u64, u64)| Some((media(f.0), media(f.1))).filter(|f| f.0 < f.1);
        if let Some(f) = self.fades[0].and_then(fade).filter(|f| f.1 > e.offset) {
            e.fade_in = Some(f);
            e.level.shape.0 = Fade::Power;
        }
        // It may end in the media only behind the last frame there.
        let end = t.media.frames;
        let last = |f: (u64, u64)| (f.0.min(end - 1), f.1.min(end));
        if let Some(f) = self.fades[1].and_then(fade).filter(|f| f.0 < e.offset + e.len) {
            e.fade_out = Some(last(f));
            e.level.shape.1 = Fade::Power;
        }
        Ok(e)
    }
}

impl Track {
    /// Make the events of a comp. Returns where it was written out before.
    pub(super) fn compose_events(
        &mut self,
        c: &mut Clip,
        t: &mut Takes,
    ) -> Result<Option<(u64, u64)>> {
        let mut old = None;
        if c.reel.is_none() {
            old = Some((t.at, t.at + t.grown.map_or(t.len, |g| g.0)));
            t.was = None;
            t.at += LEAD;
            c.reel = Some(Box::new(Reel::new(vec![])));
            c.elastic = None;
        }
        let (mut events, made) = t.conduct(c.events().unwrap_or_default());
        for m in made {
            events.push(m.finish(self)?);
        }
        ensure!(events.iter().all(|e| e.valid_event(self.media.frames)), "Damaged comp");
        if let Some(r) = &mut c.reel {
            r.set(List::new(events));
        }
        Ok(old)
    }
    /// Give clips that are linked to this one its events and its takes.
    pub(in crate::session) fn relink(&mut self, p: Place) {
        let Some(c) = self.lane.at_place(p) else { return };
        let (link, takes) = (c.link(), c.takes.clone());
        let Some(list) = c.reel.as_ref().map(|r| r.shared()).filter(|_| link != 0) else {
            return;
        };
        for c in self.lane.all_clips_mut().filter(|c| c.link() == link) {
            if let Some(r) = &mut c.reel {
                r.set(list.clone());
                c.takes.clone_from(&takes);
            }
        }
    }
    /// A stack for a clip with events: what it plays now is the first take, and
    /// goes on sounding until something else is chosen.
    pub(super) fn stack_events(&mut self, c: &mut Clip) -> Result<()> {
        ensure!(!c.acting(), UNWRITTEN);
        c.unroll();
        let old = c.takes.take().filter(|t| {
            let inside = c.offset >= t.at && c.offset + c.len <= t.at + t.len;
            t.flat && inside && t.takes.len() < MAX_TAKES
        });
        let (at, len) = old.as_ref().map_or((c.offset, c.len), |t| (t.at, t.len));
        let mut events = c.events().unwrap_or_default().to_vec();
        let print = self.print_events(&events, (at, at + len), &Progress::default())?;
        let take = Take {
            name: say("Take 1").into(),
            len,
            from: Some(print.offset),
            ..Take::default()
        };
        let mut new = Takes::of(at, len, take);
        new.comp[0].take = None;
        if let Some(old) = old {
            (new.fade, new.count) = (old.fade, old.count);
            new.takes[0].name = say("Written comp").into();
            new.takes.splice(0..0, old.takes);
        }
        events.iter_mut().for_each(|e| e.tag_mut().take = None);
        if let Some(r) = &mut c.reel {
            r.set(List::new(events));
        }
        c.takes = Some(Box::new(new));
        Ok(())
    }
    /// Let go of the takes of a clip and of those linked to it. Their events
    /// stay. Returns the takes.
    pub(super) fn leave_takes(&mut self, p: Place) -> Result<Vec<Take>> {
        let c = self.lane.at_place_mut(p).context("Select a clip")?;
        let old = c.takes.take().context("This clip has no takes")?;
        if let Some(r) = &mut c.reel {
            let mut events = r.list().to_vec();
            events.iter_mut().for_each(|e| e.tag_mut().take = None);
            r.set(List::new(events));
        }
        self.relink(p);
        Ok(old.takes)
    }
    /// The numbers of takes in the events, after one was removed.
    pub(super) fn renumber(&mut self, p: Place, k: usize) {
        let Some(c) = self.lane.at_place_mut(p) else { return };
        if let Some(r) = &mut c.reel {
            let mut events = r.list().to_vec();
            for t in events.iter_mut().filter_map(|e| e.tag.as_mut()) {
                t.take = t.take.and_then(|t| lower(t, k));
            }
            r.set(List::new(events));
        }
    }
}
