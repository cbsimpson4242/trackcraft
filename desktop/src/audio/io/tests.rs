// SPDX-License-Identifier: GPL-3.0-or-later
//! The device layer with a device that is not there: every channel, every way
//! that sound can take, and everything that can go wrong with a real one.
use super::{
    bay::Print,
    double::{channel, Double},
    loopback::Probe,
    *,
};
use crate::session::{takes::Input, Clip, Track};
use routing::{Bus, Output};
use sound::Module;
use std::time::Instant;
use tempfile::tempdir;
use Jack::{Mono, Pair};

mod clips;
mod gear;
mod keys;
mod letters;
mod modulators;
mod modules;
mod nested;
mod played;
mod server;
mod volts;

fn noise(i: usize) -> f32 {
    let x = (i as u32).wrapping_mul(0x9E37_79B9);
    ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 8) as f32 / (1 << 24) as f32 - 0.5
}
fn track(name: &str, frames: u32, f: impl Fn(u32) -> f32) -> Track {
    let mut t = session::create(name.into(), |w| {
        (0..frames).try_for_each(|n| {
            w.write_sample(f(n))?;
            Ok(w.write_sample(-f(n) / 2.)?)
        })
    })
    .unwrap();
    t.lane.volume = 1.;
    t
}
fn song(tracks: Vec<Track>) -> Session {
    Session {
        tracks,
        master: 1.,
        ..Session::default()
    }
}
/// The mix as an export has it.
fn mix(s: &Session) -> Result<Vec<Frame>> {
    let mut g = Graph::new(s, 0, false)?;
    let (mut all, mut buf) = (vec![], [[0.; 2]; BLOCK]);
    loop {
        match g.block(&mut buf)? {
            0 => return Ok(all),
            n => all.extend_from_slice(&buf[..n]),
        }
    }
}
fn play(rig: &Rig, s: &Session) -> Result<Playback> {
    Playback::on(rig, s, 0, false, None, Default::default())
}
/// The device frame that performance frame 0 was played at.
fn zero(p: &Playback) -> usize {
    (p.stats.zero().expect("nothing was played") + p.intro as i64) as usize
}
/// Two channels of everything that was played since the device was opened.
fn pair(d: &Double, first: usize) -> Vec<Frame> {
    let b = d.bench();
    let tape = b.tape.as_ref().expect("no tape");
    let frames = tape.chunks_exact(b.outs);
    frames.map(|f| [f[first], f[first + 1]]).collect()
}
fn taped(outs: usize, ins: usize, block: usize) -> Double {
    let d = Double::new(outs, ins);
    let mut b = d.bench();
    (b.block, b.tape) = (block, Some(vec![]));
    drop(b);
    d
}
fn quiet(all: &[Frame]) -> bool {
    all.iter().all(|f| *f == [0.; 2])
}
fn number(s: &Session, id: u16) -> Option<&Module> {
    let all = s.tracks.iter().map(|t| &t.lane.sound);
    let found = all.flat_map(|p| p.modules.iter()).find(|m| m.id == id);
    found
}
fn set(m: &mut Module, name: &str, value: f32) {
    let at = m.kind.specs().iter().position(|s| s.name == name);
    m.params[at.expect("no such setting")] = value;
}
/// A hardware effect that is all wet.
fn effect(to: Jack, from: Jack, late: usize) -> sound::Patch {
    let mut m = Module::new(sound::Kind::HardwareFx);
    m.id = 7;
    set(&mut m, "Send to", Jack::code(Some(to)));
    set(&mut m, "Return", Jack::code(Some(from)));
    set(&mut m, "Delay", late as f32);
    sound::Patch {
        enabled: true,
        modules: vec![m],
        ..Default::default()
    }
}

#[test]
fn every_channel_of_the_device_plays_and_records() -> Result<()> {
    let d = taped(64, 64, 256);
    d.bench().air = Some(Box::new(|at, c| {
        (at % 1000) as f32 / 2000. + c as f32 / 1000.
    }));
    let rig = d.rig();
    assert_eq!(rig.output()?.channels, 64);
    assert_eq!(rig.input()?.channels, 64);
    assert_eq!(d.bench().opened, 1);
    // A track on each of 32 stereo ports, and each of them heard only there.
    let mut tracks = vec![];
    for i in 0..32u8 {
        let level = (i + 1) as f32 / 64.;
        let mut t = track("Tone", 9_000, move |n| noise(n as usize) * level);
        t.lane.routing.output = Output::Port(Pair(i * 2));
        tracks.push(t);
    }
    let s = song(tracks);
    let p = play(&rig, &s)?;
    let dir = tempdir()?;
    let mut line = takes::Line::through(&rig, 64, Rate::FILE)?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    let lanes: Vec<_> = (0..64)
        .map(|c| takes::Lane {
            name: format!("In {c}"),
            picks: vec![c],
        })
        .collect();
    d.run(256);
    let mut reel = line.record(&keep, &lanes)?;
    d.run(8_192);
    for i in 0..32usize {
        let heard = pair(&d, i * 2);
        let from = zero(&p);
        for (n, x) in heard[from..from + 8_000].iter().enumerate() {
            let want = noise(n) * (i + 1) as f32 / 64.;
            assert_eq!(*x, [want, -want / 2.], "port {i} frame {n}");
        }
    }
    line.finish();
    reel.stop()?;
    let began = reel.began().context("nothing came")? as usize;
    for (c, f) in reel.files.iter().enumerate() {
        let all = tape(f)?;
        assert!(all.len() >= 8_000);
        for (n, x) in all.iter().enumerate().step_by(37) {
            let at = began + n;
            let want = (at % 1000) as f32 / 2000. + c as f32 / 1000.;
            assert_eq!(x[0], want, "input {c} frame {n}");
        }
    }
    assert_eq!(d.bench().allocated, 0);
    assert_eq!(rig.report().dropouts, 0);
    Ok(())
}
fn tape(f: &takes::Files) -> Result<Vec<Frame>> {
    use std::io::Read;
    let mut bytes = vec![];
    let mut file = f.tape.file()?;
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    let all = bytes.as_chunks::<4>().0.iter();
    let all: Vec<f32> = all.map(|b| f32::from_le_bytes(*b)).collect();
    Ok(all.as_chunks::<2>().0.to_vec())
}

