// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{curve_value, export, mastering, tests::render, Frame, Graph, Playback, Speaker},
    session::{self, Device, Note, Sequence, Track, Voice, STEP},
};
use hound::{WavReader, WavWriter};
use std::path::Path;
use tempfile::tempdir;

mod depth;
mod dice;
mod blocks;
mod carried;
mod together;
mod devices;
mod effects;
mod joined;
mod later;
mod lilt;
mod modulated;
mod newer;
mod offers;
mod over;
mod patches;
mod players;
mod slices;
mod stacked;
mod strands;
mod swift;
mod voiced;

const LEN: u64 = 6000;
const HOLD: Shape = Shape::Hold;
const LINE: Shape = Shape::Linear;

fn pts(list: &[(u64, f32, Shape)]) -> Vec<Point> {
    list.iter().map(|&(a, v, s)| Point::new(a, v, s)).collect()
}
fn sound(frames: u64, f: impl Fn(u64) -> [f32; 2]) -> Result<Track> {
    let dir = tempdir()?;
    let path = dir.path().join("Source.wav");
    let mut wav = WavWriter::create(&path, session::spec())?;
    for n in 0..frames {
        for x in f(n) {
            wav.write_sample(x)?;
        }
    }
    wav.finalize()?;
    let mut t = session::import(&path)?;
    t.lane.volume = 1.;
    Ok(t)
}
fn noise(n: u64) -> f32 {
    let x = (n as u32 ^ 0x51F1).wrapping_mul(0x9E37_79B1);
    let x = (x ^ x >> 15).wrapping_mul(0x85EB_CA77);
    (x ^ x >> 13) as i32 as f32 / i32::MAX as f32 * 0.4
}
/// One track at a constant level through a neutral mixer.
fn steady(frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks.push(sound(frames, |_| [0.5, 0.25])?);
    Ok(s)
}
fn left(pcm: &[f32]) -> Vec<f32> {
    pcm.iter().step_by(2).copied().collect()
}
fn step(v: &[f32]) -> f32 {
    v.windows(2).fold(0., |a, w| a.max((w[1] - w[0]).abs()))
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs()))
}
/// The same numbers, but for what panning leaves of a silent side.
#[track_caller]
fn same(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    let other = a.iter().zip(b).position(|(x, y)| (x - y).abs() > 1e-15);
    if let Some(i) = other {
        panic!("frame {}: {} is not {}", i / 2, a[i], b[i]);
    }
}
const TRACK: Owner = Owner::Track(0);

/// A session in which every kind of parameter exists and is heard.
fn rich() -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut audio = sound(LEN, |n| [noise(n), noise(n + 77)])?;
    let l = &mut audio.lane;
    l.volume = 0.7;
    l.pan = -0.2;
    l.send = 0.3;
    l.depth = 0.2;
    l.pan_depth = 0.3;
    l.period = 0.125;
    l.chain = [Fx::Drive, Fx::Filter, Fx::Delay].map(Device::new).into();
    l.chain[2].amount = 0.0625;
    l.fx = Fx::Filter;
    use sound::{Kind, Module, Route, Source};
    let p = &mut l.sound;
    p.enabled = true;
    // A sound holds 32 modules. The kinds with files of their own have tests of
    // their own below.
    for kind in Kind::ALL.into_iter().filter(|k| !devices::own(*k)) {
        let mut m = Module::new(kind);
        // Away from neutral, so that every setting has something to do.
        let set: &[(usize, f32)] = match kind {
            Kind::Lowpass => &[(0, 0.8), (1, 9000.)],
            Kind::Bandpass => &[(0, 0.3)],
            Kind::Highpass => &[(0, 0.8), (1, 90.)],
            Kind::Eq => &[(2, 6.), (5, -6.), (8, 5.)],
            Kind::Compressor => &[(1, -40.)],
            Kind::Limiter => &[(1, 9.), (0, -9.)],
            Kind::Phaser | Kind::Tremolo => &[(2, 1.), (3, 0.2)],
            Kind::Echo => &[(1, 4.), (2, 0.), (0, 0.5)],
            Kind::Stereo => &[(1, -3.), (3, 0.5)],
            Kind::Gate => &[(1, -20.), (3, -9.), (2, 1.), (5, 1.)],
            Kind::Reverb => &[(3, 1.), (0, 0.5)],
            _ => &[],
        };
        for &(i, v) in set {
            m.params[i] = v;
        }
        p.insert(p.len().checked_sub(1), m)?;
    }
    let split = p.len() - 1;
    p.nest(split, 1, Module::new(Kind::Drive))?;
    p.routes = [
        Source::Macro1,
        Source::Macro2,
        Source::Macro3,
        Source::Macro4,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, source)| Route {
        source,
        module: p.module(i).unwrap().id,
        param: 0,
        depth: -0.2,
    })
    .collect();
    s.tracks.push(audio);
    let notes = |keys: &[u8]| -> Sequence {
        let mut q = Sequence::new(300, 1);
        for (i, &key) in keys.iter().enumerate() {
            q.notes.push(Note {
                tick: i as u32 * STEP,
                key,
                len: STEP / 2,
                velocity: 100,
                expression: Default::default(),
                ops: Default::default(),
            });
        }
        q.tidy();
        q
    };
    let mut synth = notes(&[60, 67, 72, 55]);
    (synth.osc_mix, synth.fm, synth.osc_interval) = (30, 20, 7);
    s.tracks.push(session::sequence_track(
        "Synth".into(),
        synth,
        Voice::Saw,
        0,
        &[],
    )?);
    let mut drums = notes(&[36, 42, 38, 46]);
    drums.instrument = Instrument::Drums;
    s.tracks.push(session::sequence_track(
        "Drums".into(),
        drums,
        Voice::Sine,
        0,
        &[],
    )?);
    let mut sampler = notes(&[60, 64, 48]);
    sampler.instrument = Instrument::Sampler;
    let source: Vec<f32> = (0..4000).map(noise).collect();
    sampler.sample = Some(session::Sample {
        len: 2000,
        root: 60,
    });
    s.tracks.push(session::sequence_track(
        "Sampler".into(),
        sampler,
        Voice::Sine,
        0,
        &source,
    )?);
    // One track for each half of the modular nodes.
    for preset in [0, 5, 7, 15] {
        let mut t = session::sequence_track(
            "Patched".into(),
            notes(&[48, 55, 60, 72]),
            Voice::Saw,
            0,
            &[],
        )?;
        t.lane.modular = modular::Patch::preset(preset);
        s.tracks.push(t);
    }
    for t in &mut s.tracks {
        t.lane.clips[0].len = LEN;
    }
    let group = s.routing.add("Group")?;
    let back = s.routing.add("Return")?;
    let key = routing::track_key(&mut s, 2)?;
    let send = |bus, pre| routing::Send {
        bus,
        level: 0.4,
        pre,
    };
    let keyed = routing::Dynamics {
        key,
        threshold_db: -40.,
        range_db: 9.,
        ..Default::default()
    };
    s.tracks[0].lane.routing.output = routing::Output::Bus(group);
    s.tracks[0].lane.routing.sends = vec![send(back, true)];
    s.tracks[0].lane.routing.dynamics = keyed;
    let b = &mut s.routing.buses[0];
    b.gain = 0.8;
    b.pan = 0.1;
    b.sends = vec![send(back, false)];
    b.dynamics = keyed;
    b.effects = sound::Patch::preset(3);
    s.routing.buses[1].effects = sound::Patch::preset(2);
    assert!(s.routing.valid());
    routing::check(&s)?;
    Ok(s)
}
fn owners(s: &Session) -> Vec<Owner> {
    let tracks = (0..s.tracks.len()).map(Owner::Track);
    let buses = s.routing.buses.iter().map(|b| Owner::Bus(b.id));
    tracks.chain(buses).chain([Owner::PROJECT]).collect()
}
/// Set a control, with whatever has to be rendered again for it.
fn turn(s: &mut Session, owner: Owner, p: &Param, v: f32) -> Result<()> {
    write(s, owner, p, v)?;
    if let (Owner::Track(i), Param::Instrument(_)) = (owner, p) {
        let l = &s.tracks[i].lane;
        let (seq, voice, swing) = (l.sequence.clone().unwrap(), l.voice, l.swing);
        s.tracks[i] = {
            let old = &s.tracks[i];
            let source: Vec<f32> = match seq.sample {
                Some(_) => (0..4000).map(noise).collect(),
                None => vec![],
            };
            let mut t = session::sequence_track(old.lane.name.clone(), seq, voice, swing, &source)?;
            let seq = t.lane.sequence.take();
            t.lane = old.lane.clone();
            t.lane.sequence = seq;
            t
        };
    }
    Ok(())
}

