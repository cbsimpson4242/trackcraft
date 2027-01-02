// SPDX-License-Identifier: GPL-3.0-or-later
//! A bar with commands of the user's choice as buttons. Any command can be on
//! it, most of all those that have no key. Each window has its own, kept with
//! the arrangement of windows. It lies above the status line, and takes its
//! room from the panels as the keys of the piano do. Drawn by
//! `workspace/pins.rs`.
use super::{
    commands::{index, registry, Context, Rows, Run},
    lists::Scope,
    palette::{Entry, Pick},
    *,
};
use crate::lang::Context as _;
use std::cell::Cell;

/// Most commands on one bar.
pub const MOST: usize = 32;

/// What can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A command, by its position in the registry.
    Button(u16),
    /// Choose another command for the bar.
    Add,
    /// Buttons that there is no room for: those before, or those after.
    More(bool),
    /// The bar where no button is.
    Ground,
}
/// What the settings know about the bar of a window.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Kept {
    pub shown: bool,
    /// Commands by name, in their order. One that this version does not know
    /// is not shown and stays where it is.
    pub list: Vec<String>,
}
#[derive(Default)]
pub struct Bar {
    pub kept: Kept,
    /// The button with the keys. The one after the last is "Pin a command".
    pub focus: Option<usize>,
    /// The first button in view, which the drawing sees to.
    pub first: Cell<usize>,
    /// A button that is dragged along the bar.
    grab: Option<u16>,
}
impl Bar {
    pub fn again(kept: &Kept) -> Self {
        let mut kept = kept.clone();
        let mut seen = std::collections::BTreeSet::new();
        for id in &mut kept.list {
            if let Some(now) = older::now(id) {
                *id = now.into();
            }
        }
        kept.list.retain(|id| seen.insert(id.clone()));
        kept.list.truncate(MOST);
        Self {
            kept,
            ..Self::default()
        }
    }
    /// Its commands that this version knows, by their positions in the registry.
    pub fn commands(&self) -> Vec<usize> {
        let all = self.kept.list.iter();
        all.filter_map(|id| registry().find(id)).collect()
    }
    pub fn has(&self, command: usize) -> bool {
        let id = &registry().list[command].id;
        self.kept.list.iter().any(|p| p == id)
    }
    /// Put a button where another one is, and move those between.
    fn put(&mut self, from: usize, to: usize) {
        let all = self.commands();
        let (Some(a), Some(b)) = (all.get(from), all.get(to)) else {
            return;
        };
        let place = |i: usize| {
            let id = &registry().list[i].id;
            self.kept.list.iter().position(|p| p == id)
        };
        if let (Some(a), Some(b)) = (place(*a), place(*b)) {
            let id = self.kept.list.remove(a);
            self.kept.list.insert(b, id);
        }
    }
}
/// Commands of a button's own list, for the right button of the mouse and a
/// finger that rests on it.
const MENU: [&str; 6] = [
    "pins.use",
    "pins.earlier",
    "pins.later",
    "pins.remove",
    "pins.add",
    "pins.show",
];

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    fn on_button(a: &Studio) -> Option<&'static str> {
        a.pins_chosen().is_none().then_some("Choose a button of the bar first")
    }
    r.section("Pinned commands", Context::Global, 0);
    r.add("pins.show", &[], "Show pinned commands", "Show or hide the bar with your commands in this window", Call(Studio::pins_show));
    r.add("pins.focus", &[], "Go to pinned commands", "Give the bar the keys: the arrows choose a button, Enter uses it", Call(Studio::pins_focus));
    r.add("pins.add", &[], "Pin a command", "Choose commands for the bar from a list of all", Call(|a| a.show_list(Scope::Pins)));
    r.section("Pinned commands", Context::Pins, 0);
    r.add("pins.previous", &["Left"], "Previous pinned command", "Choose the button before", Call(|a| a.pins_step(-1))).repeats();
    r.add("pins.next", &["Right"], "Next pinned command", "Choose the button after", Call(|a| a.pins_step(1))).repeats();
    r.add("pins.first", &["Home"], "First pinned command", "Choose the first button of the bar", Call(|a| a.pins_step(i32::MIN)));
    r.add("pins.last", &["End"], "Last pinned command", "Choose the last button of the bar", Call(|a| a.pins_step(i32::MAX)));
    r.add("pins.use", &["Enter", "Keypad Enter"], "Use pinned command", "Run the chosen button, and give the keys back", Call(Studio::pins_use));
    r.add("pins.earlier", &["Ctrl+Left"], "Move button to the left", "Change places with the button before", Call(|a| a.pins_shift(-1))).when(on_button).repeats();
    r.add("pins.later", &["Ctrl+Right"], "Move button to the right", "Change places with the button after", Call(|a| a.pins_shift(1))).when(on_button).repeats();
    r.add("pins.remove", &["Delete", "Backspace"], "Take button off the bar", "Unpin the chosen command", Call(Studio::pins_remove)).when(on_button);
    r.add("pins.leave", &["Esc"], "Leave pinned commands", "Give the keys back to the page", Call(|a| { a.desk.pins.focus = None; Ok(()) }));
}
/// Whether a command makes sense as a button. Moving in a text or a list, and
/// in the bar itself, does not.
pub fn fits(command: usize) -> bool {
    let c = &registry().list[command];
    !c.context.fixed() && c.context != Context::Pins
}
pub fn describe(part: Part) -> String {
    match part {
        Part::Button(i) => {
            let c = &registry().list[usize::from(i)];
            told!("{name}. Right-click for its place, Ctrl+drag moves it", name = c.name)
        }
        Part::Add => say("Choose a command for the bar").into(),
        Part::More(true) => say("Show the buttons after these").into(),
        Part::More(false) => say("Show the buttons before these").into(),
        Part::Ground => say("Commands that you pinned").into(),
    }
}

