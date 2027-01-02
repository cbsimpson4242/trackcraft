// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that a window can show is told to a screen reader: every text,
//! every value and every spot that answers the pointer, with a name, once, and
//! in the order of reading. The states are those of `windows_small_tests.rs`.
use super::{small::*, *};
use crate::studio::access::holes::{texts, Judge};
use std::collections::{BTreeMap, BTreeSet};

/// What was found, by its kind, and where that was.
#[derive(Default)]
struct Found(BTreeMap<String, BTreeMap<String, BTreeSet<String>>>, usize);
impl Found {
    fn look(&mut self, a: &mut Studio, what: &str) {
        let _ = a.tick();
        self.judge(a, what);
    }
    /// As it is right now, without what threads have to say.
    fn judge(&mut self, a: &mut Studio, what: &str) {
        a.access_listen();
        for (w, id) in a.window_ids().into_iter().enumerate() {
            // What was drawn first may be laid out for another size.
            marked(a, id, 1.);
            let marks = marked(a, id, 1.);
            self.1 += 1;
            let judge = Judge::new(a);
            for h in judge.holes(w, &texts(&marks)) {
                let all = self.0.entry(h.kind).or_default();
                all.entry(h.what).or_default().insert(format!("{what}, window {w}"));
            }
            if judge.focus().is_none() {
                let all = self.0.entry("no focus".into()).or_default();
                all.entry(String::new()).or_default().insert(what.into());
            }
        }
    }
    fn none(self) -> Result<()> {
        let mut lines = vec![];
        for (kind, all) in &self.0 {
            lines.push(format!("{kind}: {} things", all.len()));
            for (what, at) in all.iter().take(12) {
                lines.push(format!("  {what}: {} times, first {}", at.len(), at.first().unwrap()));
            }
        }
        ensure!(lines.is_empty(), "in {} pictures\n{}", self.1, lines.join("\n"));
        ensure!(self.1 > 20, "only {} pictures", self.1);
        Ok(())
    }
}
pub(super) fn pages_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    every_place(profile, &mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
pub(super) fn shown_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    every_panel(profile, &mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
/// A test for each arrangement, so that they run side by side.
macro_rules! arrangements {
    ($($pages:ident $shown:ident $n:literal)*) => { $(
        #[test]
        fn $pages() -> Result<()> {
            pages_in(PROFILES[$n])
        }
        #[test]
        fn $shown() -> Result<()> {
            shown_in(PROFILES[$n])
        }
    )* };
}
arrangements! {
    pages_are_told_in_one_window panels_are_told_in_one_window 0
    pages_are_told_on_a_small_display panels_are_told_on_a_small_display 1
    pages_are_told_on_a_tablet panels_are_told_on_a_tablet 2
    pages_are_told_beside_the_mixer panels_are_told_beside_the_mixer 3
    pages_are_told_beside_the_arrangement panels_are_told_beside_the_arrangement 4
    pages_are_told_in_a_studio panels_are_told_in_a_studio 5
    pages_are_told_on_three_displays panels_are_told_on_three_displays 6
}
macro_rules! also {
    ($($name:ident $every:ident)*) => { $(
        #[test]
        pub(super) fn $name() -> Result<()> {
            let mut found = Found::default();
            $every(&mut |a, what| {
                found.look(a, what);
                Ok(())
            })?;
            found.none()
        }
    )* };
}
also! {
    whatever_a_command_opens_is_told every_opening
    every_question_is_told every_question
    what_explains_the_program_is_told every_hint
}

/// Threads work out what the browser finds, so a picture of it can come before
/// they answer or after that. It is told at both times, with the keys in any
/// column, as the panel with one column and as the window with all of them.
#[test]
fn the_browser_is_told_before_and_after_it_has_found_something() -> Result<()> {
    use crate::studio::browser::{tests::settle, Place, RESULTS};
    let mut found = Found::default();
    for place in [Place::Panel, Place::Popup] {
        let new = || -> Result<Studio> {
            let mut a = wide(4)?;
            a.browser_show(place, None)?;
            ensure!(a.browser.shown == Some(place), "{:?}", a.browser.shown);
            Ok(a)
        };
        for focus in 0..=RESULTS {
            let mut a = new()?;
            ensure!(a.browser.found.is_none(), "It was not asked yet");
            a.browser.focus = focus;
            found.judge(&mut a, &format!("{place:?}, {focus}, before"));
        }
        let mut a = new()?;
        settle(&mut a)?;
        let full = (0..RESULTS).filter(|k| !a.browser.column(*k).is_empty()).count();
        let most = (0..RESULTS).map(|k| a.browser.column(k).len()).max();
        ensure!(most > Some(120), "No column is long: {most:?}");
        ensure!(full > 3 && a.browser.count() > 20, "{full} columns hold something");
        for focus in 0..=RESULTS {
            a.browser.focus = focus;
            found.judge(&mut a, &format!("{place:?}, {focus}, after"));
            // The wheel goes to the end of the other columns.
            for k in (0..RESULTS).filter(|k| place == Place::Popup && *k != focus) {
                a.browser.values[k].1 = a.browser.column(k).len().saturating_sub(6);
            }
            found.judge(&mut a, &format!("{place:?}, {focus}, after the wheel"));
            a.browser.values = Default::default();
            if focus < RESULTS && !a.browser.column(focus).is_empty() {
                a.browser_value(focus, 0)?;
                settle(&mut a)?;
                found.judge(&mut a, &format!("{place:?}, {focus}, chosen"));
                a.browser_value(focus, 0)?;
                settle(&mut a)?;
            }
        }
    }
    found.none()
}

/// What a command opens takes the keys, and gives them back to where they were
/// as soon as it is closed with Esc.
#[test]
fn what_opens_gives_the_keys_back() -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut lost: BTreeMap<String, String> = BTreeMap::new();
    let all = &commands::registry().list;
    let mut tried = vec![0; all.len()];
    let place = |a: &mut Studio| -> Result<(String, String)> {
        let _ = a.tick();
        a.access_listen();
        for id in a.window_ids() {
            marked(a, id, 1.);
        }
        Judge::new(a).place().context("nothing has the focus")
    };
    for (name, state) in commands::tests::states() {
        let here = state()?;
        for (i, c) in all.iter().enumerate() {
            let known = tried[i] > 2 || !commands::tests::harmless(c);
            if known || here.blocked_in(i, &here.layers()).is_some() {
                continue;
            }
            tried[i] += 1;
            let mut a = state()?;
            // Some of these places have a thing open that Esc closes as well.
            if over(&a).is_some() {
                continue;
            }
            let from = place(&mut a)?;
            if a.perform(i).is_err() {
                continue;
            }
            let Some(what) = over(&a).filter(|w| seen.insert(w.clone())) else {
                continue;
            };
            let on = place(&mut a)?;
            for _ in 0..4 {
                if over(&a).is_some() {
                    crate::studio::shell_tests::key(&mut a, "Esc")?;
                }
            }
            let back = place(&mut a)?;
            let told = format!("{} on {name}", c.id);
            if on.0 == from.0 {
                lost.insert(format!("{what} takes no keys"), told);
            } else if over(&a).is_some() {
                lost.insert(format!("{what} stays"), told);
            } else if back.0 != from.0 {
                lost.insert(format!("{what}: from {} to {}", from.1, back.1), told);
            }
        }
    }
    ensure!(seen.len() > 20, "only {} things were opened", seen.len());
    let lines: Vec<_> = lost.iter().map(|(k, v)| format!("{k} ({v})")).collect();
    ensure!(lines.is_empty(), "{}", lines.join("\n"));
    Ok(())
}
