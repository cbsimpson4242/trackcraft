// SPDX-License-Identifier: GPL-3.0-or-later
//! What devices listen to is found again in other projects.
use super::{
    preset::{content::kind_of, whole, About, Content, Head, Preset, Put, Which},
    rig::Parcel,
    *,
};
use crate::audio::{
    automation::Owner,
    modulation::{Kind as Mod, Modulator},
    plugins::Plugin,
    routing::Output,
    sound::{Kind, Module, Patch},
};
use sequence::{sequence_track, Sequence};

const BASS: Owner = Owner::Track(1);
const END: folders::Place = folders::Place {
    folder: 0,
    index: usize::MAX,
};

fn song(names: &[&str]) -> Result<Session> {
    let mut s = Session {
        tracks: vec![],
        ..Session::default()
    };
    for name in names {
        let notes = Sequence::new(120, 1);
        s.tracks
            .push(sequence_track((*name).into(), notes, crate::session::Voice::Saw, 0, &[])?);
    }
    Ok(s)
}
fn keyed(tap: Tap) -> Module {
    let mut m = Module::new(Kind::CompPlus);
    let (at, on) = m.kind.key_setting().unwrap();
    m.params[at] = on;
    m.tap = Some(tap);
    m
}
fn before(key: Key) -> Tap {
    Tap {
        pre: true,
        ..Tap::at(key).unwrap()
    }
}
/// A bass with a device for each sort of source, a module of a patch, a
/// follower and a plug-in with two side inputs.
pub(in crate::session) fn busy() -> Result<Session> {
    let mut s = song(&["Kick", "Bass", "Pad"])?;
    let drums = s.routing.add("Drums")?;
    let kick = routing::track_key(&mut s, 0)?;
    let pad = routing::track_key(&mut s, 2)?;
    let mut rack = Patch {
        enabled: true,
        ..Patch::default()
    };
    let mut p = Plugin::default();
    p.listen_to(0, Some(before(pad)));
    p.listen_to(1, Tap::at(kick));
    for m in [
        keyed(before(kick)),
        keyed(Tap::at(Key::Bus(drums)).unwrap()),
        keyed(Tap::input(Jack::Pair(2))),
        keyed(Tap::OWN),
        Module::host(p),
    ] {
        rack.insert(rack.len().checked_sub(1), m)?;
    }
    let l = &mut s.tracks[1].lane;
    l.sound = rack;
    l.modular.enabled = true;
    let mut node = modular::Node::new(modular::Kind::Sidechain);
    node.tap = Some(before(pad));
    l.modular.add(node)?;
    let mut m = Modulator::new(Mod::Follower, Default::default());
    m.tap = Some(before(kick));
    l.modulation.add(m)?;
    Ok(s)
}
/// Every source on a track in order, by the names that they have there.
fn told(s: &Session, track: usize) -> Vec<String> {
    let mut out = vec![];
    let mut l = s.tracks[track].lane.clone();
    l.taps_mut(&mut |t| {
        let Some(t) = t else {
            return out.push("-".into());
        };
        let name = match s.source_owner(*t) {
            Some(Owner::Track(i)) => s.tracks[i].lane.name.clone(),
            Some(Owner::Bus(id)) => s.routing.bus(id).unwrap().name.clone(),
            _ => match t.key {
                Key::Input(jack) => jack.label(),
                Key::Own => "Own".into(),
                _ => "Nothing".into(),
            },
        };
        out.push(name + if t.pre { " before" } else { "" });
    });
    out.retain(|x| x != "-");
    out.sort();
    out
}
const ALL: [&str; 8] = [
    "3-4",
    "Drums",
    "Kick",
    "Kick before",
    "Kick before",
    "Own",
    "Pad before",
    "Pad before",
];
fn side(names: &[(Jack, &str)]) -> Side {
    let mut out = Side::default();
    names.iter().for_each(|(jack, name)| out.rename(*jack, name));
    out
}
fn through(content: &Content) -> (Head, Content) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("One.tcpreset");
    let p = Preset::new(About::named("One"), content).unwrap();
    p.write(&path, false).unwrap();
    let p = Preset::read(&path).unwrap();
    (p.head.clone(), p.content().unwrap().0)
}
/// Two tracks in front, so that all numbers are others.
fn elsewhere(names: &[&str]) -> Result<Session> {
    let mut s = song(names)?;
    for i in 0..s.tracks.len() {
        routing::track_key(&mut s, i)?;
    }
    s.routing.add("Room")?;
    s.routing.add("drums")?;
    Ok(s)
}

