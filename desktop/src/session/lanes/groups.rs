// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes of a folder and the clips below it. The row of a folder shows blocks:
//! stretches of time that clips of its tracks fill without a gap. Such a block
//! has no clip of its own. What it carries is in the lanes of the folder's bus,
//! as an automation curve or as automation clips.
//!
//! - A lane of the bus with the rule "follows clips" goes along where a whole
//!   block does, which is when every clip in it goes through the same edit:
//!   moved, copied, repeated, deleted, cropped or cut. One clip out of many
//!   leaves the lane alone.
//! - What is done inside of clips (turned around, slid, stretched, new rounds)
//!   counts for the lane if all clips of the block begin and end together, or
//!   for stretching begin together, and all of them do the same.
//! - A block that goes to tracks of another folder brings its curve to the bus
//!   of that one. Without a bus there it stays, and is named.
//! - Older projects know the one switch, which never meant folders. So a lane
//!   of a folder follows clips only if it says so itself.
//! - Lanes of the bus and lanes of its tracks never meet in one value. The bus
//!   gets what its tracks have made of theirs, and moves the sum: a fader at
//!   half in a track below a fader at half in the folder is heard at a quarter.
use super::rules::Rule;
use super::*;
use crate::session::{clips::Picks, ranges::groups::covered};
use std::collections::HashMap;

/// A block of a folder, all of whose clips go through an edit.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    folder: u16,
    bus: u16,
    pub span: (u64, u64),
    pub clips: Vec<(usize, usize)>,
    /// Where each of them begins.
    starts: Vec<u64>,
}
impl Block {
    pub fn owner(&self) -> Owner {
        Owner::Bus(self.bus)
    }
    /// What becomes of it if it is somewhere else now, or gone.
    pub fn went(&self, at: Option<u64>, copy: bool) -> Went {
        Went {
            owner: self.owner(),
            from: self.span.0,
            to: self.span.1,
            now: at.map(|at| (self.owner(), at)),
            copy,
        }
    }
    /// All of its clips begin with it.
    pub(super) fn level(&self, s: &Session) -> bool {
        self.clips.iter().all(|c| s.tracks[c.0].lane.clips[c.1].start == self.span.0)
    }
    /// They end with it as well.
    pub(super) fn even(&self, s: &Session) -> bool {
        let ends = |c: &(usize, usize)| s.tracks[c.0].lane.clips[c.1].end() == self.span.1;
        self.level(s) && self.clips.iter().all(ends)
    }
    /// What something is for each of its tracks, if it is the same for all.
    pub(super) fn agreed<T: PartialEq>(&self, of: impl Fn(usize) -> Vec<T>) -> Option<Vec<T>> {
        let mut tracks: Vec<usize> = self.clips.iter().map(|c| c.0).collect();
        tracks.dedup();
        let mut all = tracks.into_iter().map(of);
        let one = all.next().filter(|x| !x.is_empty())?;
        all.all(|x| x == one).then_some(one)
    }
}
/// What the lanes of a folder do over a block that was copied.
#[derive(Clone, Debug)]
pub struct Lifted {
    folder: u16,
    /// Which of the copied clips are in it.
    clips: Vec<usize>,
    /// Where it begins behind the first of all clips.
    at: u64,
    what: Bundle,
}

