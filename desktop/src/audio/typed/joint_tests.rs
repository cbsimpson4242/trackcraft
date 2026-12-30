// SPDX-License-Identifier: GPL-3.0-or-later
//! Trims and files of stem types together with everything that moves a setting,
//! with the drum models, modules and drawn curves that came later, and with
//! songs that have all of it.
use super::{
    tests::{float, parts, with},
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Point, Shape},
        graph_tests::{assert_same, union},
        modular::{self, Cable, Node},
        modulation::{self, assign, Home, Kind as Mover, Modulator},
        pool,
        stage_tests::drawn,
        tests::render as heard,
    },
    session::{create, folders::Row},
};
use std::collections::BTreeMap;

const SOURCE: Owner = Owner::Track(0);
const TRIM: Param = Param::Trim(Type::Drums);

fn line(a: f32, b: f32) -> Vec<Point> {
    vec![
        Point::new(1_000, a, Shape::Linear),
        Point::new(20_000, b, Shape::Linear),
    ]
}
/// A track of audio that everything moves at once: lanes ahead of its devices
/// and on its fader, a curve of its clip, a modulator on the fader, and a route
/// around the ends of a phase that has a lane as well.
fn moved() -> Result<Session> {
    let mut t = create("Loop".into(), |w| {
        for i in 0..24_000 {
            w.write_sample((i as f32 * 0.02).sin() * 0.4)?;
            w.write_sample((i as f32 * 0.03).sin() * 0.3)?;
        }
        Ok(())
    })?;
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    for kind in [
        modular::Kind::Input,
        modular::Kind::SharedPhase,
        modular::Kind::Vca,
        modular::Kind::Output,
    ] {
        p.add(Node::new(kind))?;
    }
    for (from, to, input) in [(0, 2, 0), (1, 2, 1), (2, 3, 0)] {
        p.connect(Cable {
            from,
            output: 0,
            to,
            input,
            amount: 1.,
        })?;
    }
    t.lane.modular = p;
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    let phase = Param::Node {
        node: 1,
        kind: modular::Kind::SharedPhase,
        param: 2,
    };
    auto::store(&mut s, SOURCE, &Param::Gain, line(0.6, 0.3))?;
    auto::store(&mut s, SOURCE, &Param::Volume, line(0.5, 0.35))?;
    auto::store(&mut s, SOURCE, &phase, line(0.6, 0.9))?;
    auto::store(&mut s, Owner::Clip(0, 0), &Param::Pan, line(0.2, 0.7))?;
    let all = &mut s.tracks[0].lane.modulation;
    let id = all.add(Modulator::new(Mover::Lfo, Home::Track))?;
    assign(&mut s, SOURCE, id, 0, &phase, 0.8)?;
    assign(&mut s, SOURCE, id, 0, &Param::Volume, 0.1)?;
    let m = s.tracks[0].lane.modulation.get_mut(id).unwrap();
    m.routes[0].around = true;
    s.set_type(Row::Track(0), Some(Type::Drums));
    s.check_whole()?;
    Ok(s)
}
#[track_caller]
fn near(a: &[f32], b: &[f32], gain: impl Fn(usize) -> f32) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        let want = b * gain(i / 2);
        assert!((a - want).abs() < 2e-6, "frame {}: {a} for {want}", i / 2);
    }
}
fn again(s: &Session) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    Session::open(&path)
}

