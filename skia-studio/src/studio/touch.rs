// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers and pens on the interface. `crate::touch` makes gestures out of
//! contacts; here they find what they are for. Nearly all of them end in what
//! the mouse does as well: `press`, `motion` and `release` with a tool in hand,
//! or a parameter that is moved. What a mouse cannot do has a file of its own:
//!
//! `aim.rs` finds the control that a finger means, `grips.rs` holds several
//! controls at once, and `views.rs` moves, zooms and flicks what is on show.
//!
//! Everything here belongs to one window and is never part of a project.
use super::*;
use crate::touch::{Claim, Contact, Density, Gesture, Gestures, Id, Kind, Phase};
use crate::touch::feed::Fed;
use sdl2::event::Event;
use std::time::Duration;

#[path = "touch/aim.rs"]
mod aim;
#[path = "touch/grips.rs"]
mod grips;
#[cfg(test)]
#[path = "touch/tests.rs"]
pub(super) mod tests;
#[path = "touch/views.rs"]
mod views;

/// A finger that uses the pointer tool waits this long for a second one.
const LEAD: Duration = Duration::from_millis(90);

/// What a contact came down on.
#[derive(Clone, Copy, Debug)]
struct Spot {
    id: Id,
    /// The place that was meant, and how far beside it the finger is.
    at: (f32, f32),
    off: (f32, f32),
    hit: Hit,
    what: What,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// It does something once it is let go, and nothing if the finger leaves.
    Button,
    /// An area that takes the tool in hand, or anything else that is dragged.
    Tool(views::View),
    /// A list, which one finger scrolls.
    List(views::View),
    /// A control that the finger holds, as told in `grips.rs`.
    Grip,
    /// It stopped what was still moving, and does nothing else.
    Caught,
}
/// The one contact that works as the pointer.
#[derive(Clone)]
struct Lone {
    id: Id,
    off: (f32, f32),
    from: (f32, f32),
    /// The state before it, for a gesture that was not meant.
    before: Before,
}
/// The project and the view before a gesture.
#[derive(Clone, Copy)]
struct Before {
    id: u64,
    cursor: u64,
    track: usize,
    clip: usize,
}

/// Fingers and pens of this window.
#[derive(Default)]
pub struct Touch {
    gestures: Gestures,
    /// The clock of the contacts, as the window last told.
    now: Duration,
    spots: Vec<Spot>,
    lone: Option<Lone>,
    grips: grips::Grips,
    view: views::Moving,
    /// The last thing that was used is a finger, and not mouse or keys.
    finger: bool,
    /// Numbers for areas that belong to one contact only.
    serial: u32,
}
impl Touch {
    /// A contact is on the glass, or something still moves by itself.
    pub fn active(&self) -> bool {
        self.gestures.count() > 0 || self.view.runs()
    }
    /// A finger works as the pointer, so the mouse has to wait.
    pub fn busy(&self) -> bool {
        self.lone.is_some() || !self.grips.is_empty()
    }
    fn mm(&self, n: f32) -> f32 {
        self.gestures.density.mm(n)
    }
    fn own(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1) % 1_000_000;
        views::View::LAST + self.serial
    }
}

