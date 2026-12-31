// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers and pens on the interface. `crate::touch` makes gestures out of
//! contacts; here they find what they are for. Nearly all of them end in what
//! the mouse does as well: `press`, `motion` and `release` with a tool in hand,
//! or a parameter that is moved. What a mouse cannot do has a file of its own:
//!
//! `aim.rs` finds the control that a finger means and `glass.rs` enlarges
//! where that is not clear, `grips.rs` holds several controls at once, and
//! `views.rs` moves, zooms and flicks what is on show.
//!
//! Everything here belongs to one window and is never part of a project.
use super::*;
use crate::touch::{Claim, Contact, Density, Gesture, Gestures, Id, Kind, Phase};
use crate::touch::{feed::Fed, gestures::SLOP};
use sdl2::event::Event;
use settings::Barrel;
use std::time::Duration;

#[path = "touch/aim.rs"]
mod aim;
#[path = "touch/board.rs"]
pub mod board;
#[path = "touch/edges.rs"]
mod edges;
#[path = "touch/glass.rs"]
mod glass;
pub use glass::Glass;
#[path = "touch/grips.rs"]
mod grips;
#[path = "touch/held.rs"]
pub mod held;
#[path = "touch/ink.rs"]
mod ink;
#[cfg(test)]
#[path = "touch/ink_tests.rs"]
mod ink_tests;
#[cfg(test)]
#[path = "touch/line_tests.rs"]
mod line_tests;
#[path = "touch/page.rs"]
mod page;
#[path = "touch/panes.rs"]
mod panes;
#[cfg(test)]
#[path = "touch/play_tests.rs"]
mod play_tests;
#[path = "touch/ring.rs"]
pub mod ring;
#[cfg(test)]
#[path = "touch/ring_tests.rs"]
mod ring_tests;
#[cfg(test)]
#[path = "touch/sizes.rs"]
pub(super) mod sizes;
#[cfg(test)]
#[path = "touch/tests.rs"]
pub(super) mod tests;
#[path = "touch/views.rs"]
mod views;

/// A finger that uses the pointer tool waits this long for a second one.
const LEAD: Duration = Duration::from_millis(90);

/// Buttons and places that only this file knows. Everything else that is made
/// for fingers is a registered command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The keys and pads of their page.
    Board,
    /// What lies there.
    Shape(settings::Board),
    /// A modifier key on the screen, and Esc.
    Mod(held::Mod),
    Escape,
    /// An action of the ring by its place, its middle, and all around it.
    Ring(u8),
    Around,
}

