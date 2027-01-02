// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects with the parts of older releases that have a successor now, as those
//! releases wrote them. They open, are saved again byte for byte and sound as
//! they did, until they are brought up to date. After that they sound the same
//! by what the program has today.
//!
//! The edit lists and every 151st sample of the mixes were written by the
//! program as it was before any of this was turned over.
use super::{
    automation::{self, Owner, Param, Point, Shape},
    graph_tests::assert_same,
    modulation::fine,
    routing::{Key, Mode, Output},
    stage_tests::file,
    tests::render,
    *,
};
use session::{
    control::{Goal, Whose},
    older::Report,
};
use std::fs;
use tempfile::tempdir;

type Old = (&'static str, &'static [u8], &'static [u8], u32);
macro_rules! old {
    ($name:literal, $tracks:literal) => {
        (
            $name,
            include_bytes!(concat!("fixtures/older/", $name, "-header.json")),
            include_bytes!(concat!("fixtures/older/", $name, "-mix.json")),
            $tracks,
        )
    };
}
const ALL: [Old; 12] = [
    old!("groups", 5),
    old!("ducked", 5),
    old!("rooms", 5),
    old!("sines", 4),
    old!("desk", 5),
    old!("kept", 5),
    old!("comps", 5),
    old!("comps-kept", 5),
    old!("sheets", 5),
    old!("sheets-deep", 5),
    old!("sheets-desk", 4),
    old!("sheets-kept", 2),
];
/// Those of which something has to stay as it is.
fn stays(name: &str) -> bool {
    name.ends_with("kept")
}
fn bytes(old: &Old) -> Result<Vec<u8>> {
    file(old.1, &(0..old.3).collect::<Vec<_>>())
}
/// An older project as a file, for tests of the editor.
pub(crate) fn project(name: &str) -> Result<Vec<u8>> {
    bytes(ALL.iter().find(|o| o.0 == name).context("no such project")?)
}
fn open(name: &str) -> Result<Session> {
    let dir = tempdir()?;
    let path = dir.path().join("old.tcs");
    fs::write(&path, project(name)?)?;
    Session::open(&path)
}
fn saved(s: &Session) -> Result<Vec<u8>> {
    let dir = tempdir()?;
    let path = dir.path().join("saved.tcs");
    s.save(&path, false)?;
    Ok(fs::read(&path)?)
}
/// The furthest that two mixes are apart, in dB below full scale.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    20. * worst.max(1e-12).log10()
}
fn renewed(name: &str) -> Result<(Session, Session, Report)> {
    let old = open(name)?;
    let mut new = old.clone();
    let said = new.bring_up_to_date();
    Ok((old, new, said))
}
fn track<'a>(s: &'a Session, name: &str) -> &'a session::Lane {
    &s.tracks.iter().find(|t| t.lane.name == name).unwrap().lane
}