impl Studio {
    /// How large a millimetre is, from the window that is on show.
    pub fn touch_density(&mut self, density: Density) {
        self.touch.gestures.density = density;
    }
    /// What the screen is said to have in an inch, or zero.
    pub fn touch_dots(&self) -> u16 {
        self.prefs.set.dots
    }
    /// An event of the window: whether mouse or keys are used by now.
    pub fn touch_heard(&mut self, e: &Event, fed: Fed) {
        let hand = matches!(
            e,
            Event::KeyDown { .. }
                | Event::MouseMotion { .. }
                | Event::MouseButtonDown { .. }
                | Event::MouseWheel { .. }
        );
        if hand && fed == Fed::Other {
            self.touch.finger = false;
        }
    }
    /// A finger, as the window has it.
    pub fn touch_fed(&mut self, fed: Fed) -> Result<()> {
        match fed {
            Fed::Contact(c) => self.touch(c),
            _ => Ok(()),
        }
    }
    /// The window lost the pointer, so no finger will be seen to lift.
    pub fn touch_lost(&mut self) -> Result<()> {
        let all = self.touch.gestures.clear();
        self.touch.view.stop();
        self.touch_all(all)
    }
    /// One contact has changed.
    pub fn touch(&mut self, c: Contact) -> Result<()> {
        self.touch.now = self.touch.now.max(c.at);
        self.touch.finger = c.kind == Kind::Finger;
        let mut gestures = std::mem::take(&mut self.touch.gestures);
        let all = gestures.feed(c, |c| self.touch_claim(c));
        self.touch.gestures = gestures;
        let done = self.touch_all(all);
        if matches!(c.phase, Phase::Up | Phase::Cancel) {
            self.touch.spots.retain(|s| s.id != c.id);
        }
        done
    }
    /// Time goes on: long presses, and views that run on. Called before every
    /// picture.
    pub fn touch_tick(&mut self, now: Duration) -> Result<()> {
        self.touch.now = self.touch.now.max(now);
        let all = self.touch.gestures.tick(now);
        let done = self.touch_all(all);
        self.touch_run_on();
        done
    }
    fn touch_all(&mut self, all: Vec<Gesture>) -> Result<()> {
        let mut done = Ok(());
        for g in all {
            // One that cannot be does not keep the others from ending.
            let next = self.touch_do(g);
            done = done.and(next);
        }
        done
    }
    fn touch_spot(&self, id: Id) -> Option<Spot> {
        self.touch.spots.iter().find(|s| s.id == id).copied()
    }

    /// What is under a contact that has just come down.
    fn touch_claim(&mut self, c: &Contact) -> Claim {
        let caught = self.touch.view.catch();
        self.touch.spots.retain(|s| s.id != c.id);
        let Some((hit, at)) = self.touch_aim(c) else {
            return Claim::Nothing;
        };
        let what = match self.touch_what(&hit) {
            What::Tool(_) | What::List(_) if caught => What::Caught,
            what => what,
        };
        self.touch.spots.push(Spot {
            id: c.id,
            at,
            off: (at.0 - c.x, at.1 - c.y),
            hit,
            what,
        });
        use crate::touch::gestures::One;
        match what {
            What::Grip => Claim::Control,
            What::Button => Claim::Surface(self.touch.own(), One::Use(Duration::ZERO)),
            What::List(view) => Claim::Surface(view.number(), One::Scroll),
            What::Tool(views::View::None) => {
                Claim::Surface(self.touch.own(), One::Use(Duration::ZERO))
            }
            What::Tool(view) => {
                let waits = c.kind == Kind::Finger && self.touch_waits(hit.action);
                let lead = if waits { LEAD } else { Duration::ZERO };
                Claim::Surface(view.number(), One::Use(lead))
            }
            What::Caught => match self.touch_what(&hit) {
                What::Tool(view) | What::List(view) => {
                    Claim::Surface(view.number(), One::Scroll)
                }
                _ => Claim::Nothing,
            },
        }
    }
    /// The pointer selects and moves, so a finger with it has some time to
    /// become one of two. Tools that draw begin at once.
    fn touch_waits(&self, a: Action) -> bool {
        let tool = self.tool_at(a).map(|t| t.1);
        tool.is_none_or(|t| t == tools::Tool::Pointer)
    }

