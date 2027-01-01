// SPDX-License-Identifier: GPL-3.0-or-later
//! Launched clips with what belongs to them: warped and shaped audio, curves
//! that move the track while they play, and hands that write curves meanwhile.
//! All of it has to sound as the same clips do in the arrangement.
use super::{notes::*, *};
use crate::audio::{
    automation::{self, Knob, Owner, Param, Place, Point, Shape, Tone, Written},
    instruments::{factory, zones, Kind, Patch},
    mastering, stems,
};
use session::{
    bank,
    elastic::Edit,
    level::Fade,
    notefx::{Chain, Device, Kind as Effect},
    sequence::instrument_track,
    stretch::{Mode as Stretch, Tail},
    Sequence, Voice,
};

fn point(at: u64, value: f32, shape: Shape) -> Point {
    Point::new(at, value, shape)
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let gaps = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    gaps.fold(0., f32::max)
}
fn left(s: &Session) -> Result<Vec<f32>> {
    Ok(render(s)?.into_iter().step_by(2).collect())
}
/// Hits over a chord that differ between the channels.
fn loop_of(frames: u64) -> Result<session::Track> {
    let mut t = session::create("Loop".into(), |w| {
        for n in 0..frames {
            let hit = ((n * 7919 % 601) as f32 / 300. - 1.) * (-((n % 12_000) as f32) / 900.).exp();
            let hum = (n as f32 * 0.021).sin() * 0.2;
            w.write_sample(hit * 0.4 + hum)?;
            w.write_sample(hit * 0.3 - hum)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
/// The arrangement clip of the first track, launched on the first frame.
fn launched(s: &Session, frames: usize) -> Result<Vec<f32>> {
    let mut s = s.clone();
    let slot = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.slots = Some(vec![Some(slot)]);
    s.set_launch_quantum(Quantum::Off);
    let (tx, _rx) = mpsc::channel();
    let mut graph = Graph::new(&s, 0, false)?;
    graph.open_with(Some((Some(0), 0)), &tx);
    let mut out = vec![];
    let mut block = [[0.; 2]; BLOCK];
    while out.len() < frames * 2 {
        let n = graph.block(&mut block)?;
        ensure!(n > 0, "The transport ended");
        out.extend_from_slice(block[..n].as_flattened());
    }
    out.truncate(frames * 2);
    Ok(out)
}
/// The first clip of the first track again and again from the start.
fn repeated(s: &Session, times: u64) -> Session {
    let mut s = s.clone();
    let clips = &mut s.tracks[0].lane.clips;
    let one = clips[0].clone();
    *clips = (0..times)
        .map(|k| Clip {
            start: k * one.len,
            ..one.clone()
        })
        .collect();
    s
}

#[test]
fn launched_audio_is_stretched_shaped_and_reversed_as_in_the_arrangement() -> Result<()> {
    for (k, mode) in Stretch::ALL.into_iter().enumerate() {
        let mut s = Session {
            master: 1.,
            tracks: vec![loop_of(96_000)?],
            ..Session::default()
        };
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(0, 0, Edit::Tail(Tail::Loop))?;
        s.elastic(0, 0, Edit::Length(120_000))?;
        if mode != Stretch::Raw {
            s.elastic(0, 0, Edit::Pitch(-200))?;
        }
        if matches!(mode, Stretch::Stretch | Stretch::Slice) {
            s.elastic(0, 0, Edit::Bend(vec![(5_000, 0), (70_000, 300)]))?;
        }
        if k % 2 == 1 {
            s.elastic(0, 0, Edit::Reverse)?;
        }
        let c = &mut s.tracks[0].lane.clips[0];
        (c.level.gain, c.level.pan) = (0.7, 0.3);
        c.level.envelope = vec![(c.offset + 9_000, 1.), (c.offset + 90_000, 0.2)];
        c.level.shape = (Fade::Power, Fade::Smooth);
        s.edit(0, 0, "Fade in", 7_000)?;
        s.edit(0, 0, "Fade out", 11_000)?;
        // Its part, and slices of it, too.
        for sliced in [false, true] {
            let mut s = s.clone();
            if sliced {
                s.slice(0, 0, &[33_000, 80_001])?;
                s.tracks[0].lane.clips.remove(0);
                s.tracks[0].lane.clips[0].start = 0;
            }
            let len = s.tracks[0].lane.clips[0].len as usize;
            let want = render(&repeated(&s, 3))?;
            assert!(want.iter().any(|x| x.abs() > 0.05));
            let heard = launched(&s, len * 3)?;
            assert!(heard == want, "{mode:?}, sliced: {sliced}");
        }
    }
    Ok(())
}

#[test]
fn a_clips_curve_starts_over_with_the_clip_and_goes_on_when_legato() -> Result<()> {
    // A steady signal shows the gain itself.
    let mut t = session::create("One".into(), |w| {
        (0..600_000).try_for_each(|_| Ok(w.write_sample(0.5)?))
    })?;
    t.lane.volume = 1.;
    t.lane.clips[0].len = 48_000;
    let gain = |a: f32, b: f32| automation::Curve {
        param: Param::Gain,
        label: String::new(),
        points: vec![
            point(100_000, a, Shape::Linear),
            point(110_000, b, Shape::Linear),
        ],
    };
    let curved = |legato: bool, curve| {
        let mut c = with(clip(100_000, 10_000), |c| c.legato = legato);
        c.curves = vec![curve];
        Some(c)
    };
    t.lane.slots = Some(vec![
        curved(false, gain(0., 0.5)),
        curved(true, gain(0.5, 0.)),
        Some(clip(100_000, 10_000)),
    ]);
    // The track's own curve, where no clip has one.
    t.lane.automation = vec![(0, 0.5)];
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.set_launch_quantum(Quantum::Off);
    let mut rig = Rig::new(&s, 0, false)?;
    for (at, c) in [
        (2_000, Command::Press(0, 0)),
        (28_000, Command::Press(0, 1)),
        (50_000, Command::Press(0, 0)),
        (61_000, Command::Press(0, 2)),
        (70_000, Command::Return(None)),
    ] {
        rig.run(at)?;
        rig.send(c);
    }
    rig.run(90_000)?;
    let events = rig.events();
    let from: Vec<u64> = events.iter().map(|e| e.frame).collect();
    let near = |frame: u64, want: f32| {
        // The signal is half scale, and the gain runs up to two.
        let x = rig.at(frame);
        assert!((x - want).abs() < 2e-4, "{frame}: {x}, not {want}");
    };
    near(1_000, 0.25);
    let ramp = |k: u64| (k % 10_000) as f32 / 10_000. * 0.5;
    for k in [200, 5_000, 9_990, 10_200, 17_000, 25_000] {
        near(from[0] + k, ramp(k));
    }
    // Legato takes over the place, so the falling curve starts in the middle.
    let had = from[1] - from[0];
    for k in [300, 4_000, 15_000] {
        near(from[1] + k, 0.5 - ramp(had + k));
    }
    // A launch starts the curve over, and a clip without one leaves the track
    // its own.
    near(from[2] + 5_000, ramp(5_000));
    near(from[3] + 5_000, 0.25);
    // The print has all of it.
    let mut printed = s.clone();
    let end = rig.heard.len().min(90_000);
    printed.capture_laps(&events, end as u64, false)?;
    let mix = left(&printed)?;
    let most = apart(&rig.heard[..end], &mix);
    assert!(most < 2e-5, "{most}");
    Ok(())
}

/// Curves for every slot clip of a track, and now and then one for the track.
fn dress(s: &mut Session, track: usize, params: &[Param], any: &mut impl FnMut(u64) -> u64) {
    let mut curve = |param: &Param, from: u64, len: u64| {
        let shape = |k| match k {
            0 => Shape::Hold,
            1 => Shape::Linear,
            _ => Shape::Curve(0.6),
        };
        let mut at = from;
        let mut points = vec![];
        for _ in 0..2 + any(4) {
            points.push(point(at, any(1001) as f32 / 1000., shape(any(3))));
            at += 1 + any(len / 2);
        }
        automation::Curve {
            param: param.clone(),
            label: String::new(),
            points,
        }
    };
    let lane = &mut s.tracks[track].lane;
    let slots = lane.slots.iter_mut().flatten().flatten();
    for (k, c) in slots.chain(&mut lane.clips).enumerate() {
        for (n, p) in params.iter().enumerate() {
            if (k + n) % 3 != 2 {
                c.curves.push(curve(p, c.offset, c.len));
            }
        }
    }
    let mine = curve(&params[0], 0, 200_000);
    match params[0] {
        Param::Gain => {}
        _ => lane.curves.push(mine),
    }
}

#[test]
fn any_performance_with_curves_prints_what_was_heard() -> Result<()> {
    let quick = cfg!(debug_assertions);
    for seed in 0..if quick { 5 } else { 20u64 } {
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(seed + 7_000, n) % most
        };
        let mut s = full_stage()?;
        if seed % 3 == 1 {
            uneven(&mut s, seed % 2 == 1)?;
        }
        // The first track plays through effects, the second has an instrument
        // of the collection, and the third plays what is written.
        let mut seq = s.tracks[1].sequence()?;
        let kind = Kind::ALL[seed as usize % 5];
        let mut patch = factory(kind).swap_remove(0);
        patch.set("lfo1.restart", 1.);
        seq.play_with(patch);
        s.reinstrument(1, seq, vec![])?;
        let tones = [
            Tone::Attack,
            Tone::Release,
            Tone::SecondSine,
            Tone::Interval,
        ];
        let tones = tones.map(Param::Instrument);
        dress(&mut s, 0, &tones[..2], &mut any);
        if seed % 2 == 0 {
            dress(&mut s, 2, &tones[1..], &mut any);
        }
        let next = Kind::ALL[(seed as usize + 3) % 5];
        let params = |kind: Kind| -> Vec<Param> {
            let own = |id: &str| Param::Patch {
                kind,
                id: id.into(),
            };
            match kind {
                Kind::Polysynth | Kind::Wavetable => ["filter.cutoff", "amp_env.release"],
                Kind::Organ => ["low.bar16", "speaker.depth"],
                _ => ["to1.from2", "op1_env.release"],
            }
            .map(own)
            .into()
        };
        dress(&mut s, 1, &params(kind), &mut any);
        if seed % 2 == 1 {
            let mut seq = s.tracks[2].sequence()?;
            seq.play_with(factory(next).swap_remove(0));
            s.reinstrument(2, seq, vec![])?;
            dress(&mut s, 2, &params(next), &mut any);
        }
        for i in 0..3 {
            let all = automation::lines(&s, Owner::Track(i));
            ensure!(all.iter().any(|l| l.param.played()), "nothing moves");
            assert!(s.written(i).is_err());
        }
        // Settings are read every 16 frames. What comes into effect between two
        // of them is known to a print before, and to a player only then.
        let bound = (BLEND, if seed % 3 == 1 { 1e-2 } else { 5e-4 });
        assert_random_play_within(&mut s, &mut any, &format!("seed {seed}, {kind:?}"), bound)?;
    }
    Ok(())
}

#[test]
fn curves_on_devices_and_envelopes_print_as_heard_over_loops_and_regions() -> Result<()> {
    for (round, region) in [None, Some((30_000, 77_777))].into_iter().enumerate() {
        let mut t = loop_of(400_000)?;
        t.lane.chain = vec![session::Device::new(Fx::Drive)];
        t.lane.clips[0].len = 100_000;
        t.lane.slots = Some(
            (0..4)
                .map(|k| {
                    Some(with(clip(100_000 + k * 50_000, 40_000 + k * 1_111), |c| {
                        c.legato = k == 2;
                    }))
                })
                .collect(),
        );
        let mut s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        s.cycle = region;
        s.set_launch_quantum(Quantum::Off);
        let drive = automation::device_param(&s.tracks[0].lane, 0, Knob::Amount).unwrap();
        automation::settle(&mut s, Owner::Track(0), &drive);
        let mut n = 0;
        let mut any = |most: u64| {
            n += 1;
            session::notefx::hash(round as u64 + 99, n) % most
        };
        // Devices look at their settings every 16 frames, counted on the
        // timeline. A loop of such a length moves that, and steps would show
        // it, so there only the envelopes are compared.
        let params = [Param::Gain, Param::Pan, drive.clone()];
        let count = if region.is_some() { 2 } else { 3 };
        dress(&mut s, 0, &params[..count], &mut any);
        let mut rig = Rig::new(&s, 0, true)?;
        for (at, c) in [
            (150_000, Command::Press(0, 0)),
            (260_000, Command::Press(0, 2)),
            (400_000, Command::Halt(None)),
            (420_000, Command::Press(0, 1)),
            (500_000, Command::Return(None)),
            (640_000, Command::Press(0, 3)),
        ] {
            rig.run(at)?;
            rig.send(c);
        }
        rig.run(700_000)?;
        let mut printed = s.clone();
        printed.capture_laps(&rig.events(), 700_000, true)?;
        assert_eq!(printed.cycle, s.cycle);
        let mix = left(&printed)?;
        let (from, to) = s.cycle_range();
        let mut worst = (0f32, 0);
        for (n, x) in rig.heard[..700_000].iter().enumerate() {
            // Playback jumps where the loop starts over, a print crosses over.
            let past = (n as u64).checked_sub(to).map(|k| k % (to - from));
            if past.is_some_and(|k| k < 200) {
                continue;
            }
            let gap = (x - mix[n]).abs();
            if gap > worst.0 {
                worst = (gap, n);
            }
        }
        assert!(worst.0 < 2e-3, "{region:?}: {worst:?}");
        // What lies behind the performance is as it was.
        let rest = &printed.tracks[0].lane.clips;
        assert!(rest.iter().all(|c| c.end() <= 700_000.max(s.end())));
    }
    Ok(())
}

#[test]
fn slots_that_change_while_they_play_take_their_curves_along() -> Result<()> {
    let mut s = tones()?;
    s.set_launch_quantum(Quantum::Off);
    let curve = |v: f32| automation::Curve {
        param: Param::Gain,
        label: String::new(),
        points: vec![point(0, v, Shape::Linear)],
    };
    let slot = |s: &mut Session, v: f32| -> Result<()> {
        s.edit_slot(0, 0, |c| c.curves = vec![curve(v)])
    };
    slot(&mut s, 0.5)?;
    let plain = s.clone();
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(10_000)?;
    let old = s.clone();
    slot(&mut s, 0.25)?;
    let bank = performance::Bank::new(0, Some(&old.tracks[0]), &s.tracks[0], &s)?;
    rig.send(Command::Bank(Box::new(bank)));
    rig.run(20_000)?;
    // Another graph goes on with the same clip and the same curve.
    let mut next = Graph::new(&s, 0, false)?;
    assert!(next.adopt(&mut rig.graph));
    let at = rig.graph.cursor.position();
    next.cursor.seek(at).map_err(|_| anyhow!("seek"))?;
    rig.graph = next;
    rig.run(30_000)?;
    let mut still = Rig::new(&plain, 0, false)?;
    still.send(Command::Press(0, 0));
    still.run(30_000)?;
    let (x, y) = (&rig.heard, &still.heard);
    assert!(x[..10_000] == y[..10_000]);
    for n in 10_600..30_000 {
        assert!((x[n] - y[n] * 0.5).abs() < 1e-5, "{n}: {} {}", x[n], y[n]);
    }
    // The change itself is no step.
    assert!(steepest(&x[9_000..12_000]) < 0.03);
    Ok(())
}

// ------------------------------------------------------ settings that move

/// A bar of chords on an instrument of the collection.
fn phrase(kind: Kind) -> Result<session::Track> {
    let mut seq = Sequence::new(120, 1);
    let keys: [u8; 4] = if kind == Kind::Drums {
        [36, 38, 42, 46]
    } else {
        [48, 55, 60, 64]
    };
    seq.notes = keys
        .iter()
        .enumerate()
        .map(|(i, &key)| note(i as u32 * 400, key, 600))
        .collect();
    let mut patch = factory(kind).swap_remove(0);
    let mut samples = vec![];
    if kind == Kind::Sampler {
        let tone: Vec<f32> = (0..60_000)
            .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.4)
            .collect();
        samples = vec![bank::keep(&tone)?];
        patch.zones = zones::map(&[("a A2".into(), 30_000)]);
        patch.zones[0].repeat = Some((8_000, 21_000));
    }
    seq.play_with(patch);
    let mut t = instrument_track("Keys".into(), seq, 0, samples)?;
    t.lane.volume = 1.;
    Ok(t)
}
fn alone(t: session::Track) -> Session {
    Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    }
}
/// Something that has the notes played live, and changes none of them.
fn played(s: &Session) -> Result<Session> {
    let mut s = s.clone();
    let mut seq = s.tracks[0].sequence()?;
    seq.fx = Chain(vec![Device::new(Effect::Transpose)]);
    s.resequence(0, seq, Voice::Sine, 0)?;
    Ok(s)
}

#[test]
fn every_setting_of_every_instrument_has_an_address() -> Result<()> {
    for kind in Kind::ALL {
        let plain = alone(phrase(kind)?);
        let owner = Owner::Track(0);
        let all = automation::list(&plain, owner);
        let layout = kind.layout();
        let mut s = plain.clone();
        for i in 0..layout.len() {
            let p = Param::Patch {
                kind,
                id: layout.id(i),
            };
            let info = automation::info(&s, owner, &p).context("no address")?;
            // Empty pads and knobs without a use are not offered.
            let patch = plain.tracks[0].lane.sequence.as_ref().unwrap();
            let patch = patch.patch.as_ref().unwrap();
            let id = layout.id(i);
            let pad = id.strip_prefix("pad").and_then(|x| x.split('.').next());
            let quiet = pad.is_some_and(|n| {
                let pad = n.parse::<usize>().unwrap() - 1;
                patch.pad_name(pad).is_none() || {
                    let knob = ["a", "b", "c", "d", "e", "f"]
                        .iter()
                        .position(|k| layout.id(i).ends_with(&format!(".{k}")));
                    knob.is_some_and(|k| patch.pad_knobs(pad)[k] == "-")
                }
            });
            assert_eq!(all.contains(&p), !quiet, "{} {}", layout.id(i), info.name);
            // Values land where they were read, and stay inside their range.
            for v in [0., 0.3, 1.] {
                automation::write(&mut s, owner, &p, v)?;
                let now = automation::read(&s, owner, &p).context("unread")?;
                let steps = info.scale.steps() as f32;
                let near = if steps > 0. { 0.51 / steps } else { 1e-3 };
                assert!((now - v).abs() <= near, "{}: {v} {now}", layout.id(i));
                automation::write(&mut s, owner, &p, now)?;
                assert_eq!(automation::read(&s, owner, &p), Some(now));
            }
        }
        // The address survives the file, and means nothing on another kind.
        let p = Param::Patch {
            kind,
            id: layout.id(1),
        };
        let text = serde_json::to_string(&p)?;
        assert_eq!(serde_json::from_str::<Param>(&text)?, p);
        let mut other = s.clone();
        let next = Kind::ALL[(kind as usize + 1) % 7];
        other.tracks[0] = phrase(next)?;
        assert!(automation::info(&other, owner, &p).is_none());
        assert!(!automation::moves(&other.tracks[0].lane));
    }
    // Zones keep their address when others go or move.
    let mut s = alone(phrase(Kind::Sampler)?);
    let owner = Owner::Track(0);
    let patch = |s: &mut Session, f: &mut dyn FnMut(&mut Patch)| {
        let seq = s.tracks[0].lane.sequence.as_mut().unwrap();
        f(seq.patch.as_mut().unwrap());
    };
    patch(&mut s, &mut |p| {
        let z = p.zones[0].clone();
        p.zones.push(z);
    });
    let p = automation::zone_param(&s.tracks[0].lane, 1, Place::Gain).context("no zone")?;
    automation::store(&mut s, owner, &p, vec![point(0, 0.5, Shape::Linear)])?;
    automation::write(&mut s, owner, &p, 0.25)?;
    let was = automation::read(&s, owner, &p);
    patch(&mut s, &mut |p| p.zones.swap(0, 1));
    assert_eq!(automation::read(&s, owner, &p), was);
    patch(&mut s, &mut |p| {
        p.zones.remove(0);
    });
    assert!(automation::info(&s, owner, &p).is_none());
    assert_eq!(
        automation::list(&s, owner)
            .iter()
            .filter(|p| matches!(p, Param::Zone { .. }))
            .count(),
        3
    );
    Ok(())
}

#[test]
fn moving_settings_reach_stored_and_live_notes_alike() -> Result<()> {
    let owner = Owner::Track(0);
    for kind in Kind::ALL {
        let s = alone(phrase(kind)?);
        let ids: &[&str] = match kind {
            Kind::Polysynth | Kind::Wavetable => &["filter.cutoff", "amp_env.release", "mix.noise"],
            Kind::Fm | Kind::Phase => &["to1.from2", "op1_env.release"],
            Kind::Organ => &["low.bar8", "speaker.depth"],
            Kind::Sampler => &["filter.cutoff", "play.tune"],
            Kind::Drums => &["pad01.tune", "pad03.pan", "kit.level"],
            Kind::Drum => &["out.pan", "out.level"],
            Kind::Parts => &["filter.cutoff", "amp_env.release", "wave.width"],
        };
        let known: Vec<Param> = automation::list(&s, owner);
        let mut params: Vec<Param> = known
            .iter()
            .filter(|p| matches!(p, Param::Patch { id, .. } if ids.contains(&id.as_str())))
            .cloned()
            .collect();
        assert!(!params.is_empty(), "{kind:?}: none of {ids:?}");
        if kind == Kind::Sampler {
            params.extend(
                known
                    .iter()
                    .filter(|p| matches!(p, Param::Zone { .. }))
                    .cloned(),
            );
        }
        let stored = render(&s)?;
        // Curves that stand still at the setting sound like none.
        let mut still = s.clone();
        for p in &params {
            let v = automation::read(&s, owner, p).context("unread")?;
            automation::store(&mut still, owner, p, vec![point(0, v, Shape::Linear)])?;
        }
        assert!(still.written(0).is_err());
        let end = stored.len() - 960;
        let most = apart(&render(&still)?[..end], &stored[..end]);
        assert!(most < 2e-3, "{kind:?} standing still: {most}");
        // Curves that move are heard, by both players in the same way.
        let mut moving = repeated(&s, 2);
        for (k, p) in params.iter().enumerate() {
            let v = automation::read(&s, owner, p).context("unread")?;
            let far = if v > 0.5 { v - 0.4 } else { v + 0.4 };
            let points = vec![
                point(0, v, Shape::Curve(0.3)),
                point(50_000 + k as u64 * 999, far, Shape::Hold),
                point(130_000, v, Shape::Linear),
                point(180_000, far, Shape::Linear),
            ];
            automation::store(&mut moving, owner, p, points)?;
        }
        let written = render(&moving)?;
        assert!(
            apart(&written, &render(&repeated(&s, 2))?) > 0.005,
            "{kind:?}"
        );
        let live = render(&played(&moving)?)?;
        // Written notes stop with their clip, played ones ring on.
        let bar = moving.tracks[0].lane.clips[0].len as usize * 2;
        let most = apart(&live[..bar - 960], &written[..bar - 960]);
        assert!(most < 2e-3, "{kind:?}: {most}");
        // No step where a setting moves.
        if kind != Kind::Drums {
            let near = |x: &[f32]| steepest(&x.iter().step_by(2).copied().collect::<Vec<_>>());
            assert!(near(&live) < 3. * near(&stored) + 0.05, "{kind:?}");
        }
        // Playback, files, stems and bounces are the same.
        for (name, s) in [("written", &moving), ("played", &played(&moving)?)] {
            let mix = render(s)?;
            assert!(mix == render(s)?, "{kind:?} {name} repeats itself");
            let dir = tempdir()?;
            let file = dir.path().join("mix.wav");
            export(s, &file)?;
            let read = |p: &Path| -> Result<Vec<f32>> {
                Ok(WavReader::open(p)?
                    .into_samples()
                    .collect::<hound::Result<_>>()?)
            };
            assert!(read(&file)? == mix, "{kind:?} {name} export");
            let mut two = s.clone();
            two.tracks.push(loop_of(1_000)?);
            let folder = dir.path().join("mix.stems");
            stems::write(&two, &folder)?;
            let stem = read(&folder.join("01 Keys.wav"))?;
            assert!(apart(&stem, &mix) < 1e-6, "{kind:?} {name} stem");
            let bounced = alone(mastering::bounce(s, 0)?);
            assert!(bounced.written(0).is_ok());
            let most = apart(&render(&bounced)?, &mix);
            assert!(most < 1e-6, "{kind:?} {name} bounce: {most}");
            let project = dir.path().join("a.tcs");
            s.save(&project, false)?;
            assert!(render(&Session::open(&project)?)? == mix);
            // From the middle it is the same but for what rings on.
            let from = 150_016;
            let mut graph = Graph::new(s, from, false)?;
            let mut block = [[0.; 2]; BLOCK];
            let mut heard = vec![];
            while heard.len() < 40_000 {
                let n = graph.block(&mut block)?;
                heard.extend_from_slice(block[..n].as_flattened());
            }
            let most = apart(&heard[..40_000], &mix[from as usize * 2..]);
            assert!(most < 5e-3, "{kind:?} {name} from {from}: {most}");
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- hands

#[test]
fn a_print_has_what_a_hand_did_where_it_was_heard() -> Result<()> {
    // A clip with a curve of its own is launched, and a hand takes over for a
    // while. The arrangement repeats meanwhile, and a second hand moves the
    // track's own curve in one round only.
    let mut t = session::create("One".into(), |w| {
        (0..400_000).try_for_each(|_| Ok(w.write_sample(0.5)?))
    })?;
    t.lane.volume = 1.;
    t.lane.clips[0].len = 50_000;
    let mut c = clip(100_000, 20_000);
    c.curves = vec![automation::Curve {
        param: Param::Gain,
        label: String::new(),
        points: vec![
            point(100_000, 0.1, Shape::Linear),
            point(120_000, 0.4, Shape::Linear),
        ],
    }];
    t.lane.slots = Some(vec![Some(c)]);
    let mut s = Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    };
    s.set_launch_quantum(Quantum::Off);
    let owner = Owner::Track(0);
    let old = vec![
        point(0, 0.5, Shape::Linear),
        point(49_000, 0.3, Shape::Linear),
    ];
    automation::store(&mut s, owner, &Param::Gain, old.clone())?;
    let mut rig = Rig::new(&s, 0, true)?;
    rig.send(Command::Press(0, 0));
    let hold = |rig: &mut Rig, v| rig.graph.line(owner, &Param::Gain, |l| l.touch(v));
    rig.run(110_000)?;
    let from = rig.heard.len() as u64;
    hold(&mut rig, Some(0.45));
    rig.run(120_000)?;
    let to = rig.heard.len() as u64;
    // As the editor stores it once the hand lets go.
    let place = |at: u64| at - 100_000;
    let trail = vec![
        point(place(from), 0.45, Shape::Linear),
        point(place(to - 1), 0.45, Shape::Linear),
    ];
    let mut curve = old.clone();
    curve.splice(1..1, trail.clone());
    automation::store(&mut s, owner, &Param::Gain, curve.clone())?;
    let data = automation::Data::of(&s, owner, &Param::Gain);
    rig.graph.line(owner, &Param::Gain, |l| l.set(data.clone()));
    hold(&mut rig, None);
    rig.run(230_000)?;
    rig.send(Command::Return(None));
    rig.run(340_000)?;
    let written = [Written {
        owner,
        param: Param::Gain,
        shift: 100_000,
        from: place(from),
        to: place(to - 1),
        trail,
        before: old.clone(),
        curve: curve.clone(),
    }];
    let mut printed = s.clone();
    printed.capture_written(&rig.events(), 340_000, true, &written)?;
    let mix = left(&printed)?;
    for (n, (x, y)) in rig.heard[..340_000].iter().zip(&mix).enumerate() {
        // A hand glides, a print steps softly, and a loop jumps.
        let n = n as u64;
        let near = |at: u64| (at..at + 600).contains(&n);
        if near(from) || near(to) || n % 50_000 < 600 {
            continue;
        }
        assert!((x - y).abs() < 2e-3, "{n}: {x} {y}");
    }
    // Only the printed clips have it. The slot is as it was.
    assert_eq!(printed.tracks[0].lane.slots, s.tracks[0].lane.slots);
    // Rounds before the hand moved have the old curve.
    let at = |frame| {
        let p = automation::points(&printed, owner, &Param::Gain).unwrap();
        automation::value(&p, frame).unwrap()
    };
    let mid = place((from + to) / 2);
    assert!((at(mid) - automation::value(&old, mid).unwrap()).abs() < 1e-3);
    assert!((at(200_000 + mid) - 0.45).abs() < 1e-3);
    Ok(())
}
