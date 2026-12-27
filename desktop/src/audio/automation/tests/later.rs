// SPDX-License-Identifier: GPL-3.0-or-later
//! The later kinds of modulators at work in a mix.
use super::*;
use crate::{
    audio::{
        device_tests::allocations,
        instruments::{self, Patch},
        modulation::{self, assign, kernel, Home, Kind, Modulator},
    },
    session::notefx::hash,
};

fn add(s: &mut Session, owner: Owner, m: Modulator) -> Result<u16> {
    modulation::all_mut(s, owner).unwrap().add(m)
}
fn make(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Track).with(set)
}
fn at_home(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Instrument).with(set)
}
/// Tick, key, length and velocity of notes at 120 beats a minute.
type Part<'a> = &'a [(u32, u8, u32, u8)];
fn keys(patch: Patch, notes: Part) -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = notes
        .iter()
        .map(|&(tick, key, len, velocity)| Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut samples = vec![];
    if patch.kind == instruments::Kind::Sampler {
        let tone: Vec<f32> = (0..60_000)
            .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.4)
            .collect();
        samples = vec![session::bank::keep(&tone)?];
    }
    seq.play_with(patch);
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, samples)?;
    t.lane.volume = 1.;
    Ok(Session {
        master: 1.,
        tracks: vec![t],
        ..Session::default()
    })
}
fn patch(kind: instruments::Kind, set: &[(&str, f32)]) -> Patch {
    let mut p = Patch::new(kind);
    for (id, v) in set {
        assert!(p.set(id, *v), "{id}");
    }
    p
}
/// A plain tone without a filter in its way.
fn bare() -> Patch {
    patch(
        instruments::Kind::Polysynth,
        &[
            ("osc1.shape", 0.),
            ("osc2.level", 0.),
            ("filter.cutoff", 20_000.),
            ("filter.envelope", 0.),
            ("filter.track", 0.),
            ("amp_env.attack", 0.),
            ("amp_env.sustain", 100.),
            ("amp_env.velocity", 0.),
        ],
    )
}
fn cutoff(kind: instruments::Kind) -> Param {
    Param::Patch {
        kind,
        id: "filter.cutoff".into(),
    }
}
fn blocks(g: &mut Graph, frames: usize) -> Result<Vec<f32>> {
    let (mut out, mut buf) = (vec![], [[0.; 2]; BLOCK]);
    while out.len() < frames * 2 {
        let n = g.block(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend(buf[..n].iter().flatten());
    }
    Ok(out)
}

/// A sound that the test knows, on a track that is not heard itself.
fn heard(s: &mut Session, frames: u64) -> Result<u16> {
    let tone = |i: u64| (i as f64 * 0.21).sin() as f32 * 0.4;
    let mut t = session::create("Tone".into(), |w| {
        for i in 0..frames {
            w.write_sample(tone(i))?;
            w.write_sample(tone(i))?;
        }
        Ok(())
    })?;
    (t.lane.volume, t.lane.routing.output) = (1., routing::Output::Off);
    s.tracks.push(t);
    let at = s.tracks.len() - 1;
    match routing::track_key(s, at)? {
        routing::Key::Track(id) => Ok(id),
        _ => unreachable!(),
    }
}
fn tone(i: i64) -> f32 {
    if i < 0 {
        return 0.;
    }
    (i as f64 * 0.21).sin() as f32 * 0.4
}

#[test]
fn a_sound_moves_faders_and_envelopes_on_every_frame() -> Result<()> {
    for to in [Param::Volume, Param::Gain] {
        let mut s = steady(LEN)?;
        s.tracks[0].lane.volume = 1.;
        let key = heard(&mut s, LEN)?;
        let mut m = make(Kind::Signal, &[("Listen to", 1.)]);
        m.key = key;
        let id = add(&mut s, TRACK, m)?;
        assign(&mut s, TRACK, id, 0, &to, 0.25)?;
        let out = left(&render(&s)?);
        // The other track is heard a block later. Its level is one there.
        for (i, y) in out.iter().enumerate().skip(16) {
            let x = tone(i as i64 - BLOCK as i64);
            let want = 0.5 * 2. * (0.5 + 0.25 * x);
            assert!((y - want).abs() < 2e-5, "{to:?} {i}: {y} for {want}");
        }
        // An amount that moves does so in a straight line meanwhile.
        let lfo = add(&mut s, TRACK, make(Kind::Lfo, &[("Rate", 7.)]))?;
        let amount = Param::Route {
            modulator: id,
            route: 1,
        };
        assign(&mut s, TRACK, lfo, 0, &amount, 0.125)?;
        let out = left(&render(&s)?);
        let wave = |tick: i64| {
            let t = tick.max(0) as f64 * TICK as f64 / RATE as f64;
            0.25 + 0.25 * (t * 7. * std::f64::consts::TAU).sin() as f32
        };
        for (i, y) in out.iter().enumerate().skip(16) {
            let (tick, part) = (i as i64 / 16, (i % 16 + 1) as f32 / 16.);
            let by = wave(tick - 1) + (wave(tick) - wave(tick - 1)) * part;
            let want = 0.5 + by * tone(i as i64 - BLOCK as i64);
            assert!((y - want).abs() < 2e-5, "{to:?} {i}: {y} for {want}");
        }
    }
    Ok(())
}
#[test]
fn a_sound_moves_pitch_filter_and_level_of_voices_on_every_frame() -> Result<()> {
    use instruments::Kind as I;
    // Two notes an octave apart, so that each has a frequency of its own.
    let part = [(0, 57, 900, 100)];
    let plain = keys(bare(), &part)?;
    let with = |to: &Param, by: f32, more: &[(&str, f32)]| -> Result<Vec<f32>> {
        let mut s = plain.clone();
        let key = heard(&mut s, 90_000)?;
        let mut m = at_home(Kind::Signal, &[("Listen to", 1.)]).with(more);
        m.key = key;
        let id = add(&mut s, TRACK, m)?;
        assign(&mut s, TRACK, id, 0, to, by)?;
        Ok(left(&render(&s)?))
    };
    let dry = left(&render(&plain)?);
    let level = Param::Voice(Place::Gain);
    let wet = with(&level, 0.5, &[])?;
    // The level is multiplied frame by frame. A slow one would miss this tone,
    // which goes round almost twice in the time between two looks.
    let mut most = 0f32;
    for (i, (dry, wet)) in dry.iter().zip(&wet).enumerate().take(8_000).skip(600) {
        let x = tone(i as i64 - BLOCK as i64);
        let want = dry * (1. + 2. * 0.5 * x);
        most = most.max(want.abs());
        assert!((wet - want).abs() < 2e-4, "{i}: {wet} for {want}");
    }
    assert!(most > 0.05);
    // Its phase goes with the sum of all that the pitch was moved by.
    let tune = Param::Voice(Place::Tune);
    let by = 0.1f32;
    let wet = with(&tune, by, &[])?;
    let step = 220. / RATE as f64;
    let mut phase = 0f64;
    let place = |phase: f64| {
        let at = phase / step;
        let (i, t) = (at as usize, at.fract() as f32);
        dry[i] + (dry[i + 1] - dry[i]) * t
    };
    let mut worst = 0f32;
    for (i, wet) in wet.iter().enumerate().take(12_000) {
        if i > 2_000 {
            worst = worst.max((wet - place(phase)).abs());
        }
        let x = tone(i as i64 - BLOCK as i64);
        phase += step * ((by * x * 2. * 24. / 12.) as f64).exp2();
    }
    assert!(worst < 0.01, "{worst}");
    // Every instrument follows, and none the way it does with a slow one: a
    // tone that comes round in exactly 16 frames looks the same at every tick.
    for kind in I::ALL {
        let mut targets = vec![tune.clone(), level.clone(), Param::Voice(Place::Pan)];
        if !matches!(kind, I::Organ | I::Drums) {
            targets.push(cutoff(kind));
        }
        for to in targets {
            let build = |amount: f32| -> Result<Vec<f32>> {
                let mut p = match kind {
                    I::Sampler => Patch::new(kind),
                    _ => instruments::factory(kind).swap_remove(0),
                };
                if kind == I::Sampler {
                    p.zones = instruments::zones::map(&[("a A2".into(), 30_000)]);
                    p.zones[0].repeat = Some((8_000, 21_000));
                }
                let part = [(0, if kind == I::Drums { 36 } else { 57 }, 900, 100)];
                let mut s = keys(p, &part)?;
                let mut t = session::create("Tone".into(), |w| {
                    for i in 0..60_000u32 {
                        let x = (i as f32 / 16. * std::f32::consts::TAU).sin() * 0.9;
                        w.write_sample(x)?;
                        w.write_sample(x)?;
                    }
                    Ok(())
                })?;
                (t.lane.volume, t.lane.routing.output) = (1., routing::Output::Off);
                s.tracks.push(t);
                let mut m = at_home(Kind::Signal, &[("Listen to", 1.)]);
                m.key = match routing::track_key(&mut s, 1)? {
                    routing::Key::Track(id) => id,
                    _ => 0,
                };
                let id = add(&mut s, TRACK, m)?;
                assign(&mut s, TRACK, id, 0, &to, amount)?;
                render(&s)
            };
            let (still, moved) = (build(0.)?, build(0.2)?);
            assert!(moved.iter().all(|x| x.is_finite()));
            let far = apart(&still[2000..30_000], &moved[2000..30_000]);
            assert!(far > 1e-3, "{kind:?} {to:?}: {far}");
        }
    }
    Ok(())
}
#[test]
fn a_device_that_moves_itself_hears_its_own_sound() -> Result<()> {
    // Feedback of a voice into its own pitch, a block later.
    let mut s = keys(bare(), &[(0, 45, 900, 100)])?;
    let dry = render(&s)?;
    let id = add(&mut s, TRACK, at_home(Kind::Signal, &[("Gain", 12.)]))?;
    assign(&mut s, TRACK, id, 0, &Param::Voice(Place::Tune), 0.3)?;
    let wet = render(&s)?;
    assert!(dry[..BLOCK * 2] == wet[..BLOCK * 2]);
    assert!(apart(&dry, &wet) > 0.1);
    // The amount can be every note's own: here, loud ones have more of it.
    let velocity = add(&mut s, TRACK, at_home(Kind::Velocity, &[]))?;
    let amount = Param::Route {
        modulator: id,
        route: 1,
    };
    modulation::all_mut(&mut s, TRACK).unwrap().list[0].routes[0].amount = 0.;
    assign(&mut s, TRACK, velocity, 0, &amount, 0.3)?;
    let own = render(&s)?;
    assert!(apart(&own, &dry) > 0.05 && apart(&own, &wet) > 1e-4);
    assert_eq!(own, render(&s)?);
    Ok(())
}

/// What the volume of a steady track was turned to at each frame, from a
/// modulator that moves it by its whole range.
fn gains(s: &Session) -> Result<Vec<f32>> {
    Ok(left(&render(s)?).iter().map(|x| x * 2.).collect())
}
fn moved(m: Modulator, frames: u64, by: f32) -> Result<Session> {
    let mut s = steady(frames)?;
    s.tracks[0].lane.volume = 0.;
    let id = add(&mut s, TRACK, m)?;
    assign(&mut s, TRACK, id, 0, &Param::Volume, by)?;
    Ok(s)
}

#[test]
fn notes_of_another_track_start_an_envelope_a_block_later() -> Result<()> {
    let mut s = moved(
        make(
            Kind::Cue,
            &[("Attack", 0.1), ("Sustain", 1.), ("Release", 0.1)],
        ),
        14_000,
        0.5,
    )?;
    // The second tick of a beat, for one step.
    s.tracks.push(
        keys(bare(), &[(60, 60, 60, 100), (200, 64, 40, 90)])?
            .tracks
            .remove(0),
    );
    let id = match routing::track_key(&mut s, 1)? {
        routing::Key::Track(id) => id,
        _ => 0,
    };
    s.tracks[1].lane.routing.output = routing::Output::Off;
    modulation::all_mut(&mut s, TRACK).unwrap().list[0].key = id;
    let tick = RATE as usize / 2 / 480;
    let on = |i: usize| {
        let i = i.wrapping_sub(BLOCK) as isize;
        let part = |from: usize, len: usize| {
            ((from * tick) as isize..((from + len) * tick) as isize).contains(&i)
        };
        part(60, 60) || part(200, 40)
    };
    let check = |s: &Session| -> Result<()> {
        for (i, y) in gains(s)?.iter().enumerate().take(14_000) {
            // A tick on the way there and one more until it is looked at.
            if (0..40).all(|k| on(i.saturating_sub(k)) == on(i)) {
                assert_eq!(*y, f32::from(on(i)), "{i}");
            }
        }
        Ok(())
    };
    check(&s)?;
    // A bus can listen as well, and so it does after an edit.
    let bus = s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    s.tracks[0].lane.volume = 1.;
    s.routing.buses[0].gain = 0.;
    let all = std::mem::take(&mut s.tracks[0].lane.modulation);
    s.routing.buses[0].modulation = all;
    check(&s)?;
    // Without anybody who listens, nobody keeps count.
    s.routing.buses[0].modulation.list.clear();
    let g = Graph::new(&s, 0, false)?;
    assert!(g.sources.iter().all(|x| x.mouth.is_none()));
    Ok(())
}
#[test]
fn a_knob_of_the_project_moves_every_track_with_its_curve() -> Result<()> {
    let read = || make(Kind::Global, &[("Knob", 2.), ("Smooth", 0.1)]);
    let mut s = moved(read(), LEN, 0.5)?;
    let mut other = steady(LEN)?.tracks.remove(0);
    other.lane.volume = 0.;
    s.tracks.push(other);
    let id = add(&mut s, Owner::Track(1), read())?;
    assign(&mut s, Owner::Track(1), id, 0, &Param::Volume, 0.25)?;
    let knob = Param::Global(2);
    write(&mut s, Owner::PROJECT, &knob, 0.6)?;
    assert_eq!(read_(&s, &knob), Some(0.6));
    // Both tracks together, and a gain of two is the top of a fader.
    let level = left(&render(&s)?);
    assert!(level
        .iter()
        .skip(16)
        .all(|x| (x - 0.5 * 2. * 0.6 * 0.75).abs() < 1e-5));
    store(
        &mut s,
        Owner::PROJECT,
        &knob,
        pts(&[(0, 0., LINE), (4000, 1., LINE)]),
    )?;
    let level = left(&render(&s)?);
    for (i, x) in level.iter().enumerate().skip(16) {
        let at = |tick: i64| (tick.max(0) * 16) as f32 / 4000.;
        let (tick, part) = (i as i64 / 16, (i % 16 + 1) as f32 / 16.);
        let v = at(tick - 1) + (at(tick) - at(tick - 1)) * part;
        assert!((x - 0.75 * v.min(1.)).abs() < 1e-3, "{i}: {x}");
    }
    // A hand on it is heard by all of them while they play.
    crate::audio::automation::remove(&mut s, Owner::PROJECT, &knob);
    let mut g = Graph::new(&s, 0, false)?;
    blocks(&mut g, 1024)?;
    g.tweak(Owner::PROJECT, &knob, 1.);
    let later = blocks(&mut g, 2048)?;
    let last = later[later.len() - 2];
    assert!((last - 0.75).abs() < 1e-5, "{last}");
    g.line(Owner::PROJECT, &knob, |l| l.touch(Some(0.)));
    let later = blocks(&mut g, 2048)?;
    let last = later[later.len() - 2];
    assert!(last.abs() < 1e-5, "{last}");
    // It is stored with the project, which says nothing about it otherwise.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.globals.knob_mut(2).unwrap().name = "Brightness".into();
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.globals, s.globals);
    assert_eq!(
        info(&back, Owner::PROJECT, &knob).unwrap().label(),
        info(&s, Owner::PROJECT, &knob).unwrap().label()
    );
    assert!(info(&s, Owner::PROJECT, &Param::Global(8)).is_none());
    assert!(info(&s, TRACK, &knob).is_none());
    let bytes = |s: &Session, name: &str| -> Result<Vec<u8>> {
        let path = dir.path().join(name);
        s.save(&path, false)?;
        Ok(std::fs::read(path)?)
    };
    let mut plain = steady(LEN)?;
    let before = bytes(&plain, "b.tcs")?;
    plain.globals.knob_mut(5);
    assert!(before == bytes(&plain, "c.tcs")?);
    assert!(!String::from_utf8_lossy(&before).contains("globals"));
    Ok(())
}
fn read_(s: &Session, knob: &Param) -> Option<f32> {
    read(s, Owner::PROJECT, knob)
}
#[test]
fn time_that_is_put_in_moves_the_projects_curves_along() -> Result<()> {
    let mut s = steady(LEN)?;
    let knob = Param::Global(0);
    let curve = pts(&[(1000, 0.2, LINE), (3000, 0.8, LINE)]);
    store(&mut s, Owner::PROJECT, &knob, curve.clone())?;
    let piece = s.copy_range((1000, 3000), None)?;
    s.insert_range(500, 1000, None)?;
    let at = |s: &Session| -> Vec<u64> {
        let all = points(s, Owner::PROJECT, &knob).unwrap();
        all.iter().map(|p| p.at).collect()
    };
    assert_eq!(at(&s), [2000, 4000]);
    assert_eq!(
        changed(&steady(LEN)?, &s).last(),
        Some(&(Owner::PROJECT, knob.clone()))
    );
    s.paste_range(&piece, 6000, &[0])?;
    let v = value(&points(&s, Owner::PROJECT, &knob).unwrap(), 7000).unwrap();
    assert!((v - 0.5).abs() < 1e-3, "{v}");
    Ok(())
}
#[test]
fn the_song_is_read_across_changes_of_tempo_and_bars() -> Result<()> {
    let m = make(Kind::Song, &[]);
    let mut s = moved(m, 200_000, 0.5)?;
    s.meter = 3;
    s.timing(session::Marker {
        frame: 72_000,
        bpm: 60.into(),
        meter: 2,
    })?;
    let read = |s: &mut Session, output: u8| -> Result<Vec<f32>> {
        modulation::all_mut(s, TRACK).unwrap().list[0].routes[0].output = output;
        gains(s)
    };
    let near =
        |x: f32, want: f32, what: &str| assert!((x - want).abs() < 2e-3, "{what}: {x} for {want}");
    let song = read(&mut s, 0)?;
    near(song[50_000], 0.25, "song");
    // A bar of three beats lasts 72000 frames, and one of two 96000 then.
    let bars = read(&mut s, 1)?;
    near(bars[36_000], 0.5, "bar");
    near(bars[72_000 + 24_000], 0.25, "bar");
    let beat = read(&mut s, 2)?;
    near(beat[30_000], 0.25, "beat");
    near(beat[72_000 + 60_000], 0.25, "beat");
    let tempo = read(&mut s, 3)?;
    near(tempo[60_000], 0.5, "tempo");
    near(tempo[80_000], 0., "tempo");
    near(read(&mut s, 4)?[999], 1., "playing");
    // A fill in every second bar, where notes play theirs.
    s.play.fill = 2;
    let fill = read(&mut s, 5)?;
    assert_eq!((fill[70_000], fill[72_100], fill[167_000]), (0., 1., 1.));
    near(fill[169_000], 0., "fill");
    Ok(())
}
#[test]
fn every_note_keeps_its_own_count_place_and_step() -> Result<()> {
    // Four notes that overlap, each an octave of its own.
    let part = [
        (0, 36, 1800, 100),
        (240, 48, 1500, 100),
        (480, 60, 1300, 100),
        (720, 72, 1000, 100),
    ];
    let level = Param::Voice(Place::Gain);
    let alone = |i: usize, gain: f32| -> Result<Vec<f32>> {
        let mut out = render(&keys(bare(), &part[i..i + 1])?)?;
        out.iter_mut().for_each(|x| *x *= gain);
        Ok(out)
    };
    let sum = |gains: [f32; 4]| -> Result<Vec<f32>> {
        let mut all = alone(0, gains[0])?;
        for (i, gain) in gains.into_iter().enumerate().skip(1) {
            all.iter_mut()
                .zip(alone(i, gain)?)
                .for_each(|(y, x)| *y += x);
        }
        Ok(all)
    };
    let with = |m: Modulator, output: u8| -> Result<Vec<f32>> {
        let mut s = keys(bare(), &part)?;
        let id = add(&mut s, TRACK, m)?;
        assign(&mut s, TRACK, id, output, &level, -0.5)?;
        render(&s)
    };
    // Notes that are printed ahead fade out where the bar ends.
    let near = |a: &[f32], b: &[f32]| apart(&a[..180_000], &b[..180_000]);
    // All the way down where a modulator gives one.
    let steps = [("Steps", 3.), ("Goes on", 2.)];
    let cases = [
        (
            at_home(Kind::Count, &[("Steps", 3.)]),
            0,
            [0., 1. / 3., 2. / 3., 1.],
        ),
        (
            at_home(Kind::Voice, &[("Spread", 0.)]),
            0,
            [0., 1. / 3., 2. / 3., 1.],
        ),
        (at_home(Kind::Voice, &[]), 2, [0., 1., 0., 0.]),
        (at_home(Kind::Toggle, &[]), 0, [1., 0., 1., 0.]),
        (at_home(Kind::Sets, &steps), 2, [0., 0., 1., 0.]),
        (at_home(Kind::Channel, &[("Channel 1", 0.25)]), 0, [0.25; 4]),
    ];
    for (m, output, down) in cases {
        let kind = m.kind;
        let d = near(&with(m, output)?, &sum(down.map(|x| 1. - x))?);
        assert!(d < 2e-4, "{kind:?}: {d}");
    }
    let mut names = at_home(Kind::Pitches, &[]);
    names.params[0] = 0.5;
    let d = near(&with(names, 0)?, &sum([0.5; 4])?);
    assert!(d < 2e-4, "{d}");
    // A place that is free again is taken by the next note.
    let mut s = keys(bare(), &[(0, 36, 200, 100), (240, 48, 900, 100)])?;
    let id = add(&mut s, TRACK, at_home(Kind::Voice, &[("Spread", 0.)]))?;
    assign(&mut s, TRACK, id, 0, &level, -0.5)?;
    let plain = render(&keys(bare(), &[(0, 36, 200, 100), (240, 48, 900, 100)])?)?;
    assert!(apart(&render(&s)?, &plain) < 1e-6);
    Ok(())
}
#[test]
fn voices_of_a_chord_have_later_kinds_of_their_own() -> Result<()> {
    const CHORD: [(u32, u8, u32, u8); 3] =
        [(0, 48, 1400, 120), (250, 55, 700, 60), (490, 64, 900, 90)];
    let kind = instruments::Kind::Fm;
    let p = instruments::factory(kind).swap_remove(0);
    let build = |notes: Part| -> Result<Session> {
        let mut s = keys(p.clone(), notes)?;
        let pitch = Param::Voice(Place::Tune);
        for (m, to, by) in [
            (
                at_home(Kind::Drawn, &[("Start", 1.), ("Rate", 3.), ("Smooth", 9.)]),
                &pitch,
                0.1,
            ),
            (
                at_home(Kind::Path, &[("Loop", 1.), ("Loop to", 2.)]),
                &cutoff(kind),
                -0.2,
            ),
            (
                at_home(Kind::Scan, &[("Start", 1.), ("Position", 0.7)]),
                &pitch,
                0.05,
            ),
            (at_home(Kind::Vibrato, &[("Delay", 50.)]), &pitch, 0.1),
            (at_home(Kind::Swung, &[("Start", 1.)]), &cutoff(kind), 0.1),
            (at_home(Kind::After, &[]), &Param::Voice(Place::Gain), 0.2),
            (
                at_home(Kind::Ramp, &[("Start", 1.)]),
                &Param::Voice(Place::Pan),
                0.3,
            ),
            (
                at_home(Kind::Reshape, &[("Take in", 2.)]),
                &cutoff(kind),
                0.2,
            ),
        ] {
            let id = add(&mut s, TRACK, m)?;
            assign(&mut s, TRACK, id, 0, to, by)?;
        }
        // One that is fed by a note is that note's own.
        let all = modulation::all_mut(&mut s, TRACK).unwrap();
        let hold = all.add(at_home(Kind::Hold, &[("Sample", 0.), ("Rate", 20.)]))?;
        let from = modulation::Input {
            modulator: 1,
            output: 0,
        };
        all.wire(hold, 0, Some(from))?;
        assign(&mut s, TRACK, hold, 0, &pitch, 0.05)?;
        Ok(s)
    };
    let whole = render(&build(&CHORD)?)?;
    let mut sum = vec![0f32; whole.len()];
    for n in CHORD {
        for (y, x) in sum.iter_mut().zip(render(&build(&[n])?)?) {
            *y += x;
        }
    }
    let d = apart(&whole, &sum);
    assert!(d < 3e-4 && whole.iter().any(|x| x.abs() > 0.01), "{d}");
    Ok(())
}
#[test]
fn voice_control_reaches_glide_mode_and_detune() -> Result<()> {
    let kind = instruments::Kind::Polysynth;
    let part = [(0, 45, 300, 100), (240, 57, 600, 100)];
    let set = |id: &str| Param::Patch {
        kind,
        id: id.into(),
    };
    let voices = patch(kind, &[("unison.voices", 3.), ("unison.detune", 0.)]);
    for (output, to, by) in [
        (0, "voice.mode", 0.5),
        (1, "voice.glide", 0.4),
        (2, "unison.detune", 0.5),
    ] {
        let mut s = keys(voices.clone(), &part)?;
        let mut m = at_home(Kind::Voicing, &[]);
        m.params[output as usize] = by;
        let id = add(&mut s, TRACK, m)?;
        assign(&mut s, TRACK, id, output, &set(to), 1.)?;
        // The same as the knob, turned as far.
        let mut knob = voices.clone();
        let i = kind.layout().find(to).unwrap();
        let spec = kind.layout().param(i);
        knob.put(i, spec.plain((spec.norm(voices.at(i)) + by).clamp(0., 1.)));
        let mut turned = keys(knob, &part)?;
        // Played live as well.
        let still = add(&mut turned, TRACK, make(Kind::Macro, &[]))?;
        assign(&mut turned, TRACK, still, 0, &set("out.level"), 0.)?;
        let d = apart(&render(&s)?, &render(&turned)?);
        // A glide is a whole number of frames, which can be one more or less.
        let far = apart(&render(&s)?, &render(&keys(voices.clone(), &part)?)?);
        assert!(d < 0.02 && d * 10. < far, "{to}: {d} of {far}");
    }
    Ok(())
}