/// Whether the page of a device shows a setting as one that makes no difference.
fn resting(s: &Session, owner: Owner, p: &Param) -> bool {
    let (id, n) = match p {
        Param::Module { module, param, .. } => (*module, *param as usize),
        _ => return false,
    };
    let patch = match owner {
        Owner::Track(i) => &s.tracks[i].lane.sound,
        Owner::Bus(id) => match s.routing.buses.iter().find(|b| b.id == id) {
            Some(b) => &b.effects,
            None => return false,
        },
        _ => return false,
    };
    let m = patch.index_of(id).and_then(|i| patch.module(i));
    m.is_some_and(|m| sound::picture::idle(m, n))
}

#[test]
fn a_flat_curve_sounds_like_the_control_it_stands_for() -> Result<()> {
    let mut base = rich()?;
    // Shuffle and accents are heard only while they are on.
    (base.play.groove.on, base.play.groove.accent) = (true, 60);
    let plain = render(&base)?;
    let mut silent = vec![];
    let mut count = 0;
    for owner in owners(&base) {
        for param in list(&base, owner) {
            if param.envelope() {
                continue;
            }
            count += 1;
            // An unoptimized build only has time for some of them.
            if cfg!(debug_assertions) && count % 9 != 0 {
                continue;
            }
            let what = format!("{owner:?} {}", info(&base, owner, &param).unwrap().label());
            let now = read(&base, owner, &param).unwrap();
            let far = if info(&base, owner, &param).unwrap().scale.steps() > 0 {
                0.6
            } else {
                0.35
            };
            let v = if now > 0.5 { now - far } else { now + far };
            if let (Param::Node { kind, param: n, .. }, true) =
                (&param, super::fixed(&base, owner, &param).is_some())
            {
                // The patch is wired by it. A curve leaves it where it is.
                assert!(kind.settled(*n as usize), "{what}");
                let mut kept = base.clone();
                store(&mut kept, owner, &param, pts(&[(0, v, LINE)]))?;
                assert!(render(&kept)? == plain, "{what}");
                continue;
            }
            let mut fixed = base.clone();
            turn(&mut fixed, owner, &param, v)?;
            // Whole settings land on their nearest step.
            let v = read(&fixed, owner, &param).unwrap();
            let mut moving = base.clone();
            store(&mut moving, owner, &param, pts(&[(0, v, LINE)]))?;
            // Another tempo leaves notes to be rendered anew, as every edit does.
            for s in [&mut fixed, &mut moving] {
                if s.stale_frames() > 0 {
                    s.refit_audio()?;
                }
            }
            let a = render(&fixed).with_context(|| format!("{what} set"))?;
            let b = render(&moving).with_context(|| format!("{what} by a curve"))?;
            let error = apart(&a, &b);
            assert!(error < 2e-3, "{what}: {error}");
            let keyed = match owner {
                Owner::Track(i) | Owner::Clip(i, _) => i == 0,
                Owner::Bus(id) => id == 1,
                Owner::Slot(..) => false,
            };
            let idle = matches!(param, Param::Sidechain(_)) && !keyed;
            // So short a render only gets to the first steps of a sequence.
            let later = matches!(param, Param::Node { kind, param, .. }
                if kind.sequence() && param as usize > modular::STEP_HEAD);
            // Another tempo is another length.
            let same = a.len() == plain.len() && apart(&a, &plain) < 1e-6;
            if resting(&base, owner, &param) {
                // Its page says that it does nothing, and so it is.
                assert!(same, "{what} is heard");
                continue;
            }
            if same && !idle && !later {
                silent.push(what);
            }
        }
    }
    assert!(count > 230, "{count}");
    // Settings that rightly change nothing here: they are switched off by
    // another setting, or act on something this short render does not reach.
    println!("{silent:#?}");
    assert!(silent.len() < count / 6, "{silent:#?}");
    for name in [
        "Volume",
        "Mute",
        "Room",
        "Cutoff",
        "(1) Instrument • Interval",
    ] {
        assert!(!silent.iter().any(|s| s.ends_with(name)), "{name}");
    }
    Ok(())
}

#[test]
fn shapes_meet_their_points_and_survive_being_cut() {
    let p = pts(&[
        (100, 0.25, LINE),
        (200, 0.75, HOLD),
        (300, 0., Shape::Curve(0.5)),
        (500, 1., Shape::Curve(-0.5)),
        (700, 0., LINE),
    ]);
    let at = |f| value(&p, f).unwrap();
    assert_eq!(
        [0, 100, 150, 200, 299].map(at),
        [0.25, 0.25, 0.5, 0.75, 0.75]
    );
    assert_eq!([300, 500, 700, 9000].map(at), [0., 1., 0., 0.]);
    // The amount says which end of the way is slow.
    assert!(at(400) < 0.2 && at(600) < 0.2);
    assert!((301..500).all(|f| at(f) >= at(f - 1)) && (501..700).all(|f| at(f) <= at(f - 1)));
    assert_eq!(value(&[], 5), None);
    // A new point on the curve changes nothing about it.
    for f in [0, 100, 137, 250, 333, 499, 555, 699, 800] {
        let mut q = p.clone();
        let i = cut(&mut q, f).unwrap();
        assert_eq!(q[i].at, f);
        assert!(q.windows(2).all(|w| w[0].at < w[1].at));
        for x in 0..900 {
            let d = (value(&q, x).unwrap() - at(x)).abs();
            assert!(d < 1e-5, "cut at {f}, frame {x}: {d}");
        }
    }
    assert_eq!(Shape::bent(0.), LINE);
    assert_eq!(Shape::bent(7.).amount(), 1.);
    // Short for what is common, and exact for the rest.
    let text = serde_json::to_string(&p).unwrap();
    assert!(
        text.starts_with("[[100,0.25],[200,0.75,\"Hold\"]"),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Vec<Point>>(&text).unwrap(), p);
}

