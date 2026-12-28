// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation lanes in a shared session: the tempo lane of a song that leads,
//! and of one that is led, and what the pointer or a hand holds while the
//! others go on.
use super::*;
use crate::{
    audio::automation::{self as auto, Owner, Param},
    studio::{
        envelope::Hold,
        shell_tests::see,
        strands::{Key, Tool},
    },
};

const FIRST: Owner = Owner::Track(0);

/// The tempo lane, with all of its points selected.
fn tempo_lane(a: &mut Studio) -> Result<()> {
    a.strand_show(Owner::PROJECT, Param::Tempo)?;
    see(a);
    a.strand_key(Key::All)
}
/// Two songs in one session.
fn pair(one: Session, other: Session) -> Result<(Room, usize, usize)> {
    let mut room = Room::new();
    let (a, b) = (room.seat(one, 25.), room.seat(other, -25.));
    room.join(a);
    room.run(2.)?;
    room.join(b);
    room.run(2.)?;
    Ok((room, a, b))
}

#[test]
fn what_is_changed_in_the_tempo_lane_of_a_leading_song_reaches_the_others() -> Result<()> {
    let mut mapped = song(120., 120)?;
    curve(&mut mapped)?;
    let (mut room, a, b) = pair(mapped, song(90., 120)?)?;
    room.app(a).start_playing()?;
    room.run(3.)?;
    room.app(b).start_playing()?;
    room.run(14.)?;
    assert!(room.app(a).sync.meet.view.leads());
    assert_eq!(room.app(b).now.session.bpm, 100);
    // The whole curve is raised while it plays.
    tempo_lane(room.app(a))?;
    assert_eq!(room.app(a).strand_refusal(Key::Raise(1)), None);
    for _ in 0..7 {
        room.app(a).strand_key(Key::Raise(1))?;
    }
    let raised: Vec<f64> = (room.app(a).now.session.points().iter())
        .map(|p| p.bpm.f64())
        .collect();
    assert_eq!(raised, [127., 127., 107.]);
    room.run(6.)?;
    assert!(room.app(a).sync.meet.view.leads());
    assert_eq!(room.app(a).sync.meet.view.timeline.bpm, 107);
    assert_eq!(room.app(b).now.session.bpm, 107);
    for k in [a, b] {
        assert!(room.off(k).abs() < 2., "{k}: {} ms", room.off(k));
        assert!(room.step(k) < STEP * 2.8, "{k}: {}", room.step(k));
    }
    // Undo is one more change, and it is spread as well.
    room.app(a).action(Action::Undo)?;
    room.run(6.)?;
    assert_eq!(room.app(b).now.session.bpm, 100);
    Ok(())
}

#[test]
fn the_tempo_lane_of_a_led_song_says_who_leads() -> Result<()> {
    let mut mapped = song(120., 120)?;
    curve(&mut mapped)?;
    let (mut room, a, b) = pair(mapped, song(90., 120)?)?;
    room.app(a).start_playing()?;
    room.run(3.)?;
    room.app(b).start_playing()?;
    room.run(14.)?;
    assert!(room.app(b).sync.meet.view.led());
    tempo_lane(room.app(b))?;
    room.app(b).strand_key(Key::Raise(5))?;
    room.app(b).tick()?;
    let said = &room.app(b).status;
    let why = "Another song with a tempo map leads the session, at 100 BPM";
    assert_eq!(said, why);
    room.run(1.5)?;
    assert_eq!(room.app(b).now.session.bpm, 100);
    assert_eq!(room.app(a).sync.meet.view.timeline.bpm, 100);
    // Once nobody leads any more, the lane sets the tempo of everyone.
    room.app(a).pause()?;
    room.run(0.5)?;
    tempo_lane(room.app(b))?;
    room.app(b).strand_key(Key::Raise(5))?;
    room.run(1.)?;
    assert_eq!(room.app(b).now.session.bpm, 105);
    assert_eq!(room.app(a).sync.meet.view.timeline.bpm, 105);
    Ok(())
}