/// Every kind there is, on a track with an instrument, an audio track and a
/// bus, each moving something.
pub(super) fn everything() -> Result<Session> {
    let part = [
        (0, 48, 500, 120),
        (250, 55, 700, 60),
        (490, 64, 900, 90),
        (1000, 48, 200, 99),
    ];
    let kind = instruments::Kind::Polysynth;
    let s = keys(instruments::factory(kind).swap_remove(1), &part)?;
    everything_on(s, &cutoff(kind))
}
/// The same on a track of another instrument, one of whose settings moves.
pub(super) fn everything_on(mut s: Session, setting: &Param) -> Result<Session> {
    s.tracks.push(steady(90_000)?.tracks.remove(0));
    let bus = s.routing.add("Group")?;
    s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
    let ids: Vec<u16> = (0..2)
        .map(|i| match routing::track_key(&mut s, i) {
            Ok(routing::Key::Track(id)) => Ok(id),
            _ => anyhow::bail!("no key"),
        })
        .collect::<Result<_>>()?;
    s.globals.knob_mut(1).unwrap().value = 0.4;
    for owner in [TRACK, Owner::Track(1), Owner::Bus(bus)] {
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            let mut m = make(kind, &[]);
            // Each somewhere else, as far as that is no other kind of thing.
            for (k, (v, spec)) in m.params.iter_mut().zip(kind.specs()).enumerate() {
                let x = (hash(i as u64, k as u64) >> 40) as f32 / (1u64 << 24) as f32;
                if x > 0.4 && !spec.fixed {
                    *v = spec.land(x);
                }
            }
            if kind.listens() {
                m.key = ids[usize::from(owner == TRACK)];
                if kind != Kind::Cue {
                    m.params[0] = 1.;
                }
            }
            let all = modulation::all_mut(&mut s, owner).unwrap();
            let before = all.last;
            let id = all.add(m)?;
            for k in 0..kind.feeds().len() {
                let from = modulation::Input {
                    modulator: before.saturating_sub(k as u16).max(1),
                    output: 0,
                };
                all.wire(id, k, Some(from))?;
            }
            let to = match (owner, i % 4) {
                (TRACK, 0) => Param::Voice(Place::Tune),
                (TRACK, 1) => setting.clone(),
                (_, 2) => Param::Balance,
                _ => Param::Volume,
            };
            let outs = kind.outputs().len();
            assign(&mut s, owner, id, (i % outs) as u8, &to, 0.08)?;
        }
    }
    Ok(s)
}
#[test]
fn a_project_with_every_kind_exports_as_it_plays_on_any_number_of_threads() -> Result<()> {
    let s = everything()?;
    let live = render(&s)?;
    assert!(live.iter().all(|x| x.is_finite()) && live.iter().any(|x| x.abs() > 0.01));
    assert!(crate::audio::graph_tests::assert_same(&s, 5, 30_000, 1)?);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.wav");
    let opts = mastering::Options {
        spec: mastering::Spec {
            bits: 32,
            ..Default::default()
        },
        tail: 0,
        ..Default::default()
    };
    mastering::render(&s, &path, opts, &mastering::Progress::default())?;
    let file: Vec<f32> = hound::WavReader::open(&path)?
        .samples::<f32>()
        .collect::<Result<_, _>>()?;
    let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert!(
        bits(&file) == bits(&live[..file.len()]),
        "the export differs"
    );
    // Saved, opened and saved again it is the same project.
    let (a, b) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
    s.save(&a, false)?;
    let back = Session::open(&a)?;
    back.save(&b, false)?;
    assert!(std::fs::read(&a)? == std::fs::read(&b)?);
    assert_eq!(back.tracks[0].lane.modulation, s.tracks[0].lane.modulation);
    assert!(bits(&render(&back)?) == bits(&live));
    Ok(())
}
#[test]
fn no_kind_allocates_while_it_runs() -> Result<()> {
    let s = everything()?;
    let mut g = Graph::new(&s, 0, true)?;
    let mut buf = [[0.; 2]; BLOCK];
    // Notes are chased anew where the loop begins again, whatever moves them.
    for round in 0..370 {
        let count = allocations(|| {
            if round % 9 == 0 {
                g.tweak(Owner::PROJECT, &Param::Global(1), (round % 2) as f32);
            }
            g.block(&mut buf).unwrap();
        });
        // Files and voices are made ready with the first blocks.
        assert!(count == 0 || round < 3, "{count} in block {round}");
    }
    Ok(())
}
#[test]
fn an_edit_of_something_else_goes_on_with_every_state() -> Result<()> {
    let mut s = steady(60_000)?;
    let notes = [(0, 57, 400, 100), (300, 60, 30, 80), (700, 62, 90, 60)];
    s.tracks.push(keys(bare(), &notes)?.tracks.remove(0));
    s.tracks[1].lane.routing.output = routing::Output::Off;
    let key = match routing::track_key(&mut s, 1)? {
        routing::Key::Track(id) => id,
        _ => 0,
    };
    let song = [("Start", 2.), ("Loop", 2.), ("Loop to", 3.)];
    let far = [("Listen to", 1.), ("Filter", 1.)];
    for (kind, set) in [
        (Kind::Drawn, &[("Rate", 3.), ("Smooth", 40.)][..]),
        (Kind::Path, &song),
        (Kind::Scan, &[("Set", 6.), ("Smooth", 40.)]),
        (Kind::Swung, &[("Shape", 6.)]),
        (Kind::Ramp, &[("Time", 700.), ("Play", 1.), ("Bend", 0.4)]),
        (Kind::Sets, &[("Goes on", 3.), ("Glide time", 90.)]),
        (Kind::Signal, &far),
        (Kind::Cue, &[("Attack", 90.)]),
        (Kind::Global, &[]),
        (Kind::Song, &[]),
        (Kind::Hold, &[("Sample", 2.), ("Smooth", 30.)]),
        (Kind::Compare, &[("Threshold", 0.1), ("Rise", 80.)]),
        (Kind::Toggle, &[("Turn with", 1.), ("Fall", 80.)]),
    ] {
        let mut m = make(kind, set);
        if kind.listens() {
            m.key = key;
        }
        let all = modulation::all_mut(&mut s, TRACK).unwrap();
        let id = all.add(m)?;
        for k in 0..kind.feeds().len() {
            let from = modulation::Input {
                modulator: 1 + 2 * k as u16,
                output: 0,
            };
            all.wire(id, k, Some(from))?;
        }
        assign(&mut s, TRACK, id, 0, &Param::Volume, 0.03)?;
        assign(&mut s, TRACK, id, 0, &Param::Pan, 0.03)?;
    }
    let run = |s: &Session, edit: bool| -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        let (mut out, mut buf) = (vec![], [[0.; 2]; BLOCK]);
        for i in 0..200 {
            if edit && i % 20 == 7 {
                let mut next = Graph::new(s, 0, false)?;
                next.adopt(&mut g);
                next.cursor.seek(g.cursor.position()).unwrap();
                if let (Some(a), Some(b)) = (&mut next.router, &mut g.router) {
                    a.adopt(b);
                }
                next.inherit(&g);
                g = next;
            }
            let n = g.block(&mut buf)?;
            out.extend(buf[..n].iter().flatten());
        }
        Ok(out)
    };
    // The voices of the other track are made anew each time, which its sound
    // tells. Everything else goes on as if nothing had happened.
    let d = apart(&run(&s, false)?, &run(&s, true)?);
    assert!(d < 5e-3, "{d}");
    let all = modulation::all_mut(&mut s, TRACK).unwrap();
    let signal = all.list.iter_mut().find(|m| m.kind == Kind::Signal);
    signal.unwrap().routes.clear();
    let d = apart(&run(&s, false)?, &run(&s, true)?);
    assert!(d < 1e-5, "{d}");
    Ok(())
}
#[test]
fn settings_of_a_drawn_curve_follow_their_curves() -> Result<()> {
    let mut s = moved(make(Kind::Drawn, &[("Rate", 5.), ("Range", 1.)]), LEN, 0.5)?;
    let all = modulation::all(&s, TRACK).unwrap();
    let level = all.list[0].address(modulation::kinds::DRAWN_HEAD + 4);
    store(
        &mut s,
        TRACK,
        &level,
        pts(&[(0, 1., LINE), (LEN - 1, 0., LINE)]),
    )?;
    let out = gains(&s)?;
    // The peak comes after a tenth of a second, and every fifth from there on.
    for k in 0..(LEN as usize / 9600) {
        let at = 4800 + k * 9600;
        if at < LEN as usize {
            let want = 1. - at as f32 / LEN as f32;
            assert!(
                (out[at] - want).abs() < 0.01,
                "{at}: {} for {want}",
                out[at]
            );
        }
    }
    assert!(kernel::curve(&[], 0, 0.5) == 0.);
    Ok(())
}
#[test]
fn folders_and_files_of_other_programs_keep_every_kind_and_the_projects_knobs() -> Result<()> {
    use session::{
        interchange::{self, Report},
        stretch::Progress,
    };
    let mut s = everything()?;
    s.globals.knob_mut(6).unwrap().name = "Air".into();
    let knob = Param::Global(6);
    store(
        &mut s,
        Owner::PROJECT,
        &knob,
        pts(&[(0, 0.1, LINE), (30_000, 0.9, Shape::Curve(0.3))]),
    )?;
    // Curves of settings and amounts, which other programs see as well.
    let to = modulation::all(&s, TRACK).unwrap().list[18].address(3);
    store(
        &mut s,
        TRACK,
        &to,
        pts(&[(0, 0.2, HOLD), (9000, 0.4, HOLD)]),
    )?;
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("Folder");
    let file = dir.path().join("a.dawproject");
    let (progress, mut report) = (Progress::default(), Report::default());
    interchange::write_folder(&s, "A song", &folder, &progress)?;
    interchange::write_dawproject(&s, "A song", &file, &progress, &mut report)?;
    for path in [folder, file] {
        let back = interchange::open(&path, &progress)?.session;
        assert_eq!(back.globals, s.globals);
        for (a, b) in s.tracks.iter().zip(&back.tracks) {
            assert_eq!(a.lane.modulation, b.lane.modulation);
            let points = |t: &Track| -> Vec<_> {
                let all = t.lane.curves.iter();
                all.map(|c| (c.param.clone(), c.points.clone())).collect()
            };
            assert_eq!(points(a), points(b));
        }
        assert_eq!(
            s.routing.buses[0].modulation,
            back.routing.buses[0].modulation
        );
        assert!(render(&s)? == render(&back)?, "{} differs", path.display());
    }
    Ok(())
}