#[test]
fn every_address_round_trips_and_reads_back_what_was_written() -> Result<()> {
    let mut s = rich()?;
    for owner in owners(&s) {
        let all = list(&s, owner);
        for (i, param) in all.iter().enumerate() {
            assert!(!all[..i].contains(param), "{param:?} is listed twice");
            let text = serde_json::to_string(param)?;
            assert_eq!(&serde_json::from_str::<Param>(&text)?, param);
            let info = info(&s, owner, param).context("listed but unknown")?;
            assert!(!info.group.is_empty() && !info.name.is_empty());
            for n in [0., 0.31, 1.] {
                assert!(!info.scale.show(n).is_empty());
                let back = info.scale.norm(info.scale.plain(n));
                assert!((back - n).abs() < 1e-4 || info.scale.steps() > 0);
                write(&mut s, owner, param, n)?;
                let now = read(&s, owner, param).unwrap();
                let want = if param.envelope() { 0.5 } else { back };
                assert!((now - want).abs() < 0.02, "{param:?}: {now} for {want}");
            }
        }
        assert!(write(&mut s, owner, &Param::Send(99), 0.5).is_err());
    }
    // Whatever was written is still a valid project, in its new tempo.
    s.refit_audio()?;
    let dir = tempdir()?;
    let path = dir.path().join("all.tcs");
    s.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[0].lane, s.tracks[0].lane);
    Ok(())
}

