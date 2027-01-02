// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        master::Side,
        mastering::{render as master, Spec},
        pool,
        routing::{Dynamics, Key},
        sound::{Module, Patch},
    },
    session::{create, folders::Row, Track},
};
use std::collections::BTreeMap;

/// Hits and tones that differ from track to track.
fn track(name: &str, k: u32) -> Result<Track> {
    let mut t = create(name.into(), |w| {
        for i in 0..24_000u32 {
            let hit = (-((i % 6_000) as f32) / 900.).exp();
            let x = (i as f32 * 0.01 * (k + 1) as f32).sin() * 0.25 * hit;
            w.write_sample(x)?;
            w.write_sample(x * 0.6 + (i as f32 * 0.003 * (k + 2) as f32).sin() * 0.05)?;
        }
        Ok(())
    })?;
    (t.lane.volume, t.lane.pan) = (0.8, k as f64 * 0.2 - 0.4);
    Ok(t)
}
pub(super) fn with(kinds: &[Kind]) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for (n, k) in kinds.iter().enumerate() {
        p.modules.push(Module {
            id: n as u16 + 1,
            ..Module::new(*k)
        });
    }
    p
}
/// Kick and bass in one folder, a voice and keys beside it, a reverb that all
/// but the bass send to, and effects on the whole mix.
fn song(whole: &[Kind]) -> Result<Session> {
    let mut s = Session {
        master: 0.9,
        ..Session::default()
    };
    for (k, name) in ["Kick", "Bass", "Voice", "Keys"].into_iter().enumerate() {
        s.tracks.push(track(name, k as u32)?);
    }
    s.fold_tracks(&[0, 1], "Low")?;
    let room = s.routing.add("Room")?;
    let main = s.routing.whole_mix()?;
    let at = |s: &Session, id| s.routing.index(id).unwrap();
    let k = at(&s, room);
    s.routing.buses[k].effects = with(&[Kind::Reverb]);
    let k = at(&s, main);
    s.routing.buses[k].effects = with(whole);
    for i in [0, 2, 3] {
        s.tracks[i].lane.routing.sends = vec![Send {
            bus: room,
            level: 0.4,
            pre: i == 2,
        }];
    }
    s.set_type(Row::Track(0), Some(Type::Drums));
    s.set_type(Row::Track(1), Some(Type::Bass));
    s.set_type(Row::Track(2), Some(Type::Voice));
    s.set_bus_type(room, Some(Type::Effects))?;
    Ok(s)
}
pub(in crate::audio) fn float() -> Options {
    Options {
        spec: Spec {
            bits: 32,
            ..Spec::default()
        },
        ..Options::default()
    }
}
fn read(dir: &Path) -> Result<BTreeMap<String, Vec<f32>>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let pcm = WavReader::open(&path)?
            .into_samples::<f32>()
            .collect::<hound::Result<_>>()?;
        all.insert(path.file_stem().unwrap().to_string_lossy().into(), pcm);
    }
    Ok(all)
}
/// The files, what is said about them, and how far they are from the mix.
fn go(s: &Session, opts: Options) -> Result<(BTreeMap<String, Vec<f32>>, Summary, f32)> {
    let (files, told, off) = parts(s, opts)?;
    let sum = |i: usize| files.values().map(|f| f[i]).sum::<f32>();
    let len = files.values().next().map_or(0, Vec::len);
    assert!((0..len).any(|i| sum(i).abs() > 0.02));
    Ok((files, told, off))
}
/// The same for what may be silent.
pub(in crate::audio) fn parts(s: &Session, opts: Options) -> Result<(BTreeMap<String, Vec<f32>>, Summary, f32)> {
    let dir = tempfile::tempdir()?;
    let progress = Progress::default();
    let told = render(s, &dir.path().join("a.stems"), opts, &progress)?;
    master(s, &dir.path().join("mix.wav"), opts, &progress)?;
    let mix: Vec<f32> = WavReader::open(dir.path().join("mix.wav"))?
        .into_samples::<f32>()
        .collect::<hound::Result<_>>()?;
    let files = read(&dir.path().join("a.stems"))?;
    assert!(files.values().all(|f| f.len() == mix.len()));
    let sum = |i: usize| files.values().map(|f| f64::from(f[i])).sum::<f64>();
    let off = (0..mix.len()).map(|i| (f64::from(mix[i]) - sum(i)).abs() as f32);
    let off = off.fold(0f32, f32::max);
    Ok((files, told, off))
}
fn names(files: &BTreeMap<String, Vec<f32>>) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

