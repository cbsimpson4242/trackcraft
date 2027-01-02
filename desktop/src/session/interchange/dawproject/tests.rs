// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::Imported, *};
use crate::{
    audio::{
        automation::{self, Knob, Response, Tone as Dial},
        instruments::{factory, Kind},
        modular, sound,
    },
    session::{
        elastic::{Edit, Warp},
        expression::{self, LIFE},
        launcher::{After, Quantum},
        level::Fade,
        stretch::{Mode, Progress},
    },
};
use std::io::Cursor;

mod clips;
mod mixed;
mod curves;
#[path = "tests/nest.rs"]
mod nest;
mod events;
mod layers;
mod strands;

fn note(tick: u32, key: u8, len: u32, velocity: u8) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// A project that uses as much of TrackCraft as fits in a few bars.
pub fn rich() -> Result<Session> {
    let mut s = Session::demo()?;
    s.tracks.iter_mut().for_each(|t| t.lane.clips.truncate(1));
    s.timing(Marker {
        frame: 96_000,
        bpm: 97.into(),
        meter: 3,
    })?;
    s.timing(Marker {
        frame: 336_123,
        bpm: 140.into(),
        meter: 4,
    })?;
    s.master = 0.61;
    // Audio: cut, faded, levelled, repeated, silent.
    let l = &mut s.tracks[0].lane;
    l.name = "Kick & <Snare> \"1\"".into();
    l.clips[0].len = 90_001;
    l.clips[0].fade_in = Some((0, 4_801));
    l.clips[0].level.shape.0 = Fade::Smooth;
    l.clips[0].set_cue(|c| (c.name, c.color) = ("Größe".into(), 3));
    let mut c = l.clips[0].clone();
    (c.start, c.offset, c.len) = (100_003, 48_017, 70_001);
    (c.fade_in, c.fade_out) = (None, Some((100_000, 118_018)));
    c.level.gain = 0.7;
    c.level.pan = -0.4;
    c.level.envelope = vec![(50_000, 1.), (80_000, 0.3), (110_000, 1.7)];
    c.brace = Some((60_000, 70_000));
    let mut quiet = c.clone();
    (quiet.start, quiet.silent) = (240_000, true);
    l.clips.extend([c, quiet]);
    l.volume = 0.63;
    l.pan = -0.09;
    l.solo = true;
    l.automation = vec![(0, 1.), (50_000, 0.2), (300_000, 1.3)];
    // Warped, pitched, and backwards.
    s.tracks[1].lane.clips[0].len = 96_000;
    let mut c = s.tracks[1].lane.clips[0].clone();
    (c.start, c.offset) = (200_000, 96_000);
    s.tracks[1].lane.clips.push(c.clone());
    c.start = 400_000;
    s.tracks[1].lane.clips.push(c);
    s.elastic(1, 0, Edit::Fit(5.))?;
    s.elastic(1, 0, Edit::Add(30_000))?;
    s.elastic(1, 0, Edit::Move(0, 34_000))?;
    s.elastic(1, 1, Edit::Pitch(-300))?;
    s.elastic(1, 1, Edit::Mode(Mode::Grain))?;
    s.elastic(1, 2, Edit::Reverse)?;
    // Devices and automation of every kind.
    let l = &mut s.tracks[2].lane;
    l.chain = vec![Device::new(Fx::Drive), Device::new(Fx::Delay)];
    l.chain[0].enabled = false;
    l.chain[1].id = 9;
    l.sound = sound::Patch::preset(3);
    (l.fx, l.cutoff) = (Fx::Filter, 3_210.);
    (l.depth, l.period) = (0.3, 2.);
    l.send = 0.2;
    l.mute = true;
    let points = |v: &[f32]| -> Vec<Point> {
        let shapes = [
            Shape::Linear,
            Shape::Curve(0.6),
            Shape::Hold,
            Shape::Curve(-0.3),
        ];
        let at = |i: usize| 10_007 * (i as u64 + 1);
        (v.iter().enumerate())
            .map(|(i, v)| Point::new(at(i), *v, shapes[i % 4]))
            .collect()
    };
    let curve = |param: Param, v: &[f32]| Curve {
        param,
        label: String::new(),
        points: points(v),
    };
    let module = l.sound.module(0).context("no module")?.clone();
    l.curves = vec![
        curve(Param::Volume, &[0.1, 0.5, 0.25, 0.33]),
        curve(Param::Balance, &[0.1, 0.9]),
        curve(Param::Mute, &[0., 1., 0.]),
        curve(Param::Gain, &[0.5, 0.2, 0.9]),
        curve(Param::Tremolo, &[0.4]),
        curve(
            Param::Insert {
                device: 9,
                fx: Fx::Delay,
                knob: Knob::Mix,
            },
            &[0.7, 0.1],
        ),
        curve(
            Param::Module {
                module: module.id,
                kind: module.kind,
                param: 1,
            },
            &[0.6, 0.2],
        ),
        curve(Param::Sidechain(Response::Threshold), &[0.3]),
    ];
    l.clips[0].curves = vec![
        curve(Param::Pan, &[0.5, 0., 1.]),
        curve(Param::Tremolo, &[0., 1.]),
    ];

    // Notes: a classic bar, a long sequence with effects, a kit, a sampler.
    let bar = vec![(0, 60, 104), (3, 63, 85), (8, 67, 98), (15, 62, 85)];
    s.tracks.push(synth(120, bar, Voice::Saw, 12)?);
    let mut q = Sequence::new(97, 3);
    q.notes = vec![
        note(0, 48, 700, 31),
        note(5, 60, 90, 127),
        note(481, 64, 1_111, 64),
        note(1_920, 36, 240, 90),
        note(4_000, 72, 1_760, 1),
    ];
    q.notes[1].ops.chance = 40;
    q.notes[3].ops.mute = true;
    q.notes[2].expression = sequence::Expression {
        pan: -30,
        cents: 25,
        slide: 700,
        pressure: -40,
        timbre: 12,
        touch: 60,
        ..Default::default()
    };
    q.fx = notefx::Chain::factory(1);
    q.seed = 77;
    q.program = Some(33);
    q.play_with(factory(Kind::Fm)[2].clone());
    let mut t = sequence::instrument_track("FM".into(), q, 20, vec![])?;
    let mut c = t.lane.clips[0].clone();
    c.len = 60_000;
    let mut slot = c.clone();
    slot.set_cue(|c| {
        c.name = "Loop".into();
        (c.loop_start, c.loop_len, c.entry) = (10_000, 40_000, 2_500);
        (c.quantum, c.next) = (Some(Quantum::Half), Some(After::Random));
    });
    t.lane.slots = Some(vec![None, Some(slot), None]);
    (c.start, c.offset) = (350_000, 20_000);
    t.lane.clips[0].start = 30_000;
    t.lane.clips.push(c);
    t.lane.modular = modular::Patch::preset(1);
    t.lane.modular.enabled = false;
    t.lane.curves = vec![curve(
        Param::Patch {
            kind: Kind::Fm,
            id: "op1.ratio".into(),
        },
        &[0.5, 0.6],
    )];
    s.tracks.push(t);
    let mut q = Sequence::new(140, 1);
    q.notes = vec![note(0, 36, 100, 120), note(480, 38, 100, 80)];
    q.instrument = Instrument::Drums;
    s.tracks
        .push(sequence_track("Kit".into(), q, Voice::Sine, 0, &[])?);
    let mut q = Sequence::new(120, 1);
    q.notes = vec![note(0, 60, 960, 100), note(960, 67, 400, 100)];
    q.instrument = Instrument::Sampler;
    q.sample = Some(Sample {
        len: 12_000,
        root: 60,
    });
    let source: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.02).sin() * 0.4).collect();
    let mut t = sequence_track("Sampler".into(), q, Voice::Sine, 0, &source)?;
    t.lane.curves = vec![curve(Param::Instrument(Dial::Release), &[0.2, 0.4])];
    s.tracks.push(t);

    // Buses inside buses, sends before and after the fader, a key, a group.
    let (drums, all, room) = (
        s.routing.add("Drums")?,
        s.routing.add("All")?,
        s.routing.add("Room")?,
    );
    let b = &mut s.routing.buses;
    b[0].output = Output::Bus(all);
    (b[0].gain, b[0].pan) = (0.8, 0.13);
    b[0].curves = vec![curve(Param::Volume, &[0.4, 0.5])];
    b[2].effects = sound::Patch::preset(2);
    b[2].mute = true;
    for (i, bus) in [(0, drums), (3, drums), (4, all)] {
        s.tracks[i].lane.routing.output = Output::Bus(bus);
    }
    s.tracks[5].lane.routing.output = Output::Off;
    let send = |level, pre| routing::Send {
        bus: room,
        level,
        pre,
    };
    s.tracks[0].lane.routing.sends = vec![send(0.35, false)];
    s.tracks[5].lane.routing.sends = vec![send(1.5, true)];
    let key = routing::track_key(&mut s, 0)?;
    s.tracks[1].lane.routing.dynamics.key = key;
    (s.tracks[6].lane.group, s.tracks[6].lane.bus) = (2, true);
    s.extra_groups = vec![1., 0.55];
    s.scenes_mut()[1].name = "Verse".into();
    s.scenes_mut()[0].color = 7;
    s.set_launch_quantum(Quantum::Bars2);
    s.play.seed = 5;
    // A plug-in that is not installed here.
    let p = plugins::Param {
        id: 4_000_000_000,
        name: "Drive".into(),
        min: -1.,
        max: 3.,
        steps: 0,
        base: 0.5,
        value: 2.,
        ..Default::default()
    };
    let state = [3, 0, 0, 0, 1, 2, 3, 9, 9];
    let made = plugins::Plugin::received(
        "/opt/plugins/Thing.vst3".into(),
        "0123456789ABCDEF0123456789ABCDEF".into(),
        "Thing".into(),
        vec![p],
        &state,
        false,
    )?;
    s.tracks[3].lane.plugin = Some(made);
    s.tracks[3].lane.bypass = true;
    shell(&mut s)?;
    super::super::song::check(&s)?;
    Ok(s)
}
/// Folders, markers, curves of notes and what else came with the shell, as far
/// as the format has words for it.
fn shell(s: &mut Session) -> Result<()> {
    use expression::Lane as Move;
    // Bass and chords in a folder, the chords in one without a bus inside it.
    let (band, _) = s.fold_tracks(&[1, 2], "Band & <friends>")?;
    let (keys, _) = s.fold_tracks(&[2], "Keys")?;
    s.take_bus(keys)?;
    let f = s.folder_mut(band).context("no folder")?;
    (f.folded, f.look.color) = (true, 5);
    let bus = f.bus;
    let b = s.routing.index(bus).context("no bus")?;
    s.routing.buses[b].gain = 0.77;
    s.routing.buses[b].name = "Band bus".into();
    s.routing.buses[b].effects = sound::Patch::preset(1);
    // Nothing lies in this one yet.
    s.add_folder(
        "Later",
        folders::Place {
            folder: 0,
            index: 5,
        },
    )?;
    // The kick is heard with the band, but does not lie there.
    s.tracks[0].lane.look.color = 9;
    s.tracks[4].lane.look.height = 150;
    s.add_flag(0, "Intro")?;
    s.add_flag(100_001, "Größe <2> & more")?;
    s.add_flag(400_000, "")?;
    // A section that changes nothing, but begins a bar.
    s.timing(Marker {
        frame: 420_000,
        bpm: 140.into(),
        meter: 4,
    })?;
    (s.info.author, s.info.comments) = ("Someone".into(), "Two\nlines".into());
    let q = s.tracks[5].lane.sequence.as_mut().context("no notes")?;
    let e = &mut q.notes[0].expression;
    e.draw(Move::Pitch, vec![(0, 0), (20_000, 200), (40_001, -4_800)]);
    e.draw(Move::Pressure, vec![(0, 0), (30_000, 1_000), (LIFE, 250)]);
    e.draw(Move::Gain, vec![(0, 1_500)]);
    let e = &mut q.notes[1].expression;
    e.draw(Move::Timbre, vec![(7, -1_000), (LIFE, 1_000)]);
    e.draw(Move::Pan, vec![(0, 5), (11, -5), (12, 999)]);
    q.tidy();
    Ok(())
}
/// The same with everything that only TrackCraft knows.
pub fn richest() -> Result<Session> {
    use control::{Book, Goal as To, Mapping, Page, Signal, Slot, Source};
    let mut s = rich()?;
    s.info.title = "Another name".into();
    (s.bus_gain, s.extra_groups) = (0.9, vec![0.3, 0.55, 0.4]);
    let page = |param: Param| {
        let mut p = Page {
            name: "Mine".into(),
            ..Page::default()
        };
        p.slots[3] = Some(Slot {
            name: "Knob".into(),
            ..Slot::new(param)
        });
        Book(vec![p])
    };
    let from = |n| Source {
        port: "Keys:0".into(),
        channel: Some(2),
        signal: Signal::Cc(n),
    };
    let id = s.tracks[0].lane.routing.id;
    let bus = s.routing.buses[0].id;
    let mut m = Mapping::new(from(1), To::Track(id, Param::Volume));
    (m.low, m.invert, m.label) = (0.25, true, "Kick".into());
    s.mappings = vec![
        m,
        Mapping::new(from(2), To::Bus(bus, Param::Volume)),
        Mapping::new(from(3), To::Command("transport.play".into())),
    ];
    // An instrument outside, with a controller that moves.
    let l = &mut s.tracks[6].lane;
    l.midi.input.port = Some("Pads:1".into());
    l.midi.output = Some(control::Output {
        port: "Synth:0".into(),
        channel: 4,
        members: 5,
        program: Some(9),
        controls: vec![(74, 10), (71, 64)],
        remotes: page(Param::Control(74)),
        ..control::Output::default()
    });
    l.curves.push(Curve {
        param: Param::Control(74),
        label: String::new(),
        points: vec![
            Point::new(0, 0.5, Shape::Linear),
            Point::new(9_000, 1., Shape::Hold),
        ],
    });
    // Pages of every device that can have them.
    let insert = Param::Insert {
        device: 9,
        fx: Fx::Delay,
        knob: Knob::Mix,
    };
    s.tracks[2].lane.chain[1].remotes = page(insert);
    s.tracks[2].lane.sound.remotes = page(Param::Macro(1));
    s.tracks[5].lane.modular.remotes = page(Param::Volume);
    if let Some(p) = &mut s.tracks[3].lane.plugin {
        p.remotes = page(Param::Volume);
    }
    let q = s.tracks[7].lane.sequence.as_mut().context("no notes")?;
    q.remotes = page(Param::Instrument(Dial::Release));
    // Every sound device, on as many tracks as that takes, one with a
    // recording of a room.
    let kinds: Vec<_> = sound::Kind::ALL.into_iter().collect();
    for (i, part) in kinds.chunks(9).enumerate() {
        let mut t = s.tracks[0].clone();
        t.lane = Session::demo()?.tracks[0].lane.clone();
        t.lane.clips.truncate(1);
        t.lane.clips[0].len = 30_000;
        t.lane.name = format!("  Devices {i} ");
        for kind in part {
            let mut m = sound::Module::new(*kind);
            m.port = (*kind == sound::Kind::HardwareSynth).then(|| "Synth port".into());
            if *kind == sound::Kind::Convolver {
                let pcm: Vec<f32> = (0..999).map(|i| 0.5 / (1 + i) as f32).collect();
                // As a project file has it, which keeps 16 bits of each value.
                let made = sound::impulse::Impulse::new("Room", &pcm)?;
                m.impulse = Some(serde_json::from_value(serde_json::to_value(made)?)?);
                m.params[1] = sound::impulse::FILE as f32;
            }
            let last = t.lane.sound.len().checked_sub(1);
            t.lane.sound.insert(last, m)?;
        }
        t.lane.sound.enabled = true;
        s.tracks.push(t);
    }
    // Patches old and new, one that hears the kick, one with a recording.
    for preset in [4, 20, modular::PRESETS.len() - 1] {
        let mut t = Session::demo()?.tracks.remove(1);
        t.lane.name = format!("Patch {preset}");
        t.lane.modular = modular::Patch::preset(preset);
        t.lane.modular.enabled = true;
        let mut n = modular::Node::new(modular::Kind::Sample);
        let pcm: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.1).sin()).collect();
        n.sample = Some(modular::Sample::new(&pcm, 48_000)?);
        n.name = "Mine".into();
        t.lane.modular.add(n)?;
        s.tracks.push(t);
    }
    // No clips at all, notes that were printed, and tracks in a folder of an
    // empty name.
    let mut t = Session::demo()?.tracks.remove(0);
    t.lane.name = "Empty".into();
    t.lane.clips = vec![Clip {
        start: 77,
        ..Clip::blank()
    }];
    s.tracks.push(t);
    let mut t = s.tracks[4].clone();
    t.lane.name = "Printed".into();
    t.lane.effect_print = Some(("a".into(), "b".into(), "c".into()));
    t.lane.curves.clear();
    let (id, _) = {
        s.tracks.push(t);
        let n = s.tracks.len();
        s.fold_tracks(&[n - 2, n - 1], "")?
    };
    s.folder_mut(id).context("no folder")?.look.height = 75;
    moved(&mut s)?;
    super::super::song::check(&s)?;
    Ok(s)
}
/// Every kind of modulator, with routes to whatever there is, on the tracks
/// with a sidechain, with devices and with an instrument, and on a bus.
fn moved(s: &mut Session) -> Result<()> {
    use crate::audio::modulation::{all_mut, assign, homes, settle, Home, Input, Kind, Modulator};
    let racks = s.tracks.iter().position(|t| t.lane.sound.len() > 1);
    let owners = [
        Owner::Track(0),
        Owner::Track(6),
        Owner::Track(racks.context("no rack")?),
        Owner::Bus(s.routing.buses[0].id),
    ];
    let heard = s.tracks[0].lane.routing.id;
    ensure!(heard != 0, "nobody to listen to");
    for (n, owner) in owners.into_iter().enumerate() {
        let places: Vec<Home> = homes(s, owner).into_iter().map(|h| h.0).collect();
        places.iter().for_each(|h| settle(s, owner, *h));
        let places: Vec<Home> = homes(s, owner).into_iter().map(|h| h.0).collect();
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            let mut m = Modulator::new(kind, places[i % places.len()]);
            m.name = if i % 5 == 1 {
                "Größe".into()
            } else {
                String::new()
            };
            m.on = i % 7 != 3;
            for (v, spec) in m.params.iter_mut().zip(m.kind.specs()).step_by(2) {
                *v = spec.land(0.3 + 0.1 * n as f32);
            }
            if kind == Kind::Follower {
                (m.params[0], m.key) = (1., heard);
            }
            if kind == Kind::Midi {
                m.port = "Pads:1".into();
            }
            let all = all_mut(s, owner).context("no place")?;
            let id = all.add(m)?;
            if kind == Kind::Maths {
                let from = |modulator| {
                    Some(Input {
                        modulator,
                        output: 0,
                    })
                };
                all.wire(id, 0, from(1))?;
                all.wire(id, 1, from(2))?;
            }
            let mut to = automation::list(s, owner);
            to.retain(|p| !p.envelope());
            for k in 0..3 {
                let p = to[(i * 37 + k * 11) % to.len()].clone();
                let _ = assign(s, owner, id, 0, &p, 0.05 * (k as f32 - 1.));
            }
        }
        let all = all_mut(s, owner).context("no place")?;
        // One that is gone, so that its number is never given again.
        let gone = all.add(Modulator::new(Kind::Lfo, Home::Track))?;
        all.remove(gone);
        let sends: Vec<u16> = match owner {
            Owner::Track(i) => s.tracks[i]
                .lane
                .routing
                .sends
                .iter()
                .map(|x| x.bus)
                .collect(),
            _ => vec![],
        };
        for bus in sends {
            assign(s, owner, 1, 0, &Param::Send(bus), 0.2)?;
        }
        // A curve for a setting, and one for the amount of a route.
        let all = all_mut(s, owner).context("no place")?;
        let m = all.list.iter().find(|m| m.kind == Kind::Macro);
        let m = m.context("no macro")?;
        let route = m.routes.first().context("no route")?;
        let amount = Param::Route {
            modulator: m.id,
            route: route.id,
        };
        for p in [m.address(0), amount] {
            let line = vec![
                Point::new(3, 0.25, Shape::Linear),
                Point::new(50_001, 0.75, Shape::Curve(0.3)),
                Point::new(90_000, 0.5, Shape::Hold),
            ];
            automation::store(s, owner, &p, line)?;
        }
        let all = all_mut(s, owner).context("no place")?;
        all.remotes = control::Book(vec![control::Page {
            name: "Mine".into(),
            ..Default::default()
        }]);
    }
    Ok(())
}
/// The sound of a project with everything in it. Without optimization that
/// takes minutes, so only two places are heard there.
fn part(s: &Session) -> Result<Vec<f32>> {
    use crate::audio::tests::excerpt;
    if !cfg!(debug_assertions) {
        return excerpt(s, 0, usize::MAX);
    }
    Ok([excerpt(s, 0, 12_000)?, excerpt(s, s.end() / 2, 12_000)?].concat())
}
/// Two projects that are the same to the last value.
fn same(s: &Session, b: &Session) {
    assert_eq!(s.tracks.len(), b.tracks.len());
    for (x, y) in s.tracks.iter().zip(&b.tracks) {
        let (a, b) = (unlabelled(&x.lane), unlabelled(&y.lane));
        // Short, as a whole track is thousands of lines.
        assert_eq!(a.curves, b.curves, "{}", a.name);
        assert_eq!(a.sequence, b.sequence, "{}", a.name);
        assert!(a.sound == b.sound && a.modular == b.modular, "{}", a.name);
        assert!(a == b, "{}: {a:?}\n{b:?}", a.name);
        // Audio that no clip plays any more is left behind by the format.
        let gone = x.lane.is_blank() && x.lane.sequence.is_none();
        assert!(gone || x.media.frames == y.media.frames, "{}", a.name);
        let frames = |t: &Track| t.bank.iter().map(|m| m.frames).collect::<Vec<_>>();
        assert_eq!(frames(x), frames(y));
    }
    assert_eq!((s.bpm, s.meter, &s.markers), (b.bpm, b.meter, &b.markers));
    let plain = |r: &routing::Routing| {
        let mut r = r.clone();
        let curves = r.buses.iter_mut().flat_map(|b| &mut b.curves);
        curves.for_each(|c| c.label.clear());
        r
    };
    assert_eq!(plain(&s.routing), plain(&b.routing));
    assert_eq!((s.master, s.quantum, s.play), (b.master, b.quantum, b.play));
    assert_eq!(s.launcher, b.launcher);
    assert_eq!((s.bus_gain, &s.extra_groups), (b.bus_gain, &b.extra_groups));
    assert_eq!((&s.folders, &s.cues), (&b.folders, &b.cues));
    assert_eq!((&s.info, &s.mappings), (&b.info, &b.mappings));
    assert_eq!(s.tonal, b.tonal);
    let plain = |s: &Session| {
        let mut g = s.globals.clone();
        g.curves.iter_mut().for_each(|c| c.label.clear());
        g
    };
    assert_eq!(plain(s), plain(b));
}
fn round(s: &Session, dir: &Path, change: impl FnOnce(&mut Vec<Entry>)) -> Result<Imported> {
    let path = dir.join("a.dawproject");
    let _ = std::fs::remove_file(&path);
    let mut report = Report::default();
    write(s, "A song", &path, &Progress::default(), &mut report)?;
    let mut entries = unpack(&path)?;
    let text = String::from_utf8(entries[0].1.clone())?;
    schema::check(&text)?;
    change(&mut entries);
    pack(&path, &entries)?;
    super::super::open(&path, &Progress::default())
}
type Entry = (String, Vec<u8>);
fn unpack(path: &Path) -> Result<Vec<Entry>> {
    let mut a = Archive::open(BufReader::new(File::open(path)?))?;
    let mut names = a.names();
    names.sort_by_key(|n| n != "project.xml");
    let read = |n: String| a.read(&n, 1 << 30).map(|b| (n, b));
    names.into_iter().map(read).collect()
}
fn pack(path: &Path, entries: &[Entry]) -> Result<()> {
    let mut b = Zip::new(Cursor::new(vec![]));
    for (name, data) in entries {
        b.stored(name, data.len() as u64, |put| put(data))?;
    }
    Ok(std::fs::write(path, b.finish()?.into_inner())?)
}
fn file(xml: &str, audio: &[(&str, &Session)]) -> Result<(tempfile::TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.dawproject");
    let mut entries = vec![("project.xml".into(), xml.as_bytes().to_vec())];
    for (name, s) in audio {
        entries.push((name.to_string(), std::fs::read(&s.tracks[0].media.path)?));
    }
    pack(&path, &entries)?;
    Ok((dir, path))
}
fn heard(s: &Session, dir: &Path, name: &str) -> Result<Vec<f32>> {
    let path = dir.join(name);
    crate::audio::export(s, &path)?;
    let mut wav = WavReader::open(path)?;
    Ok(wav
        .samples::<f32>()
        .collect::<std::result::Result<_, _>>()?)
}
/// Labels only repeat what a curve's address says.
fn unlabelled(l: &Lane) -> Lane {
    let mut l = l.clone();
    let clips = l
        .clips
        .iter_mut()
        .chain(l.slots.iter_mut().flatten().flatten());
    clips
        .flat_map(|c| &mut c.curves)
        .for_each(|c| c.label.clear());
    l.curves.iter_mut().for_each(|c| c.label.clear());
    l
}

