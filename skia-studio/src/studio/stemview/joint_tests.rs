// SPDX-License-Identifier: GPL-3.0-or-later
//! Types on a kit of the later drums and on a patch of the later modules, with
//! drawn curves and a route around the ends, worked as they are in the program.
use super::super::{shell_tests::*, *};
use crate::audio::{
    automation::{self as auto, Owner, Param},
    routing::{Output, Send},
    stage_tests::drawn,
    tests::render,
};
use session::{folders::Row, stemtypes::Type};

fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn pick(a: &mut Studio, track: usize) {
    a.now.track = track;
    a.pick_tracks(vec![track]);
}
fn band() -> Result<Studio> {
    let mut s = drawn::project()?;
    let room = s.routing.add("Room")?;
    for t in &mut s.tracks {
        t.lane.routing.sends = vec![Send {
            bus: room,
            level: 0.4,
            pre: false,
        }];
    }
    s.set_bus_type(room, Some(Type::Effects))?;
    s.check_whole()?;
    let mut a = Studio::from_session(s, "Later".into());
    a.arrange_refresh();
    see(&mut a);
    Ok(a)
}

#[test]
fn later_drums_and_modules_are_marked_and_switched_by_type() -> Result<()> {
    let mut a = band()?;
    let sound = render(&a.now.session)?;
    pick(&mut a, 0);
    run(&mut a, "stem.drums")?;
    pick(&mut a, 1);
    a.stem_typed("Phases")?;
    assert!(render(&a.now.session)? == sound, "a mark is heard");
    let phases = Type::Named("Phases".into());
    assert_eq!(
        a.now.session.types().used(),
        [Type::Drums, Type::Effects, phases.clone()]
    );
    let state = |a: &Studio, f: fn(&session::Lane) -> bool| -> Vec<bool> {
        a.now.session.tracks.iter().map(|t| f(&t.lane)).collect()
    };
    run(&mut a, "stem.select")?;
    assert!(a.now.track == 1 && a.status.contains("1 track selected"), "{}", a.status);
    run(&mut a, "stem.solo")?;
    assert_eq!(state(&a, |l| l.solo), [false, true]);
    let mut other = a.now.session.clone();
    other.tracks[1].lane.solo = false;
    other.tracks[0].lane.mute = true;
    // Solo of a type is the same as all others silenced.
    assert!(render(&a.now.session)? == render(&other)?);
    run(&mut a, "stem.solo")?;
    run(&mut a, "stem.mute")?;
    assert_eq!(state(&a, |l| l.mute), [false, true]);
    run(&mut a, "stem.mute")?;
    assert!(render(&a.now.session)? == sound);

    // The trims of both, by command. What moves the members is as it was.
    let lanes: Vec<_> = a.now.session.tracks.iter().map(|t| t.lane.clone()).collect();
    run(&mut a, "stem.trim-down")?;
    pick(&mut a, 0);
    run(&mut a, "stem.trim-up")?;
    let trims = &a.now.session.routing.master.trims;
    assert!(trims.gain(&phases) < 1. && trims.gain(&Type::Drums) > 1.);
    assert!(a.now.session.tracks.iter().zip(&lanes).all(|(t, l)| t.lane == *l));
    assert!(render(&a.now.session)? != sound);
    for (id, shows) in [("stem.drums", Type::Drums), ("stem.effects", Type::Effects)] {
        let at = commands::registry().find(id).context("no command")?;
        assert!(!commands::registry().list[at].name.is_empty());
        assert!(auto::list(&a.now.session, Owner::PROJECT).contains(&Param::Trim(shows)));
    }
    Ok(())
}
/// The page says beforehand what will add up, also with what came later.
#[test]
fn the_export_page_tells_which_files_there_will_be() -> Result<()> {
    let mut a = band()?;
    let s = &mut a.now.session;
    s.set_type(Row::Track(0), Some(Type::Drums));
    let main = s.routing.whole_mix()?;
    let room = s.routing.buses.iter_mut().find(|b| b.name == "Room");
    room.context("no bus")?.output = Output::Bus(main);
    let k = s.routing.index(main).context("no bus")?;
    let sound = &mut s.routing.buses[k].effects;
    sound.enabled = true;
    let at = sound.insert(None, audio::sound::Module::new(audio::sound::Kind::Reverb))?;
    s.check_whole()?;
    let told = |a: &Studio| -> Vec<String> {
        let all = a.mastering_tools().into_iter();
        let own = all.filter(|t| t.group == "By stem type");
        own.map(|t| t.value.to_string()).collect()
    };
    assert_eq!(told(&a), ["3 files", "Yes"]);
    // A compressor that only the wet part of the reverb goes through.
    let sound = &mut a.now.session.routing.buses[k].effects;
    let inside = audio::sound::Module::new(audio::sound::Kind::Compressor);
    sound.nest(at, 0, inside)?;
    a.now.session.check_whole()?;
    assert_eq!(told(&a), ["3 files", "Not exactly"]);
    Ok(())
}