/// Whatever moves a member, its trim is a gain behind all of that, and is
/// written nowhere else.
#[test]
fn a_trim_multiplies_with_everything_that_moves_a_member() -> Result<()> {
    let plain = moved()?;
    let old = heard(&plain)?;
    assert!(old.iter().any(|x| x.abs() > 0.05));
    let mut s = plain.clone();
    *s.routing.master.trims.gain_mut(&Type::Drums) = 0.5;
    near(&heard(&s)?, &old, |_| 0.5);
    assert_eq!(s.tracks[0].lane, plain.tracks[0].lane);
    assert!(heard(&again(&s)?)? == heard(&s)?);
    assert!(assert_same(&s, 3, 16_000, 1)?);

    // With a lane of its own, and a modulator of the project that moves it.
    let steps = vec![
        Point::new(0, 0.25, Shape::Hold),
        Point::new(12_000, 0.75, Shape::Hold),
    ];
    auto::store(&mut s, Owner::PROJECT, &TRIM, steps.clone())?;
    let scale = auto::info(&s, Owner::PROJECT, &TRIM).unwrap().scale;
    let gains = [0.25, 0.75].map(|x| scale.plain(x) as f32);
    let new = heard(&s)?;
    let far = |i: usize| (12_000..12_600).contains(&i);
    let want: Vec<f32> = old
        .iter()
        .enumerate()
        .map(|(i, x)| if far(i / 2) { new[i] } else { x * gains[usize::from(i / 2 >= 12_000)] })
        .collect();
    near(&new, &want, |_| 1.);
    assert_eq!(s.tracks[0].lane, plain.tracks[0].lane);
    // Switched off, it is where its fader is.
    s.with_shelf(Owner::PROJECT, |f| f.off.push(TRIM));
    near(&heard(&s)?, &old, |_| 0.5);
    s.with_shelf(Owner::PROJECT, |f| f.off.clear());
    let all = modulation::all_mut(&mut s, Owner::PROJECT).unwrap();
    let id = all.add(Modulator::new(Mover::Lfo, Home::Track))?;
    assign(&mut s, Owner::PROJECT, id, 0, &TRIM, 0.2)?;
    let swayed = heard(&s)?;
    assert!(swayed != new);
    assert!(assert_same(&s, 4, 16_000, 1)?);
    let back = again(&s)?;
    assert!(heard(&back)? == swayed);
    assert_eq!(auto::points(&back, Owner::PROJECT, &TRIM), Some(steps));
    Ok(())
}
/// Clips take the curves of their track along. A trim belongs to the project,
/// and its lane stays where it is in the song.
#[test]
fn a_lane_of_a_trim_stays_when_clips_take_their_automation_along() -> Result<()> {
    let mut plain = moved()?;
    plain.strands.follow = true;
    let mut s = plain.clone();
    let line = line(0.25, 0.4);
    auto::store(&mut s, Owner::PROJECT, &TRIM, line.clone())?;
    for s in [&mut plain, &mut s] {
        s.move_clips_along(&[(0, 0)], 7_001, Some, false)?;
        s.duplicate_clips_along(&[(0, 0)], true)?;
        s.check_whole()?;
    }
    assert_eq!(s.tracks[0].lane, plain.tracks[0].lane);
    assert_eq!(auto::points(&s, Owner::PROJECT, &TRIM), Some(line.clone()));
    // Each frame of the sound has the trim that is there now.
    let scale = auto::info(&s, Owner::PROJECT, &TRIM).unwrap().scale;
    let (a, b) = (heard(&s)?, heard(&plain)?);
    for at in [9_000, 15_000, 22_000, 40_000] {
        let want = scale.plain(auto::value(&line, at as u64).unwrap()) as f32;
        for i in at * 2..at * 2 + 400 {
            assert!((a[i] - b[i] * want).abs() < 2e-3 * want, "frame {}", i / 2);
        }
    }
    assert!(a.iter().any(|x| x.abs() > 0.01));
    Ok(())
}