#[test]
fn addresses_follow_their_device_and_go_quiet_without_it() -> Result<()> {
    let mut s = rich()?;
    let find = |s: &Session, owner, name: &str| {
        list(s, owner)
            .into_iter()
            .find(|p| info(s, owner, p).unwrap().label().ends_with(name))
            .unwrap()
    };
    let label = |s: &Session, owner, p: &Param| info(s, owner, p).map(|i| i.label());
    let flat = pts(&[(0, 0.5, LINE)]);
    let names = ["Filter • Cutoff", "Comp • Ratio", "Drive • Output"];
    let [filter, ratio, drive] = names.map(|n| find(&s, TRACK, n));
    let patched = Owner::Track(4);
    let node = find(&s, patched, "Filter • Q");
    for (owner, p) in [
        (TRACK, &filter),
        (TRACK, &ratio),
        (TRACK, &drive),
        (patched, &node),
    ] {
        store(&mut s, owner, p, flat.clone())?;
    }
    // Only now do the devices need lasting identities.
    let l = &mut s.tracks[0].lane;
    assert!(l.chain.iter().all(|d| d.id > 0));
    l.chain.swap(0, 1);
    l.chain.insert(0, Device::new(Fx::Filter));
    assert_eq!(
        label(&s, TRACK, &filter).as_deref(),
        Some("Device 2 Filter • Cutoff")
    );
    let l = &mut s.tracks[0].lane;
    let at = |p: &Param, s: &sound::Patch| match p {
        Param::Module { module, .. } => s.index_of(*module),
        _ => None,
    };
    let before = at(&ratio, &l.sound).unwrap();
    let after = l.sound.shift(before, 2).unwrap();
    assert_ne!(before, after);
    assert_eq!(at(&ratio, &l.sound), Some(after));
    assert!(label(&s, TRACK, &ratio).unwrap().contains("Comp"));
    s.tracks[4].lane.modular.nodes.reverse();
    assert!(label(&s, patched, &node).unwrap().contains("Filter"));

    // Gone: the curves stay, and neither sound nor break anything.
    let l = &mut s.tracks[0].lane;
    l.chain.remove(1);
    l.sound.remove(after).unwrap();
    let drive_at = at(&drive, &l.sound).unwrap();
    let m = l.sound.module_mut(drive_at).unwrap();
    *m = sound::Module {
        id: m.id,
        ..sound::Module::new(sound::Kind::Eq)
    };
    let node_at = match node {
        Param::Node { node, .. } => s.tracks[4].lane.modular.index_of(node).unwrap(),
        _ => unreachable!(),
    };
    s.tracks[4].lane.modular.remove(node_at);
    for (owner, p) in [
        (TRACK, &filter),
        (TRACK, &ratio),
        (TRACK, &drive),
        (patched, &node),
    ] {
        assert_eq!(label(&s, owner, p), None, "{p:?}");
        assert_eq!(read(&s, owner, p), None);
        assert!(write(&mut s, owner, p, 0.5).is_err());
        assert_eq!(points(&s, owner, p).as_ref(), Some(&flat));
        let c = curves(&s, owner).iter().find(|c| c.param == *p).unwrap();
        assert!(!c.label.is_empty());
    }
    let mut bare = s.clone();
    bare.tracks[0].lane.curves.clear();
    bare.tracks[4].lane.curves.clear();
    assert_eq!(render(&s)?, render(&bare)?);

    // What takes their place never takes their curves.
    let l = &mut s.tracks[0].lane;
    l.chain.push(Device::new(Fx::Filter));
    for _ in 0..3 {
        l.sound
            .insert(None, sound::Module::new(sound::Kind::Compressor))?;
    }
    let mut n = modular::Node::new(modular::Kind::Filter);
    n.id = 0;
    s.tracks[4].lane.modular.add(n)?;
    for (owner, p) in [(TRACK, &filter), (TRACK, &ratio), (patched, &node)] {
        assert_eq!(label(&s, owner, p), None, "{p:?}");
    }
    // The same for a send whose bus is removed and another one added.
    let back = s.routing.buses[1].id;
    let send = Param::Send(back);
    store(&mut s, TRACK, &send, flat.clone())?;
    routing::remove_bus(&mut s, back)?;
    assert_eq!(label(&s, TRACK, &send), None);
    let fresh = s.routing.add("Another")?;
    assert_ne!(fresh, back);
    s.tracks[0].lane.routing.sends.push(routing::Send {
        bus: fresh,
        level: 1.,
        pre: false,
    });
    assert_eq!(label(&s, TRACK, &send), None);
    // All of it can be saved and opened again.
    let dir = tempdir()?;
    let path = dir.path().join("stale.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane, s.tracks[0].lane);
    assert_eq!(open.routing, s.routing);
    assert_eq!(render(&open)?, render(&s)?);
    Ok(())
}

/// The envelopes and motion of earlier versions, as they were computed then.
fn older_envelope(l: &Lane, bpm: f64, dry: &[f32], start: u64) -> Vec<f32> {
    let mut out = dry.to_vec();
    let radians = std::f64::consts::TAU / l.period as f64;
    let modulated = l.depth != 0. || l.pan_depth != 0.;
    for (i, pair) in out.chunks_exact_mut(2).enumerate() {
        let frame = start + i as u64;
        let mut gain = curve_value(&l.automation, frame, l.stepped);
        let mut pan = if l.pan_curve.is_empty() {
            0.
        } else {
            curve_value(&l.pan_curve, frame, l.stepped)
        };
        if modulated {
            let beats = frame as f64 * bpm / (60. * RATE as f64);
            let wave = (beats * radians).sin() as f32;
            gain *= 1. - l.depth * (1. - wave) * 0.5;
            pan = (pan + l.pan_depth * wave).clamp(-1., 1.);
        }
        pair[0] *= gain * (1. - pan.max(0.));
        pair[1] *= gain * (1. + pan.min(0.));
    }
    out
}

#[test]
fn projects_from_before_open_unchanged_and_sound_the_same() -> Result<()> {
    let dir = tempdir()?;
    let mut s = steady(LEN)?;
    s.tracks[0] = sound(LEN, |n| [noise(n), noise(n + 3)])?;
    let dry = render(&s)?;
    let gains = vec![(3, 0.1), (500, 1.37), (501, 0.), (2222, 1.9), (5000, 0.3)];
    let pans = vec![(0, -0.7), (900, 0.33), (4000, -0.05), (4001, 1.)];
    for (n, (stepped, depth)) in [(false, 0.), (true, 0.), (false, 0.4), (true, 0.4)]
        .into_iter()
        .enumerate()
    {
        for (gain, pan) in [(true, true), (true, false), (false, true), (false, false)] {
            let l = &mut s.tracks[0].lane;
            l.stepped = stepped;
            (l.depth, l.pan_depth, l.period) = (depth, depth / 2., 0.25);
            l.automation = if gain { gains.clone() } else { vec![] };
            l.pan_curve = if pan { pans.clone() } else { vec![] };
            let want = older_envelope(&s.tracks[0].lane, 120., &dry, 0);
            same(&render(&s)?, &want);
            let path = dir.path().join(format!("old-{n}-{gain}-{pan}.tcs"));
            s.save(&path, false)?;
            // The file is one that an earlier version wrote and can read.
            let data = std::fs::read(&path)?;
            let end = 16 + u64::from_le_bytes(data[8..16].try_into()?) as usize;
            let header = std::str::from_utf8(&data[16..end])?;
            assert!(!header.contains("curves") && !header.contains("retired"));
            assert!(!header.contains("\"id\""));
            let open = Session::open(&path)?;
            same(&render(&open)?, &want);
            // Steps stay as hard as they were through loops.
            let mut g = Graph::new(&open, LEN - 100, true)?;
            let mut out = [[0.; 2]; BLOCK];
            g.block(&mut out)?;
            same(out[..100].as_flattened(), &want[LEN as usize * 2 - 200..]);
            same(out[100..].as_flattened(), &want[..312]);
        }
    }
    Ok(())
}

#[test]
fn envelopes_use_the_older_fields_until_they_are_bent() -> Result<()> {
    let mut s = steady(LEN)?;
    s.tracks[0].lane.pan_curve = vec![(10, -0.05), (500, 0.3)];
    let old = s.tracks[0].lane.clone();
    // Reading and storing the same thing changes no number.
    let p = points(&s, TRACK, &Param::Pan).unwrap();
    store(&mut s, TRACK, &Param::Pan, p.clone())?;
    assert_eq!(s.tracks[0].lane, old);
    let gains = pts(&[(0, 0.5, LINE), (900, 1., LINE)]);
    store(&mut s, TRACK, &Param::Gain, gains.clone())?;
    assert_eq!(s.tracks[0].lane.automation, [(0, 1.), (900, 2.)]);
    assert!(s.tracks[0].lane.curves.is_empty());
    let before = render(&s)?;
    // One switch cannot serve a held gain and a straight pan.
    let held = pts(&[(0, 0.5, HOLD), (900, 1., HOLD)]);
    store(&mut s, TRACK, &Param::Gain, held.clone())?;
    assert!(s.tracks[0].lane.automation.is_empty() && !s.tracks[0].lane.stepped);
    assert_eq!(points(&s, TRACK, &Param::Gain), Some(held));
    assert_eq!(s.tracks[0].lane.pan_curve, old.pan_curve);
    // A bend needs the new form as well, and going back to straight does not.
    let bent = pts(&[(0, 0.5, Shape::Curve(0.4)), (900, 1., LINE)]);
    store(&mut s, TRACK, &Param::Gain, bent.clone())?;
    assert_eq!(points(&s, TRACK, &Param::Gain), Some(bent));
    assert!(apart(&render(&s)?, &before) > 0.05);
    store(&mut s, TRACK, &Param::Gain, gains)?;
    assert!(s.tracks[0].lane.curves.is_empty());
    assert_eq!(render(&s)?, before);
    // The same curve in either form gives the same sound.
    let mut other = s.clone();
    other.tracks[0].lane.automation.clear();
    other.tracks[0].lane.curves.push(Curve {
        param: Param::Gain,
        label: String::new(),
        points: points(&s, TRACK, &Param::Gain).unwrap(),
    });
    assert!(apart(&render(&other)?, &before) < 1e-6);
    remove(&mut s, TRACK, &Param::Gain);
    assert_eq!(points(&s, TRACK, &Param::Gain), Some(vec![]));
    Ok(())
}

#[test]
fn values_land_on_their_frame_after_seeks_and_loops_and_tempo_changes() -> Result<()> {
    let mut s = steady(LEN)?;
    let curve = pts(&[
        (300, 0.1, LINE),
        (1300, 0.5, HOLD),
        (2001, 0.2, Shape::Curve(0.6)),
        (4003, 0.45, HOLD),
        (5500, 0.05, LINE),
    ]);
    // Each marker starts a new piece of the block in which it falls.
    for frame in [1111, 2002, 3999] {
        s.timing(session::Marker {
            frame,
            bpm: (60 + frame as u32 % 100).into(),
            meter: 3,
        })?;
    }
    let bus = s.routing.add("Bus")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    for (owner, param) in [(TRACK, Param::Volume), (Owner::Bus(bus), Param::Volume)] {
        let mut s = s.clone();
        store(&mut s, owner, &param, curve.clone())?;
        // Held steps are crossed in a short straight line from the point on.
        let want = |f: u64| {
            let soft = |at: u64, from: f32| {
                let left = 1. - (f - at + 1) as f32 / SOFT as f32;
                value(&curve, f).unwrap() + (from - value(&curve, at).unwrap()) * left
            };
            match f {
                2001..=2064 => soft(2001, 0.5),
                5500..=5563 => soft(5500, 0.45),
                _ => value(&curve, f).unwrap(),
            }
        };
        let whole = left(&render(&s)?);
        for (f, x) in whole.iter().enumerate() {
            let w = want(f as u64);
            assert!((x - w).abs() < 1e-5, "frame {f}: {x} for {w}");
        }
        for from in [1, 299, 1299, 2000, 2001, 2030, 3333, 4096, 5999] {
            let mut g = Graph::new(&s, from, false)?;
            let mut out = [[0.; 2]; BLOCK];
            let n = g.block(&mut out)?;
            for (i, f) in out[..n].iter().enumerate() {
                let w = whole[from as usize + i];
                assert!((f[0] - w).abs() < 1e-6, "seek to {from}, frame {i}");
            }
        }
        // The wrap itself is crossed smoothly, then every frame is exact.
        let mut g = Graph::new(&s, LEN - 700, true)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut heard = vec![];
        for _ in 0..40 {
            g.block(&mut out)?;
            heard.extend(out.iter().map(|f| f[0]));
        }
        for (i, x) in heard.iter().enumerate() {
            let f = (LEN as usize - 700 + i) % LEN as usize;
            if i < 700 || f >= SOFT as usize {
                assert!(
                    (x - whole[f]).abs() < 1e-5,
                    "frame {f} in pass {}",
                    i / 6000
                );
            }
        }
        assert!(step(&heard) < 0.45 / SOFT as f32 * 1.01, "{}", step(&heard));
    }
    Ok(())
}

#[test]
fn moving_parameters_leave_no_steps_in_the_signal() -> Result<()> {
    let mut s = steady(24_000)?;
    let group = s.routing.add("Group")?;
    let back = s.routing.add("Return")?;
    let l = &mut s.tracks[0].lane;
    l.routing.output = routing::Output::Bus(group);
    l.routing.sends = vec![routing::Send {
        bus: back,
        level: 0.5,
        pre: false,
    }];
    l.chain = vec![Device::new(Fx::Drive), Device::new(Fx::Delay)];
    l.chain[1].amount = 0.0625;
    l.sound.enabled = true;
    for kind in [sound::Kind::Gain, sound::Kind::Drive, sound::Kind::Stereo] {
        l.sound.insert(None, sound::Module::new(kind))?;
    }
    use modular::{Cable, Kind, Node};
    let m = &mut l.modular;
    m.enabled = true;
    for kind in [Kind::Input, Kind::Amp, Kind::Pan, Kind::Output] {
        m.add(Node::new(kind))?;
    }
    for i in 0..3 {
        m.connect(Cable {
            from: i,
            output: 0,
            to: i + 1,
            input: 0,
            amount: 1.,
        })?;
    }
    let bus = &mut s.routing.buses[0];
    bus.effects.enabled = true;
    bus.effects
        .insert(None, sound::Module::new(sound::Kind::Gain))?;
    let targets = [
        (
            TRACK,
            vec![
                "Volume",
                "Pan",
                "Mute",
                "Room",
                "To Return",
                "Tremolo",
                "Auto pan",
            ],
        ),
        (
            TRACK,
            vec![
                "Gain • Gain",
                "Gain • Balance",
                "Drive • Drive",
                "Drive • Output",
            ],
        ),
        (
            TRACK,
            vec![
                "Stereo • Mid",
                "Delay • Mix",
                "Delay • Feedback",
                "Delay • Time",
            ],
        ),
        (
            TRACK,
            vec![
                "Audio in • Gain",
                "Amplifier • Level",
                "Pan • Pan",
                "Audio out • Level",
            ],
        ),
        (
            Owner::Bus(group),
            vec!["Volume", "Pan", "Mute", "Gain • Gain"],
        ),
    ];
    let still = left(&render(&s)?);
    assert!(step(&still[9000..]) < 1e-3, "{}", step(&still[9000..]));
    let mut seen = 0;
    for (owner, names) in targets {
        for name in names {
            let all = every(&s, owner);
            let found: Vec<_> = all
                .iter()
                .filter(|p| info(&s, owner, p).unwrap().label().ends_with(name))
                .collect();
            assert!(!found.is_empty(), "{name}");
            for param in found {
                seen += 1;
                for shape in [HOLD, LINE, Shape::Curve(-1.)] {
                    if cfg!(debug_assertions) && shape != HOLD {
                        continue;
                    }
                    if shape == HOLD && param.envelope() {
                        // Kept as hard as it always was.
                        continue;
                    }
                    let mut s = s.clone();
                    let ends = [0.35, 0.65];
                    let list =
                        (0..8).map(|i| Point::new(9000 + i * 1501, ends[i as usize % 2], shape));
                    store(&mut s, owner, param, list.collect())?;
                    let out = render(&s)?;
                    let whole: Vec<_> = (0..2)
                        .map(|c| out.iter().skip(c).step_by(2).copied().collect::<Vec<_>>())
                        .collect();
                    for side in whole {
                        let part = &side[9100..];
                        let low = part.iter().fold(f32::MAX, |a, x| a.min(*x));
                        let high = part.iter().fold(f32::MIN, |a, x| a.max(*x));
                        // A step taken at once would be the whole distance.
                        let limit = (high - low) / 10. + 1e-3;
                        let worst = step(part);
                        assert!(worst < limit, "{name} {shape:?}: {worst} of {}", high - low);
                    }
                }
            }
        }
    }
    assert!(seen >= 24, "{seen}");
    Ok(())
}

/// Curves on a good part of everything, moving all the time.
fn busy() -> Result<Session> {
    let mut s = rich()?;
    for (n, owner) in owners(&s).into_iter().enumerate() {
        for (i, param) in list(&s, owner).into_iter().enumerate() {
            // Feedback and time settings build up; the rest is plenty.
            if (i + n) % 3 != 0 || param == Param::Mute {
                continue;
            }
            let k = (i * 7 + n) as u64;
            let shape = [HOLD, LINE, Shape::Curve(0.5)][i % 3];
            let points = (0..5).map(|j| {
                let v = ((k + j * 3) % 10) as f32 / 12. + 0.1;
                Point::new(k * 13 + j * 1117, v, shape)
            });
            store(&mut s, owner, &param, points.collect())?;
        }
    }
    store(
        &mut s,
        Owner::Track(1),
        &Param::Mute,
        pts(&[(0, 0., HOLD), (2500, 1., HOLD), (3700, 0., HOLD)]),
    )?;
    s.master = 0.4;
    s.timing(session::Marker {
        frame: 3001,
        bpm: 97.into(),
        meter: 3,
    })?;
    Ok(s)
}
fn wav(path: &Path) -> Result<Vec<f32>> {
    Ok(WavReader::open(path)?
        .samples::<f32>()
        .collect::<hound::Result<_>>()?)
}
fn listen(p: &Playback, speaker: &mut Speaker, frames: usize) -> Vec<Frame> {
    let mut out: Vec<Frame> = vec![];
    while out.len() < frames && !p.done() {
        let mut data = [0f32; 512];
        speaker.until_there(256);
        let n = speaker.rx.slots().min(256);
        speaker.fill(&mut data);
        out.extend(data[..n * 2].chunks_exact(2).map(|f| [f[0], f[1]]));
    }
    out.truncate(frames);
    out
}

#[test]
fn playback_export_stems_and_bounce_agree() -> Result<()> {
    let s = busy()?;
    let count: usize = owners(&s).iter().map(|o| curves(&s, *o).len()).sum();
    assert!(count > 90, "{count}");
    let dir = tempdir()?;
    let path = dir.path().join("busy.tcs");
    s.save(&path, false)?;
    let s = Session::open(&path)?;
    let mix = render(&s)?;
    assert!(mix.iter().all(|x| x.is_finite()));
    assert!(mix.iter().any(|x| x.abs() > 0.05));
    // Playback only differs by its limit at full scale.
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    let heard = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    let limited: Vec<_> = mix.iter().map(|x| x.clamp(-1., 1.)).collect();
    same(heard.as_flattened(), &limited);

    let file = dir.path().join("mix.wav");
    export(&s, &file)?;
    same(&wav(&file)?, &mix);
    let range = mastering::Options {
        range: Some((1500, 4500)),
        ..Default::default()
    };
    let file = dir.path().join("range.wav");
    mastering::render(&s, &file, range, &Default::default())?;
    // The room works on a shorter last block here, which rounds differently.
    assert!(apart(&wav(&file)?, &mix[3000..9000]) < 1e-6);

    let stems = dir.path().join("all.stems");
    export(&s, &stems)?;
    let mut sum = vec![0f32; mix.len()];
    for entry in std::fs::read_dir(&stems)? {
        let path = entry?.path();
        if path.is_file() {
            sum.iter_mut().zip(wav(&path)?).for_each(|(a, x)| *a += x);
        }
    }
    assert!(apart(&sum, &mix) < 1e-5, "{}", apart(&sum, &mix));

    // A bounce prints what comes before the fader and hands over the rest.
    for i in 0..s.tracks.len() {
        let mut after = s.clone();
        let printed = mastering::bounce(&s, i)?;
        assert!(printed.lane.curves.iter().all(|c| c.param.strip()));
        let strips = |c: &[Curve]| c.iter().filter(|c| c.param.strip()).count();
        assert_eq!(printed.lane.curves.len(), strips(&s.tracks[i].lane.curves));
        after.tracks[i].lane.mute = true;
        after.tracks[i].lane.routing.id = 0;
        after.tracks.insert(i + 1, printed);
        let d = apart(&render(&after)?, &mix);
        assert!(d < 2e-5, "track {i}: {d}");
    }
    Ok(())
}

#[test]
fn a_mute_or_a_bounce_covers_every_curve() -> Result<()> {
    // The button wins over a curve that would open the track.
    let mut s = steady(LEN)?;
    store(&mut s, TRACK, &Param::Mute, pts(&[(0, 0., HOLD)]))?;
    store(&mut s, TRACK, &Param::Volume, pts(&[(0, 0.5, LINE)]))?;
    assert!(render(&s)?.iter().any(|x| *x != 0.));
    s.tracks[0].lane.mute = true;
    assert!(render(&s)?.iter().all(|x| *x == 0.));
    // A static mute gives way to nothing, a curve mutes on its frame.
    s.tracks[0].lane.mute = false;
    store(
        &mut s,
        TRACK,
        &Param::Mute,
        pts(&[(0, 0., HOLD), (1000, 1., HOLD), (2000, 0., HOLD)]),
    )?;
    let out = left(&render(&s)?);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} {b}");
    near(out[999], 0.5);
    near(out[1031], 0.25);
    near(out[1063], 0.);
    near(out[1999], 0.);
    near(out[2063], 0.5);
    Ok(())
}

