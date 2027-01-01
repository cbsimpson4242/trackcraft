// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn in every window, and pressing it, for the tree in `model.rs`.
//! A child of `windows.rs`, as only that knows where the panes are.
use super::*;

/// A window: where it is on the screen, how much larger than one the interface
/// is drawn in it, and how many panes there are.
pub(in crate::studio) struct Seen {
    pub area: [i32; 4],
    pub scale: f32,
    pub panes: usize,
}

impl Studio {
    /// Window and pane with the keys. What is dragged is not looked at.
    pub(in crate::studio) fn shown_seat(&self) -> (usize, usize) {
        let w = self.windows.focus.min(self.windows.list.len() - 1);
        (w, self.windows.list[w].pane)
    }
    /// The pane of a window that had the keys last.
    pub(in crate::studio) fn shown_front(&self, w: usize) -> usize {
        self.windows.list[w].pane
    }
    pub(in crate::studio) fn shown_at(&self) -> (usize, usize) {
        self.windows.here()
    }
    pub(in crate::studio) fn shown_window(&self, w: usize) -> Option<Seen> {
        let win = self.windows.list.get(w).filter(|w| !w.hidden)?;
        let scale = self.scale_of(w);
        let (width, height) = (win.size.0 * scale, win.size.1 * scale);
        let (x, y) = win.place.as_ref().map_or((0, 0), |p| (p.x, p.y));
        Some(Seen {
            area: [x, y, width.round() as i32, height.round() as i32],
            scale,
            panes: win.panes.len(),
        })
    }
    pub(in crate::studio) fn shown_sit(&mut self, (w, p): (usize, usize)) {
        self.sit(w, p);
        if self.curve_ready() {
            self.curve_refresh();
        }
    }
    /// What can be pressed in a pane, whose view is in its place afterwards.
    pub(in crate::studio) fn shown_hits(&mut self, w: usize, p: usize) -> Vec<Hit> {
        let hits = self.pane_hits(w, p);
        // The curves of the page are those of the pane that was drawn last.
        if self.curve_ready() {
            self.curve_refresh();
        }
        hits
    }
    /// What can be pressed around and above the panes.
    pub(in crate::studio) fn shown_over(&self, w: usize) -> Vec<Hit> {
        self.windows.list[w].over.clone()
    }
    /// Whether a pane shows a page, below the arrangement or alone.
    pub(in crate::studio) fn shown_page(&self, w: usize, p: usize) -> bool {
        let pane = &self.windows.list[w].panes[p];
        !pane.rect.folded && pane.show != Show::Upper && !self.layout.mixing()
    }
    pub(in crate::studio) fn shown_high(&self, w: usize) -> f32 {
        self.windows.list[w].size.1
    }
    /// What is written in a window, as far as it can be seen.
    pub(in crate::studio) fn shown_words(&self, w: usize) -> Vec<crate::paint::words::Word> {
        self.windows.list[w].words.words()
    }
    /// The keys go to a pane, as with a click into it.
    pub(in crate::studio) fn shown_enter(&mut self, (w, p): (usize, usize)) {
        if w < self.windows.list.len() && p < self.windows.list[w].panes.len() {
            self.windows.focus = w;
            self.windows.list[w].pane = p;
            self.settle_down();
        }
    }
    pub(in crate::studio) fn shown_settle(&mut self) {
        self.windows_settle();
        self.settle_down();
    }
    /// Where a spot can be pressed, unless something else lies over it.
    pub(in crate::studio) fn shown_middle(
        &mut self,
        (w, p): (usize, usize),
        a: Action,
    ) -> Option<(f32, f32)> {
        let is = |h: &Hit| h.action == a;
        let over = self.shown_over(w);
        let inside = self.pane_hits(w, p);
        let part = match over.iter().any(is) {
            true => over,
            false => inside,
        };
        let i = part.iter().rposition(is)?;
        let h = part[i];
        // The middle, or another place that is free.
        let free = |(x, y): &(f32, f32)| {
            let within = |o: &Hit| *x >= o.x && *x < o.x + o.w && *y >= o.y && *y < o.y + o.h;
            !part[i + 1..].iter().any(within)
        };
        let at = [0.5, 0.2, 0.8, 0.05, 0.95];
        let mut all = at
            .iter()
            .flat_map(|x| at.iter().map(move |y| (h.x + h.w * x, h.y + h.h * y)));
        all.find(free)
    }
}
