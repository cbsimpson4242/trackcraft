// SPDX-License-Identifier: GPL-3.0-or-later
//! What is on show goes on while a finger drags something to its edge. A mouse
//! can leave the view for that, but a screen often ends where the view does.
use super::{views::View, *};
use roll::Area;

/// So near to an edge it begins, in millimetres.
const RIM: f32 = 7.;
/// Millimetres of the view that go by in a second at the very edge.
const PACE: f32 = 110.;
/// The finger has to come from so much further inside.
const CAME: f32 = 4.;

impl Studio {
    /// The part of the window that scrolls below a finger.
    fn edge_view(&self) -> Option<(View, Area)> {
        let l = self.touch.lone.as_ref()?;
        let s = self.touch_spot(l.id)?;
        let area = |h: Hit| Area {
            x: h.x,
            y: h.y,
            w: h.w,
            h: h.h,
        };
        match s.what {
            What::Tool(View::Lanes) => Some((View::Lanes, area(self.field().or(self.ruler())?))),
            What::Tool(View::Notes) => Some((View::Notes, self.roll_grid())),
            What::Tool(View::Audio) => Some((View::Audio, self.wave_area())),
            _ => None,
        }
    }
    pub(super) fn touch_edges(&mut self) {
        let gone = self.touch.now.saturating_sub(self.touch.edged);
        self.touch.edged = self.touch.now;
        let Some((view, area)) = self.edge_view() else {
            return;
        };
        let Some((from, at)) = self.touch.lone.as_ref().map(|l| (l.from, l.at)) else {
            return;
        };
        let (rim, came) = (self.touch.mm(RIM), self.touch.mm(CAME));
        // From nothing at the rim to all of it at the edge, one way or other.
        let push = |v: f32, was: f32, a: f32, len: f32| {
            let near = |far: f32| (1. - far / rim).clamp(0., 1.);
            let back = if was - v > came { near(v - a) } else { 0. };
            let on = if v - was > came { near(a + len - v) } else { 0. };
            on - back
        };
        let way = self.touch.mm(PACE) * gone.as_secs_f32().min(0.1);
        let dx = push(at.0, from.0, area.x, area.w) * way;
        let dy = push(at.1, from.1, area.y, area.h) * way;
        if (dx, dy) == (0., 0.) {
            return;
        }
        match view {
            View::Lanes => {
                let last = self.song().saturating_sub(self.span) as f64;
                let by = dx as f64 / area.w.max(1.) as f64 * self.span as f64;
                self.start = (self.start as f64 + by).clamp(0., last).round() as u64;
                let high = self.arrange.heights.get(self.first).copied().unwrap_or(40.);
                let n = views::whole(&mut self.touch.edge_rest, dy, high);
                let first = self.first as i64 + n as i64;
                self.first = first.clamp(0, self.arrange.last() as i64) as usize;
                self.arrange_refresh();
            }
            View::Notes => {
                let roll = &mut self.midi.roll;
                let ticks = dx as f64 / area.w.max(1.) as f64 * roll.span();
                let keys = dy / roll.row_height();
                roll.scroll(area, ticks, -keys);
                roll.follow = false;
            }
            View::Audio => self.audio_by(-dx, 1., at.0),
            _ => return,
        }
        // What is held goes along.
        self.finger_motion(at.0, at.1);
    }
}