#[test]
fn a_preset_finds_its_sources_by_name() -> Result<()> {
    let s = busy()?;
    let mut all = ALL.map(String::from);
    assert_eq!(told(&s, 1), all);
    let rack = s.rack(BASS, Which::All)?;
    let mut content = Content::Rack(kind_of(&rack, Which::All), Box::new(rack));
    content.name_ports(&side(&[(Jack::Pair(2), "Trigger")]), &Side::default());
    let (head, mut content) = through(&content);
    assert_eq!(head.format, 4, "earlier versions would leave them out");
    // The input is another one on this machine.
    content.find_ports(&side(&[(Jack::Mono(6), "trigger")]), &Side::default());
    let Content::Rack(_, rack) = &content else {
        panic!()
    };
    assert_eq!(rack.left, Vec::<String>::new());
    let there = elsewhere(&["Lead", "PAD", "Choir", "Kick", "Target"])?;
    let put = Put::After(None);
    let mut t = there.clone();
    let done = t.put_rack(Owner::Track(4), rack, put)?;
    assert_eq!(done.lost, Vec::<String>::new());
    all[0] = "7".into();
    all[1] = "drums".into();
    all[6..].fill("PAD before".into());
    all.sort();
    assert_eq!(told(&t, 4), all);
    routing::check(&t)?;
    // Several of one name: the first one, or the one that it was.
    let mut t = there.clone();
    t.tracks[0].lane.name = "Kick".into();
    t.put_rack(Owner::Track(4), rack, put)?;
    let first = t.tracks[4].lane.sound.modules[0].tap.unwrap();
    assert_eq!(t.source_owner(first), Some(Owner::Track(0)));

    // What is not here is left out, and said.
    let mut poor = song(&["Kick", "Target"])?;
    let done = poor.put_rack(Owner::Track(1), rack, put)?;
    assert_eq!(done.lost, ["the source Pad", "the source Drums"]);
    let left = ["7", "Kick", "Kick before", "Kick before", "Nothing", "Own"];
    assert_eq!(told(&poor, 1), left);
    // On the track that it listened to, or on one which that one hears, it
    // would feed back.
    let mut own = there.clone();
    let done = own.put_rack(Owner::Track(3), rack, put)?;
    let ring = "the source Kick, which would feed back";
    assert_eq!(done.lost, [ring]);
    routing::check(&own)?;
    let mut round = there.clone();
    round.tracks[3].lane.sound.enabled = true;
    let target = routing::track_key(&mut round, 4)?;
    let l = &mut round.tracks[3].lane;
    l.sound.insert(None, keyed(Tap::at(target).unwrap()))?;
    let done = round.put_rack(Owner::Track(4), rack, put)?;
    assert_eq!(done.lost, [ring]);
    routing::check(&round)?;
    Ok(())
}

#[test]
fn a_preset_without_sources_is_what_it_was() -> Result<()> {
    let mut s = song(&["Kick", "Bass"])?;
    let mut rack = Patch::default();
    rack.insert(None, Module::new(Kind::CompPlus))?;
    s.tracks[1].lane.sound = rack;
    let rack = s.rack(BASS, Which::All)?;
    let content = Content::Rack(kind_of(&rack, Which::All), Box::new(rack));
    let mut out = vec![];
    Preset::new(About::named("One"), &content)?.write_to(&mut out)?;
    let text = String::from_utf8_lossy(&out);
    assert!(!text.contains("heard") && !text.contains("\"tap\""));
    assert_eq!(through(&content).0.format, 1);
    // Numbers of a project never get into a file without their names.
    let s = busy()?;
    let mut rack = s.rack(BASS, Which::All)?;
    rack.heard = Names::default();
    let (_, content) = through(&Content::Rack(preset::Kind::Chain, Box::new(rack)));
    let mut rack = content.rack().unwrap().clone();
    let mut keys = vec![];
    rack.keys_mut(&mut |k| {
        keys.push(k);
        Some(k)
    });
    keys.retain(|k| *k != Key::None);
    assert_eq!(keys, [Key::Own]);
    Ok(())
}