#[test]
fn a_rich_project_returns_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = rich()?;
    let back = round(&s, dir.path(), |_| {})?;
    let b = &back.session;
    assert_eq!(
        (back.title.as_str(), b.tracks.len()),
        ("A song", s.tracks.len())
    );
    same(&s, b);
    assert!(heard(&s, dir.path(), "a.wav")? == heard(b, dir.path(), "b.wav")?);
    // And it is a project like any other.
    let path = dir.path().join("a.tcs");
    b.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[4].lane, b.tracks[4].lane);
    Ok(())
}

/// A project at another rate returns with it, and so do the frames of what was
/// recorded there. All else is written as the project keeps it.
#[test]
fn a_project_at_another_rate_returns_with_the_frames_that_it_has() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for own in Rate::ALL {
        let wav = dir.path().join("Tone.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: own.hz(),
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut to = hound::WavWriter::create(&wav, spec)?;
        let tone = |i: u32| (i * i % 1_009) as f32 / 2_018.;
        (0..40_001).try_for_each(|i| to.write_sample(tone(i)))?;
        to.finalize()?;
        let mut s = rich()?;
        s.run_at(own);
        let (new, _) = decode::tracks(&wav, Default::default(), own, &Default::default())?;
        s.tracks.extend(new);
        let mut rates = vec![];
        let back = round(&s, dir.path(), |all| {
            let files = all.iter().filter(|e| e.0.ends_with(".wav"));
            let hz = |b: &[u8]| u32::from_le_bytes([b[24], b[25], b[26], b[27]]);
            rates.extend(files.map(|e| hz(&e.1)));
        })?;
        let b = &back.session;
        assert_eq!(b.chosen, own);
        same(&s, b);
        let one = |r: &u32| *r == own.hz();
        assert!(rates.iter().filter(|r| one(r)).count() == 1 || own == Rate::FILE, "{rates:?}");
        assert!(rates.iter().all(|r| one(r) || *r == RATE), "{rates:?}");
        // What notes play is worked out anew.
        let sound = |t: &&Track| t.lane.sequence.is_none();
        for (x, y) in s.tracks.iter().filter(sound).zip(b.tracks.iter().filter(sound)) {
            let all = |t: &Track| -> Result<Vec<f32>> {
                let mut out = vec![0.; own.long(t.media.frames) as usize * 2];
                t.media.reader_at(own)?.read(0, &mut out)?;
                Ok(out)
            };
            assert!(x.media.frames != y.media.frames || all(x)? == all(y)?, "{}", x.lane.name);
        }
        let last = b.tracks.last().context("no tracks")?;
        // As far as the timeline has whole frames for it.
        let n = (own.long(last.media.frames) as usize).min(40_001);
        let mut got = vec![0.; n * 2];
        last.media.reader_at(own)?.read(0, &mut got)?;
        assert!((0..n * 2).all(|i| got[i] == tone(i as u32 / 2)), "{}", own.name());
    }
    Ok(())
}

