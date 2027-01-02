// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of clips that take the curves above them along, where a project wants
//! that. Each does what its namesake does, and then to the curves of the same
//! tracks what it did to the clips:
//!
//! - Where a clip goes, or is copied to, its stretch of every curve goes, too.
//! - What is cut off, deleted or cleared away takes its stretch away.
//! - What is turned around, played faster or slower, or moved inside of its
//!   clip has its curves turned, squeezed, stretched or moved alike.
//! - An edge that is moved leaves everything where it is, and so its curves.
//! - A slot has no lanes above it. The curves become the clip's own there.
//!
//! A clip counts for as long as it is heard: what lies under another clip has
//! no say in the curves there.
use super::*;
use crate::audio::automation::{Point, Shape};
use crate::session::clips::Picks;
use std::collections::HashMap;

/// What happens to the curves over a stretch of time that stays where it is.
pub enum Turn {
    Reverse,
    /// Each frame goes somewhere else, and none before another.
    Place(Box<dyn Fn(u64) -> i64>),
}
/// A stretch of a track's time.
type Span = (usize, u64, u64);
/// The same for a track or for the bus of a folder.
type Over = (Owner, u64, u64);

impl Session {
    /// The time in which a clip is heard.
    pub fn heard_time(&self, (i, j): (usize, usize)) -> Option<Span> {
        let t = self.tracks.get(i)?;
        let c = t.lane.clips.get(j).filter(|c| !c.is_blank())?;
        let end = t.clip_ends()[j];
        (end > c.start).then_some((i, c.start, end))
    }
    /// The same for many, and for how long those that start somewhere are heard.
    fn heard_from(&self, clips: Picks) -> HashMap<(usize, u64), u64> {
        let mut out = HashMap::new();
        let mut ends: HashMap<usize, Vec<u64>> = HashMap::new();
        for &(i, j) in clips {
            let Some(t) = self.tracks.get(i) else { continue };
            let ends = ends.entry(i).or_insert_with(|| t.clip_ends());
            let Some(c) = t.lane.clips.get(j) else { continue };
            let len = ends[j].saturating_sub(c.start);
            let most = out.entry((i, c.start)).or_insert(len);
            *most = len.max(*most);
        }
        out
    }
    pub(in crate::session) fn heard_end(&self, i: usize, j: usize) -> u64 {
        let ends = self.tracks.get(i).map(Track::clip_ends);
        ends.and_then(|e| e.get(j).copied()).unwrap_or(0)
    }
    /// The curves of clips that were put down, for as long as these are heard.
    pub(in crate::session) fn unpack_clips(&mut self, at: Picks, along: &[Bundle]) -> Result<()> {
        self.conform()?;
        let map = self.sections();
        let mut all = vec![];
        for (&c, b) in at.iter().zip(along) {
            if let Some((i, from, end)) = self.heard_time(c) {
                all.push((i, from, b.laid(&map, from).first(end - from)));
            }
        }
        all.sort_by_key(|a| (a.0, a.1));
        for own in all.chunk_by(|a, b| a.0 == b.0) {
            let ways: Vec<_> = own.iter().map(|(_, at, b)| (*at, b)).collect();
            let left = self.unpack_all(Owner::Track(own[0].0), &ways)?;
            // Where they come from may be gone. Their own names have to do.
            let names = left.iter().map(|p| {
                let label = own.iter().find_map(|(_, _, b)| b.name(p));
                label.map_or_else(|| crate::lang::say("A setting").to_string(), str::to_string)
            });
            let names: Vec<String> = names.collect();
            self.left_behind(names);
        }
        Ok(())
    }
    /// Say so where curves had no place to go.
    pub(super) fn left_behind(&mut self, names: Vec<String>) {
        for name in names {
            if !self.strands.left.contains(&name) {
                self.strands.left.push(name);
            }
        }
    }
    /// Change what the curves of tracks and folders do over some stretches.
    pub fn turn_curves(&mut self, all: Vec<(Over, Turn)>) -> Result<()> {
        let mut owners: Vec<Owner> = all.iter().map(|a| a.0 .0).collect();
        owners.sort_unstable();
        owners.dedup();
        for owner in owners {
            for ((_, from, to), _) in all.iter().filter(|a| a.0 .0 == owner) {
                self.kept_over(owner, (*from, to - 1));
            }
            for param in self.with_clips(owner) {
                let old = auto::points(self, owner, &param).unwrap_or_default();
                if self.held(owner, &param).is_some() {
                    for ((_, from, to), turn) in all.iter().filter(|a| a.0 .0 == owner) {
                        self.turn_blocks(owner, &param, (*from, *to), turn)?;
                    }
                    continue;
                }
                if old.iter().all(|p| p.value == old[0].value) {
                    continue;
                }
                let mut new = old.clone();
                for ((_, from, to), turn) in all.iter().filter(|a| a.0 .0 == owner) {
                    let span = (*from, to - 1);
                    let mut inner = auto::within(&old, span);
                    match turn {
                        Turn::Reverse => {
                            inner = auto::turned(&inner, |at| span.0 + span.1 - at);
                        }
                        Turn::Place(f) => inner = placed(&inner, span, f),
                    }
                    new = draw::lay(&new, span, inner);
                }
                if new != old {
                    auto::store(self, owner, &param, new)?;
                }
            }
        }
        Ok(())
    }

