// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be done to automation clips. Every one of these is made of `put`,
//! `clear` and `part`, so that blocks never come to lie on each other.
use super::{
    bake::{slice, splice, Rule},
    *,
};
use crate::session::lanes::rest;

/// A block by its lane and first frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub owner: Owner,
    pub param: Param,
    pub at: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Linked content that is another now.
pub(super) struct Relinked {
    link: u32,
    old: Vec<Vec<Point>>,
    new: Vec<Point>,
}
/// Which linked blocks of a lane have other content than before. If several of
/// one group were changed, the last one counts.
pub(super) fn relinked(before: &[Block], after: &[Block]) -> Vec<Relinked> {
    let mut out: Vec<Relinked> = vec![];
    for b in after.iter().filter(|b| b.link != 0) {
        let mut had = before.iter().filter(|x| x.link == b.link).peekable();
        if had.peek().is_none() || had.clone().any(|x| x.points == b.points) {
            continue;
        }
        match out.iter_mut().find(|r| r.link == b.link) {
            Some(r) => {
                let last = std::mem::replace(&mut r.new, b.points.clone());
                r.old.push(last);
            }
            None => out.push(Relinked {
                link: b.link,
                old: had.take(1).map(|x| x.points.clone()).collect(),
                new: b.points.clone(),
            }),
        }
    }
    out
}
pub(super) fn follow(blocks: &mut [Block], all: &[Relinked]) -> bool {
    let mut any = false;
    for b in blocks.iter_mut().filter(|b| b.link != 0) {
        let new = all
            .iter()
            .find(|r| r.link == b.link && r.old.contains(&b.points));
        if let Some(r) = new.filter(|r| r.new != b.points) {
            b.points = r.new.clone();
            any = true;
        }
    }
    any
}

impl Block {
    /// A block with what a curve does between two frames, the second one not
    /// included.
    pub fn of(points: &[Point], (from, to): (u64, u64), map: &[Section]) -> Option<Self> {
        let rule = Rule::new(map, from);
        let mut inner = slice(points, (from, to.checked_sub(1)?.max(from)));
        if inner.is_empty() {
            return None;
        }
        for p in &mut inner {
            p.at = (ROOM as f64 + rule.unit(p.at)) as u64;
        }
        Some(Self {
            at: from,
            len: to - from,
            name: String::new(),
            color: 0,
            muted: false,
            offset: ROOM,
            pace: EVEN,
            cycle: None,
            link: 0,
            turn: 0,
            points: inner,
        })
    }
    fn speed_of(&self) -> f64 {
        self.pace as f64 / EVEN as f64
    }
    /// The content that would begin at a frame inside of it.
    fn place(&self, map: &[Section], frame: u64) -> u64 {
        self.place_in(map, frame).0
    }
    /// The same with the round that it is in.
    fn place_in(&self, map: &[Section], frame: u64) -> (u64, u32) {
        let rule = Rule::new(map, self.at);
        let rounds = self.rounds(&rule);
        let here = rounds.iter().rev().find(|r| r.from <= frame);
        let here = here.or(rounds.first());
        // A round may begin within a frame, which is in it as a whole.
        let whole = |r: &super::bake::Round| r.place(&rule, frame).max(r.content as u64);
        let number = here.map_or(self.turn, |r| r.number);
        (here.map_or(self.offset, whole), number)
    }
    /// The content between its edges as if it did not repeat.
    pub fn window(&self, map: &[Section]) -> (u64, u64) {
        let units = Rule::new(map, self.at).unit(self.end()) * self.speed_of();
        (self.offset, self.offset + units.round().max(1.) as u64)
    }
    /// The same content from one frame to another, both inside of it.
    pub fn part(&self, map: &[Section], (from, to): (u64, u64)) -> Self {
        let mut out = self.clone();
        out.move_edge(map, from);
        out.len = to - from;
        out
    }
    /// Another first frame for content that stays where it is.
    fn move_edge(&mut self, map: &[Section], from: u64) {
        let here = match from >= self.at {
            true => {
                let (place, number) = self.place_in(map, from);
                self.turn = number;
                place as f64
            }
            false => self.offset as f64 + Rule::new(map, self.at).unit(from) * self.speed_of(),
        };
        let lead = Rule::new(map, from).unit(from) * self.speed_of();
        self.offset = (here - lead).round().max(0.) as u64;
        self.at = from;
    }
    /// As it is from another frame on, over as many beats.
    pub fn moved(&self, map: &[Section], at: u64) -> Self {
        let long = Rule::new(map, self.at).unit(self.end());
        let end = Rule::new(map, at).frame(long);
        Self {
            at,
            len: end.saturating_sub(at).max(1),
            ..self.clone()
        }
    }
    /// Its place in the loop, for content that has one.
    fn settle_offset(&mut self) {
        if let Some((a, b)) = self.cycle.filter(|c| self.offset >= c.1) {
            self.offset = a + (self.offset - a) % (b - a);
        }
    }
}