#[test]
fn running_curves_never_allocate() -> Result<()> {
    let s = busy()?;
    let mut graph = Graph::new(&s, 0, true)?;
    let mut out = [[0.; 2]; BLOCK];
    // Lists of notes find their size on the first way through.
    for _ in 0..30 {
        graph.block(&mut out)?;
    }
    for _ in 0..60 {
        let mut result = Ok(0);
        let count = crate::audio::device_tests::allocations(|| result = graph.block(&mut out));
        assert_eq!(result?, BLOCK);
        assert_eq!(count, 0);
    }
    Ok(())
}

#[test]
fn a_hand_on_a_parameter_takes_over_and_lets_go() -> Result<()> {
    let mut s = steady(48_000)?;
    let param = Param::Volume;
    store(&mut s, TRACK, &param, pts(&[(0, 0.5, LINE)]))?;
    let mut g = Graph::new(&s, 0, false)?;
    let heard = std::cell::RefCell::new(vec![]);
    let run = |g: &mut Graph, blocks: usize| -> Result<f32> {
        let mut out = [[0.; 2]; BLOCK];
        for _ in 0..blocks {
            g.block(&mut out)?;
            heard.borrow_mut().extend(out.iter().map(|f| f[0]));
        }
        Ok(out[BLOCK - 1][0])
    };
    assert!((run(&mut g, 4)? - 0.5).abs() < 1e-6);
    g.line(TRACK, &param, |l| l.touch(Some(0.1)));
    assert!((run(&mut g, 4)? - 0.1).abs() < 1e-6);
    // An edited curve waits until the hand is gone.
    let data = Data {
        points: pts(&[(0, 0.9, LINE)]),
        ..Data::default()
    };
    g.line(TRACK, &param, |l| l.set(data.clone()));
    assert!((run(&mut g, 4)? - 0.1).abs() < 1e-6);
    g.line(TRACK, &param, |l| l.touch(None));
    assert!((run(&mut g, 4)? - 0.9).abs() < 1e-6);
    // Without points the control itself is heard, and may be moved.
    g.line(TRACK, &param, |l| l.set(Data::default()));
    assert!((run(&mut g, 4)? - 0.5).abs() < 1e-6);
    g.set_controls(
        0,
        trackcraft_native::mixer::Controls {
            volume: 0.4,
            pan: 0.,
            mute: false,
            solo: false,
        },
    );
    assert!((run(&mut g, 4)? - 0.2).abs() < 1e-6);
    // Nothing of this makes a click.
    let worst = step(&heard.borrow());
    assert!(worst < 1. / 300., "{worst}");
    // The older envelopes can be held in the same way.
    g.line(TRACK, &Param::Gain, |l| l.touch(Some(0.25)));
    assert!((run(&mut g, 4)? - 0.1).abs() < 1e-6);
    Ok(())
}

