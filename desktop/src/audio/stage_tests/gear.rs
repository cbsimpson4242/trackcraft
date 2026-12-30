// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices, modules and a modulator for gear outside of the computer, as the
//! line that brought them wrote them, before clips had notes of their own.
use super::*;
use automation::{self as auto, Owner, Param, Point, Shape};
use io::Jack;
use modular::{Cable, Kind as Node, Patch as Modules};
use modulation::{Home, Kind as Mover, Modulator};
use sound::{volts::tuning::Tuning, Kind, Module};

pub(super) const TRACKS: [u32; 2] = [103, 103];
const BAR: u64 = 96_000;
const NODES: [Node; 6] = [
    Node::GearIn,
    Node::GearOut,
    Node::VoltsIn,
    Node::VoltsOut,
    Node::PitchVoltsIn,
    Node::PitchVoltsOut,
];

#[test]
fn a_project_with_gear_clocks_and_voltages_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("../fixtures/gear-header.json"),
        include_bytes!("../fixtures/gear-mix.json"),
        &TRACKS,
        1e-6,
    )?;
    let l = |i: usize| &s.tracks[i].lane;
    let kinds = |i: usize| l(i).sound.modules.iter().map(|m| m.kind).collect::<Vec<_>>();
    assert_eq!(
        kinds(0),
        [Kind::VoltSynth, Kind::MidiControl, Kind::MidiProgram, Kind::VoltOut]
    );
    assert_eq!(kinds(1), [Kind::VoltClock, Kind::MidiClock, Kind::MidiSong]);
    let table = l(0).sound.modules[0].tuning.as_ref().context("no table")?;
    assert_eq!((table.name.as_str(), table.points.len()), ("Low one", 3));
    assert_eq!(l(1).sound.modules[1].port.as_deref(), Some("gear"));
    let units: Vec<_> = l(1).modular.nodes.iter().map(|n| n.kind).collect();
    assert!(NODES.iter().all(|k| units.contains(k)));
    let gauge = l(0).modulation.list.iter().find(|m| m.kind == Mover::VoltIn);
    assert_eq!(gauge.context("no voltage in")?.routes.len(), 1);
    assert_eq!(l(0).curves.len(), 2);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

/// A project and a preset hold the name of a kind and never its place in a
/// list. So each line of work added to the lists where it liked, and all of
/// them can read what the others wrote.
#[test]
fn every_kind_is_kept_by_a_name_of_its_own() -> Result<()> {
    fn names<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + Copy>(
        all: &[T],
        some: &str,
    ) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for kind in all {
            let name = serde_json::to_string(kind)?;
            ensure!(name.starts_with('"'), "{name} is no name");
            ensure!(serde_json::from_str::<T>(&name)? == *kind, "{name} is another");
            ensure!(seen.insert(name.clone()), "{name} is there twice");
        }
        for name in some.split(' ') {
            ensure!(seen.contains(&format!("\"{name}\"")), "{name} is gone");
        }
        Ok(())
    }
    // What came with this project, beside what others added since.
    names(
        &Kind::ALL,
        "VoltClock VoltSynth VoltOut MidiControl MidiProgram MidiSong MidiClock Gain Vocoder",
    )?;
    names(
        Node::ALL,
        "GearIn GearOut VoltsIn VoltsOut PitchVoltsIn PitchVoltsOut \
         Tuner ScaleSteps RootKey ToggleIn ToggleOut SharedPhase Sixteen",
    )?;
    names(&Mover::ALL, "VoltIn Drawn Follower")
}

