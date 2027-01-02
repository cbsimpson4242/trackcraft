// SPDX-License-Identifier: GPL-3.0-or-later
//! Modifier keys on the screen. A tap holds one for the next gesture, a second
//! tap for as long as it takes, and a finger that stays on one holds it for the
//! others. They count like the keys themselves, so they reach every way that a
//! tool has.
use super::*;

/// A key that can be held on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mod {
    Shift,
    Ctrl,
    Alt,
    /// Everything goes where the finger is, and to no line of the grid.
    Free,
}
impl Mod {
    pub const ALL: [Self; 4] = [Self::Shift, Self::Ctrl, Self::Alt, Self::Free];
    pub fn name(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Free => "No snap",
        }
    }
}
/// How a key is held without a finger on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stays {
    #[default]
    Not,
    /// Until the next gesture is over.
    Once,
    Locked,
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Key {
    pub stays: Stays,
    /// Fingers on it.
    fingers: u8,
    /// Something was done with it while a finger held it.
    used: bool,
}

impl Studio {
    /// Whether a key on the screen counts now, and how.
    pub fn touch_held(&self, m: Mod) -> (bool, Stays) {
        let k = self.touch.keys[m as usize];
        (k.fingers > 0 || k.stays != Stays::Not, k.stays)
    }
    /// The keys as the keyboard has them, with those on the screen.
    pub(in crate::studio) fn touch_mods(&mut self, keys: (bool, bool, bool)) -> (bool, bool, bool) {
        self.touch.real = keys;
        let on = |m| self.touch_held(m).0;
        (
            keys.0 || on(Mod::Shift),
            keys.1 || on(Mod::Ctrl),
            keys.2 || on(Mod::Alt),
        )
    }
    fn touch_mods_again(&mut self) {
        let (s, c, a) = self.touch.real;
        self.modifiers(s, c, a);
    }
    pub(super) fn mod_down(&mut self, m: Mod) {
        let k = &mut self.touch.keys[m as usize];
        k.fingers += 1;
        k.used = false;
        self.touch_mods_again();
    }
    pub(super) fn mod_up(&mut self, m: Mod, tap: bool) {
        let k = &mut self.touch.keys[m as usize];
        k.fingers = k.fingers.saturating_sub(1);
        if tap && !k.used {
            self.mod_next(m);
        }
        self.touch_mods_again();
    }
    /// A tap: for once, for as long as it takes, and off again.
    fn mod_next(&mut self, m: Mod) {
        let k = &mut self.touch.keys[m as usize];
        k.stays = match k.stays {
            Stays::Not => Stays::Once,
            Stays::Once => Stays::Locked,
            Stays::Locked => Stays::Not,
        };
        self.status = match k.stays {
            Stays::Not => format!("{} is off", m.name()),
            Stays::Once => format!("{} for the next gesture   •   Tap again to keep it", m.name()),
            Stays::Locked => format!("{} until it is tapped again", m.name()),
        };
    }
    /// A click of the mouse, or a command of the palette.
    pub(in crate::studio) fn mod_click(&mut self, m: Mod) -> Result<()> {
        self.mod_next(m);
        self.touch.fresh = true;
        self.touch_mods_again();
        Ok(())
    }
    /// A gesture is over, so keys that were held for one are let go.
    pub(super) fn mods_spent(&mut self) {
        for k in &mut self.touch.keys {
            k.used |= k.fingers > 0;
            if k.stays == Stays::Once {
                k.stays = Stays::Not;
            }
        }
        self.touch_mods_again();
    }
    /// A gesture begins, or is over: the grid holds nothing in between if "No
    /// snap" is on. The setting itself is as before afterwards.
    pub(in crate::studio) fn touch_loose(&mut self, begins: bool) {
        if begins {
            let free = self.touch_held(Mod::Free).0 && self.snap;
            if free {
                (self.snap, self.touch.loose) = (false, true);
            }
        } else if std::mem::take(&mut self.touch.loose) {
            self.snap = true;
        }
    }
    /// Whether the grid is on, whatever this one gesture does.
    pub fn touch_snaps(&self) -> bool {
        self.snap || self.touch.loose
    }
    /// Room of the strip with these keys at the lower end of the window.
    pub fn touch_strip(&self) -> f32 {
        // The touch layout has them among its own keys.
        match self.touch_mode() && self.prefs.set.keys && !self.touch_layout() {
            true => crate::workspace::STRIP_KEYS,
            false => 0.,
        }
    }
    /// Room at the lower end of the window that nothing large lies over: the
    /// strip, and the status line below it.
    pub fn touch_floor(&self) -> f32 {
        match self.touch_strip() {
            s if s > 0. => s + crate::workspace::FOOT,
            _ => 0.,
        }
    }
    /// Height of the window for what lies over all panes.
    pub(in crate::studio) fn over_height(&self) -> f32 {
        self.windows.whole_height(self.desk.height) - self.touch_floor()
    }
    /// What Esc on the keyboard does.
    pub(super) fn touch_escape(&mut self) -> Result<()> {
        self.key(keymap::Chord::parse("Esc").context("a key")?, false)
    }

