// SPDX-License-Identifier: GPL-3.0-or-later
//! What the slots say about rounds and waits, against what the engine then
//! does.
use super::*;
use crate::session::Marker;

/// The studio of the other tests with one more clip of the first track.
fn rounds(change: impl FnOnce(&mut session::launcher::Cue)) -> Result<Studio> {
    let mut app = studio()?;
    let second = session::Clip {
        offset: 96_000,
        len: 48_000,
        ..Default::default()
    };
    app.now.session.tracks[0].lane.slots.as_mut().unwrap()[1] = Some(second);
    app.now.session.edit_slot(0, 0, |c| {
        c.len = 24_000;
        c.set_cue(change);
    })?;
    Ok(app)
}
fn words(r: &Rig, j: usize) -> Option<String> {
    r.app.live.told(0, j).map(|t| t[0].clone())
}
/// The last transition heard on the first track.
fn began(r: &Rig) -> u64 {
    r.app.live.heard[&0].frame
}

#[test]
fn a_waiting_slot_counts_down_and_a_playing_one_counts_up() -> Result<()> {
    let app = rounds(|c| {
        c.plays = 6;
        c.then(Some(After::Next));
    })?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    let mut seen = vec![];
    while r.played < 400_000 {
        r.run(r.played + 1)?;
        let now = r.app.live.now;
        match r.state(0, 0) {
            // Told a moment ahead. The last round is still heard.
            Now::Stopping => assert_eq!(words(&r, 0).unwrap(), "8 of 8"),
            Now::Queued => {
                let beats = (96_000 - now).div_ceil(24_000);
                let unit = if beats == 1 { "beat" } else { "beats" };
                assert_eq!(words(&r, 0).unwrap(), format!("in {beats} {unit}"));
                let left = r.app.live.until(0, 0).unwrap();
                assert!((left - (96_000 - now) as f64 / 24_000.).abs() < 1e-9);
            }
            Now::Playing => {
                // Six plays end between two bar lines, and the action waits.
                let gone = now - 96_000;
                let round = gone / 24_000 + 1;
                assert_eq!(words(&r, 0).unwrap(), format!("{round} of 8"), "{now}");
                let part = r.app.live.part(0).unwrap();
                assert_eq!(part, (gone % 24_000) as f64 / 24_000.);
            }
            _ => {}
        }
        seen.extend(words(&r, 0));
        seen.dedup();
    }
    assert_eq!(seen.len(), 4 + 8, "{seen:?}");
    // The engine went on exactly where the last round ended.
    assert_eq!((began(&r), r.state(0, 1)), (96_000 + 192_000, Now::Playing));
    assert_eq!(words(&r, 1).unwrap(), "Round 3");
    r.app.pause()?;
    assert_eq!(r.app.live.told(0, 1), None);
    Ok(())
}

#[test]
fn rounds_are_right_after_a_change_of_tempo_in_every_mode() -> Result<()> {
    for (k, mode) in [Mode::Trigger, Mode::Gate, Mode::Toggle].into_iter().enumerate() {
        let mut app = rounds(|c| {
            c.mode = mode;
            c.plays = 5;
            c.then(Some(After::Next));
            c.grid = false;
        })?;
        app.now.session.timing(Marker {
            frame: 144_000,
            bpm: 93.into(),
            meter: 3,
        })?;
        let mut r = Rig::new(app)?;
        r.run(1_000 + 48_000 * k as u64)?;
        r.key(Key::Enter(false))?;
        r.run(60_000 + 96_000 * k as u64)?;
        // A bar here has another length than the one that is waited for.
        while r.state(0, 0) == Now::Queued {
            let left = r.app.live.until(0, 0).unwrap();
            let map = r.app.now.session.sections();
            let beat = |at: u64| session::tempo::beat(&map, at as f64);
            let at = r.app.live.announced[0].frame;
            let want = beat(at) - beat(r.app.live.now);
            assert!((left - want).abs() < 1e-9, "{left} {want}");
            r.run(r.played + 1)?;
        }
        let at = began(&r);
        while r.app.live.heard[&0].slot == Some(0) {
            let gone = r.app.live.now - at;
            // The clip keeps its length in frames, whatever the song does.
            let round = (gone / 24_000 + 1).min(5);
            assert_eq!(words(&r, 0).unwrap(), format!("{round} of 5"), "{mode:?}");
            r.run(r.played + 1)?;
        }
        assert_eq!(r.app.live.heard[&0].slot, Some(1));
        assert!(began(&r).abs_diff(at + 5 * 24_000) <= 2, "{mode:?}");
        r.app.pause()?;
    }
    Ok(())
}

#[test]
fn waits_go_on_over_the_wrap_of_a_loop() -> Result<()> {
    let mut app = rounds(|c| c.quantum = Some(Quantum::Bars4))?;
    app.looping = true;
    app.arrange.cycle = Some((0, 144_000));
    app.now.session.cycle = Some((0, 144_000));
    let mut r = Rig::new(app)?;
    r.run(1_000)?;
    r.key(Key::Enter(false))?;
    r.run(2_000)?;
    // The loop point counts as a line.
    let at = r.app.live.announced[0].frame;
    assert_eq!(at, 144_000);
    let left = r.app.live.until(0, 0).unwrap();
    assert!((left - (at - r.app.live.now) as f64 / 24_000.).abs() < 1e-9);
    r.run(200_000)?;
    r.app.action(Grid(Part::Stop(0)))?;
    r.run(201_000)?;
    assert_eq!(r.state(0, 0), Now::Stopping);
    let left = r.app.live.until(0, 0).unwrap();
    assert!((left - (288_000 - r.app.live.now) as f64 / 24_000.).abs() < 1e-9);
    r.app.pause()
}