#[test]
fn everything_only_trackcraft_knows_returns_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = richest()?;
    let back = round(&s, dir.path(), |_| {})?;
    assert_eq!(back.title, "A song");
    same(&s, &back.session);
    let report = back.report.to_string();
    let line = "Kept: Modulators, which only TrackCraft can store: ";
    assert!(report.contains(line), "{report}");
    let sound = part(&s)?;
    assert!(part(&back.session)? == sound);
    // And as a folder.
    let path = dir.path().join("folder");
    super::super::write_folder(&s, "A song", &path, &Progress::default())?;
    let back = super::super::open(&path, &Progress::default())?;
    same(&s, &back.session);
    assert!(part(&back.session)? == sound);
    let about = std::fs::read_to_string(path.join("About this project.txt"))?;
    for line in [
        "\nMarkers\n  0:00.000  Intro\n",
        "\n  Band & <friends> (folder)\n    Bass (audio",
        "\n    Keys (folder)\n      Chords (audio",
        "By: Someone",
    ] {
        assert!(about.contains(line), "{line:?} in {about}");
    }
    Ok(())
}
/// A plug-in that nobody has approved here, with everything a project can say
/// about one.
fn hosted(name: &str, instrument: bool, state: &[u8]) -> Result<plugins::Plugin> {
    let param = |id: u32| plugins::Param {
        id,
        name: format!("Knob {id}"),
        max: 10.,
        steps: id % 3,
        base: 1.,
        value: 1. + id as f64,
        bypass: id == 1,
        group: "Tone".into(),
        ..Default::default()
    };
    let home = std::env::var_os("HOME").map_or("/opt".into(), PathBuf::from);
    let mut p = plugins::Plugin::received(
        home.join(format!("plug-ins/{name}.clap")),
        format!("com.example.{name}"),
        name.into(),
        (1..5).map(param).collect(),
        state,
        instrument,
    )?;
    p.note(plugins::Opened {
        latency: 64,
        side: !instrument,
        instrument,
        hears: true,
        sends: true,
        outs: vec![plugins::Output {
            name: "Drums".into(),
            channels: 2,
        }],
        ..Default::default()
    });
    p.window = Some((40, 50));
    p.scale = Some(150);
    p.ring = 7;
    p.renew();
    Ok(p)
}
/// Plug-ins ahead of an instrument, as one, among the devices of tracks, inside
/// of splits, on a bus and on the whole mix, with side-chains, outputs on other
/// tracks, controllers, curves, modulators and long states.
fn with_plugins() -> Result<Session> {
    use crate::{
        audio::modulation::{all_mut, assign, Home, Kind as Mover, Modulator},
        session::hosted::{Feed, Player},
    };
    let mut s = rich()?;
    let keys = (0..s.tracks.len()).find(|&i| {
        let l = &s.tracks[i].lane;
        s.tracks[i].takes_notes() && l.plugin.is_none() && l.midi.output.is_none()
    });
    let keys = keys.context("no notes")?;
    let kick = routing::track_key(&mut s, 0)?;
    let main = s.routing.whole_mix()?;
    let long: Vec<u8> = (0..400_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let l = &mut s.tracks[keys].lane;
    for (n, on) in [(1, true), (2, false)] {
        let plugin = hosted(&format!("Player {n}"), true, &[n])?;
        l.players.push(Player {
            plugin,
            on,
            off: false,
        });
    }
    let mut synth = hosted("Synth", true, &[9; 40])?;
    synth.controls = vec![(1, 12), (129, 64)];
    synth.stack = 3;
    l.plugin = Some(synth);
    l.bypass = false;
    let routing::Key::Track(from) = routing::track_key(&mut s, keys)? else {
        unreachable!()
    };
    s.tracks[0].lane.feed = Some(Feed { from, out: 0 });
    let listens = |p: &mut plugins::Plugin, key| {
        p.key = Some(plugins::Tap {
            key,
            pre: true,
            first: false,
        })
    };
    let sound = &mut s.tracks[1].lane.sound;
    sound.enabled = true;
    let mut far = hosted("Squeeze", false, &long)?;
    listens(&mut far, kick);
    let at = sound.insert(None, sound::Module::host(far))?;
    let module = sound.module(at).context("gone")?.id;
    let split = sound.insert(Some(at), sound::Module::new(sound::Kind::Split))?;
    sound.nest(
        split,
        0,
        sound::Module::host(hosted("Inside", false, &[4])?),
    )?;
    let b = s.routing.index(main).context("no bus")?;
    let mut last = sound::Module::host(hosted("Glue", false, &[5; 9])?);
    last.on = false;
    s.routing.buses[b].effects.insert(None, last)?;
    let line = || {
        vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(9_000, 0.7, Shape::Linear),
        ]
    };
    let (one, two) = (Owner::Track(keys), Owner::Track(1));
    automation::store(&mut s, one, &Param::Player { at: 1, id: 3 }, line())?;
    automation::store(&mut s, one, &Param::Control(1), line())?;
    let id = "com.example.Synth".to_string();
    automation::store(&mut s, one, &Param::Plugin { plugin: id, id: 4 }, line())?;
    automation::store(&mut s, two, &Param::Hosted { module, id: 2 }, line())?;
    for (owner, home, to) in [
        (two, Home::Module(module), Param::Hosted { module, id: 4 }),
        (one, Home::Player(0), Param::Player { at: 0, id: 2 }),
    ] {
        let m = Modulator::new(Mover::Lfo, home);
        let id = all_mut(&mut s, owner).context("no place")?.add(m)?;
        assign(&mut s, owner, id, 0, &to, 0.3)?;
    }
    super::super::song::check(&s)?;
    Ok(s)
}
#[test]
fn plugins_anywhere_return_with_all_they_have_and_wait_to_be_approved() -> Result<()> {
    let dir = tempfile::tempdir()?;
    plugins::use_config(dir.path());
    let mut s = with_plugins()?;
    // Nobody approved any of them here, so those that were on are off, and
    // the project remembers which.
    let mut held = s.clone();
    let names = held.hold_plugins();
    let on = |s: &Session| s.seats().iter().filter(|x| x.1).count();
    assert_eq!((names.len(), on(&held)), (4, 0));
    let back = round(&s, dir.path(), |all| {
        // The file does not say where anybody's own folder is.
        let home = std::env::var("HOME").unwrap_or("/nobody".into());
        let says = |d: &[u8]| d.windows(home.len()).any(|w| w == home.as_bytes());
        assert!(home.len() < 5 || all.iter().all(|e| !says(&e.1)));
    })?;
    same(&held, &back.session);
    for name in ["Inside", "Squeeze", "Player 1", "Synth"] {
        let line = super::super::song::waits(name);
        assert!(back.report.to_string().contains(name), "{line}");
    }
    let folder = dir.path().join("folder");
    super::super::write_folder(&s, "A song", &folder, &Progress::default())?;
    assert!(folder.join("plug-ins/0001.state").is_file());
    same(
        &held,
        &super::super::open(&folder, &Progress::default())?.session,
    );
    // Its state must be the one that was exported.
    std::fs::write(folder.join("plug-ins/0001.state"), [1, 2, 3])?;
    assert!(super::super::open(&folder, &Progress::default()).is_err());
    // Once approved, one goes on again with what it had.
    let seats: Vec<_> = held.seats().iter().map(|x| (x.0, x.2.held)).collect();
    for (seat, was) in seats {
        if was {
            held.power_plugin(seat, true)?;
        }
    }
    same(&s, &held);
    // In a file that lost what TrackCraft added, no plug-in listens to a track
    // that only has the right number.
    s.hold_plugins();
    let back = round(&s, dir.path(), |all| all.retain(|e| e.0 != EXTRA))?;
    let seats = back.session.seats();
    assert!(seats.len() > 4 && seats.iter().all(|x| x.2.key.is_none()));
    Ok(())
}
/// Songs that together have every device, module, note effect, modulator, way of
/// the sampler and drum voice, with takes, knobs of the project, a key that
/// changes and hosted plug-ins, through a DAWproject file and a folder.
#[test]
fn songs_with_everything_in_them_return_exactly() -> Result<()> {
    use crate::audio::graph_tests::union::{whole, SONGS};
    let dir = crate::audio::plugins::tests::setup();
    let (mut comps, mut knobs) = (0, 0);
    let counts = |s: &Session| {
        let clips = s.tracks.iter().flat_map(|t| &t.lane.clips);
        let comps = clips.filter(|c| c.takes.is_some()).count();
        (comps, s.globals.curves.len())
    };
    // Without optimization there is time for one, which has to have both. Which
    // songs do is chance, so look on until there is one.
    let count = if cfg!(debug_assertions) { 60 } else { SONGS };
    for n in 0..count {
        // Other programs know one curve for a setting, without random ranges.
        let s = write::plainly(&whole(n)?, &mut Report::default());
        let (some, moved) = counts(&s);
        if cfg!(debug_assertions) && (comps > 0 || some == 0 || moved == 0) {
            continue;
        }
        comps += some;
        knobs += moved;
        assert!(!s.tonal.is_default());
        let back = round(&s, dir.path(), |_| {}).with_context(|| format!("song {n}"))?;
        // A file from elsewhere starts no plug-in before someone says yes.
        let mut held = s.clone();
        held.hold_plugins();
        let approved = back.session.seats().iter().any(|x| x.1);
        let was = if approved { &s } else { &held };
        same(was, &back.session);
        let sound = part(was)?;
        assert!(part(&back.session)? == sound, "song {n}");
        let folder = dir.path().join(format!("folder {n}"));
        super::super::write_folder(&s, "x", &folder, &Progress::default())?;
        let back = super::super::open(&folder, &Progress::default())?.session;
        same(was, &back);
        assert!(part(&back)? == sound, "song {n} as a folder");
    }
    assert!(comps > 0 && knobs > 0, "{comps} {knobs}");
    Ok(())
}
/// Clips with content of their own in the arrangement and in slots, on tracks
/// with containers, lanes, curves that reach into them, sides of the
/// crossfader, parts that are deactivated and a tempo map.
#[test]
fn songs_of_clips_with_everything_beside_them_return_exactly() -> Result<()> {
    use crate::audio::clip_tests::joint::joined;
    let dir = tempfile::tempdir()?;
    let (mut lanes, mut linked) = (0, 0);
    for seed in 161..=if cfg!(debug_assertions) { 161 } else { 170 } {
        let s = joined(seed)?;
        for (i, t) in s.tracks.iter().enumerate() {
            lanes += s.shelf(Owner::Track(i)).rows.len();
            linked += t.lane.all_clips().filter(|c| c.linked()).count();
        }
        let sound = part(&s)?;
        let folder = dir.path().join(format!("folder {seed}"));
        super::super::write_folder(&s, "x", &folder, &Progress::default())?;
        let file = round(&s, dir.path(), |_| {}).with_context(|| format!("song {seed}"))?;
        let other = super::super::open(&folder, &Progress::default())?;
        for back in [file.session, other.session] {
            same(&s, &back);
            for i in 0..s.tracks.len() {
                let of = Owner::Track(i);
                assert!(s.shelf(of) == back.shelf(of), "song {seed}, track {i}");
            }
            assert!(part(&back)? == sound, "song {seed}");
        }
    }
    assert!(lanes > 0 && linked > 0, "{lanes} {linked}");
    Ok(())
}
/// Another program may leave out what TrackCraft added to the file. Modulators
/// are still there, but no route leads to a bus that only looks right.
#[test]
fn modulators_outlast_other_programs_without_naming_wrong_buses() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = richest()?;
    s.tracks.truncate(7);
    s.folders.clear();
    s.tracks.iter_mut().for_each(|t| t.lane.folder = 0);
    let back = round(&s, dir.path(), |all| all.retain(|e| e.0 != EXTRA))?;
    let kept: Vec<_> = back
        .session
        .tracks
        .iter()
        .map(|t| &t.lane.modulation)
        .collect();
    let was = &s.tracks[0].lane.modulation;
    assert!(was.sends().next().is_some());
    let now = kept
        .iter()
        .find(|m| !m.list.is_empty())
        .context("none left")?;
    assert_eq!(now.list.len(), was.list.len());
    assert!(now.sends().next().is_none() && now.list.iter().all(|m| m.key == 0));
    let report = back.report.to_string();
    assert!(report.contains("whose other end is not known"), "{report}");
    Ok(())
}
/// Projects of every earlier stage of the program, through a DAWproject file
/// and through a folder.
#[test]
fn projects_of_every_stage_return_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, file) in crate::audio::stage_tests::files()? {
        let path = dir.path().join(name).with_extension("tcs");
        std::fs::write(&path, file)?;
        let s = Session::open(&path)?;
        // Curves over others are exchanged as what they come to, see `layers`.
        let s = s.flattened().unwrap_or(s);
        let back = round(&s, dir.path(), |_| {}).context(name)?.session;
        same(&s, &back);
        let sound = part(&s)?;
        // The stand-in for the rendered notes of these is not what they sound
        // like, and a DAWproject file has the notes alone.
        let printed = ["exchange", "takes", "line-main", "guests", "parameters", "acts", "layers"];
        let printed = printed.contains(&name);
        if name == "parts" {
            // That is so for the track whose plug-in is off, and for no other.
            let without = |s: &Session| {
                let mut s = s.clone();
                s.tracks[5].lane.mute = true;
                part(&s)
            };
            assert!(without(&back)? == without(&s)?, "{name}");
        } else {
            assert!(printed || part(&back)? == sound, "{name}");
        }
        // Everything else in them is heard as it was.
        let rest = |s: &Session| {
            let mut s = s.clone();
            let notes = s.tracks.iter_mut().filter(|t| t.sequence().is_ok());
            notes.for_each(|t| t.lane.mute = true);
            part(&s)
        };
        assert!(rest(&back)? == rest(&s)?, "{name} without its notes");
        let folder = dir.path().join(name);
        super::super::write_folder(&s, "x", &folder, &Progress::default())?;
        let back = super::super::open(&folder, &Progress::default())?.session;
        same(&s, &back);
        assert!(part(&back)? == sound, "{name}");
    }
    Ok(())
}

