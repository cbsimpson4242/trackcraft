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
    // Names of the sounds, and names that somebody gave or a kit came with.
    let (sounds, given) = (["Low tom", "Mid tom", "H tom"], ["D conga", "S conga", "B conga"]);
    for (own, want) in [(false, sounds), (true, given)] {
        let mut a = Studio::new(None)?;
        let mut q = Sequence::new(120, 1);
        let mut p = Patch::new(Kind::Drums);
        (0..20).for_each(|i| p.dress(i, 1 + i));
        p.pads.resize_with(20, Default::default);
        for (pad, name) in p.pads.iter_mut().zip(["Deep", "Soft", "Bright"].iter().cycle()) {
            if own {
                pad.name = format!("{name} conga");
            }
        }
        let toms = p.key_of(8);
        q.play_with(p);
        a.now.session.tracks = vec![instrument_track("Kit".into(), q, 0, vec![])?];
        a.tidy();
        a.action(Tab(Tab::Notes))?;
        // An empty clip opens at the first pad, and these lie further up.
        see(&mut a);
        a.midi.roll.show_octave(toms);
        let (all, short) = words(&mut a);
        for n in want {
            assert!(all.iter().any(|t| t == n) && !short.iter().any(|t| t == n), "{n}: {all:?}");
        }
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

/// Notes on a track of audio are silent until an instrument plays them, and
/// the editor of these notes says so like the inspector.
#[test]
fn notes_without_an_instrument_name_none_in_their_editor() -> Result<()> {
    let hum = session::create("Hum".into(), |w| {
        (0..2 * RATE).try_for_each(|i| Ok(w.write_sample((i as f32 * 0.01).sin() * 0.1)?))
    })?;
    let s = Session {
        tracks: vec![hum],
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Hum".into());
    a.clip_draw(&[0], 96_000, 192_000)?;
    a.action(Tab(Tab::Notes))?;
    let (all, _) = words(&mut a);
    let plays = all.iter().position(|t| t == "Plays").context("the line of the editor")?;
    assert_eq!(all[plays + 1], "No instrument", "{all:?}");
    let notes = a.now.session.tracks[0].lane.sequence.as_mut();
    notes.context("its notes")?.play_with(Patch::new(Kind::Parts));
    let (all, _) = words(&mut a);
    let plays = all.iter().position(|t| t == "Plays").context("the line of the editor")?;
    assert_ne!(all[plays + 1], "No instrument");
    Ok(())
}

/// The wave behind the notes of a clip is the sound of the program's own
/// instruments. A track that a plug-in plays does not sound like it.
#[test]
fn clips_that_a_plugin_plays_show_no_wave_of_another_instrument() -> Result<()> {
    let _setup = audio::plugins::tests::setup();
    let plugin = audio::plugins::studio_tests::studio("multi");
    for own in [true, false] {
        let mut a = in_roll()?;
        a.action(Tab(Tab::Devices))?;
        let i = a.now.track;
        a.now.session.tracks[i].lane.plugin = (!own).then(|| plugin.clone());
        let mut shown = vec![];
        for level in [0.9f32, 0.] {
            let stored = &mut a.now.session.tracks[i].media;
            let all = stored.frames;
            let other = session::create("Other".into(), |w| {
                (0..all * 2).try_for_each(|_| Ok(w.write_sample(level)?))
            })?;
            *stored = other.media;
            let b = look(&mut a, (1440, 900));
            shown.push(b.peek_pixels().context("a picture")?.bytes().context("its bytes")?.to_vec());
        }
        assert_eq!(shown[0] != shown[1], own);
    }
    Ok(())
}
