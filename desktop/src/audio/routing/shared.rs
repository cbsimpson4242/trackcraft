// SPDX-License-Identifier: GPL-3.0-or-later
//! The work of `Router::load` and `Router::run`, one node at a time, for
//! several threads.
//!
//! `run` pushes what a node gives into the buses it feeds. Several threads
//! would do that in any order, and sums of floats depend on their order. Here
//! a node only leaves what it gives, and a bus adds up its inputs once all of
//! them are there, in just the order in which `run` would have come by.
use super::{along, moving, Costs, Glide, Desk, Node, Out, Router, Spans, BLOCK, MAX_GAIN};
use crate::audio::{master, pool::Lent, rig::sends::To};
use std::time::Instant;

/// Where a bus finds one of its inputs.
#[derive(Clone, Copy)]
enum Way {
    Closed,
    /// The signal of the node ahead of its fader, or behind it.
    Pre,
    Post,
    /// What layers of its instrument send there.
    Spout(usize),
    /// Behind the crossfader.
    Faded,
    /// On its way to being heard or not.
    Leaving,
    /// A signal of its own, which had to wait or whose level moves.
    Own,
}
/// What a node gives to its output or to one of its sends.
struct Gift {
    way: Way,
    level: f32,
    /// How a send opens, closes or changes in this block, instead of the level.
    turns: Option<[Glide<1>; 2]>,
    /// Empty where nothing can need it.
    own: Box<[f32]>,
}
impl Gift {
    fn add(&self, to: &mut [f32], heard: &[f32]) {
        let Some(mut turns) = self.turns else {
            for (y, x) in to.iter_mut().zip(heard) {
                *y += x * self.level;
            }
            return;
        };
        for (y, x) in to.chunks_exact_mut(2).zip(heard.chunks_exact(2)) {
            let level = along(&mut turns);
            y[0] += x[0] * level;
            y[1] += x[1] * level;
        }
    }
}
/// Everything about the routing that stays as it is while the graph runs.
pub(in crate::audio) struct Ways {
    /// Position of each node's first gift: the output, then its sends.
    first: Vec<usize>,
    gifts: Vec<Gift>,
    /// For each node, who gives what, in order.
    takes: Vec<Vec<(usize, usize)>>,
}

impl Ways {
    /// The inputs of a bus: from which node, and which gift.
    pub(super) fn takes(&self, bus: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.takes[bus].iter().copied()
    }
    /// Room for a gift of a node that is worked out elsewhere.
    pub(super) fn fill(&mut self, gift: usize, len: usize) -> &mut [f32] {
        let gift = &mut self.gifts[gift];
        (gift.way, gift.level, gift.turns) = (Way::Own, 1., None);
        &mut gift.own[..len]
    }
}