#[test]
fn older_projects_open_unchanged_and_play_as_they_did() -> Result<()> {
    for old in &ALL {
        let s = open(old.0)?;
        assert!(saved(&s)? == bytes(old)?, "{} is another file", old.0);
        assert!(s.has_old_parts(), "{}", old.0);
        let kept: Vec<f32> = serde_json::from_slice(old.2)?;
        let now: Vec<f32> = render(&s)?.into_iter().step_by(151).collect();
        assert_eq!(kept, now, "{}", old.0);
    }
    Ok(())
}
/// How far each project may move, and why. Where several tracks came together
/// in one sum they now do so in two steps, which rounds in another order.
#[test]
fn brought_up_to_date_they_sound_the_same() -> Result<()> {
    for old in &ALL {
        let (before, after, said) = renewed(old.0)?;
        let far = apart(&render(&before)?, &render(&after)?);
        println!("{}: {far:.1} dBFS, {said:#?}", old.0);
        assert!(far < -115., "{} moved by {far} dBFS", old.0);
        assert_eq!(said.kept.is_empty(), !stays(old.0));
        let names: std::collections::HashSet<_> = after.routing.buses.iter().map(|b| &b.name).collect();
        assert_eq!(names.len(), after.routing.buses.len(), "{} has two buses of one name", old.0);
        assert_eq!(after.has_old_parts(), stays(old.0));
        // Twice is as good as once.
        let mut again = after.clone();
        assert!(again.bring_up_to_date().done.is_empty());
        assert!(saved(&again)? == saved(&after)?);
    }
    Ok(())
}
/// Nothing of it goes by the number of frames in a second.
#[test]
fn brought_up_to_date_they_sound_the_same_at_other_rates() -> Result<()> {
    let all = session::Rate::ALL.into_iter().filter(|r| [44_100, 96_000].contains(&r.hz()));
    for rate in all {
        let hz = rate.hz();
        for old in &ALL {
            let (mut before, mut after, _) = renewed(old.0)?;
            before.run_at(rate);
            after.run_at(rate);
            let far = apart(&render(&before.at_own())?, &render(&after.at_own())?);
            println!("{} at {hz}: {far:.1} dBFS", old.0);
            assert!(far < -115., "{} moved by {far} dBFS at {hz}", old.0);
        }
    }
    Ok(())
}
#[test]
fn brought_up_to_date_they_are_the_same_everywhere() -> Result<()> {
    for (seed, old) in ALL.iter().enumerate() {
        let (_, after, _) = renewed(old.0)?;
        let mix = render(&after)?;
        assert!(assert_same(&after, seed as u64 + 1, mix.len() / 2, 1)?);
        // Saved and opened again, and played live, it is the same mix.
        let dir = tempdir()?;
        let path = dir.path().join("new.tcs");
        after.save(&path, false)?;
        let again = Session::open(&path)?;
        assert!(render(&again)? == mix, "{}", old.0);
        let (mut p, mut ear) = Playback::silent(&after, 0, false)?;
        let heard = ear.hear(usize::MAX);
        drop(ear);
        p.stop()?;
        assert!(heard.as_flattened() == mix, "{}", old.0);
        let target = dir.path().join("mix.wav");
        export(&after, &target)?;
        let mut file = hound::WavReader::open(&target)?;
        let file: Vec<f32> = file.samples::<f32>().collect::<Result<_, _>>()?;
        assert!(file == mix, "{}", old.0);
    }
    Ok(())
}
#[test]
fn groups_become_buses_and_ducking_the_dynamics_of_a_channel() -> Result<()> {
    let (_, s, _) = renewed("groups")?;
    let bus = |l: &session::Lane| match l.routing.output {
        Output::Bus(id) => s.routing.bus(id).unwrap(),
        _ => panic!("not on a bus"),
    };
    assert_eq!(track(&s, "First").routing.output, track(&s, "Second").routing.output);
    assert_eq!(bus(track(&s, "First")).gain, 0.7);
    assert_eq!((&*bus(track(&s, "Third")).name, bus(track(&s, "Third")).gain), ("Group 3", 1.3));
    // The other one of that group goes on to where it went before.
    let far = bus(track(&s, "Fourth"));
    assert_ne!(far.id, bus(track(&s, "Third")).id);
    assert_eq!(far.output, Output::Bus(s.routing.buses[0].id));
    assert_eq!(track(&s, "Fifth").routing.output, Output::Master);
    assert!(s.bus_gain == 1. && s.extra_groups.is_empty());

    let (_, s, _) = renewed("ducked")?;
    let d = &track(&s, "Third").routing.dynamics;
    assert_eq!(d.mode, Mode::Duck);
    assert!(matches!((track(&s, "First").routing.output, d.key), (Output::Bus(a), Key::Bus(b)) if a == b));
    let own = track(&s, "Fourth");
    assert_eq!(own.routing.dynamics.mode, Mode::Compress);
    assert_eq!(s.routing.bus(match own.routing.output {
        Output::Bus(id) => id,
        _ => 0,
    }).unwrap().dynamics.mode, Mode::Duck);
    // Nobody was there to follow.
    let idle = &track(&s, "Fifth").routing;
    assert_eq!((idle.dynamics.key, idle.output), (Key::None, Output::Master));
    Ok(())
}
#[test]
fn all_that_named_an_old_part_names_its_successor() -> Result<()> {
    let (old, s, _) = renewed("desk")?;
    let is_old = |p: &Param| session::older::is_old(p);
    assert!(old.mappings.iter().all(|m| matches!(&m.to, Goal::Track(_, p) if is_old(p))));
    let owner = |id: u16| Owner::Track(s.tracks.iter().position(|t| t.lane.routing.id == id).unwrap());
    let there = |o: Owner, p: &Param| automation::read(&s, o, p).is_some();
    for (new, was) in s.mappings.iter().zip(&old.mappings) {
        let (Goal::Track(id, p), Goal::Track(_, from)) = (&new.to, &was.to) else { panic!() };
        assert!(!is_old(p) && there(owner(*id), p), "{p:?}");
        let ends = match from {
            Param::Room => (0., 0.5),
            Param::Tremolo => (0.5, 1.),
            _ => (0.5, 0.75),
        };
        assert_eq!((new.low, new.high), ends);
        // Both ends of the control do what they did.
    }
    let far = s.routing.master.remotes.0[0].slots.iter().flatten();
    let mut count = 0;
    for slot in far {
        let Some(Whose::Track(id)) = slot.of else { panic!() };
        assert!(!is_old(&slot.param) && there(owner(id), &slot.param));
        count += 1;
    }
    assert_eq!(count, 3);
    let own: Vec<_> = track(&s, "Second").strands.remotes.0[0].slots.iter().flatten().collect();
    assert!(matches!(own[0].param, Param::Send(_)) && own[1].param == Param::Volume);
    for (i, t) in s.tracks.iter().enumerate() {
        let l = &t.lane;
        assert!(automation::params(l).into_iter().all(|p| !is_old(p)));
        assert!(l.strands.clips.iter().all(|h| !is_old(&h.param) && there(Owner::Track(i), &h.param)));
        assert!(session::launcher::sweeps::curves(&l.sweeps).all(|c| !is_old(&c.param)));
        assert!(l.modulation.list.iter().flat_map(|m| &m.routes).all(|r| !is_old(&r.to)));
        assert_eq!((l.send, l.depth, l.pan_depth), (0., 0., 0.));
        assert!(!l.bus && !l.duck);
    }
    // Automation clips are still what their curve is made of.
    let first = track(&s, "First");
    assert_eq!((first.strands.clips.len(), first.curves.len()), (1, 1));
    Ok(())
}
#[test]
fn a_sine_is_worked_out_for_every_frame() -> Result<()> {
    let (_, s, said) = renewed("sines")?;
    for (name, routes) in [("First", 1), ("Second", 1), ("Third", 2), ("Fourth", 1)] {
        let m = &track(&s, name).modulation.list[0];
        assert_eq!((m.routes.len(), m.params[fine::EVERY]), (routes, 1.));
        // A length that is not in the list is kept as it was.
        assert_eq!(m.params[fine::OWN], if name == "Third" { 0.3 } else { 0. });
    }
    assert_eq!(said.done.len(), 4);
    Ok(())
}
#[test]
fn takes_on_tracks_become_takes_of_a_clip() -> Result<()> {
    let (old, s, said) = renewed("comps")?;
    // Each list counts the tracks that the merges before it left.
    assert_eq!(said.merged, [vec![0, 1, 2], vec![1, 2]]);
    let names: Vec<&str> = s.tracks.iter().map(|t| &*t.lane.name).collect();
    assert_eq!(names, ["First", "Fourth"]);
    let c = &track(&s, "First").clips[0];
    let all = c.takes.as_deref().context("no takes")?;
    let names: Vec<&str> = all.takes.iter().map(|t| &*t.name).collect();
    assert_eq!(names, ["First", "Second", "Third"]);
    // The same places come from the same takes.
    let comp: Vec<_> = all.comp.iter().map(|r| (r.from, r.take)).collect();
    assert_eq!(comp, [(0, Some(1)), (12_000, Some(2)), (26_001, Some(0))]);
    // Any other take can be chosen, and is what lay on its track.
    let mut other = s.clone();
    let at = session::takes::Place::Clip(0);
    other.edit_takes(0, at, |t| {
        t.choose(5_000, 9_000, Some(2))?;
        Ok(vec![(5_000, 9_000)])
    })?;
    let mut was = old.clone();
    for (i, t) in was.tracks.iter_mut().enumerate().take(3) {
        for (from, cut) in [(0, 5_000), (5_000, 9_000)] {
            let k = t.lane.clips.iter().position(|c| c.start == from).context("no clip")?;
            t.split(k, cut);
        }
        let c = t.lane.clips.iter_mut().find(|c| c.start == 5_000).context("no clip")?;
        c.silent = i != 2;
    }
    // Away from the edges, where a comp fades.
    let part = |s: &Session| Ok::<_, anyhow::Error>(render(s)?[12_000..16_000].to_vec());
    assert!(apart(&part(&other)?, &part(&was)?) < -115.);
    // What moved any of the tracks moves the one that they are now.
    let ids: Vec<u16> = s.tracks.iter().map(|t| t.lane.routing.id).collect();
    let to = |g: &Goal| match g {
        Goal::Track(id, _) => *id,
        _ => 0,
    };
    assert_eq!(s.mappings.iter().map(|m| to(&m.to)).collect::<Vec<_>>(), ids);
    let slot = s.routing.master.remotes.0[0].slots[0].as_ref().unwrap();
    assert!(matches!(slot.of, Some(Whose::Track(id)) if id == ids[0]));
    let (_, _, said) = renewed("comps-kept")?;
    assert_eq!((said.kept.len(), said.done.len()), (2, 1), "{said:?}");
    Ok(())
}
#[test]
fn the_modulation_of_a_sound_becomes_modulators() -> Result<()> {
    use modulation::Kind as By;
    let (_, s, _) = renewed("sheets")?;
    let of = |name: &str| {
        let list = &track(&s, name).modulation.list;
        list.iter().map(|m| (m.kind, &*m.name, m.routes.len())).collect::<Vec<_>>()
    };
    assert_eq!(of("First"), [(By::Lfo, "LFO 1", 1), (By::Lfo, "LFO 2", 1)]);
    assert_eq!(of("Second"), [(By::Follower, "Follower", 2)]);
    assert_eq!(of("Third"), [(By::Random, "Random", 1)]);
    assert_eq!(of("Fourth"), [(By::Macro, "Macro 1", 1), (By::Macro, "Macro 3", 1)]);
    for t in &s.tracks {
        let p = &t.lane.sound;
        assert!(p.routes.is_empty() && p.macros == [0.; 4]);
        let routes = t.lane.modulation.list.iter().flat_map(|m| &m.routes);
        assert!(routes.clone().all(|r| r.eased && !r.label.is_empty()));
    }
    let (_, s, _) = renewed("sheets-deep")?;
    assert_eq!(s.routing.buses[0].modulation.list.len(), 3);
    Ok(())
}
#[test]
fn all_that_named_a_macro_names_its_modulator() -> Result<()> {
    let (_, s, _) = renewed("sheets-desk")?;
    let knob = |o: Owner, p: &Param, n: u8| {
        assert!(matches!(p, Param::Modulator { param: 0, .. }), "{p:?}");
        assert_eq!(s.successor(o, &Param::Macro(n)).unwrap().to, *p);
        assert!(automation::read(&s, o, p).is_some());
    };
    let [first, second, third] = [0, 1, 2].map(|i| &s.tracks[i].lane);
    knob(Owner::Track(0), &first.curves[0].param, 0);
    let slots: Vec<_> = second.strands.remotes.0[0].slots.iter().flatten().collect();
    knob(Owner::Track(1), &slots[0].param, 0);
    knob(Owner::Track(1), &slots[1].param, 3);
    let own = second.modulation.list.iter().find(|m| m.name.is_empty()).context("gone")?;
    knob(Owner::Track(1), &own.routes[0].to, 1);
    let swept = session::launcher::sweeps::curves(&third.sweeps).next().context("gone")?;
    knob(Owner::Track(2), &swept.param, 1);
    let b = &s.routing.buses[0];
    knob(Owner::Bus(b.id), &b.curves[0].param, 0);
    let [Goal::Track(1, a), Goal::Bus(_, b2), Goal::Selected(c)] = [0, 1, 2].map(|i| &s.mappings[i].to) else {
        panic!("{:?}", s.mappings);
    };
    knob(Owner::Track(0), a, 1);
    knob(Owner::Bus(b.id), b2, 0);
    // One for whatever is selected finds the macro of each track itself.
    assert_eq!(*c, Param::Macro(0));
    let slot = s.routing.master.remotes.0[0].slots[0].as_ref().unwrap();
    knob(Owner::Track(2), &slot.param, 0);
    Ok(())
}
/// What a sheet did in a chain of an instrument, which has modulators of its
/// own, and in a preset on its way to a track.
#[test]
fn sheets_in_chains_and_in_presets_turn_over_too() -> Result<()> {
    use session::{preset::rack::{Put, Rack, Which}, rig, sequence};
    let old = sound::Patch::preset(1);
    let mut q = session::Sequence::new(120, 1);
    q.notes = (0..4).map(|i| sequence::Note { tick: i * session::BAR / 4, key: 50 + i as u8, len: session::BAR / 8, velocity: 100, expression: Default::default(), ops: Default::default() }).collect();
    let mut t = session::sequence_track("Keys".into(), q, session::Voice::default(), 0, &[])?;
    let mut r = rig::Rig::new(rig::Kind::Layers);
    r.cells.clear();
    let mut l = session::Lane::cell("Inner".into());
    l.sound = old.clone();
    l.curves.push(automation::Curve {
        param: Param::Macro(0),
        label: String::new(),
        points: vec![automation::Point::new(0, 0.1, automation::Shape::Linear), automation::Point::new(40_000, 0.9, automation::Shape::Linear)],
    });
    r.add(l);
    t.lane.rig = Some(Box::new(r));
    let s = Session { tracks: vec![t], master: 1., ..Session::default() };
    let mut new = s.clone();
    let said = new.bring_up_to_date();
    assert_eq!((said.done.len(), said.kept.len()), (1, 0), "{said:?}");
    assert!(!new.has_old_parts());
    let far = apart(&render(&s)?, &render(&new)?);
    println!("in a chain: {far:.1} dBFS");
    assert!(far < -115.);

    let (plain, _, _) = renewed("sheets")?;
    let mut s = Session { tracks: vec![plain.tracks[0].clone()], ..Session::default() };
    s.tracks[0].lane.sound = Default::default();
    let mut was = s.clone();
    was.tracks[0].lane.sound = old.clone();
    was.tracks[0].lane.sound.enabled = true;
    let rack = Rack { sound: old, ..Rack::default() };
    s.put_rack(Owner::Track(0), &rack, Put::After(None))?;
    assert!(!s.has_old_parts() && s.tracks[0].lane.modulation.list.len() == 3);
    let far = apart(&render(&s)?, &render(&was)?);
    println!("from a preset: {far:.1} dBFS");
    assert!(far < -115.);
    assert!(s.rack(Owner::Track(0), Which::All)?.sound.routes.is_empty());
    Ok(())
}
/// Each of them would be heard, so each has its reason instead.
#[test]
fn what_would_sound_otherwise_stays() -> Result<()> {
    let (old, new, said) = renewed("kept")?;
    for (what, why) in &said.kept {
        println!("{what}: {why}");
    }
    assert_eq!(said.kept.len(), 4);
    assert!(said.done.is_empty() && saved(&old)? == saved(&new)?);
    Ok(())
}
/// A clip and a modulator that were stored with an old setting come to a track
/// that never had it. Nothing of them is lost, and the same edit turns over what
/// will sound the same.
#[test]
fn what_was_stored_with_an_old_setting_arrives_and_turns_over() -> Result<()> {
    use modulation::{Home, Kind, Modulator};
    use session::preset::{
        content::{ClipSound, Spot},
        rack::{Put, Which},
    };
    let owner = Owner::Track(0);
    let mut plain = Session::demo()?;
    plain.tracks.truncate(1);
    plain.tracks[0].lane.clips.truncate(1);
    for p in [Param::Room, Param::Tremolo, Param::AutoPan] {
        let mut from = plain.clone();
        let id = from.tracks[0].lane.modulation.add(Modulator::new(Kind::Lfo, Home::Track))?;
        modulation::assign(&mut from, owner, id, 0, &p, 0.5)?;
        let mut clip = from.tracks[0].lane.clips[0].clone();
        clip.curves = vec![automation::Curve {
            param: p.clone(),
            label: "Old".into(),
            points: vec![Point::new(0, 0.2, Shape::Linear), Point::new(9_000, 0.6, Shape::Hold)],
        }];
        let rack = from.rack(owner, Which::Modulator(id))?;
        let clip = ClipSound::of(&from, 0, &clip)?;
        for stored in ["modulator", "clip"] {
            let mut s = plain.clone();
            let done = match stored {
                "clip" => s.put_clip(&clip, Spot::Song(Some(0), 0))?.2,
                _ => s.put_rack(owner, &rack, Put::After(None))?,
            };
            assert!(done.lost.is_empty(), "{p:?} of a {stored}: {:?}", done.lost);
            let old = s.clone();
            assert!(old.has_old_parts(), "{p:?} of a {stored}");
            let said = s.follow_old_parts(&plain);
            // From nothing, half of a wave meets the end. That plays on as it did.
            let stays = stored == "modulator";
            assert_eq!((s.has_old_parts(), said.kept.len()), (stays, usize::from(stays)), "{p:?}: {said:?}");
            let far = apart(&render(&old)?, &render(&s)?);
            println!("{p:?} of a {stored}: {far:.1} dBFS");
            assert!(far < -115., "{p:?} of a {stored} moved by {far} dBFS");
        }
    }
    Ok(())
}
#[test]
fn only_an_edit_of_an_old_part_turns_it_over() -> Result<()> {
    let old = open("desk")?;
    let edit = |f: &dyn Fn(&mut Session)| {
        let mut s = old.clone();
        f(&mut s);
        let said = s.follow_old_parts(&old);
        (s, said)
    };
    let quiet: [&dyn Fn(&mut Session); 5] = [
        &|s| s.tracks[0].lane.volume = 0.2,
        &|s| s.tracks[1].lane.clips[0].start = 77,
        &|s| s.tracks.swap(0, 3),
        &|s| drop(s.tracks.remove(1)),
        &|s| s.master = 0.4,
    ];
    for f in quiet {
        let (s, said) = edit(f);
        assert!(said.is_empty() && s.has_old_parts());
    }
    let loud: [&dyn Fn(&mut Session); 6] = [
        &|s| s.tracks[0].lane.send = 0.45,
        &|s| s.bus_gain = 0.7,
        &|s| s.tracks[4].lane.duck = true,
        &|s| s.tracks[3].lane.pan_depth = 0.,
        &|s| s.tracks[1].lane.modulation.list[0].routes[0].amount = 0.1,
        &|s| {
            // A track that comes in with a room of its own.
            let mut t = s.tracks[4].clone();
            t.lane.routing.id = 0;
            s.tracks.push(t);
        },
    ];
    for f in loud {
        let (s, said) = edit(f);
        assert!(!said.is_empty() && !s.has_old_parts(), "{said:?}");
    }
    Ok(())
}
/// The room was ahead of a fader that moves and behind one that rests, and so is
/// what takes its place.
#[test]
fn the_room_is_where_it_was_whatever_else_a_track_does() -> Result<()> {
    type Turn = fn(&mut Session);
    fn curve(s: &mut Session, param: Param, points: &[(u64, f32)]) {
        let points = points.iter().map(|(at, v)| automation::Point::new(*at, *v, automation::Shape::Linear)).collect();
        automation::store(s, Owner::Track(0), &param, points).unwrap();
    }
    fn send(s: &mut Session, pre: bool) {
        let bus = s.routing.buses[0].id;
        s.tracks[0].lane.routing.sends.push(super::routing::Send { bus, level: 0.5, pre });
    }
    let turns: [(&str, Turn); 11] = [
        ("nothing else", |_| {}),
        ("a pan", |s| s.tracks[0].lane.pan = 0.4),
        ("a fader that moves", |s| curve(s, Param::Volume, &[(0, 0.5), (30_000, 0.1)])),
        ("a pan that moves", |s| curve(s, Param::Balance, &[(0, 0.2), (30_000, 0.9)])),
        ("a mute that moves", |s| curve(s, Param::Mute, &[(0, 0.), (12_000, 1.), (20_000, 0.)])),
        ("a room that moves", |s| curve(s, Param::Room, &[(0, 0.), (30_000, 1.)])),
        ("both", |s| {
            curve(s, Param::Room, &[(0, 1.), (30_000, 0.2)]);
            curve(s, Param::Volume, &[(0, 0.1), (30_000, 0.5)]);
        }),
        ("a room that moves, and a pan", |s| {
            s.tracks[0].lane.pan = -0.5;
            curve(s, Param::Room, &[(0, 0.), (30_000, 1.)]);
        }),
        ("a send", |s| send(s, false)),
        ("a send ahead of the fader", |s| {
            s.tracks[0].lane.pan = 0.3;
            send(s, true);
        }),
        ("a send that moves", |s| {
            send(s, false);
            let bus = s.routing.buses[0].id;
            curve(s, Param::Send(bus), &[(0, 0.), (30_000, 0.5)]);
        }),
    ];
    for (name, turn) in turns {
        let mut old = open("rooms")?;
        old.tracks.iter_mut().skip(1).for_each(|t| {
            (t.lane.send, t.lane.mute) = (0., true);
            t.lane.curves.clear();
            t.lane.routing.dynamics = Default::default();
        });
        turn(&mut old);
        let mut new = old.clone();
        let said = new.bring_up_to_date();
        assert!(said.kept.is_empty() && !new.has_old_parts(), "{name}: {:?}", said.kept);
        let far = apart(&render(&old)?, &render(&new)?);
        println!("{name}: {far:.1} dBFS, {:?}", said.done);
        assert!(far < -115., "{name} moved by {far} dBFS");
    }
    Ok(())
}
