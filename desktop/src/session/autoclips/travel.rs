// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips where time itself is moved: another tempo, time put in or
//! taken out, and curves that go along with clips or are copied with a range.
//! A block goes as far as it lies in such a stretch, and is cut at its ends.
use super::*;

/// What becomes of time.
#[derive(Clone, Copy, Debug)]
pub enum Shift {
    /// Taken out between two frames.
    Out(u64, u64),
    /// So many frames put in.
    In(u64, u64),
}
/// The blocks of a lane over a stretch, counted from its first frame, and the
/// free-form curve there.
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub param: Param,
    pub blocks: Vec<Block>,
    /// None if the lane has no curve apart from its blocks.
    pub under: Option<Vec<Point>>,
}

impl Lot {
    /// A stretch of curve without blocks.
    pub(in crate::session) fn bare(param: &Param, points: &[Point]) -> Self {
        Self {
            param: param.clone(),
            blocks: vec![],
            under: Some(points.to_vec()),
        }
    }
    pub(in crate::session) fn carry(&mut self, to: &dyn Fn(u64) -> u64) {
        for p in self.under.iter_mut().flatten() {
            p.at = to(p.at);
        }
        self.under.iter_mut().for_each(auto::keep_last);
        for b in &mut self.blocks {
            let end = to(b.end());
            b.at = to(b.at);
            b.len = end.saturating_sub(b.at);
        }
        self.blocks.retain(|b| b.len > 0);
    }
    /// Its first so many frames.
    pub(in crate::session) fn first(&mut self, frames: u64) {
        for all in self.under.iter_mut() {
            *all = auto::within(all, (0, frames.max(1) - 1));
        }
        self.blocks.retain(|b| b.at < frames);
        for b in &mut self.blocks {
            b.len = b.len.min(frames - b.at);
        }
    }
}
impl Held {
    /// Everything to other frames, which never change their order.
    pub(in crate::session) fn carry(&mut self, to: &dyn Fn(u64) -> u64) {
        self.under.iter_mut().for_each(|p| p.at = to(p.at));
        self.under.dedup_by_key(|p| p.at);
        self.under.retain(|p| p.at <= MAX_FRAMES);
        for b in &mut self.blocks {
            let end = to(b.end());
            b.at = to(b.at);
            b.len = end.saturating_sub(b.at);
        }
        self.blocks.retain(|b| b.len > 0 && b.end() <= MAX_FRAMES);
    }
    pub(super) fn shift(&mut self, shift: Shift, map: &[Section]) {
        match shift {
            Shift::Out(a, b) => {
                self.clear((a, b), map);
                let late = self.blocks.iter_mut().filter(|x| x.at >= b);
                late.for_each(|x| x.at -= b - a);
            }
            Shift::In(at, len) => {
                let over = self.over(at).filter(|i| self.blocks[*i].at < at);
                if let Some(i) = over {
                    let b = &self.blocks[i];
                    let parts = [(b.at, at), (at, b.end())].map(|span| b.part(map, span));
                    self.blocks.splice(i..=i, parts);
                }
                let late = self.blocks.iter_mut().filter(|x| x.at >= at);
                late.for_each(|x| x.at += len);
                self.blocks.retain(|x| x.end() <= MAX_FRAMES);
            }
        }
    }
    /// What lies between two frames, the end not included.
    pub(in crate::session) fn lot(&self, (from, to): (u64, u64), map: &[Section]) -> Lot {
        let inside = self.blocks.iter().filter(|b| b.at < to && b.end() > from);
        let blocks = inside.map(|b| {
            let mut b = b.part(map, (b.at.max(from), b.end().min(to)));
            b.at -= from;
            b
        });
        Lot {
            param: self.param.clone(),
            blocks: blocks.collect(),
            under: (!self.under.is_empty()).then(|| {
                let mut all = bake::slice(&self.under, (from, to - 1));
                all.iter_mut().for_each(|p| p.at -= from);
                all
            }),
        }
    }
}
impl Session {
    /// The same time in the blocks of a lane as in its curve, which `change`
    /// knows how to do. Its own curve is made anew, unless there is a tempo map
    /// still to come: then the caller does that.
    pub(in crate::session) fn shift_blocks(
        &mut self,
        owner: Owner,
        shift: Shift,
        change: &dyn Fn(Vec<Point>) -> Vec<Point>,
    ) -> Result<()> {
        for held in self.shelf(owner).clips.clone() {
            let param = held.param.clone();
            self.edit_blocks(owner, &param, |h, g| {
                h.under = change(std::mem::take(&mut h.under));
                h.shift(shift, &g.map);
                Ok(())
            })?;
        }
        Ok(())
    }
    /// Blocks of all lanes of an owner over a stretch.
    pub(in crate::session) fn lots(&self, owner: Owner, span: (u64, u64)) -> Vec<Lot> {
        let map = self.sections();
        let all = self.shelf(owner).clips.iter();
        let all = all.map(|h| h.lot(span, &map));
        all.filter(|l| !l.blocks.is_empty()).collect()
    }
    /// Take blocks out of a stretch, with nothing of their own left there.
    pub(in crate::session) fn lift_lot(
        &mut self,
        owner: Owner,
        param: &Param,
        (from, to): (u64, u64),
    ) -> Result<()> {
        self.edit_blocks(owner, param, |h, g| {
            h.clear((from, to), &g.map);
            if !h.under.is_empty() {
                h.under = lanes::rest(&h.under, (from, to - 1));
            }
            Ok(())
        })
    }
    /// Lay a stretch down somewhere, in the place of what is there. `points` is
    /// what is heard of it, for a lane without blocks to come.
    pub(in crate::session) fn lay_lot(
        &mut self,
        owner: Owner,
        lot: &Lot,
        (at, len): (u64, u64),
    ) -> Result<()> {
        if auto::info(self, owner, &lot.param).is_none() {
            return Ok(());
        }
        let foreign = |s: &Self, b: &Block| {
            let all = s.owners().into_iter();
            let all = all.flat_map(|o| &s.shelf(o).clips).flat_map(|h| &h.blocks);
            let mut same = all.filter(|x| b.link != 0 && x.link == b.link);
            same.any(|x| x.points != b.points)
        };
        let mut blocks = lot.blocks.clone();
        // Numbers from another project may mean something else in this one.
        for i in 0..blocks.len() {
            let old = blocks[i].clone();
            if foreign(self, &old) {
                let most = blocks.iter().map(|b| b.link).max().unwrap_or(0);
                let link = self.new_link().max(most + 1);
                let same = |b: &&mut Block| b.link == old.link && b.points == old.points;
                blocks.iter_mut().filter(same).for_each(|b| b.link = link);
            }
        }
        self.edit_blocks(owner, &lot.param, |h, g| {
            h.clear((at, at + len), &g.map);
            if let Some(under) = &lot.under {
                let mut inner = under.clone();
                inner.iter_mut().for_each(|p| p.at += at);
                match h.under.is_empty() {
                    true => h.under = inner,
                    false => bake::splice(&mut h.under, (at, at + len), inner),
                }
            }
            for mut b in blocks {
                b.at += at;
                b.len = b.len.min(MAX_FRAMES.saturating_sub(b.at));
                if b.len > 0 {
                    h.put(b, &g.map);
                }
            }
            Ok(())
        })
    }
}