/// What a contact came down on.
#[derive(Clone, Copy, Debug)]
struct Spot {
    id: Id,
    /// The place that was meant, and how far beside it the finger is.
    at: (f32, f32),
    off: (f32, f32),
    hit: Hit,
    what: What,
    /// The area that it is on, for the gestures.
    surface: u32,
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
    /// Where it is by now.
    at: (f32, f32),
    /// It rested first, and frames things instead of drawing.
    frames: bool,
    /// The state before it, for a gesture that was not meant.
    before: Before,
}
#[derive(Clone, Debug)]
pub struct Carried {
    id: Id,
    pub path: PathBuf,
    pub at: (f32, f32),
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
    /// When the view last went on below a finger at its edge.
    edged: Duration,
    edge_rest: f32,
    /// A file of the library on its way to where the finger lifts.
    carries: Option<Carried>,
    grips: grips::Grips,
    view: views::Moving,
    glass: Option<glass::Glass>,
    ring: Option<ring::Ring>,
    /// The place in a ring that the palette is to fill.
    wants: Option<(ring::Under, usize)>,
    /// The place that the settings show.
    edits: (ring::Under, usize),
    /// Modifiers on the screen, and those of the keyboard.
    keys: [held::Key; 4],
    real: (bool, bool, bool),
    /// The grid is off for the gesture under way.
    loose: bool,
    /// Something was done since the fingers came down.
    did: bool,
    /// The mouse has clicked a modifier with the button that is still down.
    fresh: bool,
    /// The mouse has finished a gesture.
    spent: bool,
    dial: Option<held::Dial>,
    ink: ink::Ink,
    /// A finger rests on a control to see what it does.
    asks: Option<Id>,
    /// The settings for fingers and pens are on show.
    pub(super) page: bool,
    /// Size of the window that is on show.
    window: (f32, f32),
    /// Where contacts came down, and the window with the last one.
    homes: Vec<panes::Home>,
    view_home: Option<panes::Home>,
    window_id: u32,
    /// The last thing that was used is a finger, and not the mouse.
    finger: bool,
    /// Things are drawn for fingers, unless the settings say otherwise.
    shown: bool,
    /// Numbers for areas that belong to one contact only.
    serial: u32,
}
impl Touch {
    /// A contact is on the glass, or something still moves by itself.
    pub fn active(&self) -> bool {
        self.gestures.count() > 0 || self.view.runs() || self.glass.is_some() || self.ring.is_some()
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
    pub fn touch_window(&mut self, w: f32, h: f32) {
        self.touch.window = (w, h);
    }
    /// What the screen is said to have in an inch, or zero.
    pub fn touch_dots(&self) -> u16 {
        self.prefs.set.dots
    }
    /// An event of the window: whether the mouse is used by now. Keys say
    /// nothing, as they go with fingers as well.
    pub fn touch_heard(&mut self, e: &Event, fed: Fed) {
        let hand = match e {
            // A knock on the desk is no use of it.
            Event::MouseMotion { xrel, yrel, .. } => xrel.abs() + yrel.abs() > 2,
            Event::MouseButtonDown { .. } | Event::MouseWheel { .. } => true,
            _ => false,
        };
        if matches!(e, Event::MouseButtonUp { .. }) && fed == Fed::Other {
            let fresh = std::mem::take(&mut self.touch.fresh);
            self.touch.spent |= !fresh;
        }
        if hand && fed == Fed::Other {
            self.touch.finger = false;
            self.touch.glass = None;
        }
    }
    /// Whether things are drawn for fingers.
    pub fn touch_mode(&self) -> bool {
        use settings::Fingers;
        match self.prefs.set.fingers {
            Fingers::Off => false,
            Fingers::On => true,
            Fingers::Auto => self.touch.shown,
        }
    }
    /// Take the sizes for fingers or the usual ones, but never while something
    /// is held, as it would move away.
    pub(super) fn touch_settle(&mut self) {
        if self.touch.gestures.count() == 0 && self.drag.is_none() {
            self.touch.shown = self.touch.finger;
        }
        crate::touch::room::set(self.touch_mode());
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
        self.touch.glass = None;
        self.ring_shut();
        // Nobody will say that a key came up.
        self.tools_lost();
        let done = self.touch_all(all);
        self.window_back();
        done
    }
    /// One contact has changed.
    pub fn touch(&mut self, c: Contact) -> Result<()> {
        self.touch.now = self.touch.now.max(c.at);
        // A pen goes with either.
        self.touch.finger |= c.kind == Kind::Finger;
        if c.kind.pen() {
            self.touch.ink.erases = c.kind == Kind::Eraser && c.phase != Phase::Away;
        }
        let home = self.touch_home(&c);
        let c = Self::touch_inside(&home, c);
        let mut gestures = std::mem::take(&mut self.touch.gestures);
        let all = gestures.feed(c, |c| self.touch_at(&home, |a| a.touch_claim(c)));
        self.touch.gestures = gestures;
        let done = match c.phase {
            // There is no place to look up for one that only hovers.
            Phase::Hover | Phase::Away => self.touch_at(&home, |a| a.touch_all_here(all)),
            _ => self.touch_all(all),
        };
        self.touch_at(&home, |a| a.touch_gone(&c));
        self.window_back();
        done
    }
    /// After a contact has lifted.
    fn touch_gone(&mut self, c: &Contact) {
        if matches!(c.phase, Phase::Up | Phase::Cancel) {
            // Above the glass it says so itself.
            self.touch.ink.erases &= !c.kind.pen();
            self.touch.spots.retain(|s| s.id != c.id);
            if self.touch.asks.take_if(|id| *id == c.id).is_some() {
                self.hover = None;
            }
            let idle = self.touch.lone.is_none() && self.touch.grips.rests();
            if idle && self.hover.is_none() {
                // No value stays beside a curve that nothing points at.
                self.strand_hover(0., 0.);
            }
            if idle && std::mem::take(&mut self.touch.did) {
                self.mods_spent();
            }
            self.touch.homes.retain(|h| !h.is(c.id));
        }
    }
    /// Time goes on: long presses, and views that run on. Called before every
    /// picture.
    pub fn touch_tick(&mut self, now: Duration) -> Result<()> {
        self.touch.now = self.touch.now.max(now);
        let all = self.touch.gestures.tick(now);
        let done = self.touch_all(all);
        if std::mem::take(&mut self.touch.spent) {
            self.mods_spent();
        }
        if self.desk.palette.is_none() {
            self.touch.wants = None;
        }
        self.glass_tick();
        self.touch_view(Self::touch_run_on);
        let lone = self.touch.lone.as_ref().map(|l| l.id);
        match lone {
            Some(id) => self.touch_for(id, Self::touch_edges),
            None => self.touch.edged = self.touch.now,
        }
        if let Some(id) = self.grip_first() {
            self.touch_for(id, Self::grip_rests);
        }
        self.window_back();
        done
    }
    fn touch_all(&mut self, all: Vec<Gesture>) -> Result<()> {
        let mut done = Ok(());
        for g in all {
            // One that cannot be does not keep the others from ending.
            let next = self.touch_gesture(g);
            done = done.and(next);
        }
        done
    }
    fn touch_all_here(&mut self, all: Vec<Gesture>) -> Result<()> {
        // As above: one that cannot be does not keep the others from ending.
        let mut done = Ok(());
        for g in all {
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
        let open = self.touch.glass.filter(|_| c.kind == Kind::Finger);
        let y = c.y + self.pane_up();
        if open.is_some_and(|g| g.below((c.x, y)).is_none()) {
            // Beside the glass a finger closes it, and does nothing else.
            self.touch.glass = None;
            return Claim::Nothing;
        }
        let Some((hit, at)) = self.touch_aim(c) else {
            return Claim::Nothing;
        };
        let pad = hit.action == Action::Patch(patch::Part::Canvas) && self.pad_at(at).is_some();
        let side = self.ink_barrel(c);
        let what = match self.touch_what(&hit) {
            // The side button of a pen opens the ring, or takes hold of the view.
            what @ (What::Tool(_) | What::List(_) | What::Grip) if side.is_some() => {
                match (side, what) {
                    (Some(Barrel::Pan), What::Tool(v)) if v != views::View::None => What::List(v),
                    (Some(Barrel::Pan), what) => what,
                    _ => What::Grip,
                }
            }
            _ if pad => What::Grip,
            What::Tool(_) | What::List(_) if caught => What::Caught,
            what => what,
        };
        self.touch.spots.push(Spot {
            id: c.id,
            at,
            off: (at.0 - c.x, at.1 - c.y),
            hit,
            what,
            surface: 0,
        });
        use crate::touch::gestures::One;
        let claim = match what {
            // They sound beside a pen as well, if they are far enough from it.
            What::Grip if matches!(hit.action, Action::Touch(_)) => Claim::Aside,
            What::Grip => Claim::Control,
            What::Button => Claim::Surface(self.touch.own(), One::Use(Duration::ZERO)),
            What::List(view) => Claim::Surface(self.touch_surface(view), One::Scroll),
            What::Tool(views::View::None) => {
                Claim::Surface(self.touch.own(), One::Use(Duration::ZERO))
            }
            What::Tool(view) => {
                let waits = c.kind == Kind::Finger && self.touch_waits(hit.action);
                let lead = if waits { LEAD } else { Duration::ZERO };
                Claim::Surface(self.touch_surface(view), One::Use(lead))
            }
            What::Caught => match self.touch_what(&hit) {
                What::Tool(view) | What::List(view) => {
                    Claim::Surface(self.touch_surface(view), One::Scroll)
                }
                _ => Claim::Nothing,
            },
        };
        if let (Claim::Surface(n, _), Some(s)) = (claim, self.touch.spots.last_mut()) {
            s.surface = n;
        }
        claim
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
            Gesture::Tap { count, contact, .. } => self.touch_tap(&contact, count),
            Gesture::Long(c) => self.touch_long(c),
            Gesture::Begin { from, now } => match self.touch_spot(from.id) {
                Some(s) if matches!(s.what, What::Tool(_)) => self.touch_begin(s, &now),
                Some(s) if s.what == What::Button && self.dials(s.hit.action) => {
                    self.touch.did = true;
                    self.dial_begin(&s);
                    self.dial_follow(&now)
                }
                _ => Ok(()),
            },
            Gesture::Slide(c) | Gesture::Draw(c) => {
                if self.touch.dial.as_ref().is_some_and(|d| d.id == c.id) {
                    return self.dial_follow(&c);
                }
                if !self.ring_follow(&c) {
                    self.touch_follow(&c);
                }
                Ok(())
            }
            Gesture::Settle(c) => match self.ring_lift(&c) {
                Some(done) => done,
                None => self.touch_end(&c),
            },
            Gesture::End(c) if self.touch.dial.as_ref().is_some_and(|d| d.id == c.id) => {
                self.dial_end(c.id);
                Ok(())
            }
            Gesture::End(c) => match self.touch_spot(c.id) {
                Some(s) if s.what == What::Button && self.touch.asks != Some(c.id) => {
                    // Lifted on the button after all.
                    let on = self.touch_aim(&c).is_some_and(|h| h.0.action == s.hit.action);
                    match on {
                        true => self.touch_tap(&c, 1),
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
                self.ink_hover(&c)
            }
        }
    }
    /// A tap is a click where it was meant.
    fn touch_tap(&mut self, contact: &Contact, count: u8) -> Result<()> {
        let Some(s) = self.touch_spot(contact.id) else {
            return Ok(());
        };
        if s.what == What::Caught || self.touch.lone.is_some() {
            return Ok(());
        }
        // What is there may have changed since the finger came down.
        if self.hit(s.at.0, s.at.1).map(|h| h.action) != Some(s.hit.action) {
            return Ok(());
        }
        if !aim::ground(s.hit.action) && self.glass_opens(&s, contact) {
            return Ok(());
        }
        self.touch.did = true;
        self.finger_motion(s.at.0, s.at.1);
        self.wave_clicks(count);
        self.ink_before(contact);
        let done = self.finger_press(s.at.0, s.at.1);
        self.ink_after(contact);
        let done = done.and(self.finger_release());
        self.ink_over();
        self.wave_clicks(1);
        self.hover = None;
        if let (Tool(i), true) = (s.hit.action, contact.kind == Kind::Finger && done.is_ok()) {
            if let Some(path) = self.library_row(i) {
                return self.library_tap(&path);
            }
        }
        done
    }
    fn touch_begin(&mut self, s: Spot, now: &Contact) -> Result<()> {
        if self.touch.lone.is_some() {
            return Ok(());
        }
        self.touch.did = true;
        self.touch.lone = Some(Lone {
            id: s.id,
            off: s.off,
            from: s.at,
            at: s.at,
            frames: false,
            before: self.touch_before(),
        });
        self.finger_motion(s.at.0, s.at.1);
        self.wave_clicks(1);
        self.ink_before(now);
        if let Err(e) = self.finger_press(s.at.0, s.at.1) {
            self.touch.lone = None;
            self.ink_over();
            return Err(e);
        }
        self.touch_follow(now);
        Ok(())
    }
    fn touch_follow(&mut self, c: &Contact) {
        let up = self.pane_up();
        if let Some(t) = self.touch.carries.as_mut().filter(|t| t.id == c.id) {
            t.at = (c.x, c.y + up);
        }
        if let Some(l) = self.touch.lone.as_mut().filter(|l| l.id == c.id) {
            let (x, y) = (c.x + l.off.0, c.y + l.off.1);
            l.at = (x, y);
            self.ink_before(c);
            self.finger_motion(x, y);
            self.ink_after(c);
        }
    }
    fn touch_end(&mut self, c: &Contact) -> Result<()> {
        if let Some(t) = self.touch.carries.take_if(|t| t.id == c.id) {
            return self.touch_drops(t);
        }
        let Some(l) = self.touch.lone.take_if(|l| l.id == c.id) else {
            return Ok(());
        };
        let done = self.finger_release();
        self.ink_over();
        let still = (l.at.0 - l.from.0).hypot(l.at.1 - l.from.1) < self.touch.mm(SLOP);
        if l.frames && still {
            // It framed nothing, so it asks what can be done here.
            if let Some(hit) = self.hit(l.from.0, l.from.1) {
                self.ring_open(&hit, l.from, None)?;
            }
        }
        // Nothing stays under a finger that is gone.
        self.hover = None;
        done
    }
    /// A finger stayed where it is.
    fn touch_long(&mut self, c: Contact) -> Result<()> {
        match self.touch_spot(c.id) {
            // What it rests on is heard until it is lifted.
            Some(s) if self.listens_to(s.hit.action).is_some() => self.touch_begin(s, &c),
            Some(s) if self.touch_frames(&s) => {
                // Ctrl is the pointer for every tool that draws.
                let own = self.touch.real;
                self.modifiers(false, true, false);
                let done = self.touch_begin(s, &c);
                if let Some(l) = &mut self.touch.lone {
                    l.frames = true;
                }
                self.modifiers(own.0, own.1, own.2);
                done
            }
            Some(s) if s.what != What::Button && self.ring_open(&s.hit, s.at, Some(c.id))? => Ok(()),
            Some(s) if matches!(s.what, What::Tool(_)) => self.touch_begin(s, &c),
            // Rows that the mouse can drag somewhere are taken along.
            Some(s) if matches!(s.what, What::List(views::View::Browser | views::View::Tree)) => {
                self.touch_begin(s, &c)
            }
            Some(s) if s.what == What::Button => {
                self.touch_ask(&s);
                Ok(())
            }
            Some(s) if s.what == What::List(views::View::Pages) => {
                let row = match s.hit.action {
                    Tool(i) => self.library_row(i),
                    _ => None,
                };
                self.touch.carries = row.map(|path| Carried {
                    id: c.id,
                    path,
                    at: (c.x, c.y + self.pane_up()),
                });
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// Where a tool draws on empty ground a finger that rested frames things.
    /// With the pointer it does that at once.
    fn touch_frames(&self, s: &Spot) -> bool {
        let empty = match s.hit.action {
            Action::Arrange(arrange::Part::Field) => true,
            Roll(roll::Part::Grid) => {
                let frame = self.midi.roll.frame(self.roll_grid());
                self.midi.roll.touch(&frame, s.at.0, s.at.1).is_none()
            }
            _ => false,
        };
        empty && !self.touch_waits(s.hit.action)
    }
    /// A file goes where it is let go of, as one from another program does. Over
    /// the list that it came from it stays there.
    fn touch_drops(&mut self, t: Carried) -> Result<()> {
        let list = |h: &Hit| matches!(h.action, Tool(_));
        let top = self.hits.iter().filter(|h| list(h)).map(|h| h.y).fold(f32::MAX, f32::min);
        if self.pane_holds(t.at) && t.at.1 >= top + self.pane_up() - self.touch.mm(5.) {
            self.status = "Drag it up to the tracks to add it".into();
            return Ok(());
        }
        let done = self.window_drop(t.at.0, t.at.1, &t.path);
        self.hover = None;
        done
    }
    /// The file under a finger, for the picture.
    pub fn touch_carries(&self) -> Option<&Carried> {
        self.touch.carries.as_ref()
    }
    /// Tell what is under a finger that rests, as a pointer does that stays.
    fn touch_ask(&mut self, s: &Spot) {
        self.touch.asks = Some(s.id);
        self.hover = Some(s.hit.action);
    }
    /// A card says what the control under the finger does.
    pub fn touch_asks(&self) -> bool {
        self.touch.asks.is_some()
    }
    /// A button of these pages, for the mouse as well.
    pub(super) fn touch_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Board => self.piano_press(piano::Part::Keys, x, y),
            Part::Shape(shape) => self.board_shape(shape),
            Part::Mod(m) => self.mod_click(m),
            Part::Escape => self.touch_escape(),
            Part::Ring(_) | Part::Around => self.ring_press(part),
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
        self.touch.carries.take_if(|t| t.id == id);
        self.ring_undo(id);
        self.dial_end(id);
        let Some(l) = self.touch.lone.take_if(|l| l.id == id) else {
            return Ok(());
        };
        let redo = std::mem::take(&mut self.redo);
        self.finger_motion(l.from.0, l.from.1);
        let done = self.finger_release();
        self.ink_over();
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