    fn touch_do(&mut self, g: Gesture) -> Result<()> {
        match g {
            Gesture::Hold(c) => self.touch_grip(c),
            Gesture::Tap { count, contact, .. } => self.touch_tap(contact.id, count),
            Gesture::Long(c) => self.touch_long(c),
            Gesture::Begin { from, now } => match self.touch_spot(from.id) {
                Some(s) if matches!(s.what, What::Tool(_)) => self.touch_begin(s, &now),
                _ => Ok(()),
            },
            Gesture::Slide(c) | Gesture::Draw(c) => {
                self.touch_follow(&c);
                Ok(())
            }
            Gesture::Settle(c) => self.touch_end(&c),
            Gesture::End(c) => match self.touch_spot(c.id) {
                Some(s) if s.what == What::Button => {
                    // Lifted on the button after all.
                    let on = self.touch_aim(&c).is_some_and(|h| h.0.action == s.hit.action);
                    match on {
                        true => self.touch_tap(c.id, 1),
                        false => Ok(()),
                    }
                }
                _ => self.touch_end(&c),
            },
            Gesture::Undo(id) => self.touch_undo(id),
            Gesture::Grasp { surface, at } => {
                self.touch_grasp(surface, at);
                Ok(())
            }
            Gesture::Pan { pinch, .. } => {
                self.touch_pan(&pinch);
                Ok(())
            }
            Gesture::Drop { speed, .. } => {
                self.touch_drop(speed);
                Ok(())
            }
            Gesture::Hover(c) => {
                if !self.touch.busy() {
                    self.motion(c.x, c.y);
                }
                Ok(())
            }
        }
    }
    /// A tap is a click where it was meant.
    fn touch_tap(&mut self, id: Id, count: u8) -> Result<()> {
        let Some(s) = self.touch_spot(id) else {
            return Ok(());
        };
        if s.what == What::Caught || self.touch.lone.is_some() {
            return Ok(());
        }
        // What is there may have changed since the finger came down.
        if self.hit(s.at.0, s.at.1).map(|h| h.action) != Some(s.hit.action) {
            return Ok(());
        }
        self.motion(s.at.0, s.at.1);
        self.wave_clicks(count);
        let done = self.press(s.at.0, s.at.1);
        let done = done.and(self.release());
        self.wave_clicks(1);
        self.hover = None;
        done
    }
    fn touch_begin(&mut self, s: Spot, now: &Contact) -> Result<()> {
        if self.touch.lone.is_some() {
            return Ok(());
        }
        self.touch.lone = Some(Lone {
            id: s.id,
            off: s.off,
            from: s.at,
            before: self.touch_before(),
        });
        self.motion(s.at.0, s.at.1);
        self.wave_clicks(1);
        if let Err(e) = self.press(s.at.0, s.at.1) {
            self.touch.lone = None;
            return Err(e);
        }
        self.touch_follow(now);
        Ok(())
    }
    fn touch_follow(&mut self, c: &Contact) {
        if let Some(l) = self.touch.lone.as_ref().filter(|l| l.id == c.id) {
            let (x, y) = (c.x + l.off.0, c.y + l.off.1);
            self.motion(x, y);
        }
    }
    fn touch_end(&mut self, c: &Contact) -> Result<()> {
        if self.touch.lone.take_if(|l| l.id == c.id).is_none() {
            return Ok(());
        }
        let done = self.release();
        // Nothing stays under a finger that is gone.
        self.hover = None;
        done
    }
    /// A finger stayed where it is.
    fn touch_long(&mut self, c: Contact) -> Result<()> {
        match self.touch_spot(c.id) {
            Some(s) if matches!(s.what, What::Tool(_)) => self.touch_begin(s, &c),
            _ => Ok(()),
        }
    }
    fn touch_before(&self) -> Before {
        Before {
            id: self.now.id,
            cursor: self.cursor,
            track: self.now.track,
            clip: self.now.clip,
        }
    }
    /// Take back what a contact has begun, as it was one of two or the hand
    /// beside a pen. Nothing of it stays, not even as a step to do again.
    fn touch_undo(&mut self, id: Id) -> Result<()> {
        let Some(l) = self.touch.lone.take_if(|l| l.id == id) else {
            return Ok(());
        };
        let redo = std::mem::take(&mut self.redo);
        self.motion(l.from.0, l.from.1);
        let done = self.release();
        if self.now.id != l.before.id && self.step_history(true, 1).is_some() {
            self.settle_history()?;
        }
        self.redo = redo;
        if self.play.is_none() {
            self.cursor = l.before.cursor;
        }
        let tracks = &self.now.session.tracks;
        if tracks.get(l.before.track).is_some() {
            (self.now.track, self.now.clip) = (l.before.track, l.before.clip);
        }
        self.hover = None;
        done
    }
}