#[test]
fn live_changes_reach_playback() -> Result<()> {
    let mut s = steady(200_000)?;
    let param = Param::Volume;
    store(&mut s, TRACK, &param, vec![])?;
    let (mut p, mut speaker) = Playback::prepare(&s, 0, false, RATE, 0)?;
    assert!((listen(&p, &mut speaker, 1000)[999][0] - 0.5).abs() < 1e-6);
    p.touch(TRACK, &param, Some(0.25));
    let heard = listen(&p, &mut speaker, 20_000);
    assert!((heard[19_999][0] - 0.25).abs() < 1e-6);
    store(&mut s, TRACK, &param, pts(&[(0, 0.75, LINE)]))?;
    p.curve(&s, TRACK, &param);
    p.touch(TRACK, &param, None);
    let heard = listen(&p, &mut speaker, 20_000);
    assert!((heard[19_999][0] - 0.75).abs() < 1e-6);
    // A replaced graph goes on from the same value.
    assert!(p.replace_graph(&s, false)?);
    let more = listen(&p, &mut speaker, 20_000);
    assert!(more.iter().all(|f| (f[0] - 0.75).abs() < 1e-6));
    drop(speaker);
    p.stop()
}

#[test]
fn a_clip_takes_its_curves_along() -> Result<()> {
    let mut s = steady(LEN)?;
    let clip = |start, offset, len| session::Clip {
        start,
        offset,
        len,
        ..Default::default()
    };
    s.tracks[0].lane.clips = vec![clip(0, 0, 2000), clip(2000, 1000, 2000)];
    let at = Owner::Clip(0, 1);
    // Times are the timeline's to whoever edits them, the source's in the file.
    let curve = pts(&[
        (2300, 0.2, Shape::Curve(0.5)),
        (3300, 0.4, HOLD),
        (3600, 0.1, LINE),
    ]);
    store(&mut s, at, &Param::Gain, curve.clone())?;
    assert_eq!(points(&s, at, &Param::Gain), Some(curve.clone()));
    assert_eq!(s.tracks[0].lane.clips[1].curves[0].points[0].at, 1300);
    store(
        &mut s,
        TRACK,
        &Param::Gain,
        pts(&[(0, 0.5, LINE), (6000, 0.3, LINE)]),
    )?;
    let track = |f: u64| 0.5 - 0.2 * f as f32 / 6000.;
    let out = left(&render(&s)?);
    for f in (0..2000).chain(2064..3600).chain(3664..4000) {
        let want = match f {
            0..2000 => track(f),
            _ => value(&curve, f).unwrap(),
        };
        let x = out[f as usize];
        assert!((x - want).abs() < 1e-5, "frame {f}: {x} for {want}");
    }
    assert!(step(&out) < 0.4 / SOFT as f32, "{}", step(&out));

    // Split anywhere, nothing changes. Not even where a bend is cut.
    for frame in [2001, 2700, 3300, 3400, 3999] {
        let mut split = s.clone();
        assert!(split.tracks[0].split(1, frame));
        let d = apart(&left(&render(&split)?), &out);
        assert!(d < 1e-5, "split at {frame}: {d}");
        // What one half does not show, it does not lose either.
        let half = Owner::Clip(0, 2);
        let shown = points(&split, half, &Param::Gain).unwrap();
        assert!(shown.iter().all(|p| p.at >= frame));
        store(&mut split, half, &Param::Gain, shown)?;
        let c = &split.tracks[0].lane.clips[2].curves[0].points;
        assert!(c.iter().any(|p| p.at == 1300));
    }
    // Moved and repeated, it sounds the same in its new place.
    let mut two = s.clone();
    two.tracks[0].lane.clips[0].len = 1000;
    let mut copy = two.tracks[0].lane.clips[1].clone();
    copy.start = 4000;
    two.tracks[0].lane.clips[1].start = 1000;
    two.tracks[0].lane.clips.push(copy);
    let heard = left(&render(&two)?);
    for i in 64..2000 {
        assert!((heard[1000 + i] - out[2000 + i]).abs() < 1e-5, "{i}");
        assert!((heard[4000 + i] - out[2000 + i]).abs() < 1e-5, "{i}");
    }
    // Trimmed from the left, the rest stays where the audio is.
    let mut trim = s.clone();
    let c = &mut trim.tracks[0].lane.clips[1];
    (c.start, c.offset, c.len) = (2500, 1500, 1500);
    let heard = left(&render(&trim)?);
    for f in 2564..4000 {
        assert!((heard[f] - out[f]).abs() < 1e-5, "{f}");
    }

    // Any parameter ahead of the fader, also without a curve on the track.
    let mut s = rich()?;
    let c = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.clips = vec![
        session::Clip {
            len: 3000,
            ..c.clone()
        },
        session::Clip {
            start: 3000,
            offset: 3000,
            len: 3000,
            ..c
        },
    ];
    let at = Owner::Clip(0, 0);
    assert!(list(&s, at).iter().all(|p| !p.strip()));
    assert!(store(&mut s, at, &Param::Volume, vec![]).is_err());
    let drive = list(&s, at)
        .into_iter()
        .find(|p| info(&s, at, p).unwrap().label() == "Device 1 Drive • Drive")
        .unwrap();
    let plain = render(&s)?;
    store(&mut s, at, &drive, pts(&[(0, 0.9, LINE)]))?;
    let moved = render(&s)?;
    assert!(apart(&moved[..4000], &plain[..4000]) > 1e-3);
    let bounced = mastering::bounce(&s, 0)?;
    assert!(bounced.lane.clips.iter().all(|c| c.curves.is_empty()));
    let mut after = s.clone();
    after.tracks[0].lane.mute = true;
    after.tracks[0].lane.routing.id = 0;
    after.tracks.insert(1, bounced);
    assert!(apart(&render(&after)?, &moved) < 2e-5);
    let dir = tempdir()?;
    let path = dir.path().join("clips.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane, s.tracks[0].lane);
    assert_eq!(render(&open)?, moved);
    // A stretch takes the points to where their sound went.
    let c = &s.tracks[0].lane.clips[0];
    let far = remap(c, |f| 10_000 + f * 2);
    assert_eq!(far[0].points[0].at, 10_000);
    Ok(())
}

#[test]
fn damaged_curves_are_refused() -> Result<()> {
    let s = steady(LEN)?;
    let dir = tempdir()?;
    let curve = |points| Curve {
        param: Param::Volume,
        label: "Volume".into(),
        points,
    };
    let bad = [
        vec![curve(pts(&[(5, 0.5, LINE), (5, 0.6, LINE)]))],
        vec![curve(pts(&[(5, 1.5, LINE)]))],
        vec![curve(pts(&[(5, 0.5, Shape::Curve(3.))]))],
        vec![curve(pts(&[(MAX_FRAMES + 1, 0.5, LINE)]))],
        vec![curve(vec![]), curve(vec![])],
    ];
    for (i, curves) in bad.into_iter().enumerate() {
        assert!(!valid(&curves));
        let mut s = s.clone();
        s.tracks[0].lane.curves = curves;
        let path = dir.path().join(format!("{i}.tcs"));
        s.save(&path, false)?;
        assert!(Session::open(&path).is_err());
    }
    Ok(())
}

#[test]
fn devices_follow_the_same_curve_from_any_starting_point() -> Result<()> {
    let mut s = steady(LEN)?;
    let l = &mut s.tracks[0].lane;
    l.chain = vec![Device::new(Fx::Drive)];
    l.sound.enabled = true;
    l.sound
        .insert(None, sound::Module::new(sound::Kind::Gain))?;
    l.modular = modular::Patch::preset(7);
    l.modular
        .nodes
        .retain(|n| matches!(n.kind, modular::Kind::Input | modular::Kind::Output));
    l.modular.cables = vec![modular::Cable {
        from: 0,
        output: 0,
        to: 4,
        input: 0,
        amount: 1.,
    }];
    let curve = pts(&[
        (0, 0.5, LINE),
        (2000, 0.7, HOLD),
        (3000, 0.55, Shape::Curve(0.4)),
        (5000, 0.75, LINE),
    ]);
    for name in ["Drive • Drive", "Gain • Gain", "Audio out • Level"] {
        let all = list(&s, TRACK);
        let label = |p: &&Param| info(&s, TRACK, p).unwrap().label().ends_with(name);
        let param = all.iter().find(label).unwrap();
        let scale = info(&s, TRACK, param).unwrap().scale;
        let mut s = s.clone();
        store(&mut s, TRACK, param, curve.clone())?;
        let whole = left(&render(&s)?);
        // Compare with the control set by hand to what the curve says there.
        for frame in [15, 1007, 2063, 4015, 5999] {
            let mut fixed = s.clone();
            fixed.tracks[0].lane.curves.clear();
            write(&mut fixed, TRACK, param, value(&curve, frame).unwrap())?;
            let want = left(&render(&fixed)?)[frame as usize];
            let got = whole[frame as usize];
            assert!((got - want).abs() < 2e-3, "{name} {frame}: {got} {want}");
        }
        assert!(scale.plain(0.7) != scale.plain(0.5));
        for from in [16, 1999, 2010, 4097] {
            let mut g = Graph::new(&s, from, false)?;
            let mut out = [[0.; 2]; BLOCK];
            g.block(&mut out)?;
            for (i, f) in out.iter().enumerate().skip(TICK as usize) {
                let d = (f[0] - whole[from as usize + i]).abs();
                assert!(d < 1e-5, "{name} from {from}, frame {i}: {d}");
            }
        }
        let mut g = Graph::new(&s, LEN - 300, true)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut heard = vec![];
        for _ in 0..20 {
            g.block(&mut out)?;
            heard.extend(out.iter().map(|f| f[0]));
        }
        let settled = 300 + SOFT as usize + TICK as usize;
        for (i, x) in heard.iter().enumerate().skip(settled) {
            let d = (x - whole[i - 300]).abs();
            assert!(d < 1e-5, "{name} in the loop, frame {}: {d}", i - 300);
        }
    }
    Ok(())
}

#[test]
fn notes_play_live_as_they_are_rendered() -> Result<()> {
    let mut s = rich()?;
    s.tracks[1].lane.sound = Default::default();
    // Clips that begin in the middle of a note, overlap and repeat.
    for t in &mut s.tracks[1..4] {
        let whole = t.lane.clips[0].clone();
        let clip = |start, offset, len| session::Clip {
            start,
            offset,
            len,
            ..whole.clone()
        };
        t.lane.clips = vec![
            clip(0, 0, 3000),
            clip(2000, 700, 2500),
            clip(4500, 5000, 1500),
        ];
        t.lane.clips[1].fade_in = Some((700, 1700));
    }
    let tones = [Tone::Attack, Tone::Release, Tone::Interval, Tone::PhaseMod];
    for i in 1..4 {
        let mut one = s.clone();
        one.tracks = vec![s.tracks[i].clone()];
        one.routing = Default::default();
        let file = render(&one)?;
        assert!(file.iter().any(|x| x.abs() > 0.02));
        for tone in tones {
            let param = Param::Instrument(tone);
            let Some(v) = read(&one, TRACK, &param) else {
                continue;
            };
            let mut live = one.clone();
            store(&mut live, TRACK, &param, pts(&[(0, v, LINE)]))?;
            let d = apart(&render(&live)?, &file);
            assert!(d < 1e-3, "track {i} {tone:?}: {d}");
        }
    }
    // A moving interval is the same whether played through or entered late.
    let mut one = s.clone();
    one.tracks = vec![s.tracks[1].clone()];
    one.routing = Default::default();
    let bend = pts(&[(0, 0.5, LINE), (3000, 0.9, LINE), (6000, 0.2, LINE)]);
    store(&mut one, TRACK, &Param::Instrument(Tone::Interval), bend)?;
    let whole = render(&one)?;
    for from in [1, 1234, 2999, 4700] {
        let mut g = Graph::new(&one, from, false)?;
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        let part = &whole[from as usize * 2..][..BLOCK * 2];
        let d = apart(out.as_flattened(), part);
        assert!(d < 1e-3, "from {from}: {d}");
    }
    Ok(())
}

#[test]
fn a_clip_turned_around_plays_its_curves_backwards() {
    let len = 4000u64;
    let c = session::Clip {
        start: 50,
        offset: 1000,
        len,
        curves: vec![Curve {
            param: Param::Gain,
            label: String::new(),
            points: pts(&[
                (500, 0.9, LINE),
                (1500, 0.2, HOLD),
                (2500, 0.8, Shape::Curve(0.6)),
                (3500, 0.4, LINE),
                (4200, 0.6, LINE),
            ]),
        }],
        ..Default::default()
    };
    let old = &c.curves[0].points;
    let place = |at: u64| 9000 + (1000 + len - 1 - at);
    let back = mirror(&c, place);
    assert!(valid(&back));
    for at in 1000..1000 + len {
        let (x, y) = (value(old, at), value(&back[0].points, place(at)));
        assert!((x.unwrap() - y.unwrap()).abs() < 1e-5, "{at}: {x:?} {y:?}");
    }
    // And forwards again.
    let c2 = session::Clip {
        offset: 9000,
        curves: back,
        ..c.clone()
    };
    let again = mirror(&c2, |at| 1000 + (9000 + len - 1 - at));
    for at in 1000..1000 + len {
        let (x, y) = (value(old, at), value(&again[0].points, at));
        assert!((x.unwrap() - y.unwrap()).abs() < 1e-5, "{at}: {x:?} {y:?}");
    }
}