#[test]
fn four_tracks_from_four_ports_lie_where_they_were_played() -> Result<()> {
    let s = song(vec![track("Guide", 60_000, |n| noise(n as usize))]);
    let dry = mix(&s)?;
    let dir = tempdir()?;
    for (block, late) in [(128, (0, 0)), (64, (100, 37)), (480, (961, 512))] {
        let d = Double::new(8, 8);
        {
            let mut b = d.bench();
            (b.block, b.late_out, b.late_in) = (block, late.0, late.1);
            // The device tells the truth about how long both ways take.
            b.cable = Some(late.0 as usize + late.1 as usize);
        }
        let rig = d.rig();
        let mut section = Section::default();
        // The guide goes out on every port that is recorded from.
        (section.main.jack, section.second.jack) = (Pair(0), Pair(2));
        section.phones.jack = Pair(6);
        (section.second.on, section.phones.on) = (true, true);
        rig.wire(section);
        let mut line = takes::Line::through(&rig, 8, Rate::FILE)?;
        let p = play(&rig, &s)?;
        let mut watch = takes::Watch::default();
        d.run(4_000);
        let lanes = [vec![0], vec![3], vec![2, 3], vec![6]];
        let lanes = lanes.map(|picks| takes::Lane {
            name: "Take".into(),
            picks,
        });
        let keep = takes::Keep {
            dir: dir.path().into(),
            depth: takes::Depth::Float,
            scratch: None,
        };
        let mut reel = line.record(&keep, &lanes)?;
        d.run(20_000);
        watch.look(&p.clock(), &line, Instant::now());
        line.finish();
        reel.stop()?;
        let began = reel.began().context("nothing came")?;
        for (offset, file) in [(0, 0), (0, 1), (25, 2), (0, 3)] {
            let place = watch.place(&line, p.latency(), offset, began);
            let place = place.context("no place")? + offset;
            let take = tape(&reel.files[file])?;
            let pick = |f: Frame| match file {
                1 => [f[1]; 2],
                2 => f,
                _ => [f[0]; 2],
            };
            for (n, x) in take.iter().enumerate().take(19_000) {
                let want = pick(dry[(n as i64 + place) as usize]);
                assert_eq!(*x, want, "{block} {late:?} file {file} frame {n}");
            }
        }
        assert_eq!(d.bench().allocated, 0);
    }
    Ok(())
}

#[test]
fn a_track_on_outputs_three_and_four_is_heard_only_there() -> Result<()> {
    let a = track("A", 20_000, |n| noise(n as usize));
    let mut b = track("B", 20_000, |n| noise(n as usize + 777));
    let mut c = track("C", 20_000, |n| noise(n as usize + 5_555) / 2.);
    b.lane.routing.output = Output::Port(Pair(2));
    let mut s = song(vec![a.clone(), b, c.clone()]);
    // A bus on a single output, with a track in it.
    let bus = s.routing.add("Click")?;
    s.tracks[2].lane.routing.output = Output::Bus(bus);
    s.routing.buses[0].output = Output::Port(Mono(5));
    let d = taped(8, 2, 256);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    d.run(24_000);
    let from = zero(&p);
    let alone = mix(&song(vec![a]))?;
    assert_eq!(pair(&d, 0)[from..from + 20_000], alone[..20_000]);
    c.lane.routing.output = Output::Master;
    let heard = &pair(&d, 2)[from..];
    for (n, x) in heard.iter().take(20_000).enumerate() {
        let want = noise(n + 777);
        assert_eq!(*x, [want, -want / 2.]);
    }
    let sum = &pair(&d, 4)[from..];
    for (n, x) in sum.iter().take(20_000).enumerate() {
        let want = noise(n + 5_555) / 2.;
        assert_eq!(*x, [0., (want - want / 2.) * 0.5]);
    }
    assert!(quiet(&pair(&d, 6)));
    // None of it is in an export, and without the ports nothing has changed.
    assert_eq!(mix(&s)?[..20_000], alone[..20_000]);
    // Classic, which has two channels, hears everything in one.
    let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let heard = out.play(4_096, Instant::now());
    let want = alone[100][0] + noise(877) + noise(5_655) / 2.;
    assert!((heard[100] - want).abs() < 1e-5);
    p.stop()
}

#[test]
fn monitors_dim_and_mono_reach_no_recording_and_no_export() -> Result<()> {
    let s = song(vec![track("A", 48_000, |n| noise(n as usize) / 2.)]);
    let clean = mix(&s)?;
    let d = taped(8, 2, 128);
    let rig = d.rig();
    let mut section = Section::default();
    section.main.jack = Pair(6);
    section.main.dim = true;
    section.second.on = true;
    section.second.jack = Pair(2);
    section.second.mono = true;
    section.phones.on = true;
    section.phones.jack = Pair(4);
    section.phones.level = -6.;
    rig.wire(section);
    let dir = tempdir()?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    let (tap, mut reel) = takes::Tap::new(&s, Input::Master, &keep, "Master")?;
    let roll = takes::Roll {
        taps: vec![tap],
        ..Default::default()
    };
    let p = Playback::on(&rig, &s, 0, false, None, roll)?;
    d.run(30_000);
    let from = zero(&p);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let db = |x: f32| 10f32.powf(x / 20.);
    let (main, second, phones) = (pair(&d, 6), pair(&d, 2), pair(&d, 4));
    for n in 0..29_000 {
        let [l, r] = clean[n];
        assert!(near(main[from + n][0], l * db(-20.)));
        assert!(
            near(second[from + n][0], (l + r) / 2.) && second[from + n][0] == second[from + n][1]
        );
        assert!(near(phones[from + n][1], r * db(-6.)));
    }
    assert!(quiet(&pair(&d, 0)));
    // Switches fade, and end where they are set.
    section.main.dim = false;
    section.second.on = false;
    rig.wire(section);
    d.run(2_048);
    d.run(8_000);
    let (main, second) = (pair(&d, 6), pair(&d, 2));
    let now = main.len() - 1_000;
    assert_eq!(main[now..now + 500], clean[now - from..now - from + 500]);
    assert!(quiet(&second[now..]));
    // The change has made no step that was not in the sound before.
    drop(p);
    reel.stop()?;
    let kept = tape(&reel.files[0])?;
    assert!(kept.len() >= 38_000);
    assert_eq!(kept[..38_000], clean[..38_000]);
    // An export of the same project knows nothing of all this.
    assert_eq!(mix(&s)?, clean);
    assert_eq!(d.bench().allocated, 0);
    Ok(())
}