    // ----------------------------------------------------- steps by a slide

    /// A control that goes one step up or down with the buttons of the mouse.
    pub(super) fn dials(&self, a: Action) -> bool {
        use clip::Key as W;
        use events::Key as E;
        use roll::Key as R;
        match a {
            Tool(i) => {
                let Some(t) = self.panel.tools.get(i) else {
                    return false;
                };
                let found = self.sheet().and_then(|s| controls::find(s, t.group, &t.label));
                found.is_some_and(|c| c.lowers())
            }
            Roll(roll::Part::Do(k)) => {
                matches!(k, R::Grid(_) | R::Desk(..) | R::Feel(roll::Way::Lane(_)))
            }
            Wave(clip::Part::Knob(_)) => true,
            Wave(clip::Part::Do(k)) => {
                matches!(k, W::Lane(_) | W::Mode(_) | W::Option(_) | W::Grid(_))
            }
            Action::Event(events::Part::Do(k)) => {
                matches!(k, E::Lane(_) | E::Mode(_) | E::Option(_) | E::Grid(_))
            }
            Action::Carried(carried::Part::Do(k)) => {
                use carried::Key as C;
                matches!(k, C::Shape(_) | C::Figure(_))
            }
            Action::Arrange(arrange::Part::Strand(part)) => {
                use strands::{Do, Part as S};
                match part {
                    S::Mode(_) | S::Kind(_) => true,
                    S::Do(k) => matches!(k, Do::Wave | Do::Period | Do::Depth | Do::Seed | Do::Close | Do::Way),
                    _ => false,
                }
            }
            Strip(mixer::Part::Side(_) | mixer::Part::Law | mixer::Part::Device(_)) => true,
            Grid(launch::Part::Chip(_)) => true,
            _ => false,
        }
    }
    pub(super) fn dial_begin(&mut self, s: &Spot) {
        self.touch.dial = Some(Dial {
            id: s.id,
            hit: s.hit,
            at: s.at,
            done: 0,
            before: self.undo.len(),
        });
    }
    /// Go as many steps as the finger has come to the right, or back.
    pub(super) fn dial_follow(&mut self, c: &Contact) -> Result<()> {
        choices::by_steps(|| self.dial_steps(c))
    }
    fn dial_steps(&mut self, c: &Contact) -> Result<()> {
        let each = self.touch.mm(STEP);
        let Some(mut d) = self.touch.dial.take_if(|d| d.id == c.id) else {
            return Ok(());
        };
        let want = ((c.x - d.at.0) / each) as i32;
        let mut done = Ok(());
        while d.done != want && done.is_ok() {
            let by = (want - d.done).signum();
            done = match d.hit.action {
                Tool(i) => self.adjust(i, by),
                _ if by > 0 => {
                    let pressed = self.finger_press(d.at.0, d.at.1);
                    pressed.and(self.finger_release())
                }
                _ => self.secondary(d.at.0, d.at.1),
            };
            self.refresh_tools(self.desk.height);
            d.done += by;
        }
        self.touch.dial = Some(d);
        done
    }
    /// All that it did is one step.
    pub(super) fn dial_end(&mut self, id: Id) {
        if let Some(d) = self.touch.dial.take_if(|d| d.id == id) {
            while self.undo.len() > d.before + 1 {
                self.undo.pop();
            }
        }
    }
}
/// Way for one step, in millimetres.
const STEP: f32 = 7.;
#[derive(Clone, Debug)]
pub(super) struct Dial {
    pub id: Id,
    hit: Hit,
    at: (f32, f32),
    done: i32,
    before: usize,
}
