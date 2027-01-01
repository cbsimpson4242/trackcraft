// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins in a shared session. Where the song goes on from another place or
//! at another tempo, the plug-in that plays then is another instance, and the
//! project, its knobs and what is typed go to that one.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        plugins::{
            live::{self, Instance, Status},
            studio_tests::studio as plugin,
            tests::setup,
        },
    },
    session::hosted,
};
use std::sync::Arc;

const FIRST: Owner = Owner::Track(0);

fn runs(a: &Studio) -> Option<Arc<Instance>> {
    let i = live::find(a.now.session.seats()[0].2.uid())?;
    (i.status() == Status::Running).then_some(i)
}
/// Goes on, in the time of the room, until something is so. What a plug-in does
/// takes real time.
fn until(room: &mut Room, what: &str, done: impl Fn(&Room) -> bool) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(60);
    while !done(room) {
        assert!(Instant::now() < end, "never came: {what}");
        room.run(0.02)?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
fn value(a: &Studio, id: u32) -> f64 {
    let p = a.now.session.seats()[0].2;
    p.params().iter().find(|p| p.id == id).unwrap().value
}
/// Two in one session, the second with a plug-in on its track.
fn pair(name: &str) -> Result<(Room, usize, usize)> {
    let mut s = song(120., 240)?;
    hosted::insert(&mut s, FIRST, plugin(name), None)?;
    s.settle_plugins();
    let mut room = Room::new();
    let (a, b) = (room.seat(song(120., 240)?, 25.), room.seat(s, -25.));
    for k in [a, b] {
        room.join(k);
        room.run(2.)?;
    }
    for k in [a, b] {
        room.app(k).start_playing()?;
    }
    until(&mut room, "the plug-in", |r| {
        runs(&r.seats[b].app).is_some()
    })?;
    runs(&room.seats[b].app).unwrap().hurry(1000);
    room.run(6.)?;
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    Ok((room, a, b))
}

#[test]
fn knobs_go_on_with_the_instance_that_plays_after_a_change_of_tempo() -> Result<()> {
    let _dir = setup();
    let (mut room, a, b) = pair("hand")?;
    let first = runs(&room.seats[b].app).unwrap();
    // It has something that it has not told, and the tempo changes.
    first.set(1000, 0.5);
    let uid = first.uid();
    room.app(a).tempo_typed(0, "126")?;
    until(&mut room, "the tempo", |r| {
        r.seats[b].app.now.session.bpm == 126
    })?;
    until(&mut room, "another instance", |r| {
        runs(&r.seats[b].app).is_some_and(|i| !Arc::ptr_eq(&i, &first))
    })?;
    let second = runs(&room.seats[b].app).unwrap();
    assert_eq!(second.uid(), uid);
    drop(first);
    room.run(6.)?;
    assert!(Arc::ptr_eq(&second, &runs(&room.seats[b].app).unwrap()));
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    // The plug-in that is heard turns its knob, and the project follows it.
    second.set(1000, 1.);
    until(&mut room, "the knob", |r| {
        value(&r.seats[b].app, 1001) == 5.9
    })?;
    // The other way round as well.
    let app = room.app(b);
    let (seat, _, p) = app.now.session.seats()[0];
    let hosted::Spot::Module(module) = seat.spot else {
        panic!("{seat:?}");
    };
    let info = auto::info(&app.now.session, FIRST, &Param::Hosted { module, id: 1001 });
    let v = info.unwrap().scale.norm(3.);
    assert_eq!(p.uid(), uid);
    app.param_moved(FIRST, Param::Hosted { module, id: 1001 }, v)?;
    until(&mut room, "the plug-in's side", |_| {
        second
            .values()
            .get(&1001)
            .is_some_and(|v| (v - 3.).abs() < 1e-3)
    })?;
    Ok(())
}

#[test]
fn a_plugin_that_gets_later_stays_on_the_beats_of_the_session() -> Result<()> {
    let _dir = setup();
    let (mut room, a, b) = pair("late")?;
    let i = runs(&room.seats[b].app).unwrap();
    let app = room.app(b);
    let (seat, ..) = app.now.session.seats()[0];
    app.now.session.plugin_mut(seat).unwrap().set(1000, 3000.)?;
    i.follow(app.now.session.plugin(seat).unwrap());
    until(&mut room, "the latency", |r| {
        let app = &r.seats[b].app;
        i.latency() == 3000 && app.now.session.seats()[0].2.latency(crate::session::Rate::FILE) == 3000
    })?;
    let plays = room.app(b).live.desk.as_ref().unwrap().len();
    room.run(5.)?;
    // The same playback goes on, and the beats are where they were.
    assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), plays);
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    // A jump right after another change has nothing left over from it.
    room.app(a).tempo_typed(0, "110")?;
    until(&mut room, "the tempo", |r| {
        r.seats[b].app.now.session.bpm == 110
    })?;
    room.run(6.)?;
    assert!(room.off(b).abs() < 2., "{} ms", room.off(b));
    let step = room.step(b);
    assert!(step < STEP * 2.8, "{step}");
    Ok(())
}