#[test]
fn the_format_alone_carries_the_music() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = rich()?;
    // As if another program had read and written the file.
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let b = &back.session;
    assert_eq!((b.bpm, &b.markers), (s.bpm, &s.markers));
    let find = |name: &str| {
        let t = b.tracks.iter().find(|t| t.lane.name == name);
        t.with_context(|| format!("{name} is missing"))
    };
    // Notes of other programs come in clips of their own.
    let mut own = s.clone();
    own.use_phrases_everywhere()?;
    for t in &own.tracks {
        let (x, y) = (&t.lane, &find(&t.lane.name)?.lane);
        assert_eq!(x.volume, y.volume, "{}", x.name);
        assert!((x.pan - y.pan).abs() < 1e-9);
        assert_eq!((x.mute, x.solo), (y.mute, y.solo));
        assert_eq!(x.clips.len(), y.clips.len());
        for (c, d) in x.clips.iter().zip(&y.clips) {
            assert_eq!(
                (c.start, c.len, c.silent),
                (d.start, d.len, d.silent),
                "{}",
                x.name
            );
            assert_eq!(
                (&c.cue().name, c.cue().color),
                (&d.cue().name, d.cue().color)
            );
            let shown = |f: Option<(u64, u64)>| f.map_or(0, |f| f.1 - f.0);
            assert_eq!(shown(c.fade_in), shown(d.fade_in));
            assert_eq!(shown(c.fade_out), shown(d.fade_out));
            assert_eq!(c.level.pan, d.level.pan);
            assert_eq!(c.curves.len(), d.curves.len());
            if c.elastic.as_ref().is_none_or(|w| w.reversed()) {
                assert_eq!(c.offset, d.offset);
            }
        }
        // Automation gives every insert a number.
        let plain = |l: &Lane| -> Vec<Device> {
            let chain = l.chain.iter().cloned();
            chain.map(|d| Device { id: 0, ..d }).collect()
        };
        assert_eq!(plain(x), plain(y));
        assert_eq!((&x.sound, &x.modular), (&y.sound, &y.modular));
        assert_eq!((x.fx, x.cutoff, x.send), (y.fx, y.cutoff, y.send));
        assert_eq!(
            (x.depth, x.period, x.voice, x.swing),
            (y.depth, y.period, y.voice, y.swing)
        );
        assert_eq!(
            (&x.notes, x.plugin.is_some()),
            (&y.notes, y.plugin.is_some())
        );
        if let Some(q) = &x.sequence {
            let mut q = q.clone();
            // Only the conditions of notes, and those that never play, are
            // unknown to the format.
            q.notes.retain(|n| !n.ops.mute);
            q.notes.iter_mut().for_each(|n| n.ops = Default::default());
            let read = y.sequence.as_ref().context("no notes")?;
            assert!(read.sounds_like(&q) && read.fx == q.fx);
            assert_eq!(read.notes, q.notes, "{}", x.name);
            let all = y.clips.iter().filter(|c| !c.is_blank());
            assert!(all.clone().count() > 0 && all.clone().all(|c| c.notes.is_some()));
        }
        // Bent curves arrive as short straight pieces.
        for c in x.curves.iter().filter(|c| c.param != Param::Gain) {
            let d = y.curves.iter().find(|d| d.param == c.param);
            let d = d.with_context(|| format!("no {:?}", c.param))?;
            for at in (0..60_000).step_by(997) {
                let value = |c: &Curve| automation::value(&c.points, at).unwrap();
                let (a, b) = (value(c), value(d));
                match c.param {
                    Param::Mute => assert_eq!(a >= 0.5, b >= 0.5, "{at}"),
                    _ => assert!((a - b).abs() < 0.01, "{:?} at {at}", c.param),
                }
            }
        }
    }
    let warp = |t: &Track, i: usize| -> Result<Warp> { Warp::of(&t.lane.clips[i]) };
    let (x, y) = (&s.tracks[1], find("Bass")?);
    for i in [0, 1] {
        let (a, b) = (warp(x, i)?, warp(y, i)?);
        assert_eq!((a.anchors(), a.cents()), (b.anchors(), b.cents()));
        assert_eq!(a.style().mode, b.style().mode);
    }
    // Rendered again from the original, and the same.
    let c = &x.lane.clips[0];
    let d = &y.lane.clips[0];
    assert!(x.media.samples(c.offset, c.len)? == y.media.samples(d.offset, d.len)?);

    let bus = |name: &str| b.routing.buses.iter().find(|b| b.name == name).unwrap();
    assert_eq!(bus("Drums").output, Output::Bus(bus("All").id));
    assert_eq!((bus("Drums").gain, bus("Drums").curves.len()), (0.8, 1));
    assert_eq!(bus("Room").effects, s.routing.buses[2].effects);
    let kick = &find("Kick & <Snare> \"1\"")?.lane.routing;
    assert_eq!(kick.output, Output::Bus(bus("Drums").id));
    let room = bus("Room").id;
    let send = routing::Send {
        bus: room,
        level: 0.35,
        pre: false,
    };
    assert_eq!(kick.sends, [send]);
    // Numbered groups are buses to everyone else.
    assert_eq!(bus("Group 2").gain, 0.55);
    // Folders are what is nested, and mix groups are not.
    let folder = |name: &str| b.folders.iter().find(|f| f.name == name);
    let band = folder("Band & <friends>").context("no folder")?;
    let keys = folder("Keys").context("no folder")?;
    assert_eq!((b.folders.len(), band.parent), (3, 0));
    assert_eq!((keys.parent, keys.bus, band.look.color), (band.id, 0, 5));
    let own = b.routing.bus(band.bus).context("no bus")?;
    assert_eq!((own.name.as_str(), own.gain), ("Band & <friends>", 0.77));
    for (name, id) in [("Bass", band.id), ("Chords", keys.id), ("Kit", 0)] {
        assert_eq!(find(name)?.lane.folder, id, "{name}");
    }
    for name in ["Bass", "Chords"] {
        assert_eq!(find(name)?.lane.routing.output, Output::Bus(band.bus));
    }
    let hue = find("Kick & <Snare> \"1\"")?.lane.look.color;
    assert_eq!(super::super::hue_rgb(hue, 0), super::super::hue_rgb(9, 0));
    assert_eq!(b.cues, s.cues);
    assert_eq!(b.info, s.info);
    let slot = find("FM")?.lane.slot(1).context("no slot")?;
    let cue = slot.cue();
    assert_eq!((cue.loop_len, cue.name.as_str()), (40_000, "Loop"));
    assert_eq!(b.launcher.scenes[1].name, "Verse");
    let p = find("Hi-hat")?.lane.plugin.as_ref().unwrap();
    let old = s.tracks[3].lane.plugin.as_ref().unwrap();
    assert_eq!((p.id(), p.state()), (old.id(), old.state()));
    let (p, old) = (&p.params()[0], &old.params()[0]);
    assert_eq!((p.id, &p.name, p.value), (old.id, &old.name, old.value));
    assert_eq!((p.min, p.max), (old.min, old.max));
    assert_ne!(p.base, p.value);
    Ok(())
}