impl Studio {
    /// Height of the bar in this window.
    pub fn pins_room(&self) -> f32 {
        match (self.desk.pins.kept.shown, self.touch_mode()) {
            (false, _) => 0.,
            (true, true) => crate::workspace::STRIP_KEYS,
            (true, false) => crate::workspace::PINS,
        }
    }
    /// The bar has the keys.
    pub(super) fn pins_focused(&self) -> bool {
        self.desk.pins.kept.shown && self.desk.pins.focus.is_some()
    }
    /// The command of the button with the keys.
    pub(super) fn pins_chosen(&self) -> Option<usize> {
        let at = self.desk.pins.focus.filter(|_| self.pins_focused())?;
        self.desk.pins.commands().get(at).copied()
    }
    /// The button with the keys, or the one that adds others.
    pub fn pins_point(&self) -> Option<Part> {
        self.pins_focused().then(|| {
            let i = self.pins_chosen();
            i.map_or(Part::Add, |i| Part::Button(i as u16))
        })
    }
    fn pins_show(&mut self) -> Result<()> {
        let bar = &mut self.desk.pins;
        (bar.kept.shown, bar.focus) = (!bar.kept.shown, None);
        self.status = match (bar.kept.shown, bar.kept.list.is_empty()) {
            (true, true) => "Choose + to pin a command, or press Insert on one in the palette",
            (true, false) => "Pinned commands are shown",
            _ => "Pinned commands are hidden",
        }
        .into();
        Ok(())
    }
    fn pins_focus(&mut self) -> Result<()> {
        self.release()?;
        self.desk.pins.kept.shown = true;
        self.pins_go(0);
        Ok(())
    }
    pub(super) fn pins_go(&mut self, at: usize) {
        let count = self.desk.pins.commands().len();
        self.desk.pins.focus = Some(at.min(count));
        self.pins_say();
    }
    fn pins_say(&mut self) {
        self.status = match self.pins_chosen() {
            Some(i) => {
                let why = self.command_blocked(i);
                let name = &registry().list[i].name;
                match why {
                    Some(why) => said!("{name}   •   Not now: {why}", name, why),
                    None => said!("{name}   •   Enter uses it, Ctrl+arrows move it", name),
                }
            }
            None => say("Pin a command   •   Enter opens the list").into(),
        };
    }
    fn pins_step(&mut self, d: i32) -> Result<()> {
        let count = self.desk.pins.commands().len() as i64;
        let at = self.desk.pins.focus.unwrap_or(0) as i64;
        self.pins_go((at + i64::from(d)).clamp(0, count) as usize);
        Ok(())
    }
    fn pins_shift(&mut self, d: i32) -> Result<()> {
        let (count, bar) = (self.desk.pins.commands().len(), &mut self.desk.pins);
        let at = bar.focus.unwrap_or(0);
        let to = at.saturating_add_signed(d as isize).min(count.saturating_sub(1));
        bar.put(at, to);
        self.pins_go(to);
        Ok(())
    }
    fn pins_remove(&mut self) -> Result<()> {
        let at = self.desk.pins.focus.unwrap_or(0);
        let i = self.pins_chosen().context("Choose a button of the bar first")?;
        self.pins_toggle(i)?;
        let left = self.desk.pins.commands().len();
        self.desk.pins.focus = Some(at.min(left.saturating_sub(1)));
        Ok(())
    }
    fn pins_use(&mut self) -> Result<()> {
        match self.pins_chosen() {
            Some(i) => self.pins_run(i),
            None => {
                self.desk.pins.focus = None;
                self.show_list(Scope::Pins)
            }
        }
    }
    /// What the button does is about whatever had the keys before.
    fn pins_run(&mut self, i: usize) -> Result<()> {
        self.desk.pins.focus = None;
        if let Some(why) = self.command_blocked(i) {
            bail!("{name}: {why}", name = registry().list[i].name, why);
        }
        self.command_run(i, 1)
    }
    /// Why a command cannot be a button.
    pub(super) fn pins_refusal(&self, i: usize) -> Option<&'static str> {
        if !fits(i) {
            return Some("This works only while the keys are where it belongs");
        }
        let bar = &self.desk.pins;
        let full = !bar.has(i) && bar.kept.list.len() >= MOST;
        full.then_some("The bar is full. Take a button off first")
    }
    /// Pin a command, or take it off.
    pub(super) fn pins_toggle(&mut self, i: usize) -> Result<()> {
        if let Some(why) = self.pins_refusal(i) {
            bail!("{why}", why);
        }
        let c = &registry().list[i];
        let bar = &mut self.desk.pins;
        self.status = if bar.has(i) {
            bar.kept.list.retain(|p| *p != c.id);
            said!("{name} is off the bar", name = c.name)
        } else {
            bar.kept.list.push(c.id.to_string());
            // Whoever pins something wants to see it.
            bar.kept.shown = true;
            said!("{name} is on the bar", name = c.name)
        };
        Ok(())
    }

    // -------------------------------------------------------------- lists

    pub(super) fn pins_entries(&self, scope: Scope) -> Vec<Entry> {
        let line = |n: usize, i: usize, why| {
            let c = &registry().list[i];
            Entry {
                name: c.name.to_string(),
                category: say(c.category).into(),
                about: c.about.to_string(),
                keys: self.key_text(&c.id),
                why,
                pick: Pick::Listed(scope, n),
            }
        };
        if scope == Scope::PinMenu {
            let layers = self.layers_below();
            let row = |(n, id): (usize, &&str)| line(n, index(id), self.blocked_in(index(id), &layers));
            return MENU.iter().enumerate().map(row).collect();
        }
        let mine = self.desk.pins.commands();
        // Those on the bar come first, in their order.
        let rest = (0..registry().list.len()).filter(|i| !mine.contains(i));
        let all = mine.iter().copied().chain(rest).filter(|i| fits(*i));
        all.map(|i| line(i, i, self.pins_refusal(i))).collect()
    }
    pub(super) fn pins_picked(&mut self, scope: Scope, n: usize) -> Result<()> {
        match scope {
            Scope::PinMenu => {
                let id = MENU.get(n).context("This is no longer available")?;
                self.perform(index(id))
            }
            _ => self.pins_toggle(n),
        }
    }

    // ------------------------------------------------------------ pointer

    pub(super) fn pins_press(&mut self, part: Part) -> Result<()> {
        let own = |i: u16| usize::from(i);
        match part {
            Part::Button(i) if self.midi.roll.mods.ctrl => {
                self.desk.pins.grab = Some(i);
                Ok(())
            }
            Part::Button(i) => self.pins_run(own(i)),
            Part::Add => self.show_list(Scope::Pins),
            Part::More(on) => {
                self.pins_wheel(if on { -1. } else { 1. });
                Ok(())
            }
            Part::Ground => Ok(()),
        }
    }
    /// The list of what can be done with a button.
    pub(super) fn pins_menu(&mut self, part: Part) -> Result<()> {
        if let Part::Button(i) = part {
            let all = self.desk.pins.commands();
            let at = all.iter().position(|c| *c == usize::from(i));
            self.desk.pins.focus = at;
            return self.show_list(Scope::PinMenu);
        }
        Ok(())
    }
    pub(super) fn pins_wheel(&mut self, up: f32) {
        let bar = &mut self.desk.pins;
        // A button with the keys would come back into view.
        bar.focus = None;
        let last = bar.commands().len().saturating_sub(1);
        let first = bar.first.get();
        bar.first.set(if up > 0. { first.saturating_sub(1) } else { (first + 1).min(last) });
    }
    /// Drag a button past its neighbours.
    pub(super) fn pins_motion(&mut self, x: f32) -> bool {
        let Some(held) = self.desk.pins.grab else {
            return false;
        };
        let over = self.hits.iter().find_map(|h| match h.action {
            Action::Pins(Part::Button(i)) if x >= h.x && x < h.x + h.w => Some((i, *h)),
            _ => None,
        });
        let all = self.desk.pins.commands();
        let place = |i: u16| all.iter().position(|c| *c == usize::from(i));
        if let Some((i, h)) = over.filter(|o| o.0 != held) {
            if let (Some(from), Some(to)) = (place(held), place(i)) {
                // Past the middle, so that buttons of any width do not flicker.
                let past = match to > from {
                    true => x > h.x + h.w / 2.,
                    false => x < h.x + h.w / 2.,
                };
                if past {
                    self.desk.pins.put(from, to);
                    // Until the next frame the old places would send it back.
                    self.hits.retain(|h| !matches!(h.action, Action::Pins(_)));
                }
            }
        }
        true
    }
    pub(super) fn pins_release(&mut self) {
        self.desk.pins.grab = None;
    }
    pub fn pins_held(&self) -> Option<u16> {
        self.desk.pins.grab
    }
}

#[cfg(test)]
#[path = "pins_tests.rs"]
mod tests;