impl Held {
    /// Take the blocks out of a stretch, the end not included. Those that reach
    /// over its edges are cut there.
    pub fn clear(&mut self, (from, to): (u64, u64), map: &[Section]) {
        let old = std::mem::take(&mut self.blocks);
        for b in old {
            if b.end() <= from || b.at >= to {
                self.blocks.push(b);
                continue;
            }
            if b.at < from {
                self.blocks.push(b.part(map, (b.at, from)));
            }
            if b.end() > to {
                self.blocks.push(b.part(map, (to, b.end())));
            }
        }
    }
    /// Put a block down in the place of what is there. Returns where it is in
    /// the list.
    pub fn put(&mut self, b: Block, map: &[Section]) -> usize {
        self.clear((b.at, b.end()), map);
        let i = self.blocks.partition_point(|x| x.at < b.at);
        self.blocks.insert(i, b);
        i
    }
    /// Leave nothing of its own in a stretch of the free-form curve.
    pub(super) fn vacate(&mut self, (from, to): (u64, u64), ground: &Ground) {
        if self.under.is_empty() {
            return;
        }
        let inside = |p: &Point| (from..to).contains(&p.at);
        // What a relative curve does before and after its points goes on.
        let rests = |p: Option<&Point>| match (ground.neutral, p) {
            (Some(v), Some(p)) => p.value == v && !p.dice.some(),
            _ => true,
        };
        let ends = rests(self.under.first()) && rests(self.under.last());
        if ends && self.blocks.is_empty() && self.under.iter().all(inside) {
            self.under.clear();
            return;
        }
        match ground.neutral {
            None => self.under = rest(&self.under, (from, to - 1)),
            Some(v) => {
                let flat = vec![
                    Point::new(from, v, Shape::Linear),
                    Point::new((to - 1).max(from + 1), v, Shape::Linear),
                ];
                let flat = if to - from > 1 {
                    flat
                } else {
                    flat[..1].to_vec()
                };
                splice(&mut self.under, (from, to), flat);
            }
        }
    }
    fn get(&mut self, at: u64) -> Result<(usize, &mut Block)> {
        let i = self.at(at).context("Select an automation clip first")?;
        Ok((i, &mut self.blocks[i]))
    }
    /// Move one edge. It stops at the blocks on either side. Returns where the
    /// block begins now.
    pub fn trim(&mut self, at: u64, side: Side, to: u64, map: &[Section]) -> Result<u64> {
        let (i, b) = self.get(at)?;
        let (from, end) = (b.at, b.end());
        match side {
            Side::Left => {
                let low = i.checked_sub(1).map_or(0, |j| self.blocks[j].end());
                self.blocks[i].move_edge(map, to.clamp(low, end - 1));
                let b = &mut self.blocks[i];
                b.len = end - b.at;
                b.settle_offset();
            }
            Side::Right => {
                let high = self.blocks.get(i + 1).map_or(MAX_FRAMES, |b| b.at);
                self.blocks[i].len = to.clamp(from + 1, high) - from;
            }
        }
        Ok(self.blocks[i].at)
    }
    /// Move the content between the edges, by parts of a quarter note on the
    /// timeline. To the right it begins earlier.
    pub fn slide(&mut self, at: u64, by: i64) -> Result<()> {
        let (_, b) = self.get(at)?;
        let by = (by as f64 * b.speed_of()).round();
        let mut to = b.offset as f64 - by;
        if let Some((a, z)) = b.cycle.filter(|c| b.offset >= c.0) {
            to = a as f64 + (to - a as f64).rem_euclid((z - a) as f64);
        }
        ensure!(
            (0. ..=(ROOM * 1024) as f64).contains(&to),
            "Its content cannot be slid any further"
        );
        b.offset = to as u64;
        Ok(())
    }
    /// Another length with the same content: slower or faster.
    pub fn stretch(&mut self, at: u64, len: u64, map: &[Section]) -> Result<()> {
        let i = self.at(at).context("Select an automation clip first")?;
        let high = self.blocks.get(i + 1).map_or(MAX_FRAMES, |b| b.at);
        let b = &mut self.blocks[i];
        ensure!(
            len > 0 && b.at + len <= high,
            "There is no room for it before the next automation clip"
        );
        let rule = Rule::new(map, b.at);
        let (old, new) = (rule.unit(b.end()).max(1.), rule.unit(b.at + len).max(1.));
        let pace = (b.pace as f64 * old / new).round();
        ensure!(
            (PACES.0 as f64..=PACES.1 as f64).contains(&pace),
            "It cannot be any faster or slower"
        );
        (b.pace, b.len) = (pace as u64, len);
        Ok(())
    }
    /// Repeat what lies between the edges now once the block is made longer, or
    /// stop that.
    pub fn cycle(&mut self, at: u64, map: &[Section]) -> Result<bool> {
        let (_, b) = self.get(at)?;
        b.cycle = match b.cycle {
            Some(_) => None,
            None => {
                let (from, to) = b.window(map);
                ensure!(to - from >= LEAST, "This is too short to repeat");
                Some((from, to))
            }
        };
        Ok(b.cycle.is_some())
    }
    /// Make it longer by one more round, or shorter by the last one.
    pub fn again(&mut self, at: u64, d: i32, map: &[Section]) -> Result<()> {
        if self.get(at)?.1.cycle.is_none() {
            ensure!(d > 0, "This automation clip does not repeat");
            self.cycle(at, map)?;
        }
        let i = self.at(at).context("Select an automation clip first")?;
        let high = self.blocks.get(i + 1).map_or(MAX_FRAMES, |b| b.at);
        let b = &mut self.blocks[i];
        let (a, z) = b.cycle.unwrap_or_default();
        let rule = Rule::new(map, b.at);
        let round = (z - a) as f64 / b.speed_of();
        let end = rule.frame(rule.unit(b.end()) + round * f64::from(d.signum()));
        ensure!(end > b.at && end < b.end() || d > 0, "One round is left");
        ensure!(
            end <= high,
            "There is no room for it before the next automation clip"
        );
        b.len = end - b.at;
        Ok(())
    }
    /// Turn what is between the edges around, or what is repeated.
    pub fn reverse(&mut self, at: u64, map: &[Section]) -> Result<()> {
        let (_, b) = self.get(at)?;
        if b.cycle.is_some_and(|c| b.offset < c.0) {
            // What comes ahead of the loop is behind it from now on, so all of
            // it is written out.
            b.points = Block::of(&b.heard(map), (b.at, b.end()), map)
                .context("This automation clip is empty")?
                .points;
            (b.offset, b.pace, b.cycle, b.turn) = (ROOM, EVEN, None, 0);
        }
        let rule = Rule::new(map, b.at);
        let frame = (rule.unit(b.at + 1) - rule.unit(b.at)) * b.speed_of();
        let frame = frame.round().max(1.) as u64;
        let last = b.place(map, b.end() - 1);
        let (low, high) = match b.cycle {
            Some((a, z)) => (a, z - 1),
            None => (b.offset, last.max(b.offset)),
        };
        let part = slice(&b.points, (low, high));
        let mut out = auto::turned(&part, |at| low + high - at);
        // A held value ends a frame after its point, not a part of one.
        for i in 1..out.len() {
            if out[i].at == out[i - 1].at + 1 {
                let next = out.get(i + 1).map_or(high, |p| p.at - 1);
                out[i].at = (out[i - 1].at + frame).min(next).max(out[i].at);
            }
        }
        b.offset = match b.cycle {
            // Less than a frame at the end of a round is none of it.
            Some(_) if last < low + frame - 1 => low,
            Some(_) => low + high - last,
            None => low,
        };
        b.points = out;
        b.link = 0;
        Ok(())
    }
}

