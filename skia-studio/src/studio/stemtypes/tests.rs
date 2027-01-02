// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::tests::render,
    session::{pattern, RATE},
    studio::mixer::Key,
};

/// Two drums and a bass in a folder, keys, and a bus that the keys send to.
fn band() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (name, key) in [("Kick", 40), ("Hat", 80), ("Line", 45), ("Keys", 64)] {
        let mut t = pattern(120, vec![(0, key, 100), (8, key, 90)])?;
        t.lane.name = name.into();
        s.tracks.push(t);
    }
    s.fold_tracks(&[0, 1, 2], "Rhythm")?;
    let room = s.routing.add("Room")?;
    let send = |bus| audio::routing::Send {
        bus,
        level: 0.5,
        pre: false,
    };
    s.tracks[3].lane.routing.sends = vec![send(room)];
    a.now.session = s;
    a.arrange_refresh();
    a.live.armed = vec![false; 4];
    a.prove()?;
    Ok(a)
}
impl Studio {
    fn prove(&mut self) -> Result<()> {
        self.now.session.check_whole()
    }
    fn signs(&mut self) -> String {
        self.mixer_refresh();
        let one = |s: &mixer::Strip| match &s.stem {
            Some((t, true)) => t.sign(),
            Some((t, false)) => t.sign().to_lowercase(),
            None => "-".into(),
        };
        self.mixer
            .strips
            .iter()
            .map(one)
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn run(&mut self, id: &str) -> Result<()> {
        let i = commands::registry().find(id).context(id.to_owned())?;
        self.perform(i)
    }
    fn choose_tracks(&mut self, tracks: Vec<usize>) {
        self.now.track = tracks[0];
        self.pick_tracks(tracks);
    }
}

#[test]
fn commands_mark_what_is_selected_and_undo_is_exact() -> Result<()> {
    let mut a = band()?;
    let sound = render(&a.now.session)?;
    let before = a.now.session.clone();
    assert_eq!(a.signs(), "- - - - - -");
    let id = a.now.session.folders[0].id;
    a.pick_folder(id);
    a.run("stem.drums")?;
    // Rows are the folder, its tracks, the keys, and the bus.
    assert_eq!(a.signs(), "Dr dr dr dr - -");
    a.choose_tracks(vec![2]);
    a.run("stem.bass")?;
    a.choose_tracks(vec![3]);
    a.run("stem.name")?;
    assert!(a.entering());
    a.desk.entry = None;
    a.stem_typed("Soft keys")?;
    // The strip of a bus, while the mixer has the keys.
    a.layout_show(layout::Kind::Mix)?;
    a.mixer_refresh();
    a.mixer_select(5)?;
    a.run("stem.effects")?;
    assert_eq!(a.signs(), "Dr dr dr Ba So Ef");
    assert_eq!(a.now.session.routing.buses[1].stem, Some(Type::Effects));
    // Nothing of it is heard, and each was one step.
    assert!(render(&a.now.session)? == sound);
    for _ in 0..4 {
        a.action(Undo)?;
    }
    assert_eq!(a.signs(), "- - - - - -");
    assert!(a.now.session.folders == before.folders && a.now.session.routing == before.routing);
    Ok(())
}
#[test]
fn everything_of_a_type_is_switched_together() -> Result<()> {
    let mut a = band()?;
    a.pick_folder(a.now.session.folders[0].id);
    a.run("stem.drums")?;
    a.choose_tracks(vec![2]);
    a.run("stem.bass")?;
    a.choose_tracks(vec![3]);
    let why = a.stem_all_refusal();
    assert_eq!(why, Some("What is selected has no stem type yet"));
    assert!(a.stem_all(All::Mute).is_err());

    a.choose_tracks(vec![1]);
    a.run("stem.select")?;
    assert_eq!(a.arrange.tracks, [0, 1]);
    let lanes = |a: &Studio, f: fn(&session::Lane) -> bool| -> Vec<bool> {
        a.now.session.tracks.iter().map(|t| f(&t.lane)).collect()
    };
    let depth = a.undo.len();
    a.now.session.tracks[0].lane.mute = true;
    a.run("stem.mute")?;
    assert_eq!(lanes(&a, |l| l.mute), [true, true, false, false]);
    a.run("stem.mute")?;
    assert_eq!(lanes(&a, |l| l.mute), [false; 4]);
    a.run("stem.solo")?;
    assert_eq!(lanes(&a, |l| l.solo), [true, true, false, false]);
    a.run("stem.solo")?;
    assert_eq!(lanes(&a, |l| l.solo), [false; 4]);
    assert_eq!(a.undo.len(), depth + 4);

    a.live.armed = vec![true, false, true, true];
    a.run("stem.disarm")?;
    assert_eq!(a.live.armed, [false, false, true, true]);
    a.now.session.tracks[1].lane.look.color = 3;
    a.choose_tracks(vec![1]);
    a.run("stem.color")?;
    let colors: Vec<u32> = a
        .now
        .session
        .tracks
        .iter()
        .map(|t| t.lane.look.color)
        .collect();
    assert_eq!(colors, [3, 3, 0, 0]);
    // The color that a track has by its place is given to others as it looks.
    a.now.session.tracks[1].lane.look.color = 0;
    a.run("stem.color")?;
    assert_eq!(a.now.session.tracks[0].lane.look.color, u32::from(MAX_COLOR) + 2);
    Ok(())
}
#[test]
fn a_return_of_the_type_goes_with_it() -> Result<()> {
    let mut a = band()?;
    let room = a.now.session.routing.buses[1].id;
    a.now.session.set_bus_type(room, Some(Type::Effects))?;
    a.stem_all_of(&Type::Effects, All::Mute)?;
    assert!(a.now.session.routing.buses[1].mute);
    a.stem_all_of(&Type::Effects, All::Mute)?;
    assert!(!a.now.session.routing.buses[1].mute);
    assert!(a.stem_all_of(&Type::Effects, All::Select).is_err());
    assert!(a.stem_all_of(&Type::Voice, All::Solo).is_err());
    Ok(())
}
#[test]
fn the_inspector_steps_and_types_marks() -> Result<()> {
    let mut a = band()?;
    a.choose_tracks(vec![0, 3]);
    a.inspect_refresh();
    let at = |a: &Studio| {
        a.inspector
            .rows
            .iter()
            .position(|r| r.label == "Stem type")
            .unwrap()
    };
    let value = |a: &mut Studio| {
        a.inspect_refresh();
        let r = &a.inspector.rows[at(a)];
        (r.value.clone(), r.mixed)
    };
    assert_eq!(value(&mut a), ("None".into(), false));
    a.inspector.at = at(&a);
    a.inspect_step(inspector::Field::Stem, 1)?;
    assert_eq!(value(&mut a), ("Drums".into(), false));
    a.inspect_typed(inspector::Field::Stem, "pads")?;
    assert_eq!(
        a.now.session.tracks[3].lane.stem,
        Some(Type::Named("pads".into()))
    );
    // A name that is in use is one of the choices, in front of none.
    a.choose_tracks(vec![2]);
    a.inspect_refresh();
    a.inspect_step(inspector::Field::Stem, -1)?;
    assert_eq!(value(&mut a).0, "pads");
    a.inspect_step(inspector::Field::Stem, 1)?;
    assert_eq!(value(&mut a).0, "None");
    let id = a.now.session.folders[0].id;
    a.pick_folder(id);
    a.inspect_refresh();
    a.inspect_typed(inspector::Field::Stem, "BASS")?;
    a.choose_tracks(vec![2]);
    assert_eq!(value(&mut a).0, "As outside: Bass");
    assert!(a
        .inspect_typed(inspector::Field::Stem, &"x".repeat(30))
        .is_err());
    let _ = (Key::Mute, RATE);
    Ok(())
}
#[test]
fn a_preset_of_a_track_keeps_its_type() -> Result<()> {
    let mut t = pattern(120, vec![(0, 60, 100)])?;
    t.lane.stem = Some(Type::Named("Choir".into()));
    let text = serde_json::to_string(&t.lane)?;
    let back: session::Lane = serde_json::from_str(&text)?;
    assert_eq!(back.stem, t.lane.stem);
    Ok(())
}