#[test]
fn simple_projects_sound_the_same_without_our_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = Session::demo()?;
    s.tracks[1].lane.clips[0].len = 96_000;
    s.elastic(1, 0, Edit::Fit(4.5))?;
    s.tracks[2].lane.chain = vec![Device::new(Fx::Delay)];
    let mut q = Sequence::new(120, 2);
    q.notes = vec![note(0, 48, 700, 31), note(1_930, 60, 90, 127)];
    let mut t = sequence_track("Notes".into(), q, Voice::Square, 0, &[])?;
    let mut c = t.lane.clips[0].clone();
    c.start = c.len;
    t.lane.clips.push(c);
    t.lane.curves = vec![Curve {
        param: Param::Volume,
        label: String::new(),
        points: vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(90_001, 0.7, Shape::Hold),
            Point::new(150_000, 0.4, Shape::Linear),
        ],
    }];
    s.tracks.push(t);
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let (a, b) = (
        heard(&s, dir.path(), "a.wav")?,
        heard(&back.session, dir.path(), "b.wav")?,
    );
    assert_eq!(a.len(), b.len());
    let far = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f32::max);
    assert!(far < 1e-6, "{far}");
    Ok(())
}

/// The way another program structures its files: clips of audio hold clips of
/// audio events, clips loop, and the tempo has a fraction.
const OTHER: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Project version="1.0">
  <Application name="Another Studio" version="5.0"/>
  <Transport>
    <Tempo max="666.0" min="20.0" unit="bpm" value="149.6" id="id0" name="Tempo"/>
    <TimeSignature denominator="8" numerator="6" id="id1"/>
  </Transport>
  <Structure>
    <Track contentType="tracks" id="g" name="Band" color="#a2eabf">
      <Channel role="submix" id="gc" destination="mc"><Volume id="gv" unit="decibel" value="-6.020599913279624"/></Channel>
      <Track contentType="notes" loaded="true" id="id2" name="Lead">
        <Channel audioChannels="2" destination="gc" role="regular" solo="false" id="id3">
          <Devices>
            <Vst3Plugin deviceID="01234567-89ab-cdef-0123-456789abcdef" deviceName="Nice Synth" deviceRole="instrument" id="id7">
              <Parameters><RealParameter id="cut" name="Cutoff" parameterID="7" unit="normalized" min="0" max="1" value="0.25"/></Parameters>
              <Enabled value="true" id="id8"/>
            </Vst3Plugin>
            <Compressor deviceName="Comp" deviceRole="audioFX" id="co">
              <Attack id="at" unit="seconds" value="0.02"/><Ratio id="ra" unit="percent" value="75"/>
              <Threshold id="th" unit="decibel" value="-30"/>
            </Compressor>
          </Devices>
          <Mute value="false" id="id6"/>
          <Pan max="1.0" min="0.0" unit="normalized" value="0.75" id="id5"/>
          <Sends><Send destination="fc" type="post" id="s1"><Volume id="sv" unit="linear" value="0.5"/></Send></Sends>
          <Volume max="2.0" min="0.0" unit="linear" value="0.659140" id="id4"/>
        </Channel>
      </Track>
    </Track>
    <Track contentType="audio" loaded="true" id="id9" name="Drumloop">
      <Channel audioChannels="2" destination="mc" role="regular" id="id10"/>
    </Track>
    <Track contentType="audio" id="fx" name="Verb"><Channel role="effect" id="fc" destination="mc"/></Track>
    <Track contentType="audio notes" id="id14" name="Master">
      <Channel audioChannels="2" role="master" id="mc"><Volume unit="linear" value="0.9" id="id16"/></Channel>
    </Track>
  </Structure>
  <Arrangement id="id19">
    <Lanes timeUnit="beats" id="id20">
      <Lanes track="id2" id="id21">
        <Clips id="id22">
          <Clip time="3.0" duration="7.0" playStart="1.0" loopStart="0.0" loopEnd="4.0" name="Riff" color="#e08a4a">
            <Notes id="id23">
              <Note time="0.000000" duration="0.250000" channel="0" key="65" vel="0.787402" rel="0.787402"/>
              <Note time="1.500000" duration="2.500000" channel="0" key="53" vel="0.787402">
                <Points unit="semitones"><Target expression="transpose"/><RealPoint time="0" value="0"/><RealPoint time="2.5" value="3" interpolation="linear"/></Points>
              </Note>
            </Notes>
          </Clip>
          <Clip time="12.0" duration="4.0" reference="id23"/>
        </Clips>
        <Points unit="linear" id="a1"><Target parameter="id4"/><RealPoint time="0" value="1.0" interpolation="linear"/><RealPoint time="4" value="0.5"/></Points>
        <Points unit="normalized" id="a2"><Target parameter="cut"/><RealPoint time="0" value="0.5"/></Points>
        <Points unit="decibel" id="a3"><Target parameter="th"/><RealPoint time="0" value="-60"/><RealPoint time="1" value="0"/></Points>
        <Points unit="linear" id="a4"><Target parameter="sv"/><RealPoint time="0" value="1"/></Points>
        <Points unit="normalized"><Target expression="channelController" controller="1"/><RealPoint time="0" value="1"/></Points>
      </Lanes>
      <Lanes track="id9" id="id24">
        <Clips id="id25">
          <Clip time="0.0" duration="24.0" playStart="0.0" loopStart="0.0" loopEnd="8.0" fadeTimeUnit="beats" fadeInTime="1.0" fadeOutTime="0.5" name="Loop">
            <Clips id="id26">
              <Clip time="0.0" duration="4.0" contentTimeUnit="beats" playStart="0.0">
                <Warps contentTimeUnit="seconds" timeUnit="beats" id="id28">
                  <Audio algorithm="stretch" channels="2" duration="16" sampleRate="48000" id="id27"><File path="audio/Drum loop.wav"/></Audio>
                  <Warp time="0.0" contentTime="0.0"/><Warp time="8.0" contentTime="4"/>
                </Warps>
              </Clip>
              <Clip time="5.0" duration="3.0" contentTimeUnit="beats" playStart="1.0">
                <Warps contentTimeUnit="seconds" timeUnit="beats" id="id29">
                  <Audio algorithm="stretch" channels="2" duration="16" sampleRate="48000" id="id30"><File path="audio/Drum loop.wav"/></Audio>
                  <Warp time="0.0" contentTime="0.0"/><Warp time="8.0" contentTime="4"/>
                </Warps>
              </Clip>
            </Clips>
          </Clip>
          <Clip time="30" duration="2" name="Gone"><Audio channels="1" duration="1" sampleRate="44100"><File path="/somewhere/secret.wav" external="true"/></Audio></Clip>
          <Clip time="32" duration="2" name="Also gone"><Audio channels="1" duration="1" sampleRate="44100"><File path="../../etc/passwd"/></Audio></Clip>
        </Clips>
      </Lanes>
    </Lanes>
    <Markers id="mk"><Marker time="0" name="Intro"/><Marker time="12" name="Verse"/></Markers>
    <TempoAutomation unit="bpm"><Target parameter="id0"/><RealPoint time="0" value="149.6"/><RealPoint time="24" value="75"/></TempoAutomation>
  </Arrangement>
  <Scenes><Scene id="sc" name="One"><Lanes id="sl"><ClipSlot track="id2" hasStop="true"><Clip time="0" duration="2" playStart="0" loopStart="0" loopEnd="2"><Notes><Note time="1" duration="1" channel="0" key="70" vel="1"/></Notes></Clip></ClipSlot></Lanes></Scene></Scenes>
</Project>"##;