#[test]
fn the_round_trip_is_exact_or_not_told() -> Result<()> {
    fn measure(d: &Double, rig: &Rig, out: Jack, input: Jack) -> Result<loopback::Found> {
        let mut probe = Probe::start(rig, out, input)?;
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(found) = probe.poll() {
                return found;
            }
            ensure!(Instant::now() < until, "no end");
            d.turn();
            // The other thread needs the processor more than an empty device.
            thread::sleep(Duration::from_micros(50));
        }
    }
    for (rate, block, cable) in [
        (48_000, 128, 0),
        (48_000, 256, 137),
        (44_100, 512, 4_001),
        (96_000, 64, 1_999),
        (48_000, 1_024, 30_000),
    ] {
        let d = Double::new(8, 4);
        {
            let mut b = d.bench();
            (b.rate, b.block, b.cable) = (rate, block, Some(cable));
            (b.late_out, b.late_in) = (block as u32, 30);
            // The room is never quite silent.
            b.air = Some(Box::new(|at, c| noise(at as usize * 3 + c) * 1e-3));
        }
        let rig = d.rig();
        let found = measure(&d, &rig, Pair(2), Mono(3))?;
        assert_eq!((found.frames, found.rate), (cable as u64, rate));
        assert_eq!(found.told, block as u64 + 30);
        let scale = |n: f64| (n * 48_000. / rate as f64).round() as i64;
        assert_eq!(found.round_trip(), scale(cable as f64));
        assert_eq!(found.offset(), scale(cable as f64 - block as f64 - 30.));
        assert_eq!(d.bench().allocated, 0);
        if cable == 137 {
            // On the output of another port there is nothing.
            let e = measure(&d, &rig, Pair(4), Mono(3));
            let e = e.unwrap_err().to_string();
            assert!(e.contains("Check the cable"), "{e}");
        }
    }
    // Streams that stopped for a while and went on, with somebody on each side.
    let d = Double::new(2, 2);
    (d.bench().cable, d.bench().late_in) = (Some(777), 20);
    let rig = d.rig();
    let (_, rx) = RingBuffer::<Frame>::new(8);
    let one = Speaker::new(rx, Default::default(), 1);
    let _player = rig.play(one, vec![Feed::Send(Pair(0))], false, vec![])?;
    let _line = takes::Line::through(&rig, 1, Rate::FILE)?;
    for _ in 0..2 {
        (0..20).for_each(|_| drop(d.turn()));
        d.fail();
        // The gap that the two sides have to get over.
        thread::sleep(Duration::from_millis(40));
        rig.tick();
        let found = measure(&d, &rig, Pair(0), Mono(0))?;
        assert_eq!((found.frames, found.told), (777, 20));
    }
    let d = Double::new(2, 2);
    let rig = d.rig();
    let e = measure(&d, &rig, Pair(0), Mono(0)).unwrap_err().to_string();
    assert!(e.contains("silent"), "{e}");
    assert!(Probe::start(&rig, Pair(2), Mono(0)).is_err());
    assert!(Probe::start(&rig, Pair(0), Mono(2)).is_err());
    Ok(())
}

#[test]
fn a_hardware_effect_comes_back_in_step_with_the_dry_signal() -> Result<()> {
    let sound = |n: u32| noise(n as usize) / 2.;
    let mut wet = track("Wet", 40_000, sound);
    let dry = mix(&song(vec![wet.clone()]))?;
    for (block, cable) in [
        (64, 0),
        (256, 137),
        (512, 1_111),
        (1_024, 9_000),
        (1_536, 40_000),
    ] {
        // Out on 3-4 and back on inputs 3-4, late by the cable.
        wet.lane.sound = effect(Pair(2), Pair(2), cable);
        let mut other = track("Dry", 40_000, move |n| -sound(n));
        other.lane.volume = 1.;
        for with in [false, true] {
            let d = taped(6, 4, block);
            d.bench().cable = Some(cable);
            let rig = d.rig();
            let mut tracks = vec![wet.clone()];
            tracks.extend(with.then(|| other.clone()));
            let p = play(&rig, &song(tracks))?;
            d.run(100_000);
            let from = zero(&p);
            let heard = pair(&d, 0);
            let song = &heard[from..from + 40_000];
            if with {
                // Every device before and beside it is as late, so nothing is left.
                assert!(quiet(song), "{block} {cable}");
            } else {
                assert!(quiet(&heard[..from]));
                assert_eq!(*song, dry[..40_000], "{block} {cable}");
            }
            assert_eq!(p.stats.underruns.load(Relaxed), 0);
            assert_eq!(d.bench().allocated, 0);
            // What is sent is heard on its connector and nowhere else.
            assert!(!quiet(&pair(&d, 2)) && quiet(&pair(&d, 4)));
        }
    }
    Ok(())
}

#[test]
fn a_hardware_effect_mixes_nests_and_runs_at_other_rates() -> Result<()> {
    // Half dry and half wet of the same is the same.
    let mut t = track("Half", 30_000, |n| (n as f32 * 0.05).sin() / 3.);
    let dry = mix(&song(vec![t.clone()]))?;
    t.lane.sound = effect(Pair(0), Pair(0), 300);
    set(&mut t.lane.sound.modules[0], "Mix", 0.5);
    set(&mut t.lane.sound.modules[0], "Send", -6.);
    set(&mut t.lane.sound.modules[0], "Level", 6.);
    // In a chain of a split, beside a plain one.
    let mut split = Module::new(sound::Kind::Split);
    split.id = 9;
    split.chains = vec![t.lane.sound.modules.clone()];
    let mut nested = t.clone();
    nested.lane.sound.modules = vec![split];
    for (rate, t) in [(48_000, &t), (48_000, &nested), (96_000, &t), (44_100, &t)] {
        let d = taped(4, 2, 256);
        let scale = |n: f64| (n * rate as f64 / 48_000.).round() as usize;
        {
            let mut b = d.bench();
            (b.rate, b.cable) = (rate, Some(scale(300.)));
        }
        // Monitors elsewhere, so that the return hears only what was sent.
        let rig = d.rig();
        let mut section = Section::default();
        section.main.jack = Pair(2);
        rig.wire(section);
        let p = play(&rig, &song(vec![t.clone()]))?;
        d.run(scale(50_000.));
        let heard = pair(&d, 2);
        let from = p.stats.zero().unwrap() as f64 + p.intro as f64 * rate as f64 / 48_000.;
        let mut worst = 0f32;
        for (n, dry) in dry.iter().enumerate().take(28_000).skip(2_000) {
            // Between two frames of the other rate.
            let at = from + n as f64 * rate as f64 / 48_000.;
            let (i, part) = (at as usize, at.fract() as f32);
            let x = heard[i][0] * (1. - part) + heard[i + 1][0] * part;
            worst = worst.max((x - dry[0]).abs());
        }
        assert!(worst < 2e-3, "{rate}: {worst}");
    }
    Ok(())
}

