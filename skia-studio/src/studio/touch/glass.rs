// SPDX-License-Identifier: GPL-3.0-or-later
//! A finger that taps where two controls are too close to tell apart gets that
//! place enlarged, and means one of them with the next tap. Everything in the
//! glass is at least as large as a finger needs it, so nothing is out of reach
//! on a small screen.
use super::{aim::REACH, *};

/// The glass opens if something else is nearer than this to the finger, in
/// millimetres.
const NEAR: f32 = 2.5;
/// It is so large where the window allows it.
const SIZE: (f32, f32) = (86., 46.);
const WIDER: (f32, f32) = (2., 3.);
/// It goes away if nobody uses it.
const STAYS: Duration = Duration::from_millis(5000);

/// Where the glass is in the window, and the corner of what it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub from: (f32, f32),
    pub wide: f32,
    until: Duration,
}
impl Glass {
    /// The place in the window that is shown at this one.
    pub fn below(&self, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let inside = |v: f32, a: f32, len: f32| (a..a + len).contains(&v);
        (inside(x, self.x, self.w) && inside(y, self.y, self.h)).then(|| {
            let at = |v: f32, a: f32, from: f32| from + (v - a) / self.wide;
            (at(x, self.x, self.from.0), at(y, self.y, self.from.1))
        })
    }
}

impl Studio {
    pub fn touch_glass(&self) -> Option<&Glass> {
        self.touch.glass.as_ref()
    }
    /// Whether a tap could just as well mean something else.
    fn glass_wanted(&self, s: &Spot, c: &Contact) -> bool {
        let (least, near) = (self.touch.mm(REACH) - 1., self.touch.mm(NEAR));
        let small = s.hit.w.min(s.hit.h) < least;
        // The larger sizes are about to come, and would move what is in it.
        let auto = self.prefs.set.fingers == settings::Fingers::Auto;
        if auto && !self.touch.shown {
            return false;
        }
        if c.kind != Kind::Finger || !small || !self.prefs.set.glass {
            return false;
        }
        self.hits.iter().any(|h| {
            if h.action == s.hit.action || aim::ground(h.action) {
                return false;
            }
            let at = (
                c.x.clamp(h.x, h.x + (h.w - 0.5).max(0.)),
                c.y.clamp(h.y, h.y + (h.h - 0.5).max(0.)),
            );
            // Something may lie on top of it there.
            let seen = self.hit(at.0, at.1).is_some_and(|t| t.action == h.action);
            seen && (at.0 - c.x).hypot(at.1 - c.y) < near
        })
    }
    /// Enlarge the place of a tap instead of doing what may not be meant.
    /// False if it is clear.
    pub(super) fn glass_opens(&mut self, s: &Spot, c: &Contact) -> bool {
        if let Some(g) = &mut self.touch.glass {
            // It is open for the next tap as well.
            g.until = self.touch.now + STAYS;
            return false;
        }
        if !self.glass_wanted(s, c) {
            return false;
        }
        self.touch.glass = Some(self.glass_at(&s.hit, (c.x, c.y)));
        self.touch.window_id = self.window_id();
        true
    }
    pub(super) fn glass_at(&self, hit: &Hit, (x, y): (f32, f32)) -> Glass {
        let (w, h) = self.touch_room();
        let up = self.pane_up();
        let y = y + up;
        // Some room above nine millimetres, for the space between things.
        let wide = self.touch.mm(REACH + 0.8) / hit.w.min(hit.h).max(1.);
        let wide = wide.clamp(WIDER.0, WIDER.1);
        let gw = self.touch.mm(SIZE.0).min(w - 16.);
        let gh = self.touch.mm(SIZE.1).min(h - 16.);
        // What is under the finger stays there, unless an edge is near. There
        // the control is moved inside, so that its name can be read.
        let place = |at: f32, size: f32, all: f32, (start, len): (f32, f32)| {
            let corner = (at - size / 2.).clamp(8., (all - size - 8.).max(8.));
            let (part, most) = (size / wide, (all - size / wide).max(0.));
            let from = (at - (at - corner) / wide).clamp(0., most);
            let whole = from.max(start + len + 3. - part).min(start - 3.).clamp(0., most);
            // The same tap again must not mean something else.
            let under = whole + (at - corner) / wide;
            let fits = len + 6. <= part && (start..start + len).contains(&under);
            (corner.round(), if fits { whole } else { from })
        };
        let (gx, fx) = place(x, gw, w, (hit.x, hit.w));
        let (gy, fy) = place(y, gh, h, (hit.y + up, hit.h));
        Glass {
            x: gx,
            y: gy,
            w: gw,
            h: gh,
            from: (fx, fy),
            wide,
            until: self.touch.now + STAYS,
        }
    }
    pub(super) fn glass_tick(&mut self) {
        let now = self.touch.now;
        let held = self.touch.gestures.count() > 0;
        self.touch.glass.take_if(|g| !held && now >= g.until);
    }
}
