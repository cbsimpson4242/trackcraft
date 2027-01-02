// SPDX-License-Identifier: GPL-3.0-or-later
//! A tool for as long as its key is down. A tap of the key takes the tool in
//! hand, as ever. If the key stays down, or the tool is used meanwhile, the
//! tool from before comes back when the key is let go. The same goes for a
//! finger that rests on the button of a tool while another one works with it.
use super::*;
use std::time::Duration;

/// A key that is down for longer than this only lends its tool.
pub const TAP: Duration = Duration::from_millis(300);

/// What holds a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Key(sdl2::keyboard::Keycode),
    Finger(crate::touch::Id),
}
/// Every tool in hand, with the way that the pencil draws in lanes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct All(displays::InHand, strands::Tool);
#[derive(Clone, Debug)]
struct Loan {
    by: By,
    /// The window it is for. Each has tools of its own.
    window: u32,
    before: All,
    after: All,
    since: Instant,
    used: bool,
    /// The key is up, and what it lent goes back when the gesture is over.
    over: bool,
}
#[derive(Clone, Debug, Default)]
pub(in crate::studio) struct Loans {
    all: Vec<Loan>,
    /// The key that lets the audition tool sound.
    sounds: Option<(sdl2::keyboard::Keycode, Instant)>,
}
impl Loans {
    /// The window whose tools go back with this key.
    pub fn window(&self, key: sdl2::keyboard::Keycode) -> Option<u32> {
        let mine = |l: &&Loan| l.by == By::Key(key) && !l.over;
        self.all.iter().find(mine).map(|l| l.window)
    }
    pub fn sounding(&self) -> bool {
        self.sounds.is_some()
    }
}
/// Put back what a loan changed, unless something else was taken since.
fn back<T: PartialEq + Copy>(now: &mut T, before: T, after: T) {
    if before != after && *now == after {
        *now = before;
    }
}
fn each(now: &mut All, before: &All, after: &All) {
    let (n, b, a) = (&mut now.0, &before.0, &after.0);
    back(&mut n.arrange, b.arrange, a.arrange);
    back(&mut n.audio, b.audio, a.audio);
    back(&mut n.curve, b.curve, a.curve);
    // Pointer and pencil are one tool of the roll that is told apart by this.
    let roll = |x: &displays::InHand| (x.notes, x.select);
    let mut own = roll(n);
    back(&mut own, roll(b), roll(a));
    (n.notes, n.select) = own;
    back(&mut now.1, before.1, after.1);
}

impl Studio {
    fn all_in_hand(&self) -> All {
        let hands = displays::InHand {
            arrange: self.hands.arrange,
            audio: self.hands.audio,
            curve: self.hands.curve,
            notes: self.midi.roll.tools.tool,
            select: self.midi.roll.select,
        };
        All(hands, self.arrange.strands.draws)
    }
    /// Take a tool in hand with a key or a finger that may stay there.
    pub(in crate::studio) fn tool_borrow<T>(
        &mut self,
        by: By,
        take: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.tools_return();
        // If the key is down already, nobody said that it came up.
        self.hands.loans.all.retain(|l| l.by != by);
        let before = self.all_in_hand();
        let done = take(self)?;
        let after = self.all_in_hand();
        if before != after {
            self.hands.loans.all.push(Loan {
                by,
                window: self.window_id(),
                before,
                after,
                since: Instant::now(),
                used: false,
                over: false,
            });
        }
        Ok(done)
    }
    /// A tool is used, so those that are lent are not there to stay.
    pub(in crate::studio) fn tools_used(&mut self) {
        self.tools_return();
        self.hands.loans.all.iter_mut().for_each(|l| l.used = true);
    }
    /// The key or the finger is gone. Fingers say for how long they were there.
    pub(in crate::studio) fn tool_let_go(&mut self, by: By, down: Option<Duration>) {
        if let Some((key, since)) = self.hands.loans.sounds {
            if by == By::Key(key) {
                self.hands.loans.sounds = None;
                if since.elapsed() > TAP && self.listens() {
                    self.tool_cancel();
                }
            }
        }
        let all = &mut self.hands.loans.all;
        let Some(n) = all.iter().position(|l| l.by == by && !l.over) else {
            return;
        };
        if !all[n].used && down.unwrap_or(all[n].since.elapsed()) <= TAP {
            // A tap. What it took stays, also for those that came later.
            all.remove(n);
            return;
        }
        all[n].over = true;
        self.tools_return();
    }
    /// No key and no finger is down any more, as far as anyone can tell.
    pub(in crate::studio) fn tools_lost(&mut self) {
        self.hands.loans.sounds = None;
        let all: Vec<By> = self.hands.loans.all.iter().map(|l| l.by).collect();
        for by in all {
            for l in &mut self.hands.loans.all {
                l.used = true;
            }
            self.tool_let_go(by, None);
        }
    }
    /// The key that was pressed last lets something sound.
    pub(in crate::studio) fn tool_sounds(&mut self, key: sdl2::keyboard::Keycode) {
        if self.listens() {
            self.hands.loans.sounds = Some((key, Instant::now()));
        }
    }
    /// A gesture keeps the tool that it began with.
    fn tool_works(&self) -> bool {
        self.hands.stroke.is_some() && !self.listens_alone()
            || self.drag.is_some()
            || self.arrange.dragging()
            || self.midi.roll.holding()
    }
    /// Give back what is no longer lent.
    pub(in crate::studio) fn tools_return(&mut self) {
        let here = self.window_id();
        while let Some(n) = self
            .hands
            .loans
            .all
            .iter()
            .position(|l| l.over && l.window == here)
        {
            if self.tool_works() {
                return;
            }
            let gone = self.hands.loans.all.remove(n);
            // Whoever borrowed after this gives back what was there before.
            for l in &mut self.hands.loans.all[n..] {
                each(&mut l.before, &gone.before, &gone.after);
            }
            let mut now = self.all_in_hand();
            each(&mut now, &gone.before, &gone.after);
            let All(hands, draws) = now;
            (self.hands.arrange, self.hands.audio) = (hands.arrange, hands.audio);
            self.hands.curve = hands.curve;
            let roll = &mut self.midi.roll;
            (roll.tools.tool, roll.select) = (hands.notes, hands.select);
            self.arrange.strands.draws = draws;
            let editor = self.tool_editor();
            if let Some(tool) = self.tool_of(editor) {
                self.status = said!("{tool} in {editor}", tool = tool.name(), editor = editor.name());
            }
        }
    }
}
/// Commands that take a tool in hand.
pub(in crate::studio) fn lends(c: &commands::Command) -> bool {
    use roll::{tools::Act, Key};
    let own = Tool::ALL.iter().any(|t| t.command() == c.id);
    let desk = matches!(c.run, commands::Run::Note(Key::Desk(Act::Pick(_), _)));
    own || desk || c.id.starts_with("lanes.tool-")
}

#[cfg(test)]
#[path = "lent_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "away_tests.rs"]
mod away;
