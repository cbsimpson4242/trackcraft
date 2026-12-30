// SPDX-License-Identifier: GPL-3.0-or-later
//! Several fingers on the graph of a device, each with a point of its own. The
//! pointer moves one at a time, in `studio/device.rs`.
use super::*;

/// A point that a finger holds: where both were at first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::studio) struct Point {
    start: Handle,
    from: (f32, f32),
    /// Ways it has moved far enough. While curves are written the others keep
    /// theirs.
    ways: [bool; 2],
}

impl Studio {
    pub(in crate::studio) fn point_take(&mut self, i: usize, at: (f32, f32)) -> Result<Point> {
        self.device_ready(true)?;
        self.device_choose(i);
        let start = self.viewer.shown.first().and_then(|s| s.handles.get(i));
        Ok(Point {
            start: *start.context("Nothing to move here")?,
            from: at,
            ways: [false; 2],
        })
    }
    pub(in crate::studio) fn finger_point_move(&mut self, p: &mut Point, (x, y): (f32, f32)) -> Result<()> {
        let (Some(a), Some(b)) = (self.under(p.from.0, p.from.1), self.under(x, y)) else {
            return Ok(());
        };
        let shown = self.viewer.shown.first().map(|s| &s.picture);
        let to = match shown {
            Some(Picture::Levels { .. }) => p.start.x + b.0 - a.0,
            _ => p.start.x * b.0 / a.0,
        };
        let up = p.start.y + (b.1 - a.1);
        p.ways[0] |= (x - p.from.0).abs() >= 4.;
        p.ways[1] |= (y - p.from.1).abs() >= 4.;
        let ways = if self.armed() { p.ways } else { [true; 2] };
        let to = (ways[0].then_some(to), ways[1].then_some(up));
        self.device_place(&p.start, to, 0., Hold::Drag)
    }
    /// The last finger has lifted: all that they did is one step.
    pub(in crate::studio) fn points_done(&mut self, base: Revision) -> Result<()> {
        if self.envelope_writing() {
            self.let_go();
            return Ok(());
        }
        let (place, way) = (self.sound_place(), self.sound_way());
        if sound_of(&base.session, place, way) != sound_of(&self.now.session, place, way) {
            self.commit(base);
            return self.rebuild();
        }
        Ok(())
    }
}