impl Router {
    pub fn ways(&self) -> Ways {
        let (mut first, mut gifts) = (vec![], vec![]);
        for n in &self.nodes {
            first.push(gifts.len());
            for s in 0..=n.links.sends.len() {
                let line = s
                    .checked_sub(1)
                    .and_then(|s| n.strip.as_ref()?.sends.get(s));
                let moves = !n.waits.printed.is_empty() || matches!(line, Some(Some(_)));
                let own = moves || n.away;
                gifts.push(Gift {
                    way: Way::Closed,
                    level: 1.,
                    turns: None,
                    own: vec![0.; if own { BLOCK * 2 } else { 0 }].into(),
                });
            }
        }
        let mut takes = vec![vec![]; self.nodes.len()];
        for &i in &self.order {
            let l = &self.nodes[i].links;
            if let Out::Node(to) = l.out {
                takes[to].push((i, first[i]));
            }
            for (s, send) in l.sends.iter().enumerate() {
                takes[send.0].push((i, first[i] + 1 + s));
            }
        }
        Ways {
            first,
            gifts,
            takes,
        }
    }
    /// Add what a gift had in the last block to something.
    pub(super) fn add_gift(&self, ways: &Ways, gift: usize, to: &mut [f32]) {
        let from = ways.first.partition_point(|f| *f <= gift) - 1;
        let (n, gift) = (&self.nodes[from], &ways.gifts[gift]);
        let heard: &[f32] = match gift.way {
            Way::Closed => return,
            Way::Pre => &n.pre,
            Way::Post => &n.post,
            Way::Spout(k) => &n.spouts[k],
            Way::Faded => &n.faded,
            Way::Leaving => &n.leaving,
            Way::Own => &gift.own,
        };
        gift.add(to, heard);
    }
    /// The nodes that must be finished before each one: whatever feeds it, and
    /// its sidechain key. A bus also waits for all that its plug-ins listen to.
    /// Those of a track hear the block before.
    pub fn needs(&self, ways: &Ways) -> Vec<Vec<usize>> {
        let feeds = |i: usize| ways.takes[i].iter().map(|t| t.0);
        let ears = |i: usize| {
            let l = self.nodes[i].links.ears.iter();
            l.filter(move |_| i >= self.tracks).map(|e| e.1)
        };
        (0..self.nodes.len())
            .map(|i| feeds(i).chain(self.nodes[i].links.key).chain(ears(i)))
            .map(Iterator::collect)
            .collect()
    }
    /// Lend the nodes to the units of one block.
    pub fn stage<'a>(
        &'a mut self,
        ways: &'a mut Ways,
        master: &'a master::Desk,
        spans: Spans<'a>,
        frames: usize,
        costs: Option<&'a Costs>,
    ) -> Stage<'a> {
        Stage {
            nodes: Lent::new(&mut self.nodes),
            gifts: Lent::new(&mut ways.gifts),
            first: &ways.first,
            takes: &ways.takes,
            silence: &self.silence,
            master,
            spans,
            frames,
            costs,
        }
    }
}

