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
