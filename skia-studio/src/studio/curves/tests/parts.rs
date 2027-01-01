// SPDX-License-Identifier: GPL-3.0-or-later
//! The drawn wave of Parts in the window for drawn curves. It has no curve of
//! its own until somebody draws one, and is only there while it is played.
use super::*;
use crate::audio::{
    instruments::{Kind as Sound, Patch},
    wavetable::supply,
};

fn patch(a: &Studio) -> &Patch {
    let lane = &a.now.session.tracks[0].lane;
    lane.sequence.as_ref().unwrap().patch.as_ref().unwrap()
}
fn parts(dir: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let voice = session::Voice::Saw;
    let mut seq = session::sequence::Sequence::new(120, 1);
    seq.notes = vec![session::Note {
        tick: 0,
        key: 57,
        len: 1500,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    a.now.session.tracks = vec![session::sequence_track("Keys".into(), seq, voice, 0, &[])?];
    begin(&mut a, dir);
    let lane = &mut a.now.session.tracks[0].lane;
    lane.sequence
        .as_mut()
        .unwrap()
        .play_with(Patch::new(Sound::Parts));
    a.tidy();
    a.now.track = 0;
    a.open_instrument()?;
    see(&mut a);
    Ok(a)
}
fn choose(a: &mut Studio, value: &str) -> Result<()> {
    // The page with the further oscillators, by its control.
    for _ in 0..8 {
        let tools = a.midi_tools();
        if tools.iter().any(|t| t.label == "Instead") {
            break;
        }
        a.midi_tool(0, 1)?;
    }
    for _ in 0..5 {
        let tools = a.midi_tools();
        let i = tools
            .iter()
            .position(|t| t.label == "Instead")
            .context("No such setting")?;
        if tools[i].value == value {
            see(a);
            return Ok(());
        }
        a.midi_tool(i, 1)?;
    }
    bail!("There is no {value}")
}

#[test]
fn the_wave_of_parts_is_drawn_in_the_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = parts(dir.path())?;
    // Nothing of it is there while something else is played.
    let edit = Action::Command(commands::index("shape.edit") as u16);
    assert!(a.curves_open().is_err());
    assert!(a.hits.iter().all(|h| h.action != edit));
    choose(&mut a, "Drawn wave")?;
    assert!(patch(&a).drawn.is_none(), "as the module has it at first");
    click(&mut a, edit)?;
    assert!(a.drawing());
    see(&mut a);
    let (from, first) = (steps(&a), drawing(&a));
    let before = render(&a.now.session)?;
    assert!(before.iter().any(|x| x.abs() > 0.01));
    let (p, q) = (spot(&a, 0), place(&a, first.points[0].at, 0.7));
    drag(&mut a, p, q)?;
    assert_eq!(steps(&a), from + 1);
    let d = drawing(&a);
    assert!(
        d != first && (d.points[0].level - 0.7).abs() < 0.13,
        "{d:?}"
    );
    assert!(patch(&a).drawn.is_some());
    // What is drawn is heard.
    assert!(render(&a.now.session)? != before);
    // It is saved, opened again and one step back it is as it was.
    let path = dir.path().join("Kept.tcs");
    a.now.session.save(&path, true)?;
    let again = Session::open(&path)?;
    let kept = again.tracks[0]
        .lane
        .sequence
        .as_ref()
        .unwrap()
        .patch
        .clone();
    assert!(kept.as_deref() == Some(patch(&a)));
    key(&mut a, "Ctrl+Z")?;
    assert_eq!((drawing(&a), patch(&a).drawn.is_none()), (first, true));
    // Every picture of the list can be heard here.
    settle(&mut a)?;
    key(&mut a, "P")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(patch(&a).drawn.is_some());
    // Whatever takes its place closes the window.
    key(&mut a, "Ctrl+Z")?;
    let goal = crate::studio::midi::instrument::waves::Goal::Oscillator(0, Default::default(), 0);
    a.waves_land(
        supply::own(3).context("No table")?.clone(),
        "Test",
        browser::take::Target::Wave(goal),
    )?;
    see(&mut a);
    assert!(!a.drawing() && a.curves_open().is_err());
    Ok(())
}