#[test]
fn tracks_find_what_they_listen_to_in_another_project() -> Result<()> {
    let mut s = busy()?;
    let kick = s.source_of(Owner::Track(0))?;
    s.tracks[1].lane.routing.dynamics.key = kick.key;
    let what = s.lift_tracks(&[1], &[])?;
    let mut there = elsewhere(&["Lead", "Pad", "Choir", "Kick"])?;
    let (at, lost) = there.drop_tracks(&what, END, false)?;
    assert_eq!(lost, Vec::<String>::new());
    let mut all = ALL.map(String::from);
    all[1] = "drums".into();
    all.sort();
    assert_eq!(told(&there, at), all);
    let key = Tap::at(there.tracks[at].lane.routing.dynamics.key).unwrap();
    assert_eq!(there.source_owner(key), Some(Owner::Track(3)));
    // One that comes along goes first, whatever else is called the same.
    let both = s.lift_tracks(&[0, 1], &[])?;
    let (at, lost) = there.clone().drop_tracks(&both, END, false)?;
    assert_eq!((at, lost.len()), (5, 0));
    let mut two = there.clone();
    two.drop_tracks(&both, END, false)?;
    let tap = two.tracks[at + 1].lane.sound.modules[0].tap.unwrap();
    assert_eq!(two.source_owner(tap), Some(Owner::Track(at)));
    // Nobody by these names.
    let mut empty = song(&["Voice"])?;
    let (at, lost) = empty.drop_tracks(&what, END, false)?;
    assert!(lost.contains(&"the source Kick".into()), "{lost:?}");
    assert!(lost.contains(&"the source Pad".into()), "{lost:?}");
    assert_eq!(told(&empty, at), ["3-4", "Nothing", "Own"]);
    // In its own project a copy hears the same ones.
    let mut same = s.clone();
    let (at, _) = same.drop_tracks(&what, END, true)?;
    assert_eq!(told(&same, at), ALL);
    // A ring by way of a name.
    let mut round = elsewhere(&["Kick", "Pad"])?;
    let drums = round.routing.buses[1].id;
    round.tracks[0].lane.sound.enabled = true;
    let hears = keyed(Tap::at(Key::Bus(drums)).unwrap());
    round.tracks[0].lane.sound.insert(None, hears)?;
    let mut feeds = s.clone();
    feeds.tracks[1].lane.routing.dynamics.key = Key::None;
    feeds.tracks[1].lane.routing.output = Output::Bus(feeds.routing.buses[0].id);
    feeds.tracks[1].lane.sound.modules.remove(1);
    let what = feeds.lift_tracks(&[1], &[])?;
    let (_, lost) = round.drop_tracks(&what, END, false)?;
    assert_eq!(lost, ["the source Kick, which would feed back"]);
    Ok(())
}

/// Templates, defaults for new tracks and presets of whole tracks.
#[test]
fn parts_of_a_project_know_the_names_of_what_stayed_behind() -> Result<()> {
    let s = busy()?;
    let mut part = s.piece(&[1], &[], &[])?;
    let names: Vec<&str> = part.outside.iter().map(|x| &*x.1).collect();
    assert_eq!((part.tracks.len(), names.len()), (1, 2));
    assert!(names.contains(&"Kick") && names.contains(&"Pad"));
    let ports = part.uproot(&side(&[(Jack::Pair(2), "Trigger")]), &Side::default());
    assert_eq!(ports.last().map(String::as_str), Some("Trigger"));
    // As a file, and out of it.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Part.tcs");
    part.save(&path, false)?;
    let mut part = Session::open(&path)?;
    let here = side(&[(Jack::Mono(6), "Trigger")]);
    let lost = part.replant(&ports, (&here, &Side::default()), (&[], &[]));
    assert_eq!(lost, Vec::<String>::new());
    let mut there = elsewhere(&["Lead", "Pad", "Choir", "Kick"])?;
    let new = there.begin(catalog::usual::Kind::Instrument, Some(&part), END)?;
    assert_eq!(new.lost, Vec::<String>::new());
    let mut all = ALL.map(String::from);
    (all[0], all[1]) = ("7".into(), "drums".into());
    all.sort();
    assert_eq!(told(&there, new.tracks.start), all);
    // The same by a preset with what is on the track.
    let whole = whole::Whole::of(&s, &[1], &[], piece::Keep::ALL)?;
    let mut content = Content::Whole(Box::new(whole));
    content.name_ports(&side(&[(Jack::Pair(2), "Trigger")]), &Side::default());
    let (head, mut content) = through(&content);
    assert_eq!(head.format, 4);
    content.find_ports(&here, &Side::default());
    content.locate(&[], &[]);
    let Content::Whole(whole) = content else {
        panic!()
    };
    let mut there = elsewhere(&["Lead", "Pad", "Choir", "Kick"])?;
    let new = whole.put(&mut there, END)?;
    assert_eq!(new.lost, Vec::<String>::new());
    assert_eq!(told(&there, new.tracks.start), all);
    // A machine without such an input.
    let mut poor = whole.clone();
    poor.ports = vec!["Trigger".into()];
    let whole = whole::Whole::of(&s, &[1], &[], piece::Keep::ALL)?;
    let mut content = Content::Whole(Box::new(whole));
    content.name_ports(&side(&[(Jack::Pair(2), "Trigger")]), &Side::default());
    let (_, mut content) = through(&content);
    content.find_ports(&Side::default(), &Side::default());
    let Content::Whole(whole) = content else {
        panic!()
    };
    assert_eq!(whole.lost, ["Trigger"]);
    // A project has no such names, and says no word about them.
    let whole = dir.path().join("Whole.tcs");
    s.save(&whole, false)?;
    let text = std::fs::read(&whole)?;
    assert!(!text.windows(9).any(|w| w == b"\"outside\""));
    Ok(())
}

