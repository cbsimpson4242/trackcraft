// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::Imported, *};
use crate::{
    audio::{
        automation::{Knob, Response, Tone as Dial},
        instruments::{factory, Kind},
        modular, sound,
    },
    session::{
        elastic::{Edit, Warp},
        launcher::{After, Quantum},
        level::Fade,
        stretch::{Mode, Progress},
    },
};
use std::io::Cursor;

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
        bpm: 97,
        meter: 3,
    })?;
    s.timing(Marker {
        frame: 336_123,
        bpm: 140,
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
    super::super::song::check(&s)?;
    Ok(s)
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
    for (x, y) in s.tracks.iter().zip(&b.tracks) {
        assert_eq!(unlabelled(&x.lane), unlabelled(&y.lane), "{}", x.lane.name);
        assert_eq!(x.media.frames, y.media.frames);
    }
    assert_eq!((s.bpm, s.meter, &s.markers), (b.bpm, b.meter, &b.markers));
    let mut want = s.routing.clone();
    want.buses
        .iter_mut()
        .flat_map(|b| &mut b.curves)
        .for_each(|c| c.label.clear());
    let mut got = b.routing.clone();
    got.buses
        .iter_mut()
        .flat_map(|b| &mut b.curves)
        .for_each(|c| c.label.clear());
    assert_eq!(want, got);
    assert_eq!((s.master, s.quantum, s.play), (b.master, b.quantum, b.play));
    assert_eq!(s.launcher, b.launcher);
    assert_eq!(s.extra_groups, b.extra_groups);
    assert!(heard(&s, dir.path(), "a.wav")? == heard(b, dir.path(), "b.wav")?);
    // And it is a project like any other.
    let path = dir.path().join("a.tcs");
    b.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[4].lane, b.tracks[4].lane);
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
    for t in &s.tracks {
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
            assert_eq!(Some(&q), y.sequence.as_ref());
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
    let slot = find("FM")?.lane.slot(1).context("no slot")?;
    let cue = slot.cue();
    assert_eq!((cue.loop_len, cue.name.as_str()), (40_000, "Loop"));
    assert_eq!(b.launcher.scenes[1].name, "Verse");
    let p = find("Hi-hat")?.lane.plugin.as_ref().unwrap();
    let old = s.tracks[3].lane.plugin.as_ref().unwrap();
    assert_eq!((p.id(), p.state()?), (old.id(), old.state()?));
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
    assert_eq!((title.as_str(), s.bpm, s.meter), ("Song", 150, 3));
    // Everything keeps to the grid of the whole tempo.
    let beat = 48_000 * 60 / 150;
    let marks: Vec<_> = s.markers.iter().map(|m| (m.frame, m.bpm)).collect();
    assert_eq!(marks, [(12 * beat, 150), (24 * beat, 75)]);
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
    // Seven beats of a loop of four that begins on its second.
    let clips: Vec<_> = l
        .clips
        .iter()
        .map(|c| (c.start / beat, c.len / beat))
        .collect();
    assert_eq!(clips, [(3, 3), (6, 4), (12, 4)]);
    assert_eq!(l.clips[0].offset, l.clips[1].offset + beat);
    assert_eq!(l.clips[1].offset, l.clips[2].offset);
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
    assert_eq!(volume.points[1], Point::new(4 * beat, 0.25, Shape::Hold));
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
    assert_eq!((slot.len, slot.cue().looped), (2 * beat, true));
    assert_eq!(s.scene(0).name, "One");
    // Three rounds of two events, each half a second for a beat, at 150 BPM.
    let l = &s.tracks[1].lane;
    let clips: Vec<_> = l
        .clips
        .iter()
        .map(|c| (c.start / beat, c.len / beat))
        .collect();
    assert_eq!(clips, [(0, 4), (5, 3), (8, 4), (13, 3), (16, 4), (21, 3)]);
    assert_eq!(l.clips[0].fade_in.map(|f| f.1 - f.0), Some(beat));
    assert_eq!(l.clips[5].fade_out.map(|f| f.1 - f.0), Some(beat / 2));
    assert!(l.clips[1..].iter().all(|c| c.fade_in.is_none()));
    let w = Warp::of(&l.clips[1])?;
    assert_eq!(w.anchors(), [(24_000, 0), (96_000, 3 * beat)]);
    assert_eq!(w.beats(), Some(3.));
    // What was left out is said.
    let text = report.to_string();
    for word in [
        "secret.wav",
        "passwd",
        "149.6",
        "6/8",
        "Nice Synth",
        "Intro, Verse",
        "channelController",
    ] {
        assert!(text.contains(word), "{word} in {text}");
    }
    assert!(report.count(super::super::Fate::Dropped) >= 3);
    Ok(())
}

#[test]
fn audio_at_its_own_speed_keeps_time_when_tempos_are_rounded() -> Result<()> {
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
    assert_eq!(got.session.bpm, 121);
    assert!(got.report.to_string().contains("keeps its time"));
    Ok(())
}

#[test]
fn tempo_ramps_become_sections() -> Result<()> {
    let xml = r#"<Project version="1.0"><Application name="X" version="1"/>
      <Transport><Tempo id="t" unit="bpm" value="100"/></Transport>
      <Structure><Track id="n" name="N" contentType="notes"><Channel id="d"/></Track></Structure>
      <Arrangement><Lanes timeUnit="beats"><Lanes track="n"><Clips><Clip time="0" duration="32"><Notes>
        <Note time="31" duration="1" channel="0" key="60"/></Notes></Clip></Clips></Lanes></Lanes>
      <TempoAutomation><Target parameter="t"/><RealPoint time="8" value="100" interpolation="linear"/>
      <RealPoint time="16" value="104"/></TempoAutomation></Arrangement></Project>"#;
    let (_dir, path) = file(xml, &[])?;
    let s = super::super::open(&path, &Progress::default())?.session;
    let bpms: Vec<_> = s.sections().iter().map(|x| x.bpm).collect();
    assert_eq!(bpms.first(), Some(&100));
    assert_eq!(bpms.last(), Some(&104));
    assert!(bpms.windows(2).all(|w| w[0] <= w[1]) && bpms.len() > 3);
    // The last note is still on beat 31, wherever that is now.
    let l = &s.tracks[0].lane;
    let seq = l.sequence.as_ref().unwrap();
    let clock = Clock::of(&s);
    let at = seq.frame(seq.notes[0].tick, 0) - l.clips[0].offset;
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
        &rich()?,
        "Sample",
        Path::new(&to),
        &Progress::default(),
        &mut Report::default(),
    )
}
