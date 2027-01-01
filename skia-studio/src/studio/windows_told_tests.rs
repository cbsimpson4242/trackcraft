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
fn pages_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    every_place(profile, &mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
fn shown_in(profile: &str) -> Result<()> {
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
        fn $name() -> Result<()> {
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