/// The nodes during one block. Every node belongs to one unit at a time, and
/// once its `run` is over it is only read.
pub(in crate::audio) struct Stage<'a> {
    nodes: Lent<'a, Node>,
    gifts: Lent<'a, Gift>,
    first: &'a [usize],
    takes: &'a [Vec<(usize, usize)>],
    silence: &'a [f32],
    master: &'a master::Desk,
    spans: Spans<'a>,
    frames: usize,
    costs: Option<&'a Costs>,
}
impl Stage<'_> {
    /// Take a track's signal, as `Router::load` does.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time.
    pub unsafe fn load(&self, i: usize, stem: &[f32]) {
        (*self.nodes.at(i)).load(stem, self.spans, self.frames);
    }
    /// And what its source had ahead of its devices.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time.
    pub unsafe fn load_raw(&self, i: usize, raw: &[f32]) {
        (*self.nodes.at(i)).load_raw(raw);
    }
    /// And the key of its dynamics, if devices of its own had that, ahead of
    /// `load`.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time.
    pub unsafe fn load_given(&self, i: usize, given: [&[f32]; 2]) {
        (*self.nodes.at(i)).load_given(given);
    }
    /// And what layers of its instrument send, ahead of `load`.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time.
    pub unsafe fn load_spout(&self, i: usize, to: To, sound: &[f32]) {
        (*self.nodes.at(i)).load_spout(to, sound);
    }
    /// As `Router::track`, for tracks that are loaded and not run yet.
    ///
    /// # Safety
    /// No other unit may write this node while the result is in use.
    pub unsafe fn track(&self, i: usize) -> &[f32] {
        let n = self.nodes.at(i);
        if (*n).speaks() {
            &(&(*n).post)[..]
        } else {
            self.silence
        }
    }
    /// As `Router::scale`.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time.
    pub unsafe fn scale(&self, i: usize, gains: &[f32; BLOCK]) {
        (*self.nodes.at(i)).scale(gains);
    }
    /// Everything `Router::run` does for one node.
    ///
    /// # Safety
    /// No other unit may reach this node at the same time, and all that
    /// `Router::needs` names for it must have run in this block.
    pub unsafe fn run(&self, i: usize) {
        let began = self.costs.map(|_| Instant::now());
        let (n, len) = (&mut *self.nodes.at(i), self.frames * 2);
        if n.id != 0 {
            let sum = &mut n.pre[..len];
            sum.fill(0.);
            for &(from, gift) in &self.takes[i] {
                let (from, gift) = (self.nodes.at(from), &*self.gifts.at(gift));
                // Only the signals of a finished node are shared, never all
                // of it.
                let heard: &[f32] = match gift.way {
                    Way::Closed => continue,
                    Way::Pre => &(&(*from).pre)[..len],
                    Way::Post => &(&(*from).post)[..len],
                    Way::Spout(k) => &(&(*from).spouts)[k][..len],
                    Way::Faded => &(&(*from).faded)[..len],
                    Way::Leaving => &(&(*from).leaving)[..len],
                    Way::Own => &gift.own[..len],
                };
                gift.add(sum, heard);
            }
        }
        let mut desk = Desk::new();
        if n.id != 0 {
            for e in 0..n.links.ears.len() {
                let (ear, k) = n.links.ears[e];
                let k = self.nodes.at(k);
                let key: &[f32] = if ear.first {
                    &(&(*k).raw)[..]
                } else if ear.pre {
                    &(&(*k).pre)[..]
                } else {
                    &(&(*k).post)[..]
                };
                n.listen(e, key, self.frames, &mut desk);
            }
        }
        let key: Option<&[f32]> = n.links.key.map(|k| {
            let k = self.nodes.at(k);
            if n.dynamics.pre {
                &(&(*k).pre)[..]
            } else {
                &(&(*k).post)[..]
            }
        });
        n.play(key, self.spans, self.frames, &mut desk, self.master);
        for s in 0..=n.links.sends.len() {
            self.give(n, s, &mut *self.gifts.at(self.first[i] + s));
        }
        n.print(self.silence, self.frames);
        if let Some((costs, began)) = self.costs.zip(began) {
            costs.add(i, began);
        }
    }
    /// Leave what goes to the output, or to send `s - 1`.
    fn give(&self, n: &mut Node, s: usize, gift: &mut Gift) {
        let len = self.frames * 2;
        (gift.way, gift.level, gift.turns) = (Way::Closed, 1., None);
        if !n.waits.printed.is_empty() {
            if let Some((_, level)) = n.late(s, self.spans, &mut gift.own[..len]) {
                (gift.way, gift.level) = (Way::Own, level);
            }
            return;
        }
        let Some(s) = s.checked_sub(1) else {
            if n.goes() && matches!(n.links.out, Out::Node(_)) {
                gift.way = match (n.swings, n.side) {
                    (true, _) => Way::Leaving,
                    (_, Some(_)) => Way::Faded,
                    (_, None) => Way::Post,
                };
            }
            return;
        };
        if !n.sends(s) {
            return;
        }
        if moving(&n.sent[s]) {
            gift.turns = Some(n.sent[s]);
        }
        let (_, level, early) = n.links.sends[s];
        if let Some(k) = s.checked_sub(n.links.buses.len()) {
            n.sent[s].iter_mut().for_each(|g| g.pass(self.frames));
            (gift.way, gift.level) = (Way::Spout(k), level);
            return;
        }
        let line = n.strip.as_mut().and_then(|x| x.sends[s].as_mut());
        let Some(line) = line.filter(|l| !l.still()) else {
            n.sent[s].iter_mut().for_each(|g| g.pass(self.frames));
            (gift.way, gift.level) = (if early { Way::Pre } else { Way::Post }, level);
            return;
        };
        let tap = if early { &n.pre } else { &n.post };
        gift.turns = None;
        let [open, _] = &mut n.sent[s];
        let own = gift.own[..len].chunks_exact_mut(2);
        for ((y, x), at) in own.zip(tap.chunks_exact(2)).zip(super::frames(self.spans)) {
            let level = super::read(line, at) * MAX_GAIN * open.next()[0] as f32;
            y[0] = x[0] * level;
            y[1] = x[1] * level;
        }
        gift.way = Way::Own;
    }
}
