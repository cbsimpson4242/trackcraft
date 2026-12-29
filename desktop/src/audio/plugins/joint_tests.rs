// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins between two lines of work: amounts for single notes and stacks of
//! voices beside curves and lanes for the same parameter, long messages beside
//! both, and all of it in containers on tracks whose clips repeat.
use super::{
    clip_tests::{turning, written},
    guest_tests::{guest, play_until, running},
    live::{self, Job},
    studio_tests::{close, studio},
    tests::setup,
    *,
};
use crate::{
    audio::{
        automation::{self, Owner, Param as Auto, Point, Shape},
        graph_tests::assert_same,
        modulation::{self, assign_in, Home, Kind as Mover, Modulator},
        tests::render,
        Playback, RATE,
    },
    session::{
        rig::{Kind as Rig, Way},
        Session,
    },
};
use std::sync::atomic::Ordering::SeqCst;

const TRACK: Owner = Owner::Track(0);
const FULL: u64 = 96_000;

/// The parameter that voices of the fixture add up, wherever it is.
fn knob(s: &Session) -> Result<Auto> {
    let mut all = automation::list(s, TRACK).into_iter();
    all.find(|p| matches!(p.split().1, Auto::Plugin { id: 1000, .. }))
        .context("no parameter")
}
/// Put the choir on the track, in a container or not, with an amount for each
/// note by its force and a place for each voice of a note.
fn sung(mut s: Session, within: Option<Rig>, stack: u8) -> Result<Session> {
    let mut choir = studio("choir");
    choir.stack = stack;
    s.tracks[0].lane.plugin = Some(choir);
    let mut home = Home::Plugin;
    if let Some(kind) = within {
        s.tracks[0].enclose(kind)?;
        home = Home::Rig;
    }
    s.settle_plugins();
    let to = knob(&s)?;
    assert!(modulation::per_note(&s, TRACK, &to));
    for (kind, by) in [(Mover::Velocity, 0.3), (Mover::Stack, 0.1)] {
        let all = modulation::all_mut_in(&mut s, TRACK, Way::default());
        let id = all.context("no modulators")?.add(Modulator::new(kind, home))?;
        assign_in(&mut s, TRACK, Way::default(), id, 0, &to, by)?;
    }
    s.check_whole()?;
    Ok(s)
}
/// A curve over all six bars, with a lane that shows it.
fn drawn(s: &mut Session) -> Result<Auto> {
    let to = knob(s)?;
    let line = [
        (0, 0.05, Shape::Linear),
        (FULL * 5 / 2, 0.4, Shape::Hold),
        (FULL * 4, 0.2, Shape::Curve(0.4)),
        (FULL * 6 - 1, 0.5, Shape::Linear),
    ];
    let points = line.map(|p| Point::new(p.0, p.1, p.2)).to_vec();
    automation::store(s, TRACK, &to, points)?;
    s.with_shelf(TRACK, |f| f.open(&to));
    Ok(to)
}

/// The curve moves the value for all notes, and every note its own amount on
/// top of that, in every round of a clip and in its linked copy.
#[test]
fn notes_move_a_parameter_that_has_a_lane_as_well() -> Result<()> {
    let _dir = setup();
    for within in [None, Some(Rig::Chain), Some(Rig::Layers)] {
        let mut a = sung(turning()?, within, 3)?;
        let mut b = sung(written()?, within, 3)?;
        let flat = render(&a)?;
        close(&render(&b)?, &flat, 0.);
        let to = drawn(&mut a)?;
        drawn(&mut b)?;
        assert_eq!(within.is_some(), matches!(to, Auto::Within { .. }));
        let both = render(&a)?;
        close(&render(&b)?, &both, 0.);
        assert!(both != flat);
        // Without the amounts of the notes it is the curve alone.
        let mut bare = a.clone();
        bare.tracks[0].lane.modulation = Default::default();
        let bare = render(&bare)?;
        assert!(bare != both && bare != flat);
        // A lane that is not read leaves the amounts of the notes.
        let mut off = a.clone();
        off.with_shelf(TRACK, |f| f.deaf = true);
        close(&render(&off)?, &flat, 0.);
        let mut off = a.clone();
        off.with_shelf(TRACK, |f| f.off.push(to.clone()));
        close(&render(&off)?, &flat, 0.);
        assert!(assert_same(&a, 3, 40_000, 1)?);
        // And a file has all of it.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sung.tcs");
        a.tidy_phrases()?;
        a.save(&path, false)?;
        let back = Session::open(&path)?;
        close(&render(&back)?, &both, 0.);
        assert_eq!(back.shelf(TRACK).rows.len(), 1);
    }
    Ok(())
}

/// Exclusive messages, curves and amounts for notes go to one helper, whatever
/// order they come in.
#[test]
fn messages_reach_a_plugin_in_a_container_while_its_curve_moves() -> Result<()> {
    let _dir = setup();
    let mut s = turning()?;
    s.tracks[0].lane.plugin = Some(guest("kit"));
    s.tracks[0].enclose(Rig::Layers)?;
    s.settle_plugins();
    // Its first parameter makes it say something of its own. This is the other.
    let mut all = automation::list(&s, TRACK).into_iter();
    let to = all.find(|p| matches!(p.split().1, Auto::Plugin { id: 1001, .. }));
    let to = to.context("no parameter")?;
    let line = (0..40).map(|k| Point::new(k * 900, (k % 7) as f32 / 7., Shape::Linear));
    automation::store(&mut s, TRACK, &to, line.collect())?;
    s.check_whole()?;
    let seat = s.seats().first().context("no plug-in")?.0;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let p = running(&s, seat);
    for n in 1..=6u8 {
        p.order(Job::Exclusive(vec![0xf0, n, 0xf7]));
        play_until(&mut out, "a message", || p.longs.load(SeqCst) == u64::from(n));
        assert_eq!(p.exclusive(), [[0xf0, n + 1, 0xf7]]);
    }
    assert_eq!(p.dropped.load(SeqCst), 0);
    assert!(p.status() == live::Status::Running);
    Ok(())
}

/// Editor and helper have one list of requests, and no number stands for two.
#[test]
fn every_request_of_the_helper_has_a_number_of_its_own() {
    use super::{helper::*, stage};
    let all = [
        SCAN, OPEN, PROCESS, SET, LOCATE, SNAPSHOT, EDIT, RUN, DETACH, AUTOMATE, EXPRESS, ALSO,
        ARRANGE, LIVE, PARAMS, SHOW, READ, LOAD, PRESETS, PRESET, DESCRIBE, SHARE, VOICED, MORE,
        OFFERS, TELL, MENU, MESSAGE, KEEP, TAKE, WINDOW,
    ];
    let count = u8::try_from(all.len()).unwrap();
    assert!(all.into_iter().eq(1..=count), "{all:?}");
    assert!([stage::SHOW_EDITOR, stage::CLOSE_EDITOR].iter().all(|n| *n > count));
}
