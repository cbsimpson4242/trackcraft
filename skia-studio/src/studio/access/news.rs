// SPDX-License-Identifier: GPL-3.0-or-later
//! What is said by itself: errors at once, and the status line, playing and
//! recording, and what a search finds when nothing else is being said. Only
//! the latest of a kind is of interest, and not more than a few in a second.
use super::{
    tree::{Node, Role, State, Tree},
    *,
};
use std::time::Duration;

/// Between two that do not interrupt, and between two that do.
const GAP: Duration = Duration::from_millis(600);
const HARD_GAP: Duration = Duration::from_millis(200);
/// Between two that differ only in their numbers, like the part that is done.
const COUNTING: Duration = Duration::from_secs(5);
/// The same error again is told again, but not for a key that is held.
const AGAIN: Duration = Duration::from_millis(900);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    State,
    Found,
    /// A switch that has not the focus.
    Switch,
    Status,
}
/// An announcement, and whether it interrupts.
pub(super) type Said = (String, bool);

#[derive(Debug, Default)]
pub(super) struct News {
    /// As they were when last looked at. None while nobody listens.
    seen: Option<[String; 3]>,
    hard: Option<String>,
    /// The last error, which comes in the status line as well.
    failed: String,
    waits: Vec<(Kind, String)>,
    /// When something was said, softly and otherwise, and what.
    soft_at: Option<Instant>,
    hard_at: Option<Instant>,
    last: String,
    last_hard: String,
}
fn bare(text: &str) -> String {
    text.chars().filter(|c| !c.is_ascii_digit()).collect()
}
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}
/// Whether the thing with the focus and what it is in say all of it already.
/// What comes after a gap tells of keys, and numbers are told by the value.
fn told(text: &str, t: &Tree, focus: usize) -> bool {
    let mut own = words(&t.nodes[focus].value);
    let mut at = focus;
    while at != 0 {
        own.extend(words(&t.nodes[at].name));
        at = t.nodes[at].parent;
    }
    let main = text.split("   ").next().unwrap_or(text);
    if t.nodes[focus].role == Role::Toggle {
        own.extend([say("on").into(), say("off").into()]);
    }
    let unit = |w: &String| matches!(w.as_str(), "db" | "l" | "r");
    let number = |w: &String| w.contains(|c: char| c.is_ascii_digit());
    let known = |w: &String| own.contains(w) || unit(w) || number(w);
    words(main).iter().all(known)
}
/// A switch that was turned by a key of its own, or two that go together.
/// Nothing if what has the focus tells of it.
pub(super) fn switched(old: &Tree, new: &Tree) -> Option<String> {
    let on = |n: &Node| n.state.has(State::PRESSED);
    if let Some(f) = new.focus().map(|i| &new.nodes[i]) {
        let was = &old.nodes[old.find(f.id)?];
        if was.name != f.name || was.value != f.value || was.state != f.state {
            return None;
        }
    }
    // The same one may be in several places. The first is told.
    let mut all: Vec<(&str, String)> = vec![];
    for n in new.nodes.iter().filter(|n| n.role == Role::Toggle) {
        let Some(i) = old.find(n.id) else { continue };
        let transport = matches!(n.name.as_str(), "Play" | "Record");
        if transport || on(n) == on(&old.nodes[i]) {
            continue;
        }
        let of = &new.nodes[n.parent].name;
        let of = of.split(',').next().unwrap_or(of);
        let text = told!("{name} {what}, {of}", name = n.name, what = if on(n) { "on" } else { "off" }, of = known(of));
        if !all.iter().any(|a| a.0 == n.name) {
            all.push((&n.name, text));
        }
    }
    let all: Vec<String> = all.into_iter().map(|a| a.1).collect();
    (1..=2).contains(&all.len()).then(|| all.join(", "))
}