#[test]
fn projects_of_other_programs_are_mapped() -> Result<()> {
    let loops = Session::demo()?;
    let (_dir, path) = file(OTHER, &[("audio/Drum loop.wav", &loops)])?;
    let Imported {
        session: s,
        title,
        report,
        ..
    } = super::super::open(&path, &Progress::default())?;
    let time = (s.bpm, s.meter, s.tempo.under);
    assert_eq!((title.as_str(), time), ("Song", (149.6.into(), 6, 8)));
    // Everything is where the file says, to the frame. Markers are markers, and
    // no longer stand for sections.
    let exact = 48_000. * 60. / 149.6;
    let beats = |n: f64| (n * exact).round() as u64;
    let marks: Vec<_> = s.sections().iter().map(|m| (m.frame, m.bpm)).collect();
    assert_eq!(marks, [(0, 149.6.into()), (beats(24.), 75.into())]);
    let whole = |x: u64| (x as f64 / exact).round() as u64;
    let near = |a: u64, b: f64| a.abs_diff(beats(b)) <= 1;
    let cues: Vec<_> = s.cues.iter().map(|f| (f.frame, f.name.as_str())).collect();
    assert_eq!(cues, [(0, "Intro"), (beats(12.), "Verse")]);
    let f = &s.folders[0];
    assert_eq!((s.folders.len(), f.name.as_str()), (1, "Band"));
    assert_eq!(
        (f.bus, s.tracks[0].lane.folder),
        (s.routing.buses[0].id, f.id)
    );
    assert_eq!(s.tracks[1].lane.folder, 0);
    let names: Vec<_> = s.tracks.iter().map(|t| t.lane.name.as_str()).collect();
    assert_eq!(names, ["Lead", "Drumloop"]);
    let band = &s.routing.buses[0];
    assert!(band.name == "Band" && (band.gain - 0.5).abs() < 1e-6);
    assert_eq!(s.master, 0.9);
    let l = &s.tracks[0].lane;
    assert_eq!(
        (l.volume, l.pan, l.routing.output),
        (0.65914, 0.5, Output::Bus(band.id))
    );
    assert_eq!(
        (l.routing.sends[0].bus, l.routing.sends[0].level),
        (s.routing.buses[1].id, 0.5)
    );
    // Seven beats of a loop of four that begins on its second, as one clip.
    let clips: Vec<_> = l
        .clips
        .iter()
        .inspect(|c| assert!(near(c.start, whole(c.start) as f64)))
        .map(|c| (whole(c.start), whole(c.len)))
        .collect();
    assert_eq!(clips, [(3, 7), (12, 4)]);
    let turn = l.clips[0].repeat().context("no loop")?;
    assert_eq!((turn.from, turn.len), (0, BAR));
    assert!(near(l.clips[0].offset - l.clips[1].offset, 1.));
    let laid: Vec<_> = s.tracks[0].laid().iter().map(|c| whole(c.start)).collect();
    assert_eq!(laid, [3, 6, 12]);
    assert_eq!(
        (l.clips[0].cue().name.as_str(), l.clips[0].cue().color),
        ("Riff", 1)
    );
    let seq = l.sequence.as_ref().context("no notes")?;
    let first: Vec<_> = seq.notes[..2]
        .iter()
        .map(|n| (n.tick, n.key, n.len, n.velocity))
        .collect();
    assert_eq!(first, [(0, 65, 120, 100), (720, 53, 1200, 100)]);
    assert_eq!(seq.notes[1].expression.slide, 300);
    // A plug-in that is not here waits with its settings and runs nothing.
    let p = l.plugin.as_ref().context("no plug-in")?;
    assert!(l.bypass && p.instrument() && !p.approved());
    assert_eq!(p.id(), "0123456789ABCDEF0123456789ABCDEF");
    let m = l.sound.module(0).context("no compressor")?;
    assert_eq!(m.kind, sound::Kind::Compressor);
    assert!((m.params[1] + 30.).abs() < 1e-3 && (m.params[2] - 4.).abs() < 1e-3);
    assert!((m.params[3] - 20.).abs() < 1e-2);
    let has = |p: Param| l.curves.iter().find(|c| c.param == p).cloned();
    let volume = has(Param::Volume).context("no volume")?;
    assert_eq!(volume.points[0], Point::new(0, 0.5, Shape::Linear));
    assert_eq!(volume.points[1], Point::new(beats(4.), 0.25, Shape::Hold));
    let level = has(Param::Module {
        module: m.id,
        kind: m.kind,
        param: 1,
    })
    .context("none")?;
    assert_eq!((level.points[0].value, level.points[1].value), (0., 1.));
    assert!(has(Param::Send(s.routing.buses[1].id)).is_some());
    assert!(has(Param::Plugin {
        plugin: p.id().into(),
        id: 7
    })
    .is_some());
    let slot = l.slot(0).context("no slot")?;
    assert_eq!((slot.len, slot.cue().looped), (beats(2.), true));
    assert_eq!(s.scene(0).name, "One");
    // Three rounds of two events in one clip, each half a second for a beat.
    let l = &s.tracks[1].lane;
    assert_eq!(l.clips.len(), 1);
    let c = &l.clips[0];
    let turn = c.reel.as_ref().and_then(|r| r.repeat).context("no loop")?;
    assert!((turn.frames() - 8. * exact).abs() < 0.01);
    let laid = s.tracks[1].laid();
    let clips: Vec<_> = laid
        .iter()
        .inspect(|c| assert!(near(c.start, whole(c.start) as f64)))
        // Rounds are not whole frames, so now and then one is held.
        .filter(|c| c.len > 1)
        .map(|c| (whole(c.start), whole(c.len)))
        .collect();
    assert_eq!(clips, [(0, 4), (5, 3), (8, 4), (13, 3), (16, 4), (21, 3)]);
    assert!(c.fade_in.is_some_and(|f| near(f.1 - f.0, 1.)));
    assert!(c.fade_out.is_some_and(|f| near(f.1 - f.0, 0.5)));
    let events = c.events().context("no events")?;
    assert!(events.iter().all(|c| c.fade_in.is_none()));
    let w = Warp::of(&events[1])?;
    assert_eq!(w.anchors(), [(24_000, 0), (96_000, beats(3.))]);
    assert_eq!(w.beats(), Some(3.));
    // What was left out is said.
    let text = report.to_string();
    for word in [
        "secret.wav",
        "passwd",
        "Nice Synth",
        "2 markers",
        "channelController",
    ] {
        assert!(text.contains(word), "{word} in {text}");
    }
    // Tempo and meter need no words, since nothing about them was changed.
    let changed = text
        .lines()
        .filter(|l| !l.starts_with("Kept"))
        .collect::<String>();
    assert!(
        !changed.contains("BPM") && !changed.contains("6/8"),
        "{text}"
    );
    assert!(report.count(super::super::Fate::Dropped) >= 3);
    Ok(())
}