#[test]
fn another_tempo_waits_until_the_pointer_lets_go_of_a_curve() -> Result<()> {
    let (mut room, a, b) = pair(song(120., 120)?, song(120., 120)?)?;
    room.app(b).strand_show(FIRST, Param::Volume)?;
    room.app(b).start_playing()?;
    room.run(2.)?;
    let app = room.app(b);
    app.undo.clear();
    (app.start, app.span) = (0, 384_000);
    see(app);
    app.strand_tool(Tool::Point);
    let n = app.arrange.strands.here().unwrap();
    let (x, y, w, h) = app.strand_rect(n).unwrap();
    app.press(x + w / 4., y + h / 2.)?;
    app.motion(x + w / 2., y + h / 3.);
    assert!(app.holding());
    room.app(a).tempo_typed(0, "90")?;
    room.run(1.)?;
    let app = room.app(b);
    assert_eq!(app.now.session.bpm, 120);
    assert_eq!(app.status, "Another tempo waits until you let go");
    app.release()?;
    let drawn = auto::points(&app.now.session, FIRST, &Param::Volume).unwrap();
    assert_eq!(drawn.len(), 1);
    let beat = |s: &Session, at: u64| beats(&s.sections(), at as f64);
    let there = beat(&app.now.session, drawn[0].at);
    room.run(3.)?;
    // Then it comes, and the point is on its beat.
    let app = room.app(b);
    assert_eq!(app.now.session.bpm, 90);
    let now = auto::points(&app.now.session, FIRST, &Param::Volume).unwrap();
    assert!((beat(&app.now.session, now[0].at) - there).abs() < 1e-3);
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    // The two steps are apart, in the order in which they happened.
    let app = room.app(b);
    app.action(Action::Undo)?;
    let back = auto::points(&app.now.session, FIRST, &Param::Volume).unwrap();
    assert_eq!((app.now.session.bpm.f64(), back), (120., drawn));
    app.action(Action::Undo)?;
    let none = auto::points(&app.now.session, FIRST, &Param::Volume);
    assert!(none.is_none_or(|p| p.is_empty()));
    Ok(())
}

#[test]
fn writing_to_a_curve_goes_on_over_a_jump_and_holds_another_tempo_off() -> Result<()> {
    let (mut room, a, b) = pair(song(120., 120)?, song(120., 120)?)?;
    for k in [a, b] {
        room.app(k).start_playing()?;
    }
    room.run(4.)?;
    room.app(b).strand_set_mode(FIRST, 2);
    let old = auto::read(&room.app(b).now.session, FIRST, &Param::Volume).unwrap();
    // The hand is where the fader stands, and goes down from there.
    let app = room.app(b);
    app.take_hold(FIRST, Param::Volume, old, Hold::Brief);
    room.run(0.1)?;
    let app = room.app(b);
    app.take_hold(FIRST, Param::Volume, old / 2., Hold::Brief);
    room.run(1.)?;
    assert!(room.app(b).envelope_writing());
    let n = room.app(b).undo.len();
    // It is a beat off, and goes on from another place.
    let before = room.app(b).live.desk.as_ref().unwrap().len();
    let align = &mut room.app(b).sync.meet.align;
    *align = align.map(|x| x + 1.);
    room.run(4.)?;
    assert!(room.app(b).live.desk.as_ref().unwrap().len() > before);
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    let app = room.app(b);
    assert!(app.envelope_writing(), "{}", app.status);
    assert_eq!(app.undo.len(), n, "one step for all of it");
    // Not taken apart by the tempo of others either.
    room.app(a).tempo_typed(0, "132")?;
    room.run(2.)?;
    let app = room.app(b);
    assert_eq!(app.now.session.bpm, 120);
    assert!(app.envelope_writing());
    assert_eq!(
        app.sync.meet.waits,
        Some("Another tempo waits until no more curves are written")
    );
    let at = app.play.as_ref().unwrap().position();
    let written = auto::points(&app.now.session, FIRST, &Param::Volume).unwrap();
    let v = auto::value(&written, at.saturating_sub(4_800)).unwrap();
    assert!((v - old / 2.).abs() < 1e-3, "{v} {old}");
    app.strand_set_mode(FIRST, 0);
    room.run(2.)?;
    assert_eq!(room.app(b).now.session.bpm, 132);
    assert!(room.step(b) < STEP * 2.8, "{}", room.step(b));
    Ok(())
}