    /// As `move_clips`, with the curves above them.
    pub fn move_clips_along(
        &mut self,
        clips: Picks,
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        copy: bool,
    ) -> Result<Vec<(usize, usize)>> {
        self.carried(clips, dt, &to, copy, |s| s.move_clips(clips, dt, &to, copy))
    }
    /// As `copy_clips`.
    pub fn copy_clips_along(
        &mut self,
        clips: Picks,
        dt: i64,
        to: impl Fn(usize) -> Option<usize>,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        self.carried(clips, dt, &to, true, |s| {
            s.copy_clips(clips, dt, &to, linked)
        })
    }
    fn carried(
        &mut self,
        clips: Picks,
        dt: i64,
        to: &dyn Fn(usize) -> Option<usize>,
        copy: bool,
        edit: impl FnOnce(&mut Self) -> Result<Vec<(usize, usize)>>,
    ) -> Result<Vec<(usize, usize)>> {
        let first = self.clip_span(clips).filter(|_| self.any_along());
        let Some((first, _)) = first else {
            return edit(self);
        };
        let place = self.places(first, dt);
        let blocks = self.whole_blocks(clips);
        let went: Vec<_> = {
            let all = clips.iter().filter_map(|&c| self.heard_time(c));
            all.map(|(i, a, b)| (i, a, b, to(i), place(a))).collect()
        };
        let out = edit(self)?;
        // Notes are as long as their beats are there.
        self.conform()?;
        let heard = self.heard_from(&out);
        let mut all = vec![];
        for (track, from, end, target, at) in went {
            let Some(target) = target else { continue };
            let len = heard.get(&(target, at)).copied().unwrap_or(end - from);
            let owner = Owner::Track(track);
            let to = self.room_for((owner, from, end), at, len);
            all.push(Went {
                owner,
                from,
                to,
                now: Some((Owner::Track(target), at)),
                copy,
            });
            if to < end && !copy && target == track {
                // Its rest is covered where it is now.
                all.push(Went {
                    owner,
                    from: to,
                    to: end,
                    now: None,
                    copy,
                });
            }
        }
        all.extend(self.blocks_moved(blocks, to, &place, &heard, copy));
        self.carry_curves(&all)?;
        Ok(out)
    }
    /// As `duplicate_clips`.
    pub fn duplicate_clips_along(
        &mut self,
        clips: Picks,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        let (from, to) = self.clip_span(clips).context("Select a clip first")?;
        self.copy_clips_along(clips, (to - from) as i64, Some, linked)
    }
    /// As `repeat_clips`.
    pub fn repeat_clips_along(
        &mut self,
        clips: Picks,
        until: u64,
        linked: bool,
    ) -> Result<Vec<(usize, usize)>> {
        if !self.any_along() {
            return self.repeat_clips(clips, until, linked);
        }
        let (from, to) = self.clip_span(clips).context("Select a clip first")?;
        let heard: Vec<Span> = clips.iter().filter_map(|&c| self.heard_time(c)).collect();
        let blocks = self.whole_blocks(clips);
        let starts = self.repeats((from, to), until)?;
        let out = self.repeat_clips(clips, until, linked)?;
        self.conform()?;
        let lens = self.heard_from(&out);
        let mut all = vec![];
        for start in starts {
            let place = self.places(from, (start - from) as i64);
            for &(track, a, b) in &heard {
                let at = place(a);
                let Some(len) = lens.get(&(track, at)) else {
                    continue;
                };
                let owner = Owner::Track(track);
                all.push(Went {
                    owner,
                    from: a,
                    to: self.room_for((owner, a, b), at, *len),
                    now: Some((owner, at)),
                    copy: true,
                });
            }
            all.extend(self.blocks_moved(blocks.clone(), &Some, &place, &lens, true));
        }
        self.carry_curves(&all)?;
        Ok(out)
    }
    /// As `loop_out`. New rounds bring what the curves do over the first one.
    pub fn loop_out_along(&mut self, clips: Picks, by: i64) -> Result<()> {
        let before: Vec<_> = clips.iter().map(|&c| (c, self.heard_time(c))).collect();
        self.loop_out(clips, by)?;
        self.new_rounds(&before)
    }
    /// The curves of rounds that clips did not have `before`.
    pub fn new_rounds(&mut self, before: &[((usize, usize), Option<Span>)]) -> Result<()> {
        if !self.any_along() {
            return Ok(());
        }
        let mut all = vec![];
        for &(at, old) in before {
            let (Some((i, _, end)), Some((_, _, now))) = (old, self.heard_time(at)) else {
                continue;
            };
            let lane = &self.tracks[i].lane;
            let c = &lane.clips[at.1];
            let cycle = lane.cycle(c);
            if now <= end || !cycle.repeats() {
                continue;
            }
            // Where on the timeline a frame of the source is.
            let time = |x: u64| c.start + x - c.offset;
            let known = cycle.window(c);
            let owner = Owner::Track(i);
            for r in cycle.rounds(c).iter().filter(|r| time(r.to) > end) {
                for w in &known {
                    let (a, b) = (r.from.max(w.from), r.last.min(w.last));
                    if a > b {
                        continue;
                    }
                    let (mut from, to) = (time(w.at + a - w.from), time(w.at + b - w.from) + 1);
                    let mut at = time(r.at + a - r.from);
                    if at < end {
                        // A part of this round was there before.
                        from += end - at;
                        at = end;
                    }
                    let to = self.room_for((owner, from, to.min(end)), at, now.saturating_sub(at));
                    if from < to {
                        all.push(Went {
                            owner,
                            from,
                            to,
                            now: Some((owner, at)),
                            copy: true,
                        });
                    }
                }
            }
        }
        let old = |c| before.iter().find(|b| b.0 == c)?.1.map(|h| h.2);
        let clips: Vec<_> = before.iter().map(|b| b.0).collect();
        for b in self.blocks_as(&clips, &old) {
            // Clips with rounds of different lengths have nothing in common that
            // the folder could repeat.
            let part = |w: &Went| (w.from, w.to, w.now.map(|n| n.1));
            let own = |i: usize| -> Vec<_> {
                let own = all.iter().filter(|w| w.owner == Owner::Track(i));
                let own = own.filter(|w| (b.span.0..b.span.1).contains(&w.from));
                own.map(part).collect()
            };
            let Some(one) = b.agreed(own) else { continue };
            all.extend(one.into_iter().map(|(from, to, at)| Went {
                owner: b.owner(),
                from,
                to,
                now: at.map(|at| (b.owner(), at)),
                copy: true,
            }));
        }
        self.carry_curves(&all).map(|_| ())
    }
    fn gone(&mut self, all: impl IntoIterator<Item = Over>) -> Result<()> {
        let went = |(owner, from, to)| Went {
            owner,
            from,
            to,
            now: None,
            copy: false,
        };
        let all: Vec<Went> = all.into_iter().map(went).collect();
        self.carry_curves(&all).map(|_| ())
    }
    /// As `delete_clips`.
    pub fn delete_clips_along(&mut self, clips: Picks) -> Result<usize> {
        let went = self.time_over(clips);
        let n = self.delete_clips(clips)?;
        if self.any_along() {
            self.gone(went)?;
        }
        Ok(n)
    }
    /// As `clear_range`.
    pub fn clear_range_along(&mut self, (a, b): (u64, u64), scope: range::Scope) -> Result<bool> {
        let mut went = vec![];
        if self.any_along() {
            let on = |i: &usize| scope.is_none_or(|s| s.contains(i));
            let all = (0..self.tracks.len()).filter(on).flat_map(|i| {
                let touches = |c: &Clip| !c.is_blank() && c.start < b && c.end() > a;
                let clips = self.tracks[i].lane.clips.iter().enumerate();
                clips.filter(move |c| touches(c.1)).map(move |(j, _)| (i, j))
            });
            let part = |(o, from, to): Over| (o, from.max(a), to.min(b));
            went.extend(self.time_over_in(&all.collect::<Vec<_>>(), (a, b)).into_iter().map(part));
            went.retain(|w| w.1 < w.2);
        }
        let some = self.clear_range((a, b), scope)?;
        self.gone(went)?;
        Ok(some)
    }
    /// As `crop_clips`.
    pub fn crop_clips_along(&mut self, clips: Picks, to: Option<(u64, u64)>) -> Result<()> {
        let mut went = vec![];
        if let (Some((a, b)), true) = (to, self.any_along()) {
            for (owner, from, end) in self.time_over(clips) {
                went.push((owner, from, end.min(a)));
                went.push((owner, from.max(b), end));
            }
            went.retain(|w| w.1 < w.2);
        }
        self.crop_clips(clips, to)?;
        self.gone(went)
    }
    /// As `split_clips`. A curve gets a point where its clip is cut, so that
    /// each half keeps its own part of a bend.
    pub fn split_clips_along(
        &mut self,
        clips: Picks,
        at: u64,
    ) -> Result<(Vec<(usize, usize)>, usize)> {
        let heard = self.time_over(clips).into_iter();
        let cut = heard.filter(|&(_, from, to)| from < at && at < to);
        let mut owners: Vec<Owner> = cut.map(|s| s.0).collect();
        owners.sort_unstable();
        owners.dedup();
        let out = self.split_clips(clips, at)?;
        if self.any_along() {
            for owner in owners {
                self.cut_curves(owner, at)?;
            }
        }
        Ok(out)
    }