impl Session {
    /// Blocks of which every clip that touches some stretch of time is among
    /// `clips`. `end` may know where a clip ended before an edit. Only those of
    /// folders whose lanes go along or are locked count.
    fn blocks_in(
        &self,
        clips: Picks,
        (a, b): (u64, u64),
        end: &dyn Fn((usize, usize)) -> Option<u64>,
    ) -> Vec<Block> {
        let mut out = vec![];
        let mut picked = vec![];
        let tree = std::cell::OnceCell::new();
        for (k, f) in self.folders.iter().enumerate().filter(|f| f.1.bus != 0) {
            let rules = &self.shelf(Owner::Bus(f.bus)).rules;
            if rules.iter().all(|r| r.1 == Rule::Stays) {
                continue;
            }
            if picked.is_empty() {
                picked = clips.to_vec();
                picked.sort_unstable();
                picked.dedup();
            }
            let mut all = vec![];
            for i in tree.get_or_init(|| folders::Tree::new(self)).tracks(k) {
                let own = self.tracks[i].lane.clips.iter().enumerate();
                all.extend(own.filter(|(_, c)| !c.is_blank()).map(|(j, c)| {
                    (c.start, end((i, j)).unwrap_or_else(|| c.end()), (i, j))
                }));
            }
            let blocks = covered(all.iter().map(|c| (c.0, c.1)));
            // Every clip lies in one block whole.
            let mut inside: Vec<Vec<(usize, usize)>> = vec![vec![]; blocks.len()];
            for (from, to, c) in all.into_iter().filter(|c| c.0 < b && c.1 > a) {
                let at = blocks.partition_point(|s| s.1 <= from);
                if let Some(own) = inside.get_mut(at).filter(|_| from < to) {
                    own.push(c);
                }
            }
            for (span, clips) in blocks.into_iter().zip(inside) {
                let start = |c: &(usize, usize)| self.tracks[c.0].lane.clips[c.1].start;
                if self.stand_for(&picked, &clips) {
                    out.push(Block {
                        folder: f.id,
                        bus: f.bus,
                        span,
                        starts: clips.iter().map(start).collect(),
                        clips,
                    });
                }
            }
        }
        out
    }
    /// Blocks of which all clips are picked.
    pub fn whole_blocks(&self, clips: Picks) -> Vec<Block> {
        self.blocks_in(clips, (0, u64::MAX), &|_| None)
    }
    /// The same as it was when clips ended somewhere else.
    pub(super) fn blocks_as(
        &self,
        clips: Picks,
        end: &dyn Fn((usize, usize)) -> Option<u64>,
    ) -> Vec<Block> {
        self.blocks_in(clips, (0, u64::MAX), end)
    }
    /// The time of clips, and that of blocks that they fill.
    pub(super) fn time_over(&self, clips: Picks) -> Vec<(Owner, u64, u64)> {
        self.time_over_in(clips, (0, u64::MAX))
    }
    /// The same for clips that are all there are in some stretch of time.
    pub(super) fn time_over_in(&self, clips: Picks, range: (u64, u64)) -> Vec<(Owner, u64, u64)> {
        let own = clips.iter().filter_map(|&c| self.heard_time(c));
        let own = own.map(|(i, a, b)| (Owner::Track(i), a, b));
        let blocks = self.blocks_in(clips, range, &|_| None).into_iter();
        own.chain(blocks.map(|b| (b.owner(), b.span.0, b.span.1))).collect()
    }
    /// The bus of a folder that some tracks are all in: that of `first`, or else
    /// of the closest one around them.
    fn home(&self, first: u16, tracks: &[usize]) -> Option<Owner> {
        let own = self.tracks.get(*tracks.first()?)?.lane.folder;
        let around = self.folder_path(own).into_iter().rev();
        let mut all = [first].into_iter().chain(around);
        all.find_map(|id| {
            let bus = self.folder(id)?.bus;
            let all = bus != 0 && tracks.iter().all(|i| self.in_folder(*i, id));
            all.then_some(Owner::Bus(bus))
        })
    }
    /// Where blocks go whose clips all move or are copied. A curve that has no
    /// place to go stays, and is named.
    /// `heard` says for how long clips are heard where they are now, by their
    /// track and frame.
    pub(super) fn blocks_moved(
        &mut self,
        blocks: Vec<Block>,
        to: &dyn Fn(usize) -> Option<usize>,
        place: &dyn Fn(u64) -> u64,
        heard: &HashMap<(usize, u64), u64>,
        copy: bool,
    ) -> Vec<Went> {
        let mut out = vec![];
        for b in blocks {
            let tracks: Option<Vec<usize>> = b.clips.iter().map(|c| to(c.0)).collect();
            let Some(tracks) = tracks else { continue };
            if let Some(owner) = self.home(b.folder, &tracks) {
                let (from, end) = b.span;
                let at = place(from);
                // Other clips that are there may cover the last ones of it.
                let ends = b.starts.iter().zip(&tracks).filter_map(|(start, &i)| {
                    let at = place(*start);
                    Some(at + heard.get(&(i, at))?)
                });
                let len = ends.max().map_or(end - from, |end| end.saturating_sub(at));
                let last = self.room_for((b.owner(), from, end), at, len);
                out.push(Went {
                    to: last,
                    now: Some((owner, at)),
                    ..b.went(None, copy)
                });
                if last < end && !copy && owner == b.owner() {
                    out.push(Went {
                        from: last,
                        ..b.went(None, copy)
                    });
                }
                continue;
            }
            let moves = |p: &Param| {
                let all = auto::points(self, b.owner(), p).unwrap_or_default();
                auto::stirs(&all, (b.span.0, b.span.1 - 1))
            };
            let all = self.with_clips(b.owner()).into_iter().filter(moves);
            let names = all.filter_map(|p| Some(auto::info(self, b.owner(), &p)?.label()));
            let names = names.collect();
            self.left_behind(names);
        }
        out
    }
    /// What lanes of folders do over the blocks that `clips` fill. These begin
    /// at `from`.
    pub(in crate::session) fn lift_blocks(&self, clips: Picks, from: u64) -> Vec<Lifted> {
        let all = self.whole_blocks(clips).into_iter().map(|b| Lifted {
            folder: b.folder,
            clips: (0..clips.len()).filter(|&k| b.clips.contains(&clips[k])).collect(),
            at: b.span.0.saturating_sub(from),
            what: self.bundle(b.owner(), b.span),
        });
        all.filter(|l| l.what.insists()).collect()
    }
    /// Lay them down where the clips are now.
    pub(in crate::session) fn lay_blocks(
        &mut self,
        all: &[Lifted],
        now: Picks,
        at: u64,
    ) -> Result<()> {
        for l in all {
            let tracks: Option<Vec<_>> = l.clips.iter().map(|&k| Some(now.get(k)?.0)).collect();
            if let Some(owner) = self.home(l.folder, &tracks.unwrap_or_default()) {
                self.unpack(owner, at + l.at, &l.what)?;
            }
        }
        Ok(())
    }
    /// Lanes of folders that go along with these tracks where time is marked on
    /// all that a folder has.
    pub fn folder_lanes(&self, tracks: &[usize]) -> Vec<(Owner, Param)> {
        let mut out = vec![];
        let tree = std::cell::OnceCell::new();
        for (k, f) in self.folders.iter().enumerate().filter(|f| f.1.bus != 0) {
            let owner = Owner::Bus(f.bus);
            let all = self.with_clips(owner);
            if all.is_empty() {
                continue;
            }
            let mut own = tree.get_or_init(|| folders::Tree::new(self)).tracks(k);
            if !own.is_empty() && own.all(|i| tracks.contains(&i)) {
                out.extend(all.into_iter().map(|p| (owner, p)));
            }
        }
        out
    }
}
