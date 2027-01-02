// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the two parts of a project meet. See `audio/live.rs`.
//!
//! What the rest gives to the live part is a number of strands: what a bus is
//! fed with, what somebody listens to, and what goes to the output by itself.
//! Both routers know all nodes, with the same ways between them, so that a bus
//! adds up its inputs in the same order whoever they come from.
use super::{shared::Ways, Router, BLOCK};
use crate::audio::{
    io::wiring::Feed,
    live::{parcel::Window, Part, Side},
    Frame,
};
use std::sync::Arc;
use trackcraft_native::glide::rounded;

/// What one strand has in it.
#[derive(Clone, Debug, PartialEq)]
enum What {
    /// Gifts to a bus, added up. Only what would be first there anyway can be
    /// more than one.
    Gifts(Vec<usize>),
    /// The signal of a node ahead of its devices, ahead of its fader or behind
    /// it. Where `aside`, for those who hear the block before.
    Tap {
        node: usize,
        first: bool,
        pre: bool,
        aside: bool,
    },
    /// Nodes that go to the master by themselves, or one that has an output of
    /// its own.
    Stems(Vec<usize>),
    Cue,
    /// What goes out to hardware.
    Gear(Feed),
}
#[derive(Clone, Debug, PartialEq)]
struct Strand {
    what: What,
    /// How much later the rest has it than the live part wants it.
    skip: i64,
    /// How much of that is the lead of the whole mix of the rest, for what comes
    /// out of its last waits. A graph that is mixed in one part runs the frames
    /// by which its lead gets longer where nobody hears them. The rest has them
    /// in its parcels: behind a change, what follows comes so much later.
    lead: i64,
}
/// All of them, in the order in which they lie in a parcel.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::audio) struct Seam {
    strands: Vec<Strand>,
}
impl Seam {
    /// As both parts have been lined up.
    pub fn new(part: &Part, rest: &Router, live: &Router, ways: &Ways) -> Self {
        let (away, here) = (Side::Rest, Side::Live);
        let has = |side, i| part.split.has(side, i);
        let mut strands = vec![];
        for b in (live.tracks..live.nodes.len()).filter(|b| has(here, *b)) {
            let skip = rest.into[b] as i64 - live.into[b] as i64;
            let mut first = true;
            let mut all: Vec<Vec<usize>> = vec![];
            for (from, gift) in ways.takes(b) {
                match has(away, from) {
                    false => first = false,
                    true if first && !all.is_empty() => all[0].push(gift),
                    true => all.push(vec![gift]),
                }
            }
            strands.extend(all.into_iter().map(|g| Strand {
                what: What::Gifts(g),
                skip,
                lead: 0,
            }));
        }
        for h in &part.heard {
            strands.push(Strand {
                what: What::Tap {
                    node: h.node,
                    first: h.tap.first,
                    pre: h.tap.pre && !h.tap.first,
                    aside: h.aside,
                },
                // Whoever hears the block before does so as late as in one
                // graph. The others are lined up.
                skip: match h.aside {
                    true => 0,
                    false => rest.nodes[h.node].waits.own as i64,
                },
                lead: 0,
            });
        }
        let lead = rest.lead as i64;
        let skip = lead - live.lead as i64;
        let (mut first, mut all) = (true, Vec::<Vec<usize>>::new());
        for i in (0..live.nodes.len()).filter(|i| live.direct(*i)) {
            match has(away, i) {
                false => first = false,
                true if first && !all.is_empty() => all[0].push(i),
                true => all.push(vec![i]),
            }
        }
        let ports = (0..live.nodes.len()).filter(|i| live.port(*i).is_some());
        all.extend(ports.filter(|i| has(away, *i)).map(|i| vec![i]));
        all.into_iter().for_each(|nodes| {
            let what = What::Stems(nodes);
            strands.push(Strand { what, skip, lead });
        });
        let what = What::Cue;
        strands.push(Strand { what, skip, lead });
        // It leaves as early as it does in a mix that is made in one.
        let gear = part.gear.iter().map(|f| What::Gear(*f));
        strands.extend(gear.map(|what| Strand { what, skip, lead }));
        Self { strands }
    }
    /// The strands that go out to hardware, by their place.
    pub fn gear(&self) -> impl Iterator<Item = (usize, Feed)> + '_ {
        let all = self.strands.iter().enumerate();
        all.filter_map(|(k, s)| match s.what {
            What::Gear(feed) => Some((k, feed)),
            _ => None,
        })
    }
    /// Add what the rest sends to hardware while the live part is at `at`. It
    /// does not come in softly, since it leaves before the song is heard.
    pub fn send(&self, feed: Feed, from: &Window, at: i64, out: &mut [Frame]) {
        let what = What::Gear(feed);
        let Some(k) = self.strands.iter().position(|s| s.what == what) else {
            return;
        };
        let mut own = [0.; WIDE];
        let own = &mut own[..out.len() * 2];
        from.read(|of| self.find(k, of), at + self.strands[k].skip, own);
        for (i, (y, x)) in out.iter_mut().zip(own.chunks_exact(2)).enumerate() {
            let level = from.fades((at + i as i64).max(0) as u64);
            *y = [y[0] + x[0] * level, y[1] + x[1] * level];
        }
    }
    pub fn len(&self) -> usize {
        self.strands.len()
    }
    /// Where the same strand is among those of another one. Most often that is
    /// the same place.
    fn place(&self, k: usize, other: &Self) -> Option<usize> {
        let what = &self.strands[k].what;
        let same = |s: &Strand| s.what == *what;
        match other.strands.get(k).is_some_and(same) {
            true => Some(k),
            false => other.strands.iter().position(same),
        }
    }
    /// The same in a parcel that was made for `other`, and how many frames more
    /// than here it is behind in there.
    fn find(&self, k: usize, other: &Self) -> (Option<usize>, i64) {
        let j = self.place(k, other);
        (j, j.map_or(0, |j| other.strands[j].lead - self.strands[k].lead))
    }
    /// Room for what comes from the rest, in the router of the live part.
    pub fn furnish(&self, live: &mut Router) {
        for s in &self.strands {
            if let What::Stems(all) = &s.what {
                live.nodes[all[0]].ghost = vec![0.; WIDE];
            }
        }
    }
    /// How far the live part looks back and ahead of its own place.
    pub fn reach(&self) -> (i64, i64) {
        let all = self.strands.iter().map(|s| s.skip);
        all.fold((0, 0), |(a, b), s| (a.min(s), b.max(s)))
    }
    /// The same in parcels that were made for `other`.
    pub fn reach_in(self: &Arc<Self>, other: &Arc<Self>) -> (i64, i64) {
        if Arc::ptr_eq(self, other) {
            return self.reach();
        }
        let all = (0..self.len()).map(|k| self.strands[k].skip + self.find(k, other).1);
        all.fold((0, 0), |(a, b), s| (a.min(s), b.max(s)))
    }
}
/// The part of a block that one strand takes.
pub(in crate::audio) const WIDE: usize = BLOCK * 2;