    /// Clips and all of the arrangement that are linked to one of them.
    fn with_links(&self, clips: Picks) -> Vec<(usize, usize)> {
        let mut out = clips.to_vec();
        for &(i, j) in clips {
            let Some(t) = self.tracks.get(i) else { continue };
            let Some(c) = t.lane.clips.get(j) else { continue };
            let all = t.lane.clips.iter().enumerate();
            out.extend(all.filter(|(_, x)| x.linked_to(c)).map(|(k, _)| (i, k)));
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    /// As `reverse_clips`.
    pub fn reverse_clips_along(&mut self, clips: Picks) -> Result<()> {
        if self.any_along() {
            // Links of an older project are only known after this.
            for &(i, _) in clips {
                self.use_phrases(i)?;
            }
        }
        let all = self.with_links(clips);
        self.reverse_clips(clips)?;
        self.turned_around(&all)
    }
    /// Turn the curves above clips around that were turned around: a clip that
    /// repeats goes backwards in every round.
    pub fn turned_around(&mut self, clips: Picks) -> Result<()> {
        if !self.any_along() {
            return Ok(());
        }
        let mut all = vec![];
        for &(i, j) in clips {
            let Some((_, start, end)) = self.heard_time((i, j)) else {
                continue;
            };
            let lane = &self.tracks[i].lane;
            let c = &lane.clips[j];
            for r in lane.cycle(c).rounds(c) {
                let (a, b) = (start + r.at - c.offset, (start + r.to - c.offset).min(end));
                if a < b {
                    all.push(((Owner::Track(i), a, b), Turn::Reverse));
                }
            }
        }
        for b in self.whole_blocks(clips).iter().filter(|b| b.even(self)) {
            // All of them went backwards in the same rounds.
            let own = |i: usize| -> Vec<_> {
                let own = all.iter().filter(|(s, _)| s.0 == Owner::Track(i));
                let own = own.filter(|(s, _)| (b.span.0..b.span.1).contains(&s.1));
                own.map(|(s, _)| (s.1, s.2)).collect()
            };
            let Some(one) = b.agreed(own) else { continue };
            all.extend(one.into_iter().map(|(x, y)| ((b.owner(), x, y), Turn::Reverse)));
        }
        self.turn_curves(all)
    }
    /// Put a finished edit of a clip of audio in place, which turned it around
    /// or made it longer or shorter.
    pub fn adopt_along(
        &mut self,
        done: elastic::Done,
        at: (usize, usize),
        turned: bool,
    ) -> Result<()> {
        let old = self.heard_time(at);
        let clip = |s: &Self| Some(s.tracks.get(at.0)?.lane.clips.get(at.1)?.clone());
        let before = clip(self);
        let blocks = self.whole_blocks(&[at]);
        // Linked clips that show the same turn around with it.
        let mut all = self.with_links(&[at]);
        all.retain(|&(i, j)| {
            let c = &self.tracks[i].lane.clips[j];
            let same = |b: &Clip| (b.offset, b.len) == (c.offset, c.len);
            (i, j) == at || before.as_ref().is_some_and(same)
        });
        self.adopt(done)?;
        if turned {
            return self.turned_around(&all);
        }
        let (Some(old), Some(now)) = (old, self.heard_time(at)) else {
            return Ok(());
        };
        let len = |c: Option<Clip>| c.map_or(1, |c| c.len.max(1));
        let (a, b) = (len(before), len(clip(self)));
        if !self.any_along() || a == b {
            return Ok(());
        }
        let start = old.1;
        let place = move |x: u64| {
            let by = (x - start) as f64 * b as f64 / a as f64;
            start as i64 + by.round() as i64
        };
        // A clip that is the whole block of a folder stretches its lanes, too.
        let owners = blocks.iter().map(|b| b.owner());
        let owners = [Owner::Track(old.0)].into_iter().chain(owners);
        let span = |o| (o, start, old.2.max(now.2));
        let turn = |o| (span(o), Turn::Place(Box::new(place) as _));
        self.turn_curves(owners.map(turn).collect())
    }
    /// As `scale_clips`.
    pub fn scale_clips_along(&mut self, clips: Picks, num: u32, den: u32) -> Result<()> {
        if !self.any_along() {
            return self.scale_clips(clips, num, den);
        }
        for &(i, _) in clips {
            self.use_phrases(i)?;
        }
        let all = self.with_links(clips);
        let heard: Vec<_> = all.iter().filter_map(|&c| Some((c, self.heard_time(c)?))).collect();
        let mut blocks = self.whole_blocks(&all);
        blocks.retain(|b| b.level(self));
        self.scale_clips(clips, num, den)?;
        let map: Arc<[Section]> = self.sections().into();
        let k = f64::from(num) / f64::from(den);
        let tracks = heard.into_iter().filter_map(|(at, (i, start, end))| {
            Some((Owner::Track(i), start, end.max(self.heard_time(at)?.2)))
        });
        let folders = blocks.iter().map(|b| {
            let ends = b.clips.iter().filter_map(|&c| Some(self.heard_time(c)?.2));
            (b.owner(), b.span.0, ends.max().unwrap_or(0).max(b.span.1))
        });
        let turns = tracks.chain(folders).map(|(owner, start, end)| {
            let map = map.clone();
            let zero = tempo::snapped(&map, start as i64);
            let place = move |x: u64| {
                let beats = tempo::snapped(&map, x as i64) - zero;
                tempo::place(&map, zero + beats * k).round() as i64
            };
            ((owner, start, end), Turn::Place(Box::new(place) as _))
        });
        let turns: Vec<_> = turns.collect();
        self.turn_curves(turns)
    }
    /// As `slip_clips`.
    pub fn slip_clips_along(&mut self, clips: Picks, by: i64) -> Result<()> {
        if !self.any_along() {
            return self.slip_clips(clips, by);
        }
        let offsets = |s: &Self| -> Vec<Option<u64>> {
            let one = |&(i, j): &(usize, usize)| {
                let c = s.tracks.get(i)?.lane.clips.get(j)?;
                // Notes and loops have as much as anybody wants.
                (c.notes.is_none() && !c.loops()).then_some(c.offset)
            };
            clips.iter().map(one).collect()
        };
        let before = offsets(self);
        self.slip_clips(clips, by)?;
        let map: Arc<[Section]> = self.sections().into();
        let after = offsets(self);
        // By so many frames, or by beats.
        let slid = |k: usize| Some(before[k]? as i64 - after[k]? as i64);
        let mut spans = vec![];
        for (k, &c) in clips.iter().enumerate() {
            let time = self.heard_time(c).map(|(i, a, b)| (Owner::Track(i), a, b));
            spans.extend(time.map(|t| (t, slid(k))));
        }
        for b in self.whole_blocks(clips).iter().filter(|b| b.even(self)) {
            let mut own = (0..clips.len()).filter(|&k| b.clips.contains(&clips[k])).map(slid);
            let one = own.next().flatten();
            if own.all(|x| x == one) {
                spans.push(((b.owner(), b.span.0, b.span.1), one));
            }
        }
        let mut all = vec![];
        for (span, frames) in spans {
            let place: Box<dyn Fn(u64) -> i64> = match frames {
                Some(by) => Box::new(move |x| x as i64 + by),
                None => {
                    let map = map.clone();
                    let by = by as f64 / PPQ as f64;
                    Box::new(move |x| {
                        let to = tempo::snapped(&map, x as i64) - by;
                        tempo::place(&map, to).round() as i64
                    })
                }
            };
            all.push((span, Turn::Place(place)));
        }
        self.turn_curves(all)
    }

    /// What the curves of a track do over a clip, as curves of its own, for a
    /// place that has no lanes. Those that it has already stay. Curves of the
    /// mixer's settings, and of settings that the track `to` does not have,
    /// stay behind.
    pub(in crate::session) fn clad(&mut self, track: usize, c: &Clip, to: usize) -> Clip {
        let mut out = c.clone();
        if c.is_blank() {
            return out;
        }
        let owner = Owner::Track(track);
        let mut left = vec![];
        for param in self.go_along(owner) {
            let old = auto::points(self, owner, &param).unwrap_or_default();
            let own = |x: &Curve| x.param == param && !x.points.is_empty();
            let still = old.iter().all(|p| p.value == old[0].value);
            if still || c.curves.iter().any(own) {
                continue;
            }
            let label = auto::label(self, owner, &param);
            let there = auto::info(self, Owner::Track(to), &param).is_some();
            if param.strip() || !there || out.curves.len() >= auto::MAX_CURVES {
                left.extend(auto::info(self, owner, &param).map(|i| i.label()));
                continue;
            }
            let lane = &self.tracks[track].lane;
            let cycle = lane.cycle(c);
            let mut points = vec![];
            for r in cycle.window(c) {
                let time = |x: u64| c.start + x - c.offset;
                let mut part = auto::within(&old, (time(r.at), time(r.to) - 1));
                part.iter_mut().for_each(|p| p.at = c.offset + p.at - c.start);
                points.extend(part);
            }
            cycle.back(&mut points);
            out.curves.retain(|x| x.param != param);
            out.curves.push(Curve {
                param,
                label: label.unwrap_or_default().chars().take(200).collect(),
                points,
            });
        }
        self.left_behind(left);
        out
    }
}
/// A way whose frames go somewhere else, over the stretch it had. Beyond its
/// ends it goes on with the values that are there.
pub(in crate::session) fn placed(points: &[Point], (from, to): (u64, u64), f: impl Fn(u64) -> i64) -> Vec<Point> {
    // Some may go ahead of the first frame there is.
    const ROOM: u64 = 4 * MAX_FRAMES;
    let place = |p: &Point| Point {
        at: ROOM.saturating_add_signed(f(p.at)),
        ..*p
    };
    let mut out: Vec<Point> = points.iter().map(place).collect();
    auto::unmet(&mut out);
    if let Some(p) = out.last_mut() {
        p.shape = Shape::Linear;
    }
    let mut out = auto::within(&out, (ROOM + from, ROOM + to));
    out.iter_mut().for_each(|p| p.at -= ROOM);
    out
}