#[test]
fn copied_devices_find_their_sources_in_another_project() -> Result<()> {
    let s = busy()?;
    let ids: Vec<u16> = s.tracks[1].lane.sound.modules.iter().map(|m| m.id).collect();
    let l = &s.tracks[1].lane;
    let mut parcel = Parcel::of_modules(&l.sound, &l.modulation, &ids)?;
    parcel.name_sources(&s);
    let mut there = elsewhere(&["Lead", "Kick", "Target"])?;
    let lost = parcel.abroad(&mut there)?;
    assert_eq!(lost, ["the source Pad"]);
    let (mut sound, mut all) = (Patch::default(), Default::default());
    let spot = crate::audio::sound::nest::Spot { home: None, at: 0 };
    parcel.put_sound(&mut sound, &mut all, spot)?;
    there.tracks[2].lane.sound = sound;
    let now = ["3-4", "Kick", "Kick before", "Own", "drums"];
    assert_eq!(told(&there, 2), now);
    Ok(())
}

/// What stands in the loop of a delay listens like everything else: it finds
/// its source in another project by name, and is without one where there is none.
#[test]
fn a_loop_takes_its_sources_along() -> Result<()> {
    let mut s = song(&["Kick", "Bass"])?;
    let kick = routing::track_key(&mut s, 0)?;
    let mut ear = Module::new(Kind::Receiver);
    ear.tap = Tap::at(kick);
    let mut p = Plugin::default();
    p.listen_to(0, Some(before(kick)));
    let mut delay = Module::new(Kind::PingPong);
    *delay.room(0).unwrap() = vec![ear, Module::host(p), keyed(Tap::at(kick).unwrap())];
    let l = &mut s.tracks[1].lane;
    l.sound.enabled = true;
    l.sound.insert(None, delay)?;
    routing::check(&s)?;
    let all = told(&s, 1);
    assert_eq!(all, ["Kick", "Kick", "Kick before"]);

    // By a preset and by copying, to where the source is and to where it is not.
    let rack = s.rack(BASS, Which::All)?;
    let (_, content) = through(&Content::Rack(kind_of(&rack, Which::All), Box::new(rack)));
    let Content::Rack(_, rack) = &content else {
        panic!()
    };
    let ids = [s.tracks[1].lane.sound.modules[0].id];
    for (names, lost) in [
        (["Lead", "Kick", "Target"], vec![]),
        (["Lead", "Choir", "Target"], vec!["the source Kick"]),
    ] {
        let want = if lost.is_empty() { all.clone() } else { vec![] };
        let mut there = elsewhere(&names)?;
        let done = there.put_rack(Owner::Track(2), rack, Put::After(None))?;
        assert_eq!(done.lost, lost);
        let heard = |s: &Session| -> Vec<String> {
            told(s, 2).into_iter().filter(|x| x != "Nothing").collect()
        };
        assert_eq!(heard(&there), want);
        let l = &s.tracks[1].lane;
        let mut parcel = Parcel::of_modules(&l.sound, &l.modulation, &ids)?;
        parcel.name_sources(&s);
        let mut there = elsewhere(&names)?;
        assert_eq!(parcel.abroad(&mut there)?, lost);
        let (mut sound, mut more) = (Patch::default(), Default::default());
        let spot = crate::audio::sound::nest::Spot { home: None, at: 0 };
        parcel.put_sound(&mut sound, &mut more, spot)?;
        sound.enabled = true;
        there.tracks[2].lane.sound = sound;
        assert_eq!(heard(&there), want);
    }
    Ok(())
}
