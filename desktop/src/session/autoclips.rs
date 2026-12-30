// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips: blocks in a lane, each with a piece of curve of its own.
//!
//! The curve of a setting always holds what is heard, blocks included. Playback,
//! exports and everything else that reads curves know nothing of blocks. The
//! lane keeps beside it what this was made of: the free-form curve below, and
//! the blocks. Whoever changes a block has the curve made anew by `edit_blocks`.
//! Whoever changes the curve itself, by drawing or by recording, has the change
//! written into the block that is there, see `absorb`.
//!
//! The rules:
//! - Blocks of a lane do not overlap. One that is put down takes the place of
//!   what is there.
//! - Between blocks the lane follows its free-form curve. Without one, an
//!   absolute lane stays at the last value of the block before, or at the first
//!   one of the block after, and a relative lane changes nothing.
//! - A block that is muted is as if it were not there.
//! - The kind of a block is that of its lane.
//! - Points in a block lie on beats, so that repeats stay on them where the
//!   tempo moves. Between points a curve is straight in time, as everywhere.
//! - Blocks with the same content under one number are linked: what is changed
//!   in one changes in all of them. Place, edges, loop, pace, name, colour and
//!   mute are each block's own.
use super::{lanes::Shelf, tempo::QUARTER, *};
use crate::audio::automation::{self as auto, Layer, Owner, Param, Point, Shape};

mod bake;
mod edit;
pub mod library;
#[cfg(test)]
mod tests;
mod timed;
#[cfg(test)]
mod timed_tests;
pub mod travel;
#[allow(unused_imports)]
pub use edit::{Place, Side};

/// Pace of a block that runs along with the beats.
pub const EVEN: u64 = 1_000_000_000;
/// Slowest and fastest a block can be stretched.
pub const PACES: (u64, u64) = (EVEN / 256, EVEN * 256);
/// Content has room to be slid this far to the right.
pub const ROOM: u64 = 1024 * QUARTER;
/// A loop is a 64th of a quarter note at least.
pub const LEAST: u64 = QUARTER / 64;
/// Most blocks in a lane, and most points that all of its rounds come to.
pub const MOST: usize = 10_000;
pub const MOST_POINTS: usize = 1 << 20;

fn even() -> u64 {
    EVEN
}
fn is_even(x: &u64) -> bool {
    *x == EVEN
}
fn zero(x: &u8) -> bool {
    *x == 0
}
fn alone(x: &u32) -> bool {
    *x == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    /// First frame and length on the timeline.
    pub at: u64,
    pub len: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// As for clips: 0 is that of the track.
    #[serde(default, skip_serializing_if = "zero")]
    pub color: u8,
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub muted: bool,
    /// The place in its content that its left edge is at, in parts of a quarter
    /// note, see `QUARTER`.
    pub offset: u64,
    /// Content in a beat of the timeline, in billionths.
    #[serde(default = "even", skip_serializing_if = "is_even")]
    pub pace: u64,
    /// The part of the content that is played again and again once its end is
    /// reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<(u64, u64)>,
    /// The same number in blocks with the same content. 0 for one of its own.
    #[serde(default, skip_serializing_if = "alone")]
    pub link: u32,
    /// The round that it begins in, if it is the later part of one that was cut
    /// in two. Only dice ask.
    #[serde(default, skip_serializing_if = "alone")]
    pub turn: u32,
    /// The content. Places are in parts of a quarter note.
    pub points: Vec<Point>,
}
impl Block {
    pub fn end(&self) -> u64 {
        self.at + self.len
    }
    pub fn covers(&self, frame: u64) -> bool {
        (self.at..self.end()).contains(&frame)
    }
    pub fn valid(&self) -> bool {
        self.len > 0
            && self.at <= MAX_FRAMES
            && self.end() <= MAX_FRAMES
            && self.name.chars().count() <= 120
            && self.color <= launcher::MAX_COLOR
            && self.offset <= ROOM * 1024
            && (PACES.0..=PACES.1).contains(&self.pace)
            && self
                .cycle
                .is_none_or(|(a, b)| b <= ROOM * 1024 && a + LEAST <= b)
            && sound(&self.points)
    }
}
/// Points that a block can have as its content.
fn sound(points: &[Point]) -> bool {
    let one = auto::Curve {
        param: Param::Volume,
        label: String::new(),
        points: points.to_vec(),
    };
    !points.is_empty() && points.len() <= MOST_POINTS && auto::valid_to(ROOM * 1024, &[one])
}