fn made(kind: Kind, port: Option<&str>, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    m.port = port.map(Into::into);
    for (name, v) in set {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.unwrap_or_else(|| panic!("no {name}"))] = *v;
    }
    m
}
fn track(name: &str, keys: [u8; 6], modules: Vec<Module>) -> Result<session::Track> {
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = (0..6u32)
        .map(|i| session::Note {
            tick: i * 160,
            key: keys[i as usize],
            len: 120 + i * 20,
            velocity: 70 + (i * 13 % 50) as u8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let sound = instruments::factory(instruments::Kind::Polysynth);
    seq.play_with(sound.into_iter().next().context("no sound")?);
    let mut t = session::sequence::instrument_track(name.into(), seq, 0, vec![])?;
    let mut wav = WavReader::new(std::io::Cursor::new(media(TRACKS[0])?))?;
    let frames: Vec<f32> = wav.samples::<f32>().collect::<Result<_, _>>()?;
    t.media = session::bank::keep(&frames)?;
    t.lane.volume = 0.5;
    t.lane.sound.enabled = true;
    t.lane.sound.modules = modules;
    for (i, m) in t.lane.sound.modules.iter_mut().enumerate() {
        m.id = i as u16 + 1;
    }
    Ok(t)
}
fn project() -> Result<Session> {
    let jack = |n: u8| Jack::code(Some(Jack::Mono(n)));
    let mut synth = made(Kind::VoltSynth, None, &[("Pitch to", jack(4)), ("Gate to", jack(5))]);
    synth.tuning = Some(Tuning {
        name: "Low one".into(),
        points: vec![[0., 0.123_456], [2.5, 2.75], [5., 5.25]],
    });
    let voices = vec![
        synth,
        made(Kind::MidiControl, Some("gear"), &[("Knob 1", 0.5), ("2 Number", 20.)]),
        made(Kind::MidiProgram, Some("gear"), &[("Bank", 1.), ("Program", 7.)]),
        made(Kind::VoltOut, None, &[("Value", 0.25), ("Smooth", 3.)]),
    ];
    let clocks = vec![
        made(Kind::VoltClock, None, &[("Clock to", jack(6)), ("Swing", 0.6)]),
        made(Kind::MidiClock, Some("gear"), &[("Offset", -4.)]),
        made(Kind::MidiSong, Some("other"), &[("Song", 9.), ("Transport", 1.)]),
    ];
    let mut s = Session {
        tracks: vec![
            track("Voices", [36, 42, 38, 43, 46, 37], voices)?,
            track("Clocks", [48, 53, 50, 55, 48, 58], clocks)?,
        ],
        ..Session::default()
    };
    // Sound goes through the patch. What comes in is added to it, and all of it
    // is sent out as well.
    let mut p = Modules::default();
    for kind in [Node::Input, Node::Output].iter().chain(&NODES) {
        p.add(modular::Node::new(*kind))?;
    }
    for (i, n) in p.nodes.iter_mut().skip(2).enumerate() {
        n.params[0] = jack(8 + i as u8);
    }
    for (from, to, amount) in [(0, 1, 1.), (2, 1, 0.5), (0, 3, 1.), (4, 5, 1.), (6, 7, 1.)] {
        p.connect(Cable {
            from,
            output: 0,
            to,
            input: 0,
            amount,
        })?;
    }
    p.enabled = true;
    s.tracks[1].lane.modular = p;
    // Settings of two of the devices move.
    let keys = Owner::Track(0);
    for (kind, name) in [(Kind::MidiControl, "Knob 1"), (Kind::VoltOut, "Value")] {
        let at = kind.specs().iter().position(|x| x.name == name);
        let own = |p: &Param| {
            matches!(p, Param::Module { kind: k, param, .. }
                if *k == kind && Some(*param as usize) == at)
        };
        let param = auto::list(&s, keys).into_iter().find(own);
        let line = vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(BAR / 2, 0.9, Shape::Hold),
        ];
        auto::store(&mut s, keys, &param.context("no setting")?, line)?;
    }
    // The other sound moves its first control, so that it is played as it goes.
    let clocks = Owner::Track(1);
    let first = auto::list(&s, clocks).into_iter().find(|p| {
        let own = matches!(p, Param::Patch { .. });
        own && auto::fixed(&s, clocks, p).is_none()
    });
    let line = vec![
        Point::new(0, 0.4, Shape::Hold),
        Point::new(BAR / 2, 0.6, Shape::Hold),
    ];
    auto::store(&mut s, clocks, &first.context("no control")?, line)?;
    let gauge = Modulator::new(Mover::VoltIn, Home::Track).with(&[("Input", jack(3)), ("Offset", 0.4)]);
    let gauge = s.tracks[0].lane.modulation.add(gauge)?;
    modulation::assign(&mut s, keys, gauge, 0, &Param::Volume, 0.3)?;
    s.check_whole()?;
    Ok(s)
}

/// Writes the project of this stage: `FIXTURES=folder cargo test
/// write_the_gear_project -- --ignored`. Without a folder it only shows that
/// the project can still be written and played.
#[test]
#[ignore = "only for writing the files of a new stage"]
fn write_the_gear_project() -> Result<()> {
    let spare = tempdir()?;
    let given = std::env::var_os("FIXTURES").map(PathBuf::from);
    let dir = given.unwrap_or_else(|| spare.path().into());
    let path = dir.join("gear.tcs");
    project()?.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let header = &bytes[16..16 + size];
    ensure!(
        file(header, &TRACKS)? == bytes,
        "the audio beside it is something else"
    );
    fs::write(dir.join("gear-header.json"), header)?;
    let mix = super::super::tests::render(&Session::open(&path)?)?;
    let some: Vec<f32> = mix.into_iter().step_by(151).collect();
    ensure!(some.iter().any(|x| x.abs() > 1e-2), "it is silent");
    fs::write(dir.join("gear-mix.json"), serde_json::to_vec(&some)?)?;
    Ok(())
}
