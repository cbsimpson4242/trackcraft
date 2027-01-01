// SPDX-License-Identifier: GPL-3.0-or-later
//! What somebody found who edited notes by the help alone: words that say what
//! happens, and notes and names that stay in sight.
use super::{shell_tests::*, tools::tests::*, *};
use crate::{
    audio::instruments::{Kind, Patch},
    paint::marks::{self, Mark},
    session::{
        notefx::{Chain, Device, Kind as Effect},
        sequence::{instrument_track, Sequence},
    },
};

/// Every text in a picture of the window, whole or shortened.
fn words(a: &mut Studio) -> (Vec<String>, Vec<String>) {
    marks::watch();
    see(a);
    let (mut all, mut short) = (vec![], vec![]);
    for m in marks::taken() {
        match m {
            Mark::Text { text, .. } => all.push(text),
            Mark::Short(whole, ..) => short.push(whole),
            _ => {}
        }
    }
    (all, short)
}

#[test]
fn the_line_of_the_pencil_says_what_alt_does_to_notes() {
    use tools::{hint, Editor, Tool};
    assert!(hint(Editor::Curve, Tool::Pencil).contains("Alt erases"));
    let notes = hint(Editor::Notes, Tool::Pencil);
    assert!(!notes.contains("erases"), "{notes}");
    assert!(notes.contains("Alt leaves the grid"), "{notes}");
}

#[test]
fn step_input_without_a_port_names_the_letters() -> Result<()> {
    let mut a = in_roll()?;
    a.roll_command(roll::Key::Desk(roll::tools::Act::Steps, 1))?;
    let key = a.key_text("keys.piano");
    assert!(!key.is_empty() && a.status.contains(&key), "{}", a.status);
    Ok(())
}

/// The lane takes its room from the notes. The chosen one does not go with it.
#[test]
fn a_chosen_note_stays_in_view_when_the_expression_lane_opens() -> Result<()> {
    let mut a = in_roll()?;
    let grid = a.roll_grid();
    let f = a.midi.roll.frame(grid);
    let key = f.lines().min().unwrap() as u8;
    a.midi.roll.cursor = (1920 * 2, key);
    once(&mut a, "draw", |a| super::shell_tests::key(a, "Enter"))?;
    assert_eq!(a.midi.roll.count(), 1);
    let n = a.midi.roll.notes()[a.midi.roll.first().unwrap()];
    see(&mut a);
    super::shell_tests::key(&mut a, "K")?;
    for _ in 0..4 {
        see(&mut a);
        a.tick()?;
    }
    let less = a.roll_grid();
    assert!(less.h < grid.h, "{} {}", less.h, grid.h);
    let f = a.midi.roll.frame(less);
    let y = f.y(n.key.into());
    assert!(y >= less.y && y + f.row <= less.y + less.h + 0.5, "{y} {less:?}");
    // Afterwards one can scroll away from it.
    a.midi.roll.scroll(less, 0., 24.);
    let at = a.midi.roll.look_now();
    for _ in 0..4 {
        see(&mut a);
        a.tick()?;
    }
    assert_eq!(a.midi.roll.look_now(), at);
    Ok(())
}

/// Two toms are two names and not twice the word that they have in common.
#[test]
fn names_of_hits_are_told_apart() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut q = Sequence::new(120, 1);
    let mut p = Patch::new(Kind::Drums);
    (0..20).for_each(|i| p.dress(i, 1 + i));
    let base = p.key_of(0);
    q.play_with(p);
    a.now.session.tracks = vec![instrument_track("Kit".into(), q, 0, vec![])?];
    a.tidy();
    a.action(Tab(Tab::Notes))?;
    a.midi.roll.show_octave(base);
    see(&mut a);
    let (all, short) = words(&mut a);
    for n in ["Low tom", "Mid tom", "H tom", "L conga", "H conga"] {
        assert!(all.iter().any(|t| t == n) && !short.iter().any(|t| t == n), "{n}: {all:?}");
    }
    Ok(())
}

#[test]
fn a_container_of_notes_without_layers_says_that_nothing_is_heard() -> Result<()> {
    for kind in [Effect::Layers, Effect::Selector] {
        let mut a = Studio::new(None)?;
        a.midi_fx("", |c| *c = Chain(vec![Device::new(kind)]))?;
        a.open_note_effects()?;
        let (all, _) = words(&mut a);
        let said = all.iter().any(|t| t == "No layers yet, so no note is heard");
        assert!(said, "{kind:?}: {all:?}");
    }
    Ok(())
}