#[test]
fn an_export_with_hardware_needs_a_pass_in_real_time_and_repeats_it() -> Result<()> {
    let mut a = track("Vox", 30_000, |n| noise(n as usize) / 2.);
    let b = track("Dry", 30_000, |n| noise(n as usize + 99) / 3.);
    a.lane.sound = effect(Pair(2), Pair(2), 500);
    let mut s = song(vec![b, a]);
    let bus = s.routing.add("Room")?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.routing.buses[0].effects = effect(Mono(4), Mono(3), 250);
    assert_eq!(bay::needs(&s), ["Vox", "Room"]);
    let dir = tempdir()?;
    let out = dir.path().join("out.wav");
    let options = || mastering::Options::default();
    let export = |s: &Session| mastering::render(s, &out, options(), &Default::default());
    let e = format!("{:#}", export(&s).unwrap_err());
    assert!(e.contains("Vox, Room") && e.contains("real time"), "{e}");
    assert!(!out.exists());

    let d = taped(6, 4, 256);
    d.bench().cable = Some(500);
    // What comes back is not what was sent.
    d.bench().air = Some(Box::new(|at, c| noise(at as usize * 5 + c) / 8.));
    let rig = d.rig();
    let print = Arc::new(Print::new(&s, dir.path())?);
    let roll = takes::Roll {
        print: Some(print.clone()),
        ..Default::default()
    };
    let mut p = Playback::on(&rig, &s, 0, false, None, roll)?;
    while !p.done() {
        d.run(256);
    }
    let from = zero(&p);
    p.stop()?;
    assert_eq!(print.trouble(), 0);
    let heard = pair(&d, 0)[from..from + 30_000].to_vec();
    assert!(!quiet(&heard));
    for threads in [1, 2, 3, 4, 8] {
        let again = bay::printed(Some(print.clone()), || -> Result<Vec<Frame>> {
            let crane = bay::offline(&s)?;
            let stage = bay::Stage::enter(crane.as_ref().map(|c| c.bay.clone()));
            let mut g = Graph::new(&s, 0, false)?;
            drop(stage);
            g.crane = crane;
            g.pool = pool::Pool::offline(threads);
            let (mut all, mut buf) = (vec![], [[0.; 2]; BLOCK]);
            loop {
                match g.block(&mut buf)? {
                    0 => return Ok(all),
                    n => all.extend_from_slice(&buf[..n]),
                }
            }
        })?;
        assert_eq!(again[..30_000], heard[..]);
    }
    bay::printed(Some(print.clone()), || export(&s))?;
    let file = hound::WavReader::open(&out)?;
    assert_eq!(file.duration(), 30_000);
    // One track alone gets its own returns.
    let one = bay::printed(Some(print.clone()), || mastering::bounce(&s, 1))?;
    assert_eq!(one.lane.name, "Vox (audio)");
    // Another setting is another sound, and needs another pass.
    set(&mut s.tracks[1].lane.sound.modules[0], "Delay", 501.);
    assert!(bay::printed(Some(print), || export(&s)).is_err());
    Ok(())
}

#[test]
fn a_hardware_instrument_gets_its_notes_early_and_sounds_in_time() -> Result<()> {
    use session::{Note, Voice};
    let step = session::STEP;
    let notes = [0, 3, 8, 13].map(|i| Note {
        tick: i * step,
        key: 60 + i as u8,
        len: step,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    });
    let mut q = session::Sequence::new(120, 1);
    q.notes = notes.to_vec();
    let mut t = session::sequence_track("Synth".into(), q, Voice::Sine, 0, &[])?;
    t.lane.volume = 1.;
    let mut m = Module::new(sound::Kind::HardwareSynth);
    m.id = 4;
    m.port = Some("some port".into());
    set(&mut m, "Return", Jack::code(Some(Mono(1))));
    set(&mut m, "Channel", 5.);
    set(&mut m, "Delay", 333.);
    t.lane.sound = sound::Patch {
        enabled: true,
        modules: vec![m],
        ..Default::default()
    };
    let s = song(vec![t, track("Guide", 90_000, |_| 0.)]);
    let spots = bay::spots(&s);
    let to = spots[0].notes.as_ref().context("no notes")?;
    assert_eq!((to.port.as_str(), to.channel), ("some port", 4));
    assert_eq!(spots[0].late, 333);
    let d = taped(2, 2, 256);
    let struck: Arc<std::sync::Mutex<Vec<u64>>> = Default::default();
    let known = struck.clone();
    // It clicks 333 frames after every note that it gets.
    d.bench().air = Some(Box::new(move |at, c| {
        let hit = c == 1 && known.lock().unwrap().iter().any(|n| n + 333 == at);
        if hit {
            0.5
        } else {
            0.
        }
    }));
    let rig = d.rig();
    let p = play(&rig, &s)?;
    let clock = p.clock();
    let mut count = 0;
    // Notes are collected while the block they belong to is still to come.
    let base = p.intro as i64;
    for _ in 0..420 {
        // As full as the queue is when the device takes its time.
        d.wait(3_000);
        for pulse in clock.board.pulses() {
            assert_eq!(pulse.device, 5);
            if matches!(pulse.what, midiout::What::On { .. }) {
                count += 1;
                let at = base + pulse.frame;
                assert!(at >= d.at() as i64 + 1_000, "a note came too late");
                struck.lock().unwrap().push(at as u64);
            }
        }
        d.turn();
    }
    assert_eq!(zero(&p) as i64, base);
    assert_eq!(count, 4);
    let heard = &pair(&d, 0)[zero(&p)..];
    let hits: Vec<usize> = (0..90_000).filter(|n| heard[*n][0] != 0.).collect();
    // 120 beats a minute of 480 ticks.
    let want: Vec<usize> = notes.iter().map(|n| n.tick as usize * 50).collect();
    assert_eq!(hits, want);
    // The settings of the device are not lost in the file.
    assert_eq!(
        number(&s, 4).and_then(|m| m.port.clone()).as_deref(),
        Some("some port")
    );
    Ok(())
}