impl News {
    /// Nobody listens. What changes meanwhile is not told later.
    pub fn rest(&mut self) {
        *self = Self::default();
    }
    pub fn fail(&mut self, text: &str) {
        let text = say::line(text);
        if !text.is_empty() {
            self.failed = text.clone();
            self.hard = Some(text);
        }
    }
    /// A switch was turned. The status line says it, or else this does.
    pub fn switch(&mut self, text: String) {
        let name = words(&text).into_iter().next().unwrap_or_default();
        self.waits.retain(|w| w.0 != Kind::Switch);
        let same = |w: &(Kind, String)| w.0 == Kind::Status && words(&w.1).contains(&name);
        if !self.waits.iter().any(same) {
            self.waits.push((Kind::Switch, text));
        }
    }
    /// Look at what there is: playing or not, what was found, the status line.
    pub fn look(&mut self, now: [String; 3], tree: &Tree) {
        let Some(seen) = &mut self.seen else {
            self.seen = Some(now);
            return;
        };
        let focus = tree.focus();
        let kinds = [Kind::State, Kind::Found, Kind::Status];
        for ((kind, old), new) in kinds.into_iter().zip(seen.iter_mut()).zip(now) {
            if *old == new {
                continue;
            }
            *old = new.clone();
            self.waits.retain(|w| w.0 != kind);
            let known = kind == Kind::Status && focus.is_some_and(|i| told(&new, tree, i));
            if new == self.failed {
                self.failed.clear();
                continue;
            }
            if new.is_empty() || known {
                continue;
            }
            self.waits.push((kind, new));
        }
        // "Playing" and a status line that says the same are said once.
        let state = self.waits.iter().find(|w| w.0 == Kind::State).cloned();
        if let Some((_, state)) = state {
            let same = |t: &str| words(t).first() == words(&state).first();
            self.waits.retain(|w| w.0 != Kind::Status || !same(&w.1));
        }
    }
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.hard.is_some() || !self.waits.is_empty()
    }
    /// What may be said by now.
    pub fn next(&mut self, now: Instant) -> Option<Said> {
        let since = |t: Option<Instant>| t.map_or(Duration::MAX, |t| now.duration_since(t));
        if let Some(text) = &self.hard {
            let gap = match *text == self.last_hard {
                true => AGAIN,
                false => HARD_GAP,
            };
            if since(self.hard_at) < gap {
                if gap == AGAIN {
                    self.hard = None;
                }
                return None;
            }
            let text = self.hard.take()?;
            self.last_hard = text.clone();
            (self.hard_at, self.soft_at) = (Some(now), Some(now));
            return Some((text, true));
        }
        let (kind, text) = self.waits.first()?;
        let counting = *kind == Kind::Status && bare(text) == bare(&self.last);
        if since(self.soft_at) < if counting { COUNTING } else { GAP } {
            return None;
        }
        let text = text.clone();
        self.waits.remove(0);
        self.last = text.clone();
        self.soft_at = Some(now);
        Some((text, false))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        tree::{mark, Role, State},
        *,
    };

    fn news(state: &str, found: &str, status: &str) -> [String; 3] {
        [state.into(), found.into(), status.into()]
    }
    fn tree(name: &'static str, value: &str) -> Tree {
        let mut t = Tree::new("Test");
        let mut n = Node::new(mark("x"), Role::Slider, name);
        n.value = value.into();
        n.state |= State::FOCUSED;
        t.add(0, n);
        t
    }

    #[test]
    fn the_latest_is_said_with_time_between_and_nothing_twice() {
        let (mut n, t) = (News::default(), tree("Cutoff", "1.2 kilohertz"));
        let at = Instant::now();
        n.look(news("Stopped", "", "Ready"), &t);
        assert!(!n.waits(), "the first look is no news");
        n.look(news("Playing", "", "Playing"), &t);
        assert_eq!(n.next(at), Some(("Playing".into(), false)));
        assert!(!n.waits());
        for i in 0..50 {
            n.look(news("Playing", "", &format!("Message {i} x")), &t);
            n.look(news("Playing", "", "Another"), &t);
        }
        assert_eq!(n.next(at + GAP / 2), None);
        assert_eq!(n.next(at + GAP), Some(("Another".into(), false)));
        // What the focus says by itself is left out.
        n.look(news("Playing", "", "Cutoff, 1.2 kilohertz"), &t);
        assert!(!n.waits());
        // Percentages are counted slowly.
        let at = at + 2 * GAP;
        n.look(news("Playing", "", "Export 1%"), &t);
        assert!(n.next(at).is_some());
        n.look(news("Playing", "", "Export 2%"), &t);
        assert_eq!(n.next(at + GAP), None);
        n.look(news("Playing", "", "Export 60%"), &t);
        assert_eq!(n.next(at + COUNTING), Some(("Export 60%".into(), false)));
    }
    #[test]
    fn an_error_goes_first_and_a_held_key_does_not_repeat_it() {
        let (mut n, t) = (News::default(), tree("", ""));
        let at = Instant::now();
        n.look(news("Stopped", "", ""), &t);
        n.fail("Stop recording first");
        n.look(news("Recording", "", "Stop recording first"), &t);
        assert_eq!(n.next(at), Some(("Stop recording first".into(), true)));
        for _ in 0..9 {
            n.fail("Stop recording first");
            assert_eq!(n.next(at + AGAIN / 2), None);
        }
        assert_eq!(n.next(at + GAP), Some(("Recording".into(), false)));
        n.fail("Stop recording first");
        assert!(n.next(at + AGAIN).is_some(), "pressed again, told again");
    }
}