/// Edits that change nothing that is heard.
impl Session {
    /// Turn a stretch of a lane into a block. Returns where it begins.
    pub fn make_block(
        &mut self,
        owner: Owner,
        param: &Param,
        (from, to): (u64, u64),
    ) -> Result<Place> {
        ensure!(from < to, "Mark some time first");
        if let Some(why) = auto::fixed(self, owner, param) {
            anyhow::bail!(why);
        }
        let mut points = auto::points(self, owner, param).unwrap_or_default();
        let empty = points.is_empty();
        if empty {
            let v = auto::read(self, owner, param).unwrap_or(0.5);
            points.push(Point::new(from, v, Shape::Linear));
        }
        let make = |h: &mut Held, g: &Ground| -> Result<()> {
            let b = Block::of(&points, (from, to), &g.map).context("There is no curve here")?;
            h.vacate((from, to), g);
            h.put(b, &g.map);
            Ok(())
        };
        match empty {
            true => self.edit_blocks(owner, param, make)?,
            false => self.rename_blocks(owner, param, make)?,
        }
        self.with_shelf(owner, |f| {
            if let Some(i) = f.at(param) {
                f.rows[i].blocks = true;
            }
        });
        Ok(Place {
            owner,
            param: param.clone(),
            at: from,
        })
    }
    /// Turn blocks into free-form points, all of them or those between two
    /// frames.
    pub fn dissolve(
        &mut self,
        owner: Owner,
        param: &Param,
        which: impl Fn(&Block) -> bool,
    ) -> Result<usize> {
        let heard = auto::points(self, owner, param).unwrap_or_default();
        self.rename_blocks(owner, param, |h, g| {
            let (gone, left): (Vec<_>, Vec<_>) = h.blocks.drain(..).partition(|b| which(b));
            ensure!(!gone.is_empty(), "There is no automation clip here");
            h.blocks = left;
            if h.blocks.is_empty() {
                return Ok(gone.len());
            }
            if h.under.is_empty() {
                h.under = heard.clone();
                for (from, to) in h.blocks.iter().map(|b| (b.at, b.end())).collect::<Vec<_>>() {
                    h.vacate((from, to), g);
                }
            } else {
                for b in gone.iter().filter(|b| !b.muted) {
                    splice(&mut h.under, (b.at, b.end()), b.heard(&g.map));
                }
            }
            Ok(gone.len())
        })
    }
    /// Cut a block in two at a frame inside of it.
    pub fn split_block(&mut self, at: &Place, frame: u64) -> Result<Place> {
        self.rename_blocks(at.owner, &at.param, |h, g| {
            let (i, b) = h.get(at.at)?;
            ensure!(
                b.at < frame && frame < b.end(),
                "The playhead is not inside of it"
            );
            let parts = [(b.at, frame), (frame, b.end())].map(|span| b.part(&g.map, span));
            h.blocks.splice(i..=i, parts);
            Ok(())
        })?;
        Ok(Place {
            at: frame,
            ..at.clone()
        })
    }
    /// Make one block of several in a row, with what is heard between them.
    pub fn join_blocks(&mut self, owner: Owner, param: &Param, all: &[u64]) -> Result<Place> {
        let heard = auto::points(self, owner, param).unwrap_or_default();
        let at = self.rename_blocks(owner, param, |h, g| {
            let picked = |b: &&Block| all.contains(&b.at);
            let mine: Vec<_> = h.blocks.iter().filter(picked).cloned().collect();
            ensure!(
                mine.len() > 1,
                "Select automation clips of one lane to join"
            );
            let (first, last) = (&mine[0], &mine[mine.len() - 1]);
            let span = (first.at, last.end());
            let one = Block::of(&heard, span, &g.map).context("There is no curve here")?;
            h.put(
                Block {
                    name: first.name.clone(),
                    color: first.color,
                    ..one
                },
                &g.map,
            );
            Ok(span.0)
        })?;
        Ok(Place {
            owner,
            param: param.clone(),
            at,
        })
    }
    /// Give blocks content of their own again.
    pub fn unlink_blocks(&mut self, all: &[Place]) -> Result<usize> {
        self.each_block(all, true, |b| {
            let linked = b.link != 0;
            b.link = 0;
            linked
        })
    }
    /// Change blocks one by one in ways that keep their places. `silent` if
    /// nothing of that is heard. Returns how many said that they changed.
    pub fn each_block(
        &mut self,
        all: &[Place],
        silent: bool,
        mut f: impl FnMut(&mut Block) -> bool,
    ) -> Result<usize> {
        let mut n = 0;
        for p in all {
            let mut one = |h: &mut Held, _: &Ground| {
                n += usize::from(f(h.get(p.at)?.1));
                Ok(())
            };
            match silent {
                true => self.rename_blocks(p.owner, &p.param, &mut one)?,
                false => self.edit_blocks(p.owner, &p.param, &mut one)?,
            }
        }
        Ok(n)
    }
    /// Take blocks away. What is below them is heard.
    pub fn delete_blocks(&mut self, all: &[Place]) -> Result<()> {
        for p in all {
            self.edit_blocks(p.owner, &p.param, |h, _| {
                let i = h.get(p.at)?.0;
                h.blocks.remove(i);
                Ok(())
            })?;
        }
        Ok(())
    }
    /// Put a block down that is not in the project yet. Linked, it is so with
    /// one that has the same content, if there is any.
    pub fn lay_block(&mut self, to: &Place, mut b: Block, linked: bool) -> Result<()> {
        if let Some(why) = auto::fixed(self, to.owner, &to.param) {
            anyhow::bail!(why);
        }
        let was = std::mem::take(&mut b.link);
        if linked {
            let all = self.owners().into_iter().flat_map(|owner| {
                let all = self.shelf(owner).clips.iter();
                all.flat_map(move |h| h.blocks.iter().map(move |x| (owner, &h.param, x)))
            });
            let mut same = all.filter(|(_, _, x)| x.points == b.points);
            let same = same.find(|(_, _, x)| was == 0 || x.link == was);
            let found = same.map(|(owner, param, x)| {
                let at = x.at;
                let param = param.clone();
                (Place { owner, param, at }, x.link)
            });
            if let Some((place, link)) = found {
                b.link = if link == 0 { self.new_link() } else { link };
                let link = b.link;
                self.each_block(&[place], true, |x| {
                    std::mem::replace(&mut x.link, link) != link
                })?;
            }
        }
        self.edit_blocks(to.owner, &to.param, |h, g| {
            let b = b.moved(&g.map, to.at);
            ensure!(b.end() <= MAX_FRAMES, "Timeline limit reached");
            h.put(b, &g.map);
            Ok(())
        })
    }
    /// Move blocks to other times and lanes, or leave copies there, which can be
    /// linked. All of them are taken up before one is put down. `to` says where
    /// each one goes.
    pub fn place_blocks(
        &mut self,
        all: &[Place],
        copy: Option<bool>,
        to: impl Fn(&Place) -> Option<Place>,
    ) -> Result<Vec<Place>> {
        let mut held = vec![];
        for p in all {
            let to = to(p).context("There is no lane for it there")?;
            if let Some(why) = auto::fixed(self, to.owner, &to.param) {
                anyhow::bail!(why);
            }
            let h = self.held(p.owner, &p.param);
            let i = h.and_then(|h| h.at(p.at));
            let i = i.context("Select an automation clip first")?;
            held.push((to, self.blocks(p.owner, &p.param)[i].clone()));
        }
        match copy {
            None => self.delete_blocks(all)?,
            Some(false) => held.iter_mut().for_each(|(_, b)| b.link = 0),
            Some(true) => {
                for (p, (_, b)) in all.iter().zip(&mut held) {
                    if b.link == 0 {
                        b.link = self.new_link();
                        let link = b.link;
                        self.each_block(std::slice::from_ref(p), true, |b| {
                            b.link = link;
                            true
                        })?;
                    }
                }
            }
        }
        let mut out = vec![];
        for (to, b) in held {
            self.edit_blocks(to.owner, &to.param, |h, g| {
                let b = b.moved(&g.map, to.at);
                ensure!(b.end() <= MAX_FRAMES, "Timeline limit reached");
                h.put(b, &g.map);
                Ok(())
            })?;
            out.push(to);
        }
        Ok(out)
    }
}