impl Router {
    /// What the rest has made in this block, strand by strand. `cue` is what is
    /// cued there.
    pub fn hand_out(&self, ways: &Ways, seam: &Seam, cue: &[f32], pcm: &mut [f32]) {
        for (strand, to) in seam.strands.iter().zip(pcm.chunks_exact_mut(WIDE)) {
            let to = &mut to[..cue.len()];
            let add = |to: &mut [f32], from: &[f32], level: f32| {
                for (y, x) in to.iter_mut().zip(from) {
                    *y += x * level;
                }
            };
            match &strand.what {
                What::Gifts(all) => {
                    to.fill(0.);
                    for &g in all {
                        self.add_gift(ways, g, to);
                    }
                }
                What::Tap {
                    node, first, pre, ..
                } => {
                    let n = &self.nodes[*node];
                    let from = match (first, pre) {
                        (true, _) => &n.raw,
                        (_, true) => &n.pre,
                        _ => &n.post,
                    };
                    to.copy_from_slice(&from[..to.len()]);
                }
                What::Stems(all) => {
                    to.fill(0.);
                    all.iter().for_each(|i| add(to, self.stem(*i), 1.));
                }
                What::Cue => to.copy_from_slice(cue),
                // Its crane knows it.
                What::Gear(_) => to.fill(0.),
            }
        }
    }
    /// Take all that as if the nodes of the rest had been worked out here. What
    /// is cued there is added to `cue` once the block is done.
    pub fn take_in(
        &mut self,
        ways: &mut Ways,
        (seam, old): (&Arc<Seam>, Option<&Seam>),
        from: &Window,
        (at, beat): (u64, usize),
        cue: &mut [f32],
    ) {
        let len = cue.len();
        for (k, strand) in seam.strands.iter().enumerate() {
            if matches!(strand.what, What::Gear(_)) {
                continue;
            }
            let now = at as i64;
            let at = now + strand.skip;
            let to = self.taker(strand, ways, beat, &mut *cue);
            let place = |of: &Arc<Seam>| match Arc::ptr_eq(of, seam) {
                true => (Some(k), 0),
                false => seam.find(k, of),
            };
            from.read(place, at, to);
            // Where it goes on at another moment, the one fades into the other.
            let was = old.and_then(|o| {
                let o = &o.strands[seam.place(k, o)?];
                Some(now + o.skip + strand.lead - o.lead)
            });
            if let Some(was) = was.filter(|was| *was != at) {
                let mut before = [0.; WIDE];
                from.read(place, was, &mut before[..len]);
                let frames = to.chunks_exact_mut(2).zip(before.chunks_exact(2));
                for (i, (to, before)) in frames.enumerate() {
                    let x = rounded((beat + i + 1) as f32 / BLOCK as f32);
                    for (y, b) in to.iter_mut().zip(before) {
                        *y = b + (*y - b) * x;
                    }
                }
            }
            if from.rests.is_some() || from.rises.is_some() {
                for (i, to) in to.chunks_exact_mut(2).enumerate() {
                    let level = from.level(now as u64 + i as u64);
                    to.iter_mut().for_each(|y| *y *= level);
                }
            }
        }
    }
    /// Where a strand of the rest goes in a step that begins at `beat`.
    fn taker<'a>(
        &'a mut self,
        strand: &Strand,
        ways: &'a mut Ways,
        beat: usize,
        cue: &'a mut [f32],
    ) -> &'a mut [f32] {
        let len = cue.len();
        match &strand.what {
            What::Gifts(all) => ways.fill(all[0], len),
            What::Tap {
                node,
                first,
                pre,
                aside,
            } => {
                let n = &mut self.nodes[*node];
                let own = match (aside, first, pre) {
                    (true, true, _) => &mut n.past[0][beat * 2..],
                    (true, _, true) => &mut n.past[1][beat * 2..],
                    (true, ..) => &mut n.past[2][beat * 2..],
                    (_, true, _) => &mut n.raw,
                    (_, _, true) => &mut n.pre,
                    _ => &mut n.post,
                };
                &mut own[..len]
            }
            What::Stems(all) => &mut self.nodes[all[0]].ghost[..len],
            What::Cue | What::Gear(_) => cue,
        }
    }
    /// Add what another performance still has, from its frame `at` on.
    pub fn haunt(
        &mut self,
        ways: &mut Ways,
        seam: &Arc<Seam>,
        from: &Window,
        (at, beat): (u64, usize),
        cue: &mut [f32],
    ) {
        for (k, strand) in seam.strands.iter().enumerate() {
            if matches!(strand.what, What::Gear(_)) {
                continue;
            }
            let mut before = [0.; WIDE];
            let before = &mut before[..cue.len()];
            from.read(|of| seam.find(k, of), at as i64 + strand.skip, before);
            let to = self.taker(strand, ways, beat, &mut *cue);
            let frames = to.chunks_exact_mut(2).zip(before.chunks_exact(2));
            for (i, (to, before)) in frames.enumerate() {
                let level = from.level(at + i as u64);
                to[0] += before[0] * level;
                to[1] += before[1] * level;
            }
        }
    }
}
