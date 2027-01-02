// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps shorter than a block, for the part of a project that is played live.
//!
//! Much in the engine hears the block before the present one: modulators,
//! patches, side inputs of instruments, the keys of plug-ins on tracks. That is
//! a fixed delay of one block, and has to stay one, or what is played live
//! would not sound like the mix. So a step never reaches over the end of a
//! block, and what is heard later is put together here until the block is
//! whole. It is only passed on then, and the listeners read it bit by bit.
use super::{Heard, Router, BLOCK};
use crate::audio::Source;

/// Where a graph is in its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) struct Beat {
    pub at: usize,
    /// The longest step that is wanted.
    pub most: usize,
    /// It goes on from another graph within a block, whose beginning is still
    /// to be made up for.
    pub fresh: bool,
}
impl Default for Beat {
    fn default() -> Self {
        Self {
            at: 0,
            most: BLOCK,
            fresh: false,
        }
    }
}
impl Beat {
    pub fn begins(&self) -> bool {
        self.at == 0
    }
    /// How long the next step may be.
    pub fn room(&self) -> usize {
        self.most.clamp(1, BLOCK - self.at)
    }
    pub fn go_on(&mut self, frames: usize) {
        self.at = (self.at + frames) % BLOCK;
        self.fresh = false;
    }
}
/// A place of a node that somebody hears a block late.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::audio) struct Late {
    pub node: usize,
    pub first: bool,
    pub pre: bool,
}
impl Late {
    /// Which of the three signals that are kept it is.
    pub fn place(&self) -> usize {
        match (self.first, self.pre) {
            (true, _) => 0,
            (_, true) => 1,
            _ => 2,
        }
    }
}
/// Keys on their way to the devices and plug-ins of tracks, by track: the one
/// of the channel first, and then one for each ear.
#[derive(Default)]
pub(super) struct Keys(Vec<Vec<Box<[f32]>>>);

impl Router {
    /// Keep what these places have, a block at a time.
    pub fn keep(&mut self, all: &[Late]) {
        for l in all {
            self.nodes[l.node].past[l.place()] = vec![0.; BLOCK * 2];
        }
        self.late = all.to_vec();
        let keys = self.nodes[..self.tracks].iter();
        let room = |n: &super::Node| {
            let count = 1 + n.links.ears.len();
            let wanted = n.links.key.is_some() || count > 1;
            let count = if wanted { count } else { 0 };
            (0..count).map(|_| vec![0.; BLOCK * 2].into()).collect()
        };
        self.keys = Keys(keys.map(room).collect());
    }
    /// After a step that began at `at`, for the nodes that are worked out here.
    pub fn remember(&mut self, at: usize, frames: usize) {
        for l in &self.late {
            let n = &mut self.nodes[l.node];
            if !n.away {
                let from = match l.place() {
                    0 => &n.raw,
                    1 => &n.pre,
                    _ => &n.post,
                };
                let to = &mut n.past[l.place()][at * 2..][..frames * 2];
                to.copy_from_slice(&from[..frames * 2]);
            }
        }
    }
    /// The last whole block of a node, where it is kept.
    pub(super) fn past(&self, heard: Heard) -> Option<&[f32]> {
        let (i, place) = match heard {
            Heard::Track(i) => (i, 2),
            Heard::Node(i, tap) => {
                let (first, pre) = (tap.first, tap.pre);
                let late = Late {
                    node: i,
                    first,
                    pre,
                };
                (i, late.place())
            }
        };
        let n = &self.nodes[i];
        let past = &n.past[place];
        if past.is_empty() {
            return None;
        }
        Some(match heard {
            Heard::Track(_) if !n.speaks() => &self.silence,
            _ => past,
        })
    }
    /// As `pass_keys` and `pass_ears`, once the block is whole.
    pub fn pass_late(&mut self, sources: &mut [Source], at: usize, frames: usize) {
        let whole = at + frames == BLOCK;
        let mut keys = std::mem::take(&mut self.keys);
        for (i, (source, keys)) in sources.iter_mut().zip(&mut keys.0).enumerate() {
            let Some((own, ears)) = keys.split_first_mut() else {
                continue;
            };
            if let Some(k) = self.nodes[i].links.key.filter(|_| source.listens()) {
                let pre = self.nodes[i].dynamics.pre;
                let key = if pre { &self.nodes[k].pre } else { &self.nodes[k].post };
                let to = &mut own[at * 2..][..frames * 2];
                to.copy_from_slice(&key[..frames * 2]);
                self.nodes[i].waits.hear.run(to);
                if whole {
                    source.hear_key(None, own);
                }
            }
            for (e, own) in ears.iter_mut().enumerate() {
                let (ear, k) = self.nodes[i].links.ears[e];
                let to = &mut own[at * 2..][..frames * 2];
                to.copy_from_slice(&self.nodes[k].heard(ear)[..frames * 2]);
                if let Some(wait) = self.nodes[i].waits.ears.get_mut(e) {
                    wait.run(to);
                }
                if whole {
                    source.hear_key(Some(ear), own);
                }
            }
        }
        self.keys = keys;
    }
}
