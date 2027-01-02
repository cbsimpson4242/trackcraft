// SPDX-License-Identifier: GPL-3.0-or-later
//! Blocks: filled slots of one row with none empty between them. The actions
//! after a clip stay within its block, and the focus goes from one to the next.
use super::*;

/// Where a slot stands among those of its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub first: usize,
    pub last: usize,
}
impl Block {
    /// The block that a filled slot belongs to.
    pub fn of(slot: usize, count: usize, filled: impl Fn(usize) -> bool) -> Option<Self> {
        if slot >= count || !filled(slot) {
            return None;
        }
        let first = (0..slot).rev().take_while(|k| filled(*k)).last();
        let last = (slot + 1..count).take_while(|k| filled(*k)).last();
        Some(Self {
            first: first.unwrap_or(slot),
            last: last.unwrap_or(slot),
        })
    }
    /// In words, where there is more than one clip in it.
    pub fn told(&self, slot: usize) -> Option<String> {
        let all = self.last - self.first + 1;
        Some(match slot - self.first + 1 {
            _ if all == 1 => return None,
            1 => format!("first of a block of {all}"),
            n if n == all => format!("last of a block of {all}"),
            n => format!("{n} of {all} in its block"),
        })
    }
}
/// The block of a slot, as the engine has it: music and automation of a track
/// stand in rows of their own there, so that one ends the block of the other.
pub fn block(s: &Session, track: usize, slot: usize) -> Option<Block> {
    let count = s.scene_count();
    let moved = |rail: Rail| Block::of(slot, count, |k| s.sweep(rail, k).is_some());
    if let Some(rail) = Rail::numbered(track) {
        return moved(rail);
    }
    let lane = &s.tracks.get(track)?.lane;
    let music = Block::of(slot, count, |k| lane.slot(k).is_some());
    music.or_else(|| moved(Rail::Track(track)))
}

impl Studio {
    /// The first slot of every block in the row with the focus. For a folder
    /// and for whole scenes a scene is full if anything lies in it.
    fn blocks_here(&self) -> Vec<usize> {
        let s = &self.now.session;
        let count = s.scene_count();
        if self.live.folder.is_some() || self.live.whole() {
            let filled = |k: usize| match self.live.folder {
                Some(id) => self.group_filled(id, k) > 0,
                None => self.scene_filled(k),
            };
            return (0..count).filter(|k| filled(*k) && (*k == 0 || !filled(k - 1))).collect();
        }
        let row = match self.live.bus {
            Some(id) => Rail::Bus(id).number(),
            None => self.now.track,
        };
        (0..count).filter(|k| block(s, row, *k).is_some_and(|b| b.first == *k)).collect()
    }
    /// The first slot of another block, or why there is none.
    fn block_there(&self, d: i32) -> std::result::Result<usize, &'static str> {
        let (all, j) = (self.blocks_here(), self.live.slot);
        match d > 0 {
            true => all.iter().find(|k| **k > j).ok_or("There is no block after this one"),
            false => all.iter().rev().find(|k| **k < j).ok_or("There is no block before this one"),
        }
        .copied()
    }
    pub(in crate::studio) fn block_refusal(&self, d: i32) -> Option<&'static str> {
        self.block_there(d).err()
    }
    /// Go to the first clip of another block. Backwards that is the one that
    /// the focus is in, unless it stands at its beginning.
    pub(in crate::studio) fn block_go(&mut self, d: i32) -> Result<()> {
        self.release()?;
        self.grid_tidy();
        self.live.slot = self.block_there(d).map_err(anyhow::Error::msg)?;
        self.live.chip = None;
        self.grid_reveal();
        self.grid_say();
        Ok(())
    }
}