#[test]
fn files_add_up_to_the_mix_through_shared_buses() -> Result<()> {
    let s = song(&[Kind::Eq, Kind::Reverb, Kind::Echo])?;
    let want = [
        "01 Drums",
        "02 Bass",
        "03 Voice",
        "04 Effects",
        "05 Without a type",
    ];
    assert_eq!(
        super::files(&s),
        ["Drums", "Bass", "Voice", "Effects", "Without a type"]
    );
    assert!(uneven(&s).is_empty());
    let (files, told, off) = go(&s, float())?;
    assert_eq!(names(&files), want);
    assert!(told.adds_up() && off < 3e-6, "{} {off}", told.apart);
    assert!(files.values().all(|f| f.iter().any(|x| x.abs() > 1e-3)));
    // The reverb is a channel of its own, so nothing of it is in a track's file.
    let mut dry = s.clone();
    dry.tracks
        .iter_mut()
        .for_each(|t| t.lane.routing.sends.clear());
    let (other, ..) = go(&dry, float())?;
    let same = |name: &str| {
        let pairs = files[name].iter().zip(&other[name]);
        pairs.fold(0f32, |a, (x, y)| a.max((x - y).abs()))
    };
    assert!(same("01 Drums") < 1e-6 && same("03 Voice") < 1e-6);
    Ok(())
}
#[test]
fn a_limiter_on_the_whole_mix_is_told_and_measured() -> Result<()> {
    let mut s = song(&[Kind::Limiter])?;
    s.master = 4.;
    let main = s.routing.index(s.routing.main).unwrap();
    // Loud enough that it has something to do.
    let mut drive = Module::new(Kind::Gain);
    (drive.id, drive.params[0]) = (9, 18.);
    s.routing.buses[main].effects.modules.insert(0, drive);
    let told = uneven(&s);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "Mix");
    let (_, sum, off) = go(&s, float())?;
    assert!(!sum.adds_up() && sum.apart > -40., "{}", sum.apart);
    // What was measured is what the files show.
    let measured = 10f64.powf(sum.apart / 20.) as f32;
    assert!(
        (measured - off).abs() < off * 0.01 + 1e-5,
        "{measured} {off}"
    );
    // With only one type behind it, nothing is shared.
    for t in &mut s.tracks {
        t.lane.stem = Some(Type::Other);
    }
    s.routing
        .buses
        .iter_mut()
        .for_each(|b| b.stem = Some(Type::Other));
    assert!(uneven(&s).is_empty());
    let (files, sum, _) = go(&s, float())?;
    assert_eq!(names(&files), ["01 Other"]);
    assert!(sum.adds_up());
    Ok(())
}
#[test]
fn a_key_hears_everything_and_the_parts_still_add_up() -> Result<()> {
    let mut s = song(&[Kind::Eq])?;
    let main = s.routing.index(s.routing.main).unwrap();
    let key = routing::track_key(&mut s, 0)?;
    // The bus of the whole mix ducks for the kick, and the voice for the folder.
    let duck = |key: Key| Dynamics {
        key,
        threshold_db: -40.,
        ratio: 8.,
        range_db: 30.,
        ..Dynamics::default()
    };
    s.routing.buses[main].dynamics = duck(key);
    let low = s.folders[0].bus;
    s.tracks[2].lane.routing.dynamics = duck(Key::Bus(low));
    // One of them is on the crossfader, and one is soloed, with a safe one.
    s.routing.master.fade = 0.3;
    s.tracks[1].lane.routing.side = Some(Side::A);
    let (_, told, off) = go(&s, float())?;
    assert!(told.adds_up() && off < 3e-6, "{} {off}", told.apart);
    s.tracks[0].lane.solo = true;
    s.tracks[3].lane.routing.safe = true;
    let (files, told, off) = go(&s, float())?;
    assert!(told.adds_up() && off < 3e-6, "{} {off}", told.apart);
    assert!(files["02 Bass"].iter().all(|x| *x == 0.));
    assert!(files["01 Drums"].iter().any(|x| *x != 0.));
    Ok(())
}
#[test]
fn other_rates_ranges_and_thread_counts_give_the_same_parts() -> Result<()> {
    let s = song(&[Kind::Eq, Kind::Compressor])?;
    let mut first = None;
    for threads in [1, 2, 3, 4, 8] {
        pool::FORCED.set(threads);
        let (files, told, _) = go(&s, float())?;
        pool::FORCED.set(0);
        let now = (files, told.apart, told.peak);
        assert!(
            first.get_or_insert_with(|| now.clone()) == &now,
            "{threads} threads"
        );
    }
    let opts = Options {
        spec: Spec {
            rate: 44_100,
            bits: 32,
            ..Spec::default()
        },
        range: Some((3_001, 20_000)),
        ..Options::default()
    };
    let s = song(&[Kind::Eq])?;
    let (_, told, off) = go(&s, opts)?;
    assert!(told.rate == 44_100 && told.adds_up() && off < 4e-6, "{off}");
    Ok(())
}
#[test]
fn a_project_without_buses_or_types_works_as_well() -> Result<()> {
    let mut s = Session {
        master: 1.,
        tracks: vec![track("One", 0)?, track("Two", 1)?],
        ..Session::default()
    };
    let (files, told, off) = go(&s, float())?;
    assert_eq!(names(&files), ["01 Without a type"]);
    assert!(told.adds_up() && off < 1e-6);
    s.tracks[1].lane.stem = Some(Type::Named("Side/line".into()));
    let (files, told, off) = go(&s, float())?;
    assert_eq!(names(&files), ["01 Side_line", "02 Without a type"]);
    assert!(told.adds_up() && off < 1e-6);
    // A track that leaves on its own is no part of the mix, nor is one that
    // sleeps.
    s.tracks[1].lane.rest.track = true;
    assert_eq!(super::files(&s), ["Without a type"]);
    s.tracks[1].lane.rest.track = false;
    s.tracks[1].lane.routing.output = Output::Off;
    assert_eq!(super::files(&s), ["Without a type"]);
    s.tracks[0].lane.routing.output = Output::Off;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.stems");
    let e = render(&s, &path, float(), &Progress::default()).unwrap_err();
    assert!(e.to_string().contains("Nothing"), "{e}");
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}
#[test]
fn buses_in_buses_are_shared_as_far_as_they_have_to_be() -> Result<()> {
    let mut s = song(&[Kind::Eq])?;
    // The folder plays into another bus, together with the keys, which sends to
    // the reverb as well.
    let sum = s.routing.add("Sum")?;
    let room = s
        .routing
        .buses
        .iter()
        .position(|b| b.name == "Room")
        .unwrap();
    let low = s.routing.index(s.folders[0].bus).unwrap();
    s.routing.buses[low].output = Output::Bus(sum);
    s.tracks[3].lane.routing.output = Output::Bus(sum);
    let at = s.routing.index(sum).unwrap();
    s.routing.buses[at].effects = with(&[Kind::Eq, Kind::Chorus]);
    s.routing.buses[at].sends = vec![Send {
        bus: s.routing.buses[room].id,
        level: 0.3,
        pre: false,
    }];
    let (files, told, off) = go(&s, float())?;
    assert_eq!(files.len(), 5);
    assert!(told.adds_up() && off < 4e-6, "{} {off}", told.apart);
    // Too much of that does not fit.
    for i in 0..MAX_BUSES - 6 {
        let id = s.routing.add(&format!("More {i}"))?;
        s.routing.buses.last_mut().unwrap().output = Output::Bus(sum);
        s.tracks[3].lane.routing.output = Output::Bus(id);
    }
    let dir = tempfile::tempdir()?;
    let e = render(
        &s,
        &dir.path().join("a.stems"),
        float(),
        &Progress::default(),
    );
    assert!(e.unwrap_err().to_string().contains("Too many buses"));
    Ok(())
}
/// The list of devices that nothing is said about is not longer than what is
/// true with the settings they come with.
#[test]
fn devices_that_are_said_to_add_up_do() -> Result<()> {
    for kind in Kind::ALL.into_iter().filter(|k| linear(*k)) {
        let s = song(&[kind])?;
        assert!(uneven(&s).is_empty());
        let (_, told, _) = go(&s, float())?;
        assert!(told.adds_up(), "{kind:?}: {:.1} dB", told.apart);
    }
    Ok(())
}
/// The same with settings anywhere in their range, and in the places inside of
/// echoes and reverbs.
#[test]
fn devices_that_are_said_to_add_up_do_so_with_any_settings() -> Result<()> {
    let dice = |mut seed: u64| {
        move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        }
    };
    let (mut roll, mut late) = (dice(77), dice(78));
    let mut wrong = vec![];
    for kind in Kind::ALL.into_iter().filter(|k| linear(*k)) {
        for round in 0..4 {
            let mut p = with(&[kind]);
            let m = &mut p.modules[0];
            // Settings that came later have dice of their own, so that the rest
            // stays as it was.
            let known = crate::audio::graph_tests::known(kind);
            for (k, (v, spec)) in m.params.iter_mut().zip(kind.specs()).enumerate() {
                let share = if k < known { roll() } else { late() };
                *v = spec.value(share);
            }
            if let Some((at, choice)) = unless(kind) {
                if m.params[at].round() as usize == choice {
                    m.params[at] = 0.;
                }
            }
            let set = m.params.clone();
            let behind = kind.slots().iter().position(|s| *s == "Wet");
            if let Some(chain) = behind.and_then(|n| m.room(n)) {
                chain.push(Module {
                    id: 9,
                    ..Module::new(Kind::Eq)
                });
            }
            let mut s = song(&[])?;
            let main = s.routing.index(s.routing.main).unwrap();
            s.routing.buses[main].effects = p;
            s.check_whole()?;
            assert!(uneven(&s).is_empty());
            let dir = tempfile::tempdir()?;
            let told = render(&s, &dir.path().join("a.stems"), float(), &Progress::default())?;
            // What is louder is further apart by as much.
            if told.apart - told.peak.max(0.) > CLOSE {
                wrong.push(format!("{kind:?} {round}: {:.1} dB, {set:?}", told.apart));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
#[test]
fn what_is_inside_of_a_shared_device_is_told_as_well() -> Result<()> {
    let mut s = song(&[Kind::Reverb])?;
    let main = s.routing.index(s.routing.main).unwrap();
    let wet = |s: &mut Session, m: Module| {
        let host = &mut s.routing.buses[main].effects.modules[0];
        *host.room(0).unwrap() = vec![m];
    };
    let mut inside = Module::new(Kind::Compressor);
    inside.id = 9;
    wet(&mut s, inside.clone());
    s.check_whole()?;
    assert_eq!(uneven(&s), [("Mix".into(), inside.title())]);
    inside.on = false;
    wet(&mut s, inside.clone());
    assert!(uneven(&s).is_empty());
    // Deactivated with what it is in.
    (inside.on, inside.off) = (true, true);
    wet(&mut s, inside.clone());
    assert!(uneven(&s).is_empty());
    // What is outside cannot play each of them.
    let refused = |s: &Session| -> Result<()> {
        let dir = tempfile::tempdir()?;
        let e = render(s, &dir.path().join("a.stems"), float(), &Progress::default());
        let e = e.unwrap_err().to_string();
        ensure!(e.contains("has hardware"), "{e}");
        Ok(())
    };
    for kind in [Kind::HardwareFx, Kind::VoltSynth] {
        let mut hardware = Module::new(kind);
        hardware.id = 9;
        wet(&mut s, hardware);
        refused(&s)?;
    }
    let mut s = song(&[Kind::Gain])?;
    let gauge = modulation::Modulator::new(Follow::VoltIn, modulation::Home::Track);
    s.routing.buses[main].modulation.add(gauge)?;
    refused(&s)?;
    // A phaser is fine until it bends what goes round in it, or could.
    let mut s = song(&[Kind::Phaser])?;
    assert!(uneven(&s).is_empty());
    let (at, choice) = unless(Kind::Phaser).unwrap();
    s.routing.buses[main].effects.modules[0].params[at] = choice as f32;
    assert_eq!(uneven(&s).len(), 1);
    s.routing.buses[main].effects.modules[0].params[at] = 0.;
    let own = Param::Module {
        module: 1,
        kind: Kind::Phaser,
        param: at as u8,
    };
    let point = vec![automation::Point::new(0, 0.3, automation::Shape::Hold)];
    let bus = Owner::Bus(s.routing.main);
    // A curve that only adds to it moves it as well.
    let mut added = s.clone();
    let add = own.kind(Some(automation::Layer::Add));
    automation::store(&mut added, bus, &add, point.clone())?;
    assert_eq!(uneven(&added).len(), 1);
    automation::store(&mut s, bus, &own, point)?;
    assert_eq!(uneven(&s).len(), 1);
    // The follower inside of a sound hears the part that is there.
    let mut s = song(&[Kind::Gain])?;
    s.routing.buses[main].effects.routes = vec![sound::Route {
        source: Source::Follower,
        module: 1,
        param: 0,
        depth: 0.5,
    }];
    s.check_whole()?;
    let (_, told, _) = go(&s, float())?;
    assert!(!told.adds_up());
    assert_eq!(uneven(&s), [("Mix".into(), "Follower".into())]);
    Ok(())
}
/// Every kind of modulator on a bus that several types share.
#[test]
fn modulators_of_a_shared_bus_move_each_part_alike() -> Result<()> {
    use modulation::{assign, Home, Kind as Mover, Modulator};
    let mut told_of = vec![];
    for kind in Mover::ALL {
        let mut s = song(&[Kind::Gain, Kind::Eq])?;
        let main = Owner::Bus(s.routing.main);
        let mut all = automation::list(&s, main).into_iter();
        let gain = |p: &automation::Param| matches!(p, automation::Param::Module { kind: Kind::Gain, param: 0, .. });
        let gain = all.find(gain).unwrap();
        let all = modulation::all_mut(&mut s, main).unwrap();
        let Ok(id) = all.add(Modulator::new(kind, Home::Track)) else {
            continue;
        };
        if assign(&mut s, main, id, 0, &gain, 0.4).is_err() || s.check_whole().is_err() {
            continue;
        }
        // A voltage from outside is there once, for all types together.
        if kind == Mover::VoltIn {
            assert!(parts(&s, float()).is_err());
            continue;
        }
        let told = uneven(&s);
        let (_, sum, _) = parts(&s, float())?;
        assert!(sum.adds_up() || !told.is_empty(), "{kind:?}: {:.1} dB", sum.apart);
        told_of.extend(told.into_iter().map(|t| t.1));
    }
    assert_eq!(told_of, [Mover::Follower.name(), Mover::Signal.name()]);
    Ok(())
}
#[test]
fn trims_are_in_the_files_and_in_copies_of_a_shared_bus() -> Result<()> {
    let mut s = song(&[Kind::Eq])?;
    // The folder of kick and bass is a drum bus with a bass in it, and nothing
    // else of the drums plays into it.
    let low = s.folders[0].bus;
    s.set_bus_type(low, Some(Type::Drums))?;
    s.set_type(Row::Track(0), Some(Type::Voice));
    let (before, ..) = go(&s, float())?;
    for (of, gain) in [(Type::Drums, 0.5), (Type::Bass, 0.25), (Type::Effects, 0.)] {
        *s.routing.master.trims.gain_mut(&of) = gain;
    }
    let (files, told, off) = go(&s, float())?;
    assert!(told.adds_up() && off < 3e-6, "{} {off}", told.apart);
    let peak = |f: &[f32]| f.iter().fold(0f32, |a, x| a.max(x.abs()));
    let of = |all: &BTreeMap<String, Vec<f32>>, name: &str| {
        let found = all.iter().find(|f| f.0.ends_with(name));
        peak(found.unwrap().1)
    };
    let part = of(&files, "Bass") / of(&before, "Bass");
    assert!((part - 0.125).abs() < 1e-3, "{part}");
    assert_eq!(of(&files, "Effects"), 0.);
    Ok(())
}
/// Notes and audio of one track are one channel, so they are never apart, by
/// type as by track, whatever is behind them.
#[test]
fn both_kinds_of_one_track_stay_in_one_file() -> Result<()> {
    let keys = |name: &str| -> Result<Track> {
        let notes = (0..4).map(|i| (i * 4, 48 + i * 3, 90)).collect();
        let mut t = crate::session::synth(120, notes, crate::session::Voice::Saw, 0)?;
        t.lane.name = name.into();
        Ok(t)
    };
    let mut s = song(&[])?;
    for i in [0, 2] {
        let old = s.tracks[i].clone();
        let mut t = crate::audio::mixed_tests::joined(keys(&old.lane.name)?, old.clone())?;
        // The clips lie side by side, and one skips the devices.
        let c = t.lane.clips.iter_mut().find(|c| c.audio);
        c.context("no audio")?.past = i == 0;
        t.lane.sound = with(&[Kind::Saturator]);
        t.lane.folder = old.lane.folder;
        (t.lane.routing, t.lane.stem) = (old.lane.routing, old.lane.stem);
        s.tracks[i] = t;
    }
    let (files, told, off) = go(&s, float())?;
    assert!(told.adds_up() && off < 3e-6, "{} {off}", told.apart);
    // Neither kind is missing from the file of its type.
    for (i, name) in [(0, "01 Drums"), (2, "03 Voice")] {
        for keys in [true, false] {
            let mut less = s.clone();
            let t = &mut less.tracks[i];
            let kinds: Vec<_> = t.lane.clips.iter().map(|c| t.keys(c)).collect();
            for (c, is) in t.lane.clips.iter_mut().zip(kinds) {
                c.silent |= is == keys;
            }
            let (other, ..) = parts(&less, float())?;
            let mut pairs = files[name].iter().zip(&other[name]);
            assert!(pairs.any(|(a, b)| (a - b).abs() > 1e-3), "{name} {keys}");
        }
    }
    // A file for each track, which is not divided either. In this song it is
    // the same as the one of the type.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("b.stems");
    crate::audio::stems::render(&s, &path, float(), &Progress::default())?;
    let mut found = vec![];
    let mut folders = vec![path];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
            } else if name.contains("Kick") {
                let x = WavReader::open(&path)?.into_samples::<f32>();
                found.push(x.collect::<hound::Result<Vec<_>>>()?);
            }
        }
    }
    assert_eq!(found.len(), 1);
    let mut pairs = found[0].iter().zip(&files["01 Drums"]);
    assert!(pairs.all(|(a, b)| (a - b).abs() < 1e-6));
    Ok(())
}