/// Folders with and without a channel, a mix group beside its tracks, markers
/// in seconds, and notes that move in every way the format knows.
#[test]
fn folders_groups_and_moving_notes_of_other_programs() -> Result<()> {
    use expression::Lane as Move;
    let note = |lines: &str| {
        format!(
            r#"<Note time="0" duration="2" channel="3" key="60" vel="0.5"><Lanes>{lines}</Lanes></Note>"#
        )
    };
    let line = |what: &str, unit: &str, points: &[(f64, f64, &str)]| {
        let points: String = points
            .iter()
            .map(|(t, v, i)| format!(r#"<RealPoint time="{t}" value="{v}" interpolation="{i}"/>"#))
            .collect();
        format!(r#"<Points unit="{unit}"><Target expression="{what}"/>{points}</Points>"#)
    };
    let (to, hold) = ("linear", "hold");
    let moves = [
        line(
            "transpose",
            "semitones",
            &[(0., 0., to), (1., 12., to), (3., -12., to)],
        ),
        line(
            "pressure",
            "normalized",
            &[(0., 0.2, hold), (1., 0.8, hold)],
        ),
        line("timbre", "normalized", &[(0.5, 0., to), (1.5, 1., to)]),
        line(
            "gain",
            "decibel",
            &[(0., 0., to), (0.5, -6.020_599_913, to), (2., 0., to)],
        ),
        line("pan", "percent", &[(0., 25., to)]),
        line("formant", "semitones", &[(0., 1., to)]),
    ]
    .concat();
    let lifted = line("transpose", "semitones", &[(0., 7.25, to)]);
    let xml = format!(
        r##"<Project version="1.0"><Application name="Another" version="1"/>
        <Transport><Tempo unit="bpm" value="120"/></Transport>
        <Structure>
          <Track id="f" name="Plain folder" contentType="tracks" color="#d16f98">
            <Track id="g" name="Inner" contentType="tracks"><Channel id="gc" role="submix" destination="m"><Volume unit="linear" value="0.5"/></Channel>
              <Track id="a" name="A" contentType="notes"><Channel id="ac" destination="gc"/></Track>
              <Track id="b" name="B" contentType="notes"><Channel id="bc" destination="mix"/></Track>
            </Track>
            <Track id="c" name="C" contentType="notes"><Channel id="cc"/></Track>
          </Track>
          <Track id="e" name="Nothing in it" contentType="tracks"/>
          <Track id="x" name="Mix group" contentType="audio"><Channel id="mix" role="submix" destination="m"/></Track>
          <Track id="z" name="Master" contentType="audio"><Channel id="m" role="master"/></Track>
        </Structure>
        <Arrangement><Lanes timeUnit="beats">
          <Lanes track="a"><Clips><Clip time="0" duration="4"><Notes>{}</Notes></Clip></Clips></Lanes>
          <Lanes track="b"><Clips><Clip time="0" duration="4"><Notes>{}</Notes></Clip></Clips></Lanes>
          </Lanes>
          <Markers timeUnit="seconds"><Marker time="3" name="Drop"/><Marker time="3" name="Twice"/><Marker time="1.5"/></Markers>
        </Arrangement></Project>"##,
        note(&moves),
        note(&lifted)
    );
    let (_dir, path) = file(&xml, &[])?;
    let got = super::super::open(&path, &Progress::default())?;
    let s = &got.session;
    let (outer, inner) = (&s.folders[0], &s.folders[1]);
    assert_eq!(
        (outer.name.as_str(), outer.bus, outer.parent),
        ("Plain folder", 0, 0)
    );
    assert_eq!(super::super::hue_rgb(outer.look.color, 0), 0xD16F98);
    assert_eq!((inner.name.as_str(), inner.parent), ("Inner", outer.id));
    let empty = &s.folders[2];
    assert_eq!(
        (empty.name.as_str(), empty.at, s.folders.len()),
        ("Nothing in it", 3, 3)
    );
    let bus = |name: &str| s.routing.buses.iter().find(|b| b.name == name).unwrap().id;
    assert_eq!((s.routing.buses.len(), inner.bus), (2, bus("Inner")));
    let outs: Vec<_> = (s.tracks.iter())
        .map(|t| (t.lane.name.as_str(), t.lane.folder, t.lane.routing.output))
        .collect();
    let want = [
        ("A", inner.id, Output::Bus(inner.bus)),
        ("B", inner.id, Output::Bus(bus("Mix group"))),
        ("C", outer.id, Output::Master),
    ];
    assert_eq!(outs, want);
    // A track without clips has none, and says nothing about it.
    assert!(s.tracks[2].lane.is_blank());
    let cues: Vec<_> = s.cues.iter().map(|f| (f.frame, f.name.as_str())).collect();
    assert_eq!(cues, [(72_000, ""), (144_000, "Drop")]);

    let n = &s.tracks[0]
        .lane
        .sequence
        .as_ref()
        .context("no notes")?
        .notes[0];
    let at = |lane, t: f64| n.expression.at(lane, t);
    let half = f64::from(LIFE / 2) / f64::from(LIFE);
    for (lane, t, want) in [
        (Move::Pitch, 0.25, 600.),
        (Move::Pitch, 0.5, 1200.),
        // The point after the release tells the way there.
        (Move::Pitch, 1., 0.),
        (Move::Pressure, 0.4999, 200.),
        (Move::Pressure, 0.5001, 800.),
        (Move::Pressure, 1., 800.),
        (Move::Timbre, 0., -1000.),
        (Move::Timbre, half, 0.),
        (Move::Gain, 0.25, 500.),
        (Move::Gain, 1., 1000.),
        (Move::Pan, 0.7, -500.),
    ] {
        assert!(
            (at(lane, t) - want).abs() < 2.,
            "{lane:?} {} at {t}",
            at(lane, t)
        );
    }
    assert_eq!((n.key, n.velocity), (60, 64));
    // A note that is off its key all along is another key, a little sharp.
    let n = &s.tracks[1]
        .lane
        .sequence
        .as_ref()
        .context("no notes")?
        .notes[0];
    assert_eq!((n.key, n.expression.cents), (67, 25));
    let text = got.report.to_string();
    for word in ["formant", "\"Twice\"", "3 folders", "2 markers"] {
        assert!(text.contains(word), "{word} in {text}");
    }
    assert!(!text.contains("silent clip"));
    // Deeper than folders can lie in each other, and than anyone needs.
    let deep = |n: usize| {
        let open: String = (0..n)
            .map(|i| format!(r#"<Track id="f{i}" name="F{i}" contentType="tracks"><Channel id="c{i}" role="submix"/>"#))
            .collect();
        format!(
            r#"<Project version="1.0"><Structure>{open}<Track id="t" name="T" contentType="notes"><Channel id="tc"/></Track>{}</Structure>
            <Arrangement><Lanes timeUnit="beats"><Lanes track="t"><Clips><Clip time="0" duration="4"><Notes>
            <Note time="0" duration="1" channel="0" key="60"/></Notes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#,
            "</Track>".repeat(n)
        )
    };
    for n in [40, 200] {
        let (_dir, path) = file(&deep(n), &[])?;
        let got = super::super::open(&path, &Progress::default())?;
        let s = &got.session;
        assert_eq!(s.folders.len(), n.min(folders::MAX_NESTED));
        assert_eq!(s.routing.buses.len(), n);
        let last = s.routing.buses.last().unwrap();
        assert_eq!(s.tracks[0].lane.routing.output, Output::Bus(last.id));
        // Every one of 40 has a bus of its own. Of 200 some are no folders.
        let lost = got.report.count(super::super::Fate::Dropped) > 0;
        assert_eq!(lost, n > folders::MAX_NESTED);
    }
    Ok(())
}
/// More tracks and buses than such a file could bring at first.
#[test]
fn a_very_large_project_returns_whole() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = crate::audio::size_tests::vast(1_200, 300, 20)?;
    let got = round(&s, dir.path(), |_| ())?;
    let lost = got.report.count(super::super::Fate::Dropped);
    assert_eq!(lost, 0, "{}", got.report);
    same(&got.session, &s);
    Ok(())
}
/// Tracks that another program moved keep the order it gave them, wherever that
/// is needed to keep folders together.
#[test]
fn our_order_never_tears_folders() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = Session::demo()?;
    s.fold_tracks(&[0, 1], "Both")?;
    let names = |s: &Session| -> Vec<(String, u16)> {
        let all = s.tracks.iter();
        all.map(|t| (t.lane.name.clone(), t.lane.folder)).collect()
    };
    let was = names(&s);
    let back = round(&s, dir.path(), |files| {
        // Take the second track out of the folder and put it last.
        let text = String::from_utf8(files[0].1.clone()).unwrap();
        let at = text.find("name=\"Bass\"").unwrap();
        let from = text[..at].rfind("<Track").unwrap();
        let to = from + text[from..].find("</Track>").unwrap() + "</Track>".len();
        let track = text[from..to].to_string();
        let mut text = text.replacen(&track, "", 1);
        let last = text.find("name=\"Master\"").unwrap();
        let last = text[..last].rfind("<Track").unwrap();
        text.insert_str(last, &track);
        files[0].1 = text.into_bytes();
    })?;
    let now = names(&back.session);
    // It is out of the folder. Our order of tracks still fits.
    let id = was[0].1;
    assert_eq!(now[0], was[0]);
    assert_eq!(now[1], ("Bass".to_string(), 0));
    assert_eq!(back.session.folder_tracks(id), 0..1);
    Ok(())
}

#[test]
fn audio_at_its_own_speed_keeps_time_at_decimal_tempos() -> Result<()> {
    let xml = r#"<Project version="1.0"><Application name="X" version="1"/>
      <Transport><Tempo unit="bpm" value="120.5"/></Transport>
      <Structure><Track id="t" name="A" contentType="audio"><Channel id="c" role="regular"/></Track>
      <Track id="n" name="N" contentType="notes"><Channel id="d" role="regular"/></Track></Structure>
      <Arrangement><Lanes timeUnit="beats"><Lanes track="t"><Clips>
        <Clip time="8" duration="4" contentTimeUnit="seconds" playStart="0.5" fadeTimeUnit="seconds" fadeInTime="-0.1">
        <Audio channels="2" sampleRate="48000" duration="16"><File path="a.wav"/></Audio></Clip>
      </Clips></Lanes><Lanes track="n"><Clips><Clip time="16" duration="4"><Notes>
        <Note time="0" duration="1" channel="0" key="60"/></Notes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    let demo = Session::demo()?;
    let (_dir, path) = file(xml, &[("a.wav", &demo)])?;
    let got = super::super::open(&path, &Progress::default())?;
    let beat = 48_000. * 60. / 120.5;
    let c = &got.session.tracks[0].lane.clips[0];
    // A crossfade begins ahead of its clip.
    assert_eq!(c.start, (8. * beat - 4_800f64).round() as u64);
    assert_eq!(c.offset, 24_000 - 4_800);
    assert_eq!(c.fade_in, Some((19_200, 24_000)));
    assert_eq!(
        got.session.tracks[1].lane.clips[0].start,
        (16. * beat).round() as u64
    );
    assert_eq!(got.session.bpm, 120.5);
    assert_eq!(got.report.count(super::super::Fate::Approximated), 0);
    Ok(())
}

#[test]
fn tempo_ramps_stay_ramps() -> Result<()> {
    let xml = r#"<Project version="1.0"><Application name="X" version="1"/>
      <Transport><Tempo id="t" unit="bpm" value="100"/></Transport>
      <Structure><Track id="n" name="N" contentType="notes"><Channel id="d"/></Track></Structure>
      <Arrangement><Lanes timeUnit="beats"><Lanes track="n"><Clips><Clip time="0" duration="32"><Notes>
        <Note time="31" duration="1" channel="0" key="60"/></Notes></Clip></Clips></Lanes></Lanes>
      <TempoAutomation><Target parameter="t"/><RealPoint time="8" value="100" interpolation="linear"/>
      <RealPoint time="16" value="104"/></TempoAutomation></Arrangement></Project>"#;
    let (_dir, path) = file(xml, &[])?;
    let s = super::super::open(&path, &Progress::default())?.session;
    let points: Vec<_> = s.points().iter().map(|p| (p.at, p.bpm, p.ramp)).collect();
    let q = tempo::QUARTER;
    assert_eq!(
        points[points.len() - 2..],
        [(8 * q, 100.into(), true), (16 * q, 104.into(), false)]
    );
    assert_eq!(s.bpm, 100);
    // Eight beats that go from 100 to 104 take this long.
    let ramp = 48_000. * 60. * 8. / 4. * (1.04f64).ln();
    let (a, b) = (s.sections()[1], s.sections()[2]);
    assert!((b.exact - a.exact - ramp).abs() < 1e-3, "{a:?} {b:?}");
    assert_eq!(s.bpm_at((a.frame + b.frame) / 2).round(), 102);
    // The last note is still on beat 31, wherever that is now.
    let l = &s.tracks[0].lane;
    let seq = l.sequence.as_ref().unwrap();
    let clock = Clock::of(&s);
    let flow = l.clips[0].flow.as_ref().context("no flow")?;
    let at = flow.frame(seq.notes[0].tick.into()) - l.clips[0].offset;
    assert!((at as f64 - clock.frame(31.)).abs() < 60., "{at}");
    Ok(())
}

#[test]
fn damaged_and_hostile_files_are_errors() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = Session::demo()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.clips[0].len = 9_000;
    let path = dir.path().join("a.dawproject");
    let quiet = Progress::default();
    write(&s, "x", &path, &quiet, &mut Report::default())?;
    // An existing file is never replaced.
    assert!(write(&s, "x", &path, &quiet, &mut Report::default()).is_err());
    let good = std::fs::read(&path)?;
    let entries = unpack(&path)?;
    let bad = dir.path().join("b.dawproject");
    let open = |data: &[u8]| {
        std::fs::write(&bad, data).unwrap();
        super::super::open(&bad, &quiet).map(|_| ())
    };
    for cut in [0, 1, 100, good.len() / 3, good.len() - 1] {
        assert!(open(&good[..cut]).is_err());
    }
    let pack_in = |entries: &[Entry]| -> Result<Vec<u8>> {
        let p = dir.path().join("c.zip");
        pack(&p, entries)?;
        Ok(std::fs::read(p)?)
    };
    let text = String::from_utf8(entries[0].1.clone())?;
    let swap = |text: String| -> Result<Vec<u8>> {
        let mut e: Vec<Entry> = entries.clone();
        e[0].1 = text.into_bytes();
        pack_in(&e)
    };
    let root = "<Project version=\"1.0\">";
    for (from, to) in [
        (
            root,
            "<!DOCTYPE x [<!ENTITY a \"aaaa\">]><Project version=\"1.0\">",
        ),
        (root, "<Other>"),
        ("</Structure>", ""),
    ] {
        assert!(text.contains(from));
        assert!(open(&swap(text.replacen(from, to, 1))?).is_err());
    }
    // Numbers that are none, or far too large, end in an error or a report.
    let mut dice = 1u32;
    for _ in 0..150 {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let quotes: Vec<_> = text.match_indices('"').map(|q| q.0).collect();
        let at = quotes[(dice >> 8) as usize % (quotes.len() / 2) * 2];
        let end = at + 1 + text[at + 1..].find('"').unwrap();
        let odd = [
            "",
            "-1",
            "1e300",
            "nan",
            "inf",
            "99999999999",
            "id1",
            "true",
            "0",
        ];
        let mut t = text.clone();
        t.replace_range(at + 1..end, odd[(dice >> 4) as usize % odd.len()]);
        let _ = open(&swap(t)?);
    }
    // The extra settings may hold anything as well.
    let i = entries.iter().position(|e| e.0 == EXTRA).unwrap();
    let extra = String::from_utf8(entries[i].1.clone())?;
    for (from, to) in [
        ("\"offset\":0", "\"offset\":18446744073709551615"),
        ("\"len\":9000", "\"len\":0"),
        ("\"volume\":0.75", "\"volume\":99"),
        ("\"swing\":0", "\"swing\":255"),
        ("{", "[{"),
    ] {
        assert!(extra.contains(from), "{from}");
        let mut e = entries.clone();
        e[i].1 = extra.replacen(from, to, 1).into_bytes();
        if let Ok(()) = open(&pack_in(&e)?) {
            let s = super::super::open(&bad, &quiet)?.session;
            super::super::song::check(&s)?;
        }
    }
    let stop = Progress::default();
    stop.cancel();
    assert!(super::super::open(&path, &stop).is_err());
    let new = dir.path().join("never.dawproject");
    assert!(write(&s, "x", &new, &stop, &mut Report::default()).is_err());
    assert!(!new.exists());
    Ok(())
}
/// Small files that ask for an unreasonable amount of work.
#[test]
fn loops_and_tempo_cannot_explode() -> Result<()> {
    let file_of = |clips: &str, tempo: &str| {
        let xml = format!(
            r#"<Project version="1.0"><Application name="X" version="1"/>
            <Transport><Tempo id="t" unit="bpm" value="100"/></Transport>
            <Structure><Track id="n" name="N" contentType="notes"><Channel id="d"/></Track></Structure>
            <Arrangement><Lanes timeUnit="beats"><Lanes track="n"><Clips>{clips}</Clips></Lanes></Lanes>
            <TempoAutomation><Target parameter="t"/>{tempo}</TempoAutomation></Arrangement></Project>"#
        );
        file(&xml, &[])
    };
    let note = r#"<Notes><Note time="0" duration="1e-3" channel="0" key="60"/></Notes>"#;
    let tight =
        format!(r#"<Clip time="0" duration="1000" loopStart="0" loopEnd="1e-5">{note}</Clip>"#);
    let nested = format!(
        r#"<Clip time="0" duration="1000" loopStart="0" loopEnd="1e-5"><Clips>{}</Clips></Clip>"#,
        tight.repeat(40)
    );
    let ramps: String = (0..20_000)
        .map(|i| {
            format!(
                r#"<RealPoint time="{i}" value="{}" interpolation="linear"/>"#,
                60 + i % 2 * 200
            )
        })
        .collect();
    let began = std::time::Instant::now();
    for (clips, tempo) in [
        (tight.repeat(300), ""),
        (nested.repeat(30), ""),
        (tight, &ramps),
    ] {
        let (_dir, path) = file_of(&clips, tempo)?;
        let _ = super::super::open(&path, &Progress::default());
    }
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
    Ok(())
}
#[test]
fn vst_presets_keep_both_states() -> Result<()> {
    let state = [2, 0, 0, 0, 7, 8, 9];
    let made = preset::pack("0123456789ABCDEF0123456789ABCDEF", &state);
    assert_eq!(&made[8..40], b"0123456789ABCDEF0123456789ABCDEF");
    assert_eq!(preset::unpack(&made)?, state);
    for cut in 0..made.len() {
        assert!(preset::unpack(&made[..cut]).is_err());
    }
    Ok(())
}
#[test]
#[ignore = "Writes a file for checking with the published schema"]
fn write_a_sample() -> Result<()> {
    let Ok(to) = std::env::var("TRACKCRAFT_SAMPLE") else {
        eprintln!("Skipped: TRACKCRAFT_SAMPLE does not name a file");
        return Ok(());
    };
    write(
        &richest()?,
        "Sample",
        Path::new(&to),
        &Progress::default(),
        &mut Report::default(),
    )
}
/// Cues, sides of the crossfader, comments, next actions and all that is
/// deactivated.
fn remarked() -> Result<Session> {
    use follow::{Follow, Then};
    use routing::{Law, Side};
    let mut s = rich()?;
    const SAID: &str = "Größer & <lauter>\n\t\"again\"";
    for (i, t) in s.tracks.iter_mut().enumerate() {
        let l = &mut t.lane;
        l.comment = format!("{SAID} {i}");
        l.routing.cue = i % 2 == 0;
        l.routing.side = [None, Some(Side::A), Some(Side::B)][i % 3];
        l.rest.track = i == 1;
        l.rest.instrument = i == 6;
        l.rest.plugin = l.plugin.is_some();
        l.rest.patch = l.modular.enabled;
        l.chain.iter_mut().for_each(|d| d.off = i == 2);
        l.sound.modules.iter_mut().for_each(|m| m.off = true);
        l.clips[0].comment = SAID.into();
        l.clips[0].off = i == 0;
        for c in l.slots.iter_mut().flatten().flatten() {
            c.comment = "In a slot".into();
            c.set_cue(|c| {
                (c.bars, c.beats, c.chance) = (3, 2, 40);
                c.second = Some(After::Again);
                c.then(Some(After::RoundRobin));
            });
        }
    }
    let b = &mut s.routing.buses[0];
    (b.cue, b.side, b.off) = (true, Some(Side::B), true);
    b.comment = SAID.into();
    let m = &mut s.routing.master;
    (m.fade, m.law, m.cue, m.blend) = (0.2, Law::Cut, 1.5, 0.75);
    m.curves = vec![Curve {
        param: Param::Crossfade,
        label: String::new(),
        points: vec![
            Point::new(0, 0.5, Shape::Linear),
            Point::new(9_000, 1., Shape::Hold),
        ],
    }];
    s.launcher.seed = 77;
    let scene = &mut s.scenes_mut()[0];
    scene.comment = SAID.into();
    scene.follow = Some(Follow {
        then: Then::Random,
        bars: 8,
    });
    s.cues.push(range::Flag {
        frame: 700_000,
        name: "Late".into(),
        comment: SAID.into(),
        color: 4,
    });
    s.info.comments = SAID.into();
    super::super::song::check(&s)?;
    Ok(s)
}
/// Colours of one's own on everything that has one, and fixed ones beside them,
/// with and without what this program adds for itself.
#[test]
fn any_color_returns() -> Result<()> {
    use colors::own;
    let dir = tempfile::tempdir()?;
    let mut s = remarked()?;
    let (folder, _) = s.fold_tracks(&[0, 1], "Both")?;
    s.folder_mut(folder).unwrap().look.color = own(0xFEDCBA);
    for (i, c) in [own(0x123456), 7].into_iter().enumerate() {
        s.tracks[i].lane.look.color = c;
        s.tracks[i].lane.clips[0].set_cue(|q| q.color = if c == 7 { own(0) } else { 3 });
    }
    s.cues = [own(0x3FAE9F), 0, 12]
        .into_iter()
        .enumerate()
        .map(|(i, color)| range::Flag {
            frame: i as u64 * 48_000,
            name: format!("Marker {i}"),
            color,
            ..Default::default()
        })
        .collect();
    s.scenes_mut();
    let of = |s: &Session| {
        let tracks = s.tracks.iter().map(|t| t.lane.look.color);
        let clips = s.tracks.iter().map(|t| t.lane.clips[0].cue().color);
        let both = s.folders.iter().filter(|f| f.name == "Both").map(|f| f.look.color);
        let more = s.cues.iter().map(|f| f.color).chain(both);
        tracks.take(2).chain(clips.take(2)).chain(more).collect::<Vec<_>>()
    };
    let want = of(&s);
    let back = round(&s, dir.path(), |_| {})?.session;
    assert_eq!(of(&back), want);
    // As any other program writes it.
    let back = round(&s, dir.path(), |all| all.retain(|e| e.0 != EXTRA))?.session;
    assert_eq!(of(&back), want);
    Ok(())
}
/// Clips of one track in the older form play the same notes, however much of
/// the silence behind them each one shows.
#[test]
fn clips_that_show_more_and_more_of_one_tape_share_its_notes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut seq = Sequence::new(120, 4);
    for (tick, chance) in [(0, 70), (300, 100), (1_000, 40)] {
        let mut n = note(tick, 60, 200, 90);
        n.ops.chance = chance;
        seq.notes.push(n);
    }
    let bar = Sequence::new(120, 1).frames();
    let mut t = sequence_track("Bars".into(), seq, Voice::Saw, 0, &[])?;
    let one = t.lane.clips[0].clone();
    let shows = |start, bars| Clip {
        start: start * bar,
        len: bars * bar,
        ..one.clone()
    };
    for order in [[1, 2, 4], [4, 1, 2]] {
        let starts = [0, order[0], order[0] + order[1]];
        t.lane.clips = starts.into_iter().zip(order).map(|(at, n)| shows(at, n)).collect();
        let s = Session {
            tracks: vec![t.clone()],
            ..Session::default()
        };
        let back = round(&s, dir.path(), |_| {})?.session;
        same(&s, &back);
    }
    Ok(())
}
/// The same for note effects and pads, on a tempo with decimals, a ramp and
/// another meter.
#[test]
fn notes_that_are_deactivated_and_a_curve_return_exactly() -> Result<()> {
    use crate::{
        audio::instruments::{Kind as Player, Patch},
        session::{
            notefx::{Device, Kind},
            tempo::{parts, Meter, Point},
        },
    };
    let dir = tempfile::tempdir()?;
    let mut s = remarked()?;
    let mut seq = Sequence::new(120, 2);
    let mut kit = Patch::new(Player::Drums);
    (0..4).for_each(|i| kit.dress(i, 1 + i));
    kit.rest_pad(2, true);
    seq.play_with(kit);
    seq.fx.0 = vec![Device::new(Kind::Echo), Device::new(Kind::Chord)];
    seq.fx.0[1].off = true;
    let t = sequence::instrument_track("Rested kit".into(), seq, 0, vec![])?;
    s.tracks.push(t);
    let i = s.tracks.len() - 1;
    s.tracks[i].lane.comment = "Rests\nhere: Zoë 音".into();
    let point = |beat: f64, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[point(0., 119.37, true), point(3., 87.654_321, false)],
        &[meter(0., 4, 4), meter(4., 6, 8)],
    )?;
    s.refit_audio()?;
    let back = round(&s, dir.path(), |_| {})?.session;
    same(&s, &back);
    let folder = dir.path().join("folder");
    super::super::write_folder(&s, "x", &folder, &Progress::default())?;
    let again = super::super::open(&folder, &Progress::default())?.session;
    for b in [&back, &again] {
        same(&s, b);
        let q = b.tracks[i].lane.sequence.as_ref().context("no notes")?;
        assert_eq!(
            q.fx.0.iter().map(|d| d.off).collect::<Vec<_>>(),
            [false, true]
        );
        let kit = q.patch.as_ref().context("no kit")?;
        assert!(kit.pad_off(2) && !kit.pad_off(1));
        assert_eq!(b.sections(), s.sections());
    }
    Ok(())
}
#[test]
fn comments_sides_and_what_is_deactivated_return_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = remarked()?;
    let back = round(&s, dir.path(), |_| {})?.session;
    same(&s, &back);
    assert!(part(&back)? == part(&s)?);
    let folder = dir.path().join("folder");
    super::super::write_folder(&s, "x", &folder, &Progress::default())?;
    same(
        &s,
        &super::super::open(&folder, &Progress::default())?.session,
    );
    // As another program leaves the file: what the format has a place for.
    let back = round(&s, dir.path(), |files| files.retain(|f| f.0 != EXTRA))?;
    let b = &back.session;
    for t in &s.tracks {
        let there = b.tracks.iter().find(|x| x.lane.name == t.lane.name);
        let (x, y) = (&t.lane, &there.context("a track is missing")?.lane);
        assert_eq!(x.comment, y.comment);
        assert_eq!(x.clips[0].comment, y.clips[0].comment);
        assert_eq!(x.clips[0].off, y.clips[0].silent);
        assert_eq!(x.rest, y.rest, "{}", x.name);
        let off = |l: &Lane| l.sound.modules.iter().map(|m| m.off).collect::<Vec<_>>();
        assert_eq!(off(x), off(y), "{}", x.name);
    }
    // Buses may come in another order.
    let own = &s.routing.buses[0];
    let bus = b.routing.buses.iter().find(|x| x.name == own.name);
    let bus = bus.context("a bus is missing")?;
    assert_eq!((bus.off, &bus.comment), (own.off, &own.comment));
    assert_eq!((&b.cues, &b.info.comments), (&s.cues, &s.info.comments));
    assert_eq!(b.scene(0).comment, s.scene(0).comment);
    Ok(())
}