/// What the curve of a lane with blocks is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Held {
    pub param: Param,
    /// The free-form curve below the blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<Point>,
    /// In the order of time.
    pub blocks: Vec<Block>,
}
impl Held {
    pub fn valid(&self) -> bool {
        let below = auto::Curve {
            param: self.param.clone(),
            label: String::new(),
            points: self.under.clone(),
        };
        auto::valid(&[below])
            && self.param != Param::Tempo
            && (1..=MOST).contains(&self.blocks.len())
            && self.blocks.iter().all(Block::valid)
            && self.blocks.windows(2).all(|w| w[0].end() <= w[1].at)
    }
    /// The block at a frame.
    pub fn over(&self, frame: u64) -> Option<usize> {
        let i = self.blocks.partition_point(|b| b.at <= frame);
        i.checked_sub(1).filter(|i| self.blocks[*i].covers(frame))
    }
    pub fn at(&self, from: u64) -> Option<usize> {
        self.blocks.binary_search_by_key(&from, |b| b.at).ok()
    }
}

/// What a lane with blocks needs to know about its surroundings.
#[derive(Clone)]
pub struct Ground {
    pub map: Arc<[Section]>,
    /// The value that changes nothing, for a relative curve.
    pub neutral: Option<f32>,
}
impl Session {
    pub fn held(&self, owner: Owner, param: &Param) -> Option<&Held> {
        if matches!(owner, Owner::Clip(..)) {
            return None;
        }
        self.shelf(owner).clips.iter().find(|h| h.param == *param)
    }
    pub fn blocks(&self, owner: Owner, param: &Param) -> &[Block] {
        self.held(owner, param).map_or(&[], |h| &h.blocks)
    }
    pub fn ground(&self, param: &Param) -> Ground {
        Ground {
            map: self.sections().into(),
            neutral: param.layer().map(Layer::neutral),
        }
    }
    /// Change the blocks of a lane, and make its curve anew. Blocks that are
    /// linked with one whose content changes get the same content.
    pub fn edit_blocks<T>(
        &mut self,
        owner: Owner,
        param: &Param,
        edit: impl FnOnce(&mut Held, &Ground) -> Result<T>,
    ) -> Result<T> {
        self.change_blocks(owner, param, false, edit)
    }
    /// The same for edits that change nothing that is heard. The curve is not
    /// touched, so that not one value in it is another.
    pub(super) fn rename_blocks<T>(
        &mut self,
        owner: Owner,
        param: &Param,
        edit: impl FnOnce(&mut Held, &Ground) -> Result<T>,
    ) -> Result<T> {
        self.change_blocks(owner, param, true, edit)
    }
    fn change_blocks<T>(
        &mut self,
        owner: Owner,
        param: &Param,
        silent: bool,
        edit: impl FnOnce(&mut Held, &Ground) -> Result<T>,
    ) -> Result<T> {
        ensure!(
            !matches!(owner, Owner::Clip(..)),
            "Automation clips lie in the lanes of a track, a bus or the project"
        );
        ensure!(*param != Param::Tempo, "The tempo has one free-form curve");
        let ground = self.ground(param);
        let before = match self.held(owner, param) {
            Some(h) => h.clone(),
            None => Held {
                param: param.clone(),
                under: auto::points(self, owner, param).unwrap_or_default(),
                blocks: vec![],
            },
        };
        let mut held = before.clone();
        let out = edit(&mut held, &ground)?;
        let relinked = edit::relinked(&before.blocks, &held.blocks);
        edit::follow(&mut held.blocks, &relinked);
        ensure!(
            held.blocks.is_empty() || held.valid(),
            "This does not fit into the lane"
        );
        if !silent || !relinked.is_empty() {
            let points = held.heard(&ground)?;
            auto::store_whole(self, owner, param, points)?;
        }
        self.put_held(owner, held);
        if !relinked.is_empty() {
            self.follow_links(&relinked)?;
        }
        Ok(out)
    }
    pub(super) fn put_held(&mut self, owner: Owner, held: Held) {
        self.with_shelf(owner, |f| {
            f.clips.retain(|h| h.param != held.param);
            if !held.blocks.is_empty() {
                f.clips.push(held);
            }
        });
    }
    /// Bring blocks elsewhere in line with those that they are linked with.
    fn follow_links(&mut self, all: &[edit::Relinked]) -> Result<()> {
        for owner in self.owners() {
            let mut lanes = self.shelf(owner).clips.clone();
            for held in &mut lanes {
                if edit::follow(&mut held.blocks, all) {
                    let points = held.heard(&self.ground(&held.param))?;
                    auto::store_whole(self, owner, &held.param, points)?;
                    self.put_held(owner, held.clone());
                }
            }
        }
        Ok(())
    }
    /// Points for a curve that somebody drew or played. Where a block lies they
    /// go into it, and the rest into the free-form curve. False if there is no
    /// block.
    pub(crate) fn absorb(&mut self, owner: Owner, param: &Param, points: &[Point]) -> Result<bool> {
        if self.held(owner, param).is_none() {
            return Ok(false);
        }
        let old = auto::points(self, owner, param).unwrap_or_default();
        if points.is_empty() {
            // Muted blocks alone make no curve, and stay.
            if !old.is_empty() {
                self.drop_blocks(owner, param);
            }
            return Ok(old.is_empty());
        }
        self.edit_blocks(owner, param, |h, g| {
            h.absorb(&old, points, g);
            Ok(())
        })?;
        Ok(true)
    }
    /// Store a curve that is being drawn or played over what there was in
    /// `from`, as is done again and again until the pointer lets go. Each time
    /// begins with the blocks as they were, so that repeats and linked ones do
    /// not take what was written a moment ago for something new.
    pub fn store_over(
        &mut self,
        from: &Self,
        owner: Owner,
        param: &Param,
        points: Vec<Point>,
    ) -> Result<()> {
        if let Some(held) = from.held(owner, param) {
            let mine: Vec<u32> = held.blocks.iter().map(|b| b.link).collect();
            for o in from.owners() {
                for h in &from.shelf(o).clips {
                    let linked = |b: &Block| b.link != 0 && mine.contains(&b.link);
                    if (o, &h.param) == (owner, param) || h.blocks.iter().any(linked) {
                        let was = auto::points(from, o, &h.param).unwrap_or_default();
                        auto::store_whole(self, o, &h.param, was)?;
                        self.put_held(o, h.clone());
                    }
                }
            }
        }
        auto::store(self, owner, param, points)
    }
    /// Other lanes with blocks that are linked with one in this lane.
    pub fn linked_lanes(&self, owner: Owner, param: &Param) -> Vec<(Owner, Param)> {
        let mine = self.blocks(owner, param).iter().map(|b| b.link);
        let mine: Vec<u32> = mine.filter(|l| *l != 0).collect();
        if mine.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for o in self.owners() {
            for h in &self.shelf(o).clips {
                let linked = h.blocks.iter().any(|b| mine.contains(&b.link));
                if linked && (o, &h.param) != (owner, param) {
                    out.push((o, h.param.clone()));
                }
            }
        }
        out
    }
    /// The lanes whose curve is another than in `from`, for playback.
    pub fn lanes_unlike(&self, from: &Self) -> Vec<(Owner, Param)> {
        let mut out: Vec<(Owner, Param)> = vec![];
        for s in [self, from] {
            for o in s.owners() {
                for h in &s.shelf(o).clips {
                    let known = out.iter().any(|x| x.0 == o && x.1 == h.param);
                    let points = |s: &Self| auto::points(s, o, &h.param);
                    if !known && points(self) != points(from) {
                        out.push((o, h.param.clone()));
                    }
                }
            }
        }
        out
    }
    /// Forget what a curve was made of. It stays as it is heard.
    pub fn drop_blocks(&mut self, owner: Owner, param: &Param) {
        if self.held(owner, param).is_some() {
            self.with_shelf(owner, |f| f.clips.retain(|h| h.param != *param));
        }
    }
    /// A number for blocks that are linked from now on.
    pub fn new_link(&self) -> u32 {
        let all = self.owners().into_iter();
        let all = all
            .flat_map(|o| &self.shelf(o).clips)
            .flat_map(|h| &h.blocks);
        all.map(|b| b.link).max().unwrap_or(0) + 1
    }
    /// How many blocks have the content of this one, itself included.
    pub fn links_of(&self, b: &Block) -> usize {
        if b.link == 0 {
            return 1;
        }
        let all = self.owners().into_iter();
        let all = all
            .flat_map(|o| &self.shelf(o).clips)
            .flat_map(|h| &h.blocks);
        all.filter(|x| x.link == b.link && x.points == b.points)
            .count()
    }
    /// Make every curve with blocks anew, as after a change of tempo.
    pub(crate) fn bake_all(&mut self, owners: &[Owner]) -> Result<()> {
        for &owner in owners {
            for held in self.shelf(owner).clips.clone() {
                let points = held.heard(&self.ground(&held.param))?;
                auto::store_whole(self, owner, &held.param, points)?;
            }
        }
        Ok(())
    }
}
impl Shelf {
    /// Something in it is news to builds without automation clips.
    pub(super) fn blocky(&self) -> bool {
        !self.clips.is_empty() || self.rows.iter().any(|r| r.blocks)
    }
}