#[test]
fn a_device_that_vanishes_ends_playback_and_keeps_the_take() -> Result<()> {
    let s = song(vec![track("A", 200_000, |n| noise(n as usize))]);
    let d = Double::new(4, 4);
    d.bench().air = Some(Box::new(|at, _| noise(at as usize)));
    let rig = d.rig();
    let mut p = play(&rig, &s)?;
    let mut line = takes::Line::through(&rig, 2, Rate::FILE)?;
    let dir = tempdir()?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    d.run(2_048);
    let lane = takes::Lane {
        name: "Take".into(),
        picks: vec![0],
    };
    let mut reel = line.record(&keep, &[lane])?;
    d.run(10_240);
    assert_eq!(rig.tick(), None);

    // It only ran dry: whoever is on it goes on, and nothing is lost.
    d.fail();
    assert_eq!(rig.tick(), None);
    assert_eq!(rig.report().dropouts, 1);
    d.run(5_120);
    assert!(!p.done() && !line.failed());
    let opened = d.bench().opened;
    assert_eq!(opened, 2);

    // Pulled out.
    d.bench().gone = true;
    d.fail();
    let Some(News::Lost(why)) = rig.tick() else {
        panic!("nothing was told");
    };
    assert!(why.contains("No such device"), "{why}");
    assert!(p.done() && line.failed());
    assert!(rig.report().lost.is_some() && rig.report().output.is_none());
    let began = crate::audio::pace::Watch::start();
    assert!(p.stop().is_err());
    line.finish();
    reel.stop()?;
    assert!(began.elapsed() < Duration::from_secs(1));
    // Everything up to that moment is there.
    let took = tape(&reel.files[0])?;
    assert!(took.len() >= 15_360, "{}", took.len());
    reel.began().context("nothing came")?;
    assert!((0..10_240).all(|n| took[n][0] == noise(2_048 + n)));
    drop((p, line));
    assert!(rig.output().is_err());
    assert!(play(&rig, &s).is_err());

    // And back again, without anybody asking.
    d.bench().gone = false;
    let until = Instant::now() + Duration::from_secs(10);
    let back = loop {
        if let Some(news) = rig.tick() {
            break news;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(back, News::Back("the double".into()));
    let p = play(&rig, &s)?;
    d.run(1_024);
    assert!(p.position() > 0);
    Ok(())
}

#[test]
fn another_buffer_size_changes_nothing_that_is_heard() -> Result<()> {
    let s = song(vec![track("A", 60_000, |n| noise(n as usize))]);
    let want = mix(&s)?;
    let d = taped(2, 2, 128);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    for block in [128, 1_024, 64, 480, 2_048, 1] {
        // The server just asks for other blocks.
        d.bench().block = block;
        d.run(4_096);
        assert_eq!(rig.tick(), None);
    }
    // The user asks for another one, and the device is opened again.
    d.bench().block = 256;
    let config = AudioConfig {
        buffer: 256,
        ..Default::default()
    };
    rig.configure(&config, || unreachable!())?;
    d.run(4_096);
    assert_eq!(
        (d.bench().opened, rig.report().output.unwrap().block),
        (2, 256)
    );
    let from = zero(&p);
    let heard = pair(&d, 0);
    assert!(heard.len() > 28_000);
    assert_eq!(heard[from..], want[..heard.len() - from]);
    assert_eq!(p.stats.underruns.load(Relaxed), 0);
    // With other channels nobody can go on.
    d.bench().outs = 6;
    let config = AudioConfig::default();
    rig.configure(&config, || unreachable!())?;
    assert!(p.done());
    Ok(())
}

#[test]
fn hardware_stays_in_step_after_a_gap() -> Result<()> {
    let sound = |n: u32| noise(n as usize) / 2.;
    let mut wet = track("Wet", 90_000, sound);
    wet.lane.sound = effect(Pair(2), Pair(2), 700);
    let dry = track("Dry", 90_000, move |n| -sound(n));
    let d = taped(4, 4, 256);
    d.bench().cable = Some(700);
    let rig = d.rig();
    let p = play(&rig, &song(vec![wet, dry]))?;
    d.run(20_000);
    // Callbacks that do not wait for the engine. Longer ones empty the queue
    // however fast that is.
    let gaps = || p.stats.underruns.load(Relaxed);
    for size in [256, 1_024, 4_096, 16_384].into_iter().cycle() {
        if gaps() >= 3 {
            break;
        }
        assert!(!p.done(), "the queue never ran dry");
        d.bench().block = size;
        d.turn();
    }
    d.bench().block = 256;
    d.run(40_000);
    let heard = pair(&d, 0);
    let last = &heard[heard.len() - 15_000..];
    assert!(quiet(last), "the return is out of step");
    assert!(rig.report().dropouts >= 3);
    Ok(())
}

#[test]
fn missing_ports_play_with_the_master_and_are_saved_as_they_were() -> Result<()> {
    let dir = tempdir()?;
    let mut a = track("A", 20_000, |n| noise(n as usize) / 2.);
    a.lane.routing.output = Output::Port(Pair(10));
    a.lane.record.input = Input::Mono(17);
    let mut b = track("B", 20_000, |n| noise(n as usize + 9) / 2.);
    b.lane.sound = effect(Pair(20), Pair(30), 100);
    let mut c = track("C", 20_000, |_| 0.);
    c.lane.record.input = Input::None;
    let mut s = song(vec![a, b, c]);
    s.routing.buses.push(Bus {
        output: Output::Port(Mono(63)),
        id: 1,
        name: "Far".into(),
        ..Bus::default()
    });
    let (one, two) = (dir.path().join("one.tcs"), dir.path().join("two.tcs"));
    s.save(&one, false)?;
    let open = Session::open(&one)?;
    let d = taped(2, 2, 256);
    let rig = d.rig();
    let p = play(&rig, &open)?;
    d.run(30_000);
    let from = zero(&p);
    let heard = pair(&d, 0);
    for (n, x) in heard[from..from + 20_000].iter().enumerate() {
        // The effect gets nothing back.
        let want = noise(n) / 2.;
        assert_eq!(*x, [want, -want / 2.]);
    }
    drop(p);
    let section = Section {
        lost: Lost::Silence,
        ..Section::default()
    };
    rig.wire(section);
    let at = d.bench().tape.as_ref().unwrap().len() / 2;
    let _p = play(&rig, &open)?;
    d.run(10_000);
    assert!(quiet(&pair(&d, 0)[at..]));
    open.save(&two, false)?;
    assert_eq!(std::fs::read(&one)?, std::fs::read(&two)?);
    let back = Session::open(&two)?;
    assert_eq!(back.tracks[0].lane.routing.output, Output::Port(Pair(10)));
    assert_eq!(back.tracks[0].lane.record.input, Input::Mono(17));
    assert_eq!(back.tracks[2].lane.record.input, Input::None);
    Ok(())
}

#[test]
fn the_mix_is_the_same_on_any_device_and_any_number_of_cores() -> Result<()> {
    let mut s = Session::demo()?;
    for t in &mut s.tracks {
        t.lane.clips.truncate(2);
    }
    let end = s.end().min(120_000) as usize;
    let want = mix(&s)?;
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock();
    for (threads, outs, block) in [
        (1, 64, 256),
        (2, 2, 512),
        (3, 8, 100),
        (4, 64, 1_024),
        (8, 3, 64),
    ] {
        pool::set(threads);
        let d = taped(outs, 64, block);
        let rig = d.rig();
        let p = play(&rig, &s)?;
        d.run(end);
        let from = zero(&p);
        let heard = pair(&d, 0);
        let n = heard.len() - from;
        assert!(n + 2_000 > end);
        let clip = |f: &Frame| f.map(|x| x.clamp(-1., 1.));
        for (i, x) in heard[from..].iter().enumerate() {
            assert_eq!(*x, clip(&want[i]), "{threads} threads, frame {i}");
        }
        assert_eq!(channel(&d.turn(), outs, outs - 1).len(), block);
        assert_eq!(d.bench().allocated, 0);
    }
    pool::set(0);
    Ok(())
}

#[test]
fn keys_that_are_played_are_heard_on_the_cue() -> Result<()> {
    let d = taped(6, 0, 256);
    let rig = d.rig();
    let section = Section {
        cue: Some(Pair(4)),
        ..Section::default()
    };
    rig.wire(section);
    assert!(rig.input().is_err());
    let mut cue = audition::Cue::through(&rig, Rate::FILE)?;
    cue.send(session::LiveMidi::On {
        channel: 0,
        key: 60,
        velocity: 100,
    })?;
    d.run(4_000);
    assert!(quiet(&pair(&d, 0)) && !quiet(&pair(&d, 4)));
    // The same while the song plays.
    let mut p = play(&rig, &song(vec![track("A", 48_000, |_| 0.)]))?;
    drop(cue);
    d.run(4_000);
    let from = pair(&d, 4).len();
    let on = session::LiveMidi::On {
        channel: 0,
        key: 64,
        velocity: 100,
    };
    p.cue.play(on)?;
    d.run(4_000);
    assert!(quiet(&pair(&d, 0)) && !quiet(&pair(&d, 4)[from..]));
    assert_eq!(d.bench().allocated, 0);
    Ok(())
}

/// Something to hear before it is chosen, which stands still.
fn sample(level: f32) -> impl FnOnce() -> Result<preview::Show> + Send {
    move || {
        Ok(preview::Show {
            session: song(vec![track("Sample", 24_000, |_| level)]),
            from: 0,
            frames: 24_000,
        })
    }
}
fn sounds(b: &preview::Booth) {
    let begun = Instant::now();
    while b.phase() != preview::Phase::Sounding {
        assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", b.phase());
        thread::sleep(Duration::from_millis(1));
    }
}
/// The user's choice, and the outputs and the sound that it means for a
/// preview of 0.25 on the left and -0.125 on the right.
fn choices() -> Vec<(&'static str, Section, u8, Frame)> {
    let db = |x: f32| 10f32.powf(x / 20.);
    let plain = [0.25, -0.125];
    let mut s = Section::default();
    s.second.jack = Pair(2);
    s.phones.jack = Pair(4);
    let mut all = vec![("with the master", s, 0, plain)];
    let on = |jack| Section {
        cue: Some(jack),
        ..s
    };
    all.push(("main speakers", on(Pair(0)), 0, plain));
    // These are off, so the mix is not heard there, but previews are.
    all.push(("second speakers", on(Pair(2)), 2, plain));
    all.push(("headphones", on(Pair(4)), 4, plain));
    all.push(("other outputs", on(Pair(6)), 6, plain));
    let mut s = on(Pair(2));
    s.second.dim = true;
    // What is set for another place says nothing here.
    s.main.mono = true;
    let dim = plain.map(|x| x * db(-20.));
    all.push(("second speakers, dim", s, 2, dim));
    let mut s = on(Pair(4));
    (s.phones.mono, s.phones.level, s.main.dim) = (true, -6., true);
    all.push(("headphones, mono", s, 4, [0.0625 * db(-6.); 2]));
    let mut s = on(Pair(0));
    (s.main.dim, s.main.mono) = (true, true);
    all.push(("main speakers, both", s, 0, [0.0625 * db(-20.); 2]));
    s.cue = None;
    all.push(("with the master, both", s, 0, [0.0625 * db(-20.); 2]));
    all
}

#[test]
fn previews_are_heard_where_the_user_wants_them() -> Result<()> {
    let near = |a: Frame, b: Frame| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
    // The song leaves the outputs silent, so that only the preview is left.
    let still = song(vec![track("Still", 48_000, |_| 0.)]);
    for playing in [false, true] {
        for (what, section, first, want) in choices() {
            let d = taped(8, 0, 256);
            let rig = d.rig();
            rig.wire(section);
            let mut alone = None;
            let mut p = None;
            let booth = match playing {
                true => &mut p.insert(play(&rig, &still)?).preview,
                false => alone.insert(preview::Booth::through(&rig)?),
            };
            booth.hear(sample(0.25), None);
            sounds(booth);
            d.run(1_024);
            for c in [0, 2, 4, 6] {
                let heard = pair(&d, c);
                match c == usize::from(first) {
                    true => assert!(near(heard[1_000], want), "{what}: {:?}", heard[1_000]),
                    false => assert!(quiet(&heard), "{what}, but also on {c}"),
                }
            }
            assert_eq!(d.bench().allocated, 0, "{what}");
        }
    }
    // The choice counts at once, also for what sounds already.
    let d = taped(8, 0, 256);
    let rig = d.rig();
    let mut booth = preview::Booth::through(&rig)?;
    booth.hear(sample(0.25), None);
    sounds(&booth);
    d.run(512);
    rig.wire(Section {
        cue: Some(Pair(6)),
        ..Section::default()
    });
    d.run(1_024);
    assert!(near(pair(&d, 6)[1_500], [0.25, -0.125]));
    assert_eq!(pair(&d, 0)[1_500], [0.; 2]);
    // It says so when the device goes away.
    assert!(!booth.lost());
    d.bench().gone = true;
    d.fail();
    rig.tick();
    assert!(booth.lost());
    assert!(matches!(booth.phase(), preview::Phase::Failed(_)));
    Ok(())
}

#[test]
fn a_preview_begins_on_a_beat_of_a_song_on_a_shared_device() -> Result<()> {
    let s = song(vec![track("Still", 96_000, |_| 0.)]);
    let d = taped(4, 0, 128);
    let rig = d.rig();
    rig.wire(Section {
        cue: Some(Pair(2)),
        ..Section::default()
    });
    // Whoever was there before does not matter for the count.
    let before = preview::Booth::through(&rig)?;
    d.run(1_280);
    let mut p = play(&rig, &s)?;
    d.run(1_024);
    let clock = p.clock();
    p.preview.hear(sample(0.25), Some(clock));
    sounds(&p.preview);
    d.run(48_000);
    let heard = &pair(&d, 2)[zero(&p)..];
    let beat = RATE as usize * 60 / s.bpm.f64() as usize;
    assert!(quiet(&heard[..beat]), "too early");
    assert!((heard[beat][0] - 0.25).abs() < 1e-3, "{:?}", heard[beat]);
    assert_eq!(d.bench().allocated, 0);
    drop(before);
    Ok(())
}

#[test]
fn previews_reach_no_recording_no_export_and_no_pass() -> Result<()> {
    let s = song(vec![track("A", 48_000, |n| noise(n as usize) / 2.)]);
    let clean = mix(&s)?;
    let d = taped(8, 2, 128);
    let rig = d.rig();
    let dir = tempdir()?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    let (tap, mut reel) = takes::Tap::new(&s, Input::Master, &keep, "Master")?;
    let roll = takes::Roll {
        taps: vec![tap],
        ..Default::default()
    };
    // Heard together with the master, which is the worst case.
    let mut p = Playback::on(&rig, &s, 0, false, None, roll)?;
    p.preview.hear(sample(0.25), None);
    sounds(&p.preview);
    d.run(10_000);
    let from = zero(&p);
    let added = pair(&d, 0)[from + 1_000][0] - clean[1_000][0];
    assert!((added - 0.25).abs() < 1e-3, "it sounds: {added}");
    // An export while it sounds, and the samples of the recording.
    assert_eq!(mix(&s)?, clean);
    d.run(30_000);
    drop(p);
    reel.stop()?;
    let kept = tape(&reel.files[0])?;
    assert!(kept.len() >= 38_000);
    assert_eq!(kept[..38_000], clean[..38_000]);

    // What a pass in real time keeps is what the hardware has got and nothing
    // else. The preview has outputs of its own beside it.
    let pass = |hear: bool| -> Result<Vec<Frame>> {
        let mut s = s.clone();
        s.tracks[0].lane.sound = effect(Pair(2), Pair(2), 500);
        let d = taped(8, 4, 256);
        d.bench().cable = Some(500);
        let rig = d.rig();
        rig.wire(Section {
            cue: Some(Pair(6)),
            ..Section::default()
        });
        let print = Arc::new(Print::new(&s, dir.path())?);
        let roll = takes::Roll {
            print: Some(print.clone()),
            ..Default::default()
        };
        let mut p = Playback::on(&rig, &s, 0, false, None, roll)?;
        if hear {
            p.preview.hear(sample(0.25), None);
            sounds(&p.preview);
        }
        while !p.done() {
            d.run(256);
        }
        p.stop()?;
        assert_eq!(quiet(&pair(&d, 6)), !hear);
        let out = dir.path().join(format!("{hear}.wav"));
        let options = mastering::Options::default();
        bay::printed(Some(print), || {
            mastering::render(&s, &out, options, &Default::default())
        })?;
        let mut file = hound::WavReader::open(&out)?;
        let all: Vec<f32> = file.samples::<f32>().collect::<Result<_, _>>()?;
        Ok(all.as_chunks::<2>().0.to_vec())
    };
    let (without, with) = (pass(false)?, pass(true)?);
    assert!(!quiet(&without));
    assert_eq!(without, with);
    Ok(())
}

#[test]
fn stems_of_direct_outputs_have_a_folder_of_their_own() -> Result<()> {
    let a = track("A", 5_000, |n| noise(n as usize));
    let mut b = track("B", 5_000, |n| noise(n as usize));
    b.lane.routing.output = Output::Port(Pair(2));
    let dir = tempdir()?;
    let out = dir.path().join("all");
    let done = stems::render(
        &song(vec![a, b]),
        &out,
        Default::default(),
        &Default::default(),
    )?;
    assert_eq!(done.files, 2);
    let inside = std::fs::read_dir(out.join("Direct outputs"))?;
    assert_eq!(inside.count(), 1);
    Ok(())
}

#[test]
fn a_blank_clip_keeps_a_pass_open_for_the_tail() -> Result<()> {
    let mut t = track("Wet", 10_000, |n| noise(n as usize));
    t.lane.sound = effect(Pair(0), Pair(0), 0);
    let short = song(vec![t]);
    let mut long = short.clone();
    long.tracks[0].lane.clips.push(Clip {
        start: 57_999,
        ..Clip::blank()
    });
    assert_eq!((short.end(), long.end()), (10_000, 58_000));
    let dir = tempdir()?;
    assert!(Print::new(&long, dir.path())?.fits(&short));
    Ok(())
}

/// A track that is only on the cue, as steady as the preview of `sample`.
fn cued() -> Session {
    let mut t = track("Cued", 48_000, |_| 0.25);
    t.lane.mute = true;
    t.lane.routing.cue = true;
    song(vec![track("Still", 48_000, |_| 0.), t])
}
#[test]
fn the_cue_is_heard_where_previews_are_and_as_loud() -> Result<()> {
    let near = |a: Frame, b: Frame| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
    let s = cued();
    for (what, section, first, want) in choices() {
        let d = taped(8, 0, 256);
        let rig = d.rig();
        rig.wire(section);
        let p = play(&rig, &s)?;
        d.run(4_000);
        let at = zero(&p) + 2_000;
        for c in [0, 2, 4, 6] {
            let heard = pair(&d, c);
            match c == usize::from(first) {
                true => assert!(near(heard[at], want), "{what}: {:?}", heard[at]),
                false => assert!(quiet(&heard), "{what}, but also on {c}"),
            }
        }
        // Another choice counts at once, while it plays.
        rig.wire(Section {
            cue: Some(Pair(6)),
            ..Section::default()
        });
        d.run(1_024);
        let last = |c| *pair(&d, c).last().unwrap();
        assert!(near(last(6), [0.25, -0.125]), "{what}: {:?}", last(6));
        assert_eq!(last(if first == 6 { 4 } else { first.into() }), [0.; 2]);
        assert_eq!(d.bench().allocated, 0, "{what}");
    }
    // A single channel has both sides of it, too.
    let d = taped(8, 0, 256);
    let rig = d.rig();
    rig.wire(Section {
        cue: Some(Mono(5)),
        ..Section::default()
    });
    let p = play(&rig, &s)?;
    d.run(4_000);
    let heard = pair(&d, 4)[zero(&p) + 2_000];
    assert!(near(heard, [0., 0.0625]), "{heard:?}");
    assert!(quiet(&pair(&d, 0)));
    Ok(())
}
/// The blend is for one place that has both the mix and the cue. The mix that
/// is heard elsewhere has nothing of it.
#[test]
fn the_blend_works_where_the_mix_and_the_cue_meet_and_nowhere_else() -> Result<()> {
    let mut s = cued();
    s.tracks[0] = track("Mix", 48_000, |_| 0.5);
    let mut section = Section::default();
    (section.phones.jack, section.phones.on) = (Pair(4), true);
    section.cue = Some(Pair(4));
    for (blend, want) in [(0., 0.5), (0.5, 0.75), (1., 0.25)] {
        s.routing.master.blend = blend;
        let d = taped(6, 0, 256);
        let rig = d.rig();
        rig.wire(section);
        let p = play(&rig, &s)?;
        d.run(4_000);
        let at = zero(&p) + 2_000;
        let (main, phones) = (pair(&d, 0)[at][0], pair(&d, 4)[at][0]);
        assert_eq!(main, 0.5, "{blend}");
        assert!((phones - want).abs() < 1e-5, "{blend}: {phones}");
    }
    Ok(())
}

#[test]
fn the_cue_is_in_no_pass_and_no_recording_of_the_master() -> Result<()> {
    let dir = tempdir()?;
    let made = |cue: bool| -> Result<(Vec<Frame>, Vec<Frame>)> {
        let mut s = song(vec![
            track("A", 48_000, |n| noise(n as usize) / 2.),
            track("B", 48_000, |n| noise(n as usize + 7) / 2.),
        ]);
        s.tracks[0].lane.sound = effect(Pair(2), Pair(2), 500);
        s.tracks[1].lane.mute = true;
        for t in &mut s.tracks {
            t.lane.routing.cue = cue;
        }
        let d = taped(8, 4, 256);
        d.bench().cable = Some(500);
        // The cue is on the outputs of the hardware, which is the worst case.
        let rig = d.rig();
        rig.wire(Section {
            cue: Some(Pair(0)),
            ..Section::default()
        });
        let print = Arc::new(Print::new(&s, dir.path())?);
        let keep = takes::Keep {
            dir: dir.path().into(),
            depth: takes::Depth::Float,
            scratch: None,
        };
        let (tap, mut reel) = takes::Tap::new(&s, Input::Master, &keep, "Master")?;
        let roll = takes::Roll {
            print: Some(print.clone()),
            taps: vec![tap],
            ..Default::default()
        };
        let mut p = Playback::on(&rig, &s, 0, false, None, roll)?;
        while !p.done() {
            d.run(256);
        }
        p.stop()?;
        drop(p);
        reel.stop()?;
        let out = dir.path().join(format!("{cue}.wav"));
        let options = mastering::Options::default();
        bay::printed(Some(print), || {
            mastering::render(&s, &out, options, &Default::default())
        })?;
        let mut file = hound::WavReader::open(&out)?;
        let all: Vec<f32> = file.samples::<f32>().collect::<Result<_, _>>()?;
        Ok((all.as_chunks::<2>().0.to_vec(), tape(&reel.files[0])?))
    };
    let (without, with) = (made(false)?, made(true)?);
    assert!(!quiet(&without.0));
    assert_eq!(without.0, with.0, "the export");
    let n = without.1.len().min(with.1.len());
    assert!(n > 40_000 && without.1[..n] == with.1[..n], "the recording");
    Ok(())
}

/// Delays of hardware are times and not beats, so a tempo that moves changes
/// nothing about them.
#[test]
fn hardware_stays_in_step_while_tempo_and_meter_change() -> Result<()> {
    use session::tempo::{parts, Meter, Point};
    let bend = |s: &mut Session| -> Result<()> {
        let point = |beat, bpm: f64, ramp| Point {
            at: parts(beat),
            bpm: bpm.into(),
            ramp,
        };
        let meter = |beat, over, under| Meter {
            at: parts(beat),
            over,
            under,
        };
        let points = [
            point(0., 90., true),
            point(1.5, 200., true),
            point(2.5, 70., false),
        ];
        s.retime(&points, &[meter(0., 4, 4), meter(1., 3, 8)])?;
        s.refit_audio()
    };
    let mut wet = track("Wet", 40_000, |n| noise(n as usize) / 2.);
    let mut other = track("Dry", 40_000, |n| -noise(n as usize) / 2.);
    // Two clips on beats, so that the curve moves them.
    for t in [&mut wet, &mut other] {
        let c = t.lane.clips[0].clone();
        t.lane.clips = vec![
            Clip {
                len: 9_000,
                ..c.clone()
            },
            Clip {
                start: RATE as u64,
                offset: 9_000,
                len: 9_000,
                ..c
            },
        ];
    }
    wet.lane.sound = effect(Pair(2), Pair(2), 1_111);
    let mut s = song(vec![wet, other]);
    bend(&mut s)?;
    assert_ne!(s.tracks[0].lane.clips[1].start, RATE as u64);
    let d = taped(6, 4, 256);
    d.bench().cable = Some(1_111);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    d.run(100_000);
    let heard = pair(&d, 0);
    assert!(quiet(&heard[zero(&p)..]));
    assert!(!quiet(&pair(&d, 2)));
    Ok(())
}

#[test]
fn a_deactivated_hardware_device_gives_its_ports_back() -> Result<()> {
    let mut wet = track("Wet", 20_000, |n| noise(n as usize) / 2.);
    wet.lane.sound = effect(Pair(2), Pair(2), 100);
    let on = song(vec![wet.clone()]);
    assert_eq!(
        (bay::spots(&on).len(), bay::needs(&on)),
        (1, vec!["Wet".into()])
    );
    let mut device = on.clone();
    device.tracks[0].lane.sound.modules[0].off = true;
    let mut whole = on.clone();
    whole.tracks[0].lane.rest.track = true;
    for (what, s) in [("device", device), ("track", whole)] {
        assert!(
            bay::spots(&s).is_empty() && bay::needs(&s).is_empty(),
            "{what}"
        );
        // It plays without them, sends nothing, and exports like any other.
        let d = taped(6, 4, 256);
        d.bench().cable = Some(100);
        let rig = d.rig();
        let p = play(&rig, &s)?;
        d.run(24_000);
        assert!(quiet(&pair(&d, 2)), "{what}");
        assert_eq!(!quiet(&pair(&d, 0)[zero(&p)..]), what == "device");
        mix(&s)?;
    }
    Ok(())
}