/// What devices listen to is known by numbers that only this program writes.
#[test]
fn sources_of_devices_come_back_and_are_said_to_be_gone_without_their_numbers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = crate::session::heard::tests::busy()?;
    let back = round(&s, dir.path(), |_| {})?;
    // The plug-in waits to be approved, with its sources.
    let taps = |s: &Session| {
        let mut all = vec![];
        s.clone().taps_mut(&mut |t| all.extend(*t));
        all
    };
    assert_eq!(taps(&s).len(), 8);
    assert_eq!(taps(&back.session), taps(&s));
    let report = back.report.to_string();
    let line = "Kept: What devices listen to, which only TrackCraft can store: ";
    assert!(report.contains(line), "{report}");
    // Another program has written it, and left out what it does not know.
    let own = |e: &Entry| e.0 != EXTRA;
    let back = round(&s, dir.path(), |all| all.retain(own))?;
    let report = back.report.to_string();
    let line = "What devices listened to, as its other end is not known";
    assert!(report.contains(line), "{report}");
    let far = |k: routing::Key| matches!(k, routing::Key::Track(_) | routing::Key::Bus(_));
    let left = taps(&back.session);
    assert!(!left.is_empty() && !left.iter().any(|t| far(t.key)), "{left:?}");
    Ok(())
}
