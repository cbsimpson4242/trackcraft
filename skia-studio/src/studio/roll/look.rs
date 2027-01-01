// SPDX-License-Identifier: GPL-3.0-or-later
//! What the piano roll shows: taken, put back, and set to a part of the time.
use super::*;

/// Time and keys in view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub start: f64,
    pub span: f64,
    middle: f32,
    row: f32,
}
impl Roll {
    /// Go up or down to the nearest of the chosen notes, or of those in the
    /// active clip, unless one of them is in view.
    pub(in crate::studio) fn bring(&mut self, own: bool, area: Area) {
        let top = self.frame(area).top as f32;
        let low = top - (area.h / self.row).floor();
        let beside = |r: f32| (r + 1. - top).max(low - r).max(0.);
        let layer = self.deck.own;
        let all = self.notes.iter().zip(&self.picked);
        let near = all
            .filter(|(n, p)| if own { n.ops.layer == layer } else { **p })
            .map(|(n, _)| self.rows.row(n.key.into()) as f32)
            .min_by(|a, b| beside(*a).total_cmp(&beside(*b)));
        if let Some(r) = near.filter(|r| beside(*r) > 0.) {
            self.middle = r + 0.5;
            self.settle_rows(area);
        }
    }
    pub(in crate::studio) fn look_now(&self) -> Look {
        Look {
            start: self.start,
            span: self.span,
            middle: self.middle,
            row: self.row,
        }
    }
    pub(in crate::studio) fn look_back(&mut self, l: Look, area: Area) {
        (self.start, self.span) = (l.start, l.span);
        (self.middle, self.row) = (l.middle, l.row.clamp(ROWS.0, ROWS.1));
        self.follow = false;
        self.clamp();
        self.settle_rows(area);
    }
    /// So much time, with the tick `at` at a share of the width.
    pub(in crate::studio) fn look_around(&mut self, span: f64, at: f64, share: f64) {
        self.span = span.clamp(MIN_SPAN, self.longest());
        self.start = at - share * self.span;
        self.follow = false;
        self.clamp();
    }
    /// Time between two ticks fills the view. The keys stay.
    pub(in crate::studio) fn show_time(&mut self, from: f64, to: f64) {
        self.look_around((to - from) * 1.05, (from + to) / 2., 0.5);
    }
}
