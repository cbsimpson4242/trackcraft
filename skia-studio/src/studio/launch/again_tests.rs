// SPDX-License-Identifier: GPL-3.0-or-later
//! The clip that plays starts again from the keys of the launcher and of the
//! editors, and what is edited waits for its next round if that is wanted.
use super::*;

fn run(r: &mut Rig, id: &str) -> Result<()> {
    r.app.perform(commands::index(id))?;
    r.out.settle();
    Ok(())
}
fn why(r: &Rig, id: &str) -> Option<&'static str> {
    r.app.blocked_in(commands::index(id), &[commands::Context::Global])
}
/// One bar of notes in the slot of the note track, playing since frame 0.
fn keys() -> Result<Rig> {
    let mut app = studio()?;
    app.now.session.set_launch_quantum(Quantum::Quarter);
    let mut r = Rig::new(app)?;
    r.app.now.session.use_phrases_everywhere()?;
    r.app.now.track = 2;
    r.app.live.slot = 0;
    let notes = (0..4).map(|k| session::Note {
        tick: k * session::PPQ,
        len: session::STEP,
        key: 60 + k as u8,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    });
    let notes: Vec<_> = notes.collect();
    r.app.grid_change("Notes", |s| {
        s.lay_notes(2, 0, 96_000, notes)?;
        s.set_slot(2, 0, Some(0))
    })?;
    r.key(Key::Enter(false))?;
    while r.state(2, 0) != Now::Playing {
        r.run(r.played + 1)?;
    }
    Ok(r)
}

#[test]
fn a_clip_starts_again_from_the_cursor_of_the_editor_that_shows_it() -> Result<()> {
    let mut r = keys()?;
    let at = r.app.live.heard[&2].frame;
    r.run(at + 30_000)?;
    assert_eq!(why(&r, "launcher.again"), None);
    assert!(why(&r, "launcher.again-cursor").is_some(), "no editor is open");
    assert!(!r.app.again_shown());
    r.app.slot_open()?;
    r.app.roll_sync();
    assert!(r.app.again_shown());
    r.app.midi.roll.cursor.0 = 2 * session::PPQ;
    run(&mut r, "launcher.again-cursor")?;
    r.run(at + 60_000)?;
    let e = r.app.live.heard[&2].clone();
    assert_eq!((e.frame, e.from), (at + 48_000, 48_000));
    // At once, and from the beginning.
    run(&mut r, "launcher.again-now")?;
    let asked = r.played;
    r.run(at + 90_000)?;
    let e = r.app.live.heard[&2].clone();
    assert_eq!(e.from, 0);
    assert!(e.frame >= asked && e.frame < asked + 12_000, "{}", e.frame);
    assert_eq!(r.app.live.count(2).unwrap().round, 1);
    // The clip of the arrangement has the same notes, so its cursor will do.
    r.app.midi.sheet.slot = None;
    assert!(r.app.again_shown());
    // Without a clip in the editor there is no cursor.
    r.app.now.clip = 9;
    assert!(r.app.again(true, false).is_err());
    // Nothing plays any more.
    r.app.halt(Some(2))?;
    r.run(r.played + 60_000)?;
    assert!(why(&r, "launcher.again").is_some());
    r.app.pause()
}

#[test]
fn the_audio_editor_has_a_cursor_to_start_from_too() -> Result<()> {
    let mut app = studio()?;
    app.now.session.set_launch_quantum(Quantum::Quarter);
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    r.run(60_000)?;
    assert_eq!(r.state(0, 0), Now::Playing);
    r.app.slot_open()?;
    r.app.wave.cursor = 31_000.;
    run(&mut r, "launcher.again-cursor")?;
    r.run(100_000)?;
    let e = r.app.live.heard[&0].clone();
    assert_eq!((e.frame % 24_000, e.from), (0, 31_000));
    let n = e.frame + 5_000;
    assert_eq!(r.at(n), mark(36_000));
    r.app.pause()
}

#[test]
fn edits_wait_for_the_next_round_where_that_is_set() -> Result<()> {
    let mut app = studio()?;
    app.now.session.set_launch_quantum(Quantum::Quarter);
    app.now.session.edit_slot(0, 0, |c| c.len = 48_000)?;
    // The first edit of an old project makes a new graph, which waits for
    // nothing.
    app.now.session.use_phrases_everywhere()?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    r.run(80_000)?;
    let at = r.app.live.heard[&0].frame;
    let chip = |r: &Rig| {
        let all = r.app.grid_chips();
        let c = all.into_iter().find(|c| c.knob == Knob::Edits).unwrap();
        (c.value, c.on)
    };
    assert_eq!(chip(&r), ("At once".to_string(), false));
    run(&mut r, "launcher.set.edits")?;
    assert_eq!(chip(&r), ("Next round".to_string(), true));
    r.app.grid_change("Moved", |s| s.edit_slot(0, 0, |c| c.offset = 50_000))?;
    r.run(at + 3 * 48_000)?;
    let edge = at + 48_000 * ((80_000 - at) / 48_000 + 1);
    for n in at + 1_000..at + 3 * 48_000 {
        let p = (n - at) % 48_000;
        let from = if n < edge { 0 } else { 50_000 };
        assert_eq!(r.at(n), mark(from + p), "frame {n}, edge {edge}");
    }
    // An edit of the notes alone keeps the count of the rounds.
    let was = r.app.live.count(0).unwrap().round;
    r.app.grid_change("Softer", |s| {
        s.edit_slot(0, 0, |c| c.level.gain = 0.5)
    })?;
    r.run(r.played + 48_000)?;
    assert_eq!(r.app.live.count(0).unwrap().round, was + 1);
    // Undo waits like any other edit.
    r.app.action(Undo)?;
    assert!(r.app.play.is_some());
    r.app.pause()?;
    // It is a setting of the program, and no project knows of it.
    assert!(!super::super::control::net::host::allowed("launcher.set.edits"));
    for id in ["launcher.again", "launcher.again-now", "launcher.again-cursor", "launcher.again-cursor-now"] {
        assert!(super::super::control::net::host::allowed(id), "{id}");
    }
    Ok(())
}