/// A kit of the later drums with looped and linked clips, and a synth behind a
/// patch of the later modules, with a drawn curve of 64 points that goes around
/// the ends of a lane: in one folder, with a reverb that both send to.
fn later() -> Result<(Session, u16)> {
    let mut s = drawn::project()?;
    s.fold_tracks(&[0, 1], "All")?;
    let room = s.routing.add("Room")?;
    let at = s.routing.index(room).unwrap();
    s.routing.buses[at].effects = with(&[Kind::Reverb]);
    for t in &mut s.tracks {
        t.lane.routing.sends = vec![Send {
            bus: room,
            level: 0.5,
            pre: false,
        }];
    }
    let all = s.folders[0].bus;
    let at = s.routing.index(all).unwrap();
    s.routing.buses[at].effects = with(&[Kind::Eq, Kind::Phaser]);
    // The reverb goes on into the folder, and is a channel of its own there.
    let at = s.routing.index(room).unwrap();
    s.routing.buses[at].output = Output::Bus(all);
    s.set_type(Row::Track(0), Some(Type::Drums));
    s.set_type(Row::Track(1), Some(Type::Named("Phases".into())));
    s.set_bus_type(room, Some(Type::Effects))?;
    s.check_whole()?;
    Ok((s, room))
}
fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |a, x| a.max(x.abs()))
}
type Files = BTreeMap<String, Vec<f32>>;
#[test]
fn later_drums_and_modules_are_exported_by_their_types() -> Result<()> {
    let (mut s, _) = later()?;
    assert_eq!(files(&s), ["Drums", "Effects", "Phases"]);
    assert!(uneven(&s).is_empty());
    let mut first: Option<Files> = None;
    for threads in [1, 8] {
        pool::FORCED.set(threads);
        let done = parts(&s, float());
        pool::FORCED.set(0);
        let (all, told, off) = done?;
        assert!(told.adds_up() && off < 4e-6, "{} {off}", told.apart);
        assert!(all.values().all(|x| loud(x) > 1e-3));
        assert!(first.get_or_insert_with(|| all.clone()) == &all, "{threads}");
    }
    let first = first.unwrap();
    // The reverb is whole in its own file: muted, it is missing there alone.
    let mut other = s.clone();
    let room = other.routing.buses.iter_mut().find(|b| b.name == "Room");
    room.unwrap().mute = true;
    let (all, ..) = parts(&other, float())?;
    assert!(all["01 Drums"] == first["01 Drums"] && all["03 Phases"] == first["03 Phases"]);
    assert_eq!(loud(&all["02 Effects"]), 0.);
    // A trim is in the file of its type, and in what that sends on.
    let phases = Type::Named("Phases".into());
    *s.routing.master.trims.gain_mut(&phases) = 0.5;
    let (all, told, _) = parts(&s, float())?;
    assert!(told.adds_up() && all["01 Drums"] == first["01 Drums"]);
    let half = loud(&all["03 Phases"]) / loud(&first["03 Phases"]);
    assert!((half - 0.5).abs() < 1e-3, "{half}");
    // Solo leaves the other type out, and the reverb of what is heard in.
    s.tracks[0].lane.solo = true;
    let (all, told, _) = parts(&s, float())?;
    assert!(told.adds_up());
    assert_eq!(loud(&all["03 Phases"]), 0.);
    assert!(loud(&all["01 Drums"]) > 1e-3 && loud(&all["02 Effects"]) > 1e-4);
    Ok(())
}
/// Songs with every device, module, modulator and plug-in: the files are the
/// same on one thread and on eight, and either add up or were said not to.
#[test]
fn songs_with_everything_are_exported_by_type_as_they_were_told() -> Result<()> {
    let _dir = crate::audio::plugins::tests::setup();
    let slow = cfg!(debug_assertions);
    let (mut good, mut far) = (0, vec![]);
    for n in 0..if slow { 1 } else { union::SONGS } {
        let s = union::whole(n)?;
        let mut opts = float();
        opts.range = Some((0, if slow { 4_000 } else { 24_000 }));
        let told = uneven(&s);
        let mut first: Option<Files> = None;
        for threads in [1, 8] {
            pool::FORCED.set(threads);
            let done = parts(&s, opts);
            pool::FORCED.set(0);
            let (all, sum, _) = done.with_context(|| format!("song {n}"))?;
            if first.is_none() {
                assert!(sum.adds_up() || !told.is_empty(), "song {n}: {:.1} dB", sum.apart);
                assert!(all.len() >= 3, "song {n}");
                good += usize::from(sum.adds_up());
                far.push((sum.apart, told.clone()));
            }
            assert!(first.get_or_insert_with(|| all.clone()) == &all, "song {n}, {threads}");
        }
    }
    println!("{good} add up: {far:?}");
    Ok(())
}