#[test]
fn edits_change_the_number_of_rounds_and_a_moved_clip_keeps_it() -> Result<()> {
    let app = rounds(|c| {
        c.quantum = Some(Quantum::Off);
        c.plays = 8;
        c.next = Some(After::Next);
    })?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    r.run(2 * 24_000 + 5_000)?;
    assert_eq!(words(&r, 0).unwrap(), "3 of 8");
    r.app.grid_change("Plays", |s| {
        s.edit_slot(0, 0, |c| c.set_cue(|c| c.plays = 4))
    })?;
    r.run(2 * 24_000 + 8_000)?;
    assert_eq!(words(&r, 0).unwrap(), "3 of 4");
    // A scene before it takes the clip along to another slot.
    r.app.grid_change("Scene", |s| s.insert_scene(0))?;
    r.run(2 * 24_000 + 14_000)?;
    assert_eq!(r.state(0, 1), Now::Playing);
    assert_eq!(words(&r, 1).unwrap(), "3 of 4");
    r.run(3 * 24_000 + 8_000)?;
    assert_eq!(words(&r, 1).unwrap(), "4 of 4");
    let at = r.played;
    r.run(4 * 24_000 + 8_000)?;
    assert!(began(&r) > at && r.state(0, 2) == Now::Playing);
    r.app.pause()
}

#[test]
fn a_chance_that_was_let_go_starts_the_count_over() -> Result<()> {
    let app = rounds(|c| {
        c.quantum = Some(Quantum::Off);
        (c.plays, c.chance) = (2, 0);
        c.next = Some(After::Next);
    })?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    while r.state(0, 0) != Now::Playing {
        r.run(r.played + 1)?;
    }
    let at = began(&r);
    let mut rounds = 0;
    while r.state(0, 0) == Now::Playing && r.played < 40 * 24_000 {
        let round = (r.app.live.now - at) / 24_000;
        assert_eq!(words(&r, 0).unwrap(), format!("{} of 2", round % 2 + 1));
        rounds = rounds.max(round);
        r.run(r.played + 1)?;
    }
    assert!(rounds > 6, "{rounds}");
    r.app.pause()
}

#[test]
fn a_clip_without_a_loop_and_one_that_waits_for_beats_have_no_last_round() -> Result<()> {
    let app = rounds(|c| {
        c.quantum = Some(Quantum::Off);
        c.bars = 2;
        c.next = Some(After::Next);
    })?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    r.run(80_000)?;
    assert_eq!(words(&r, 0).unwrap(), "Round 4");
    r.app.grid_change("Once", |s| {
        s.edit_slot(0, 0, |c| {
            c.len = 96_000;
            c.set_cue(|c| (c.looped, c.next) = (false, None))
        })
    })?;
    // A clip with other bounds starts anew, as soon as that can be heard.
    let at = began(&r);
    while began(&r) == at {
        r.run(r.played + 1)?;
    }
    r.run(r.played + 6_000)?;
    assert_eq!((r.state(0, 0), words(&r, 0)), (Now::Playing, None));
    assert!(r.app.live.part(0).unwrap() > 0.05);
    r.app.pause()
}

/// Everything that is said about one state of the first track.
#[test]
fn places_and_screen_readers_say_the_same() -> Result<()> {
    use super::super::control::read_at;
    let app = rounds(|c| {
        c.plays = 4;
        c.next = Some(After::Next);
    })?;
    let mut r = Rig::new(app)?;
    r.key(Key::Enter(false))?;
    r.run(25_000)?;
    let read = |r: &mut Rig, path: &str| read_at(&mut r.app, path);
    assert_eq!(r.app.live.read_out(0, 0).unwrap(), "Starts at bar 2");
    assert_eq!(read(&mut r, "grid.cell.1.1.turn"), "in 3 beats");
    assert_eq!(read(&mut r, "grid.column.1.turn"), "in 3 beats");
    let wait: f64 = read(&mut r, "grid.cell.1.1.wait").parse()?;
    let want = (96_000 - r.app.live.now) as f64 / 24_000.;
    assert!((wait - want).abs() < 1e-3, "{wait} {want}");
    r.run(96_000 + 2 * 24_000 + 12_800)?;
    assert_eq!(r.app.live.read_out(0, 0).unwrap(), "Round 3 of 4");
    for of in ["cell.1.1", "column.1"] {
        assert_eq!(read(&mut r, &format!("grid.{of}.turn")), "3 of 4");
        assert_eq!(read(&mut r, &format!("grid.{of}.round")), "3");
        assert_eq!(read(&mut r, &format!("grid.{of}.rounds")), "4");
        let part: f64 = read(&mut r, &format!("grid.{of}.progress")).parse()?;
        assert!((part - 0.5).abs() < 0.05, "{part}");
        assert_eq!(read(&mut r, &format!("grid.{of}.wait")), "none");
    }
    assert_eq!(read(&mut r, "grid.cell.1.2.turn"), "none");
    r.app.pause()
}
