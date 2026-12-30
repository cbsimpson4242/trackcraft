// SPDX-License-Identifier: GPL-3.0-or-later
//! Points of an automation curve one at a time, for controllers. They are the
//! same edits that the pointer and the keys make, each a step to undo.
use super::*;
use auto::Point;

impl Studio {
    fn point_ready(&mut self) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        self.editable()?;
        self.release()
    }
    /// Add a point, or give the one at this moment another value.
    pub(in crate::studio) fn point_add(
        &mut self,
        (owner, param): &(Owner, Param),
        at: u64,
        value: f32,
    ) -> Result<()> {
        self.point_ready()?;
        self.strand_insert(*owner, param, at, Some(value))
    }
    /// Move a point. It stays between those beside it.
    pub(in crate::studio) fn point_move(
        &mut self,
        (owner, param): &(Owner, Param),
        i: usize,
        at: Option<u64>,
        value: Option<f32>,
    ) -> Result<()> {
        self.point_ready()?;
        let mut all: Vec<Point> = self.strand_points(*owner, param).into_owned();
        let low = i
            .checked_sub(1)
            .and_then(|i| all.get(i))
            .map_or(0, |p| p.at + 1);
        let high = all.get(i + 1).map_or(session::MAX_FRAMES, |p| p.at - 1);
        let p = all.get_mut(i).context("This point is gone")?;
        p.at = at.unwrap_or(p.at).clamp(low, high.max(low));
        p.value = value.unwrap_or(p.value).clamp(0., 1.);
        self.point_store("Move a point", *owner, param, all)
    }
    pub(in crate::studio) fn point_remove(
        &mut self,
        (owner, param): &(Owner, Param),
        i: usize,
    ) -> Result<()> {
        self.point_ready()?;
        let mut all: Vec<Point> = self.strand_points(*owner, param).into_owned();
        ensure!(i < all.len(), "This point is gone");
        all.remove(i);
        self.point_store("Delete a point", *owner, param, all)
    }
    fn point_store(
        &mut self,
        label: &str,
        owner: Owner,
        param: &Param,
        all: Vec<Point>,
    ) -> Result<()> {
        self.arrange.strands.drop_marks();
        self.arrange.strands.chosen.clear();
        self.strand_apply(label, None, vec![(owner, param.clone(), all)])?;
        Ok(())
    }
}
