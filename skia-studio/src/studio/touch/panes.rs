// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers in a program with several windows, and in windows that share their
//! room among panes. A contact belongs to where it came down until it lifts,
//! and is counted from there, as the pointer is. What lies over a whole
//! window, the ring and the glass, has its places in the window itself.
use super::{super::windows::Area, *};

/// Where a contact came down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Home {
    id: Id,
    /// The window by its number.
    window: u32,
    area: Area,
    /// How far down that pane lies in it.
    up: f32,
}

impl Home {
    pub fn is(&self, id: Id) -> bool {
        self.id == id
    }
}
impl Studio {
    /// The part of the program that a contact is about.
    pub(super) fn touch_home(&mut self, c: &Contact) -> Home {
        let known = self.touch.homes.iter().find(|h| h.id == c.id).copied();
        let begins = matches!(c.phase, Phase::Down | Phase::Hover | Phase::Away);
        if let Some(home) = known.filter(|_| !begins) {
            return home;
        }
        let w = self.windows.focus;
        let window = self.windows.list[w].id;
        let glass = self.touch.glass.filter(|_| c.kind == Kind::Finger);
        let (x, y) = glass.and_then(|g| g.below((c.x, c.y))).unwrap_or((c.x, c.y));
        let mut home = Home {
            id: c.id,
            window,
            area: self.window_area(w, x, y),
            up: 0.,
        };
        home.up = self.touch_at(&home, |a| a.pane_up());
        if c.kind == Kind::Finger && matches!(home.area, Area::Pane(_)) && !self.window_simple(w) {
            // The edge between two panes is thinner than a finger, which means
            // it where there is nothing else.
            let there = Contact {
                y: c.y - home.up,
                ..*c
            };
            let taken = |h: Option<(Hit, _)>| h.is_some_and(|h| !aim::ground(h.0.action));
            if !taken(self.touch_at(&home, |a| a.touch_aim(&there))) {
                let around = Home {
                    area: Area::Shell,
                    up: 0.,
                    ..home
                };
                if taken(self.touch_at(&around, |a| a.touch_aim(c))) {
                    home = around;
                }
            }
        }
        self.touch.homes.retain(|h| h.id != c.id);
        if c.phase == Phase::Down {
            self.touch.window_id = window;
            self.touch.homes.push(home);
        }
        home
    }
    /// Contacts count from the pane that they are in.
    pub(super) fn touch_inside(home: &Home, c: Contact) -> Contact {
        Contact {
            y: c.y - home.up,
            ..c
        }
    }
    /// Do something where a contact came down.
    pub(super) fn touch_at<R>(&mut self, home: &Home, f: impl FnOnce(&mut Self) -> R) -> R {
        match self.windows.at(home.window) {
            Some(w) => self.window_within(w, home.area, f),
            None => f(self),
        }
    }
    /// The same for a contact by its number.
    pub(super) fn touch_for<R>(&mut self, id: Id, f: impl FnOnce(&mut Self) -> R) -> R {
        let own = self.touch.homes.iter().find(|h| h.id == id).copied();
        self.touch_where(own, f)
    }
    fn touch_where<R>(&mut self, home: Option<Home>, f: impl FnOnce(&mut Self) -> R) -> R {
        match home {
            Some(home) => self.touch_at(&home, f),
            None => f(self),
        }
    }
    /// Do what a gesture says in the pane that it is about.
    pub(super) fn touch_gesture(&mut self, g: Gesture) -> Result<()> {
        let id = match &g {
            Gesture::Hold(c)
            | Gesture::Long(c)
            | Gesture::Slide(c)
            | Gesture::Settle(c)
            | Gesture::Draw(c)
            | Gesture::End(c)
            | Gesture::Hover(c)
            | Gesture::Tap { contact: c, .. }
            | Gesture::Begin { from: c, .. } => c.id,
            Gesture::Undo(id) => *id,
            Gesture::Grasp { surface, .. } => {
                let on = |s: &&Spot| matches!(s.what, What::Tool(_) | What::List(_) | What::Caught);
                let own = |s: &&Spot| s.surface == *surface;
                let spots = self.touch.spots.iter().filter(on);
                let id = spots.filter(own).map(|s| s.id).next_back();
                let homes = &self.touch.homes;
                self.touch.view_home = id.and_then(|id| homes.iter().find(|h| h.id == id)).copied();
                return self.touch_view(|a| a.touch_do(g));
            }
            Gesture::Pan { .. } | Gesture::Drop { .. } => {
                return self.touch_view(|a| a.touch_do(g));
            }
        };
        self.touch_for(id, |a| a.touch_do(g))
    }
    /// Do something in the pane whose view fingers move, or have moved last.
    pub(super) fn touch_view<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.touch_where(self.touch.view_home, f)
    }
    /// The number of a view for the gestures. Two panes may both have it.
    pub(super) fn touch_surface(&self, view: views::View) -> u32 {
        let (w, p) = self.windows.here();
        view.number() + views::View::EACH * ((w * 3 + p) as u32 % 5)
    }
    /// What is over the whole window belongs to this one.
    pub fn touch_here(&self) -> bool {
        self.windows.list[self.windows.here().0].id == self.touch.window_id
    }
    /// Width and height of the window.
    pub(super) fn touch_room(&self) -> (f32, f32) {
        let w = self.windows.here().0;
        match self.window_simple(w) {
            true => (self.touch.window.0, self.desk.height),
            false => self.windows.list[w].size,
        }
    }

    // ------------------------------------------------- what the pointer does

    /// These go the way of the pointer, so that a finger drags the edge of a
    /// pane, or a clip into another one, just the same.
    pub(super) fn finger_press(&mut self, x: f32, y: f32) -> Result<()> {
        let y = y + self.pane_up();
        self.windows.exact = true;
        let done = self.window_press(x, y);
        self.windows.exact = false;
        done
    }
    pub(super) fn finger_motion(&mut self, x: f32, y: f32) {
        let id = self.windows.list[self.windows.here().0].id;
        self.window_motion(id, x, y + self.pane_up());
    }
    pub(super) fn finger_release(&mut self) -> Result<()> {
        self.window_release()
    }
}
