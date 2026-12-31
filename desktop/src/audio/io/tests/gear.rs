// SPDX-License-Identifier: GPL-3.0-or-later
//! Gear that is played with voltages, and that is not there either: an
//! oscillator with faults of its own between the simulated outputs and inputs.
use super::{volts::*, *};
use crate::{
    audio::{
        automation::{Curve, Param, Point, Shape},
        io::calibrate::{Calibration, Found, Task},
    },
    session::{sequence::Expression, Note, Sequence, Voice},
};
use sound::{
    volts::tuning::{Scale, Tuning},
    Kind,
};

/// Frames of a tick at 120 beats a minute.
const TICK: usize = 50;
pub(super) fn note(tick: u32, len: u32, key: u8, velocity: u8) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Expression::default(),
        ops: Default::default(),
    }
}
pub(super) fn melody(notes: Vec<Note>, modules: Vec<Module>) -> Track {
    let mut q = Sequence::new(120, 4);
    q.notes = notes;
    let mut t = session::sequence_track("Gear".into(), q, Voice::Sine, 0, &[]).unwrap();
    t.lane.volume = 1.;
    t.lane.sound = chain(modules);
    t
}
/// Pitch, gate, velocity and one more on outputs 5 to 8, at five volts.
fn synth(more: &[(&str, f32)]) -> Module {
    let mut all = vec![
        ("Pitch to", to(4)),
        ("Gate to", to(5)),
        ("Velocity to", to(6)),
        ("Extra to", to(7)),
        ("Full scale", 5.),
        ("Gate volts", 5.),
        ("Velo volts", 5.),
        ("Extra volts", 2.5),
    ];
    all.extend(more);
    made(Kind::VoltSynth, 4, &all)
}
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn notes_leave_as_volts_on_both_scales() -> Result<()> {
    let notes = vec![
        note(480, 240, 48, 127),
        note(960, 480, 43, 64),
        // Struck as the one before ends, and again on the same key.
        note(1440, 240, 60, 100),
        note(1680, 240, 60, 20),
        note(2400, 480, 41, 90),
    ];
    let volts = |hertz: bool, key: u8| match hertz {
        false => (key as f32 - 36.) / 12.,
        true => ((key as f32 - 36.) / 12.).exp2(),
    };
    for (scale, late) in [(0., false), (1., false), (0., true)] {
        let mut all = vec![synth(&[("Scale", scale)])];
        if late {
            all.insert(0, made(Kind::TruePeak, 1, &[]));
            all.push(made(Kind::TruePeak, 2, &[]));
        }
        let s = song(vec![
            guide(180_000, 6_000, vec![]),
            melody(notes.clone(), all),
        ]);
        let d = taped(8, 2, 256);
        let at = heard(&d, &s, 0, false, 170_000)?;
        let [pitch, gate, velocity] = [4, 5, 6].map(|c| wire(&d, c));
        let gates: Vec<(usize, usize)> = pulses(&gate)
            .iter()
            .map(|(a, n)| (a - at, a - at + n))
            .collect();
        // Two milliseconds of pause where notes touch, taken from the first.
        let want = [
            (480, 720, 0),
            (960, 1440, 96),
            (1440, 1680, 96),
            (1680, 1920, 0),
            (2400, 2880, 0),
        ];
        let want = want.map(|(a, b, gap)| (a * TICK, b * TICK - gap));
        assert_eq!(gates[..], want[..], "{scale} {late}");
        assert!(gate.iter().all(|x| *x == 0. || *x == 1.));
        for n in &notes {
            let from = at + n.tick as usize * TICK;
            let level = volts(scale == 1., n.key) / 5.;
            for i in [from, from + n.len as usize * TICK - 97] {
                assert!(near(pitch[i], level), "{} {}", n.key, pitch[i] * 5.);
                assert!(near(velocity[i], n.velocity as f32 / 127.));
            }
        }
        // The pitch stays when a note is let go, so that it can fade.
        assert!(near(pitch[at + 730 * TICK], volts(scale == 1., 48) / 5.));
        // The mix is not moved, and hears nothing of it.
        let mix = pair(&d, 0);
        assert!((0..150_000).all(|n| mix[at + n][0] == if n % 6_000 == 0 { 0.5 } else { 0. }));
    }
    Ok(())
}

#[test]
fn a_pitch_glides_bends_and_is_corrected() -> Result<()> {
    let mut held = note(480, 1920, 48, 100);
    // Up by an octave over the whole note, with its pressure.
    held.expression = Expression {
        slide: 1200,
        touch: 100,
        ..Default::default()
    };
    let mut m = synth(&[("Glide", 50.), ("Tune", 100.)]);
    let points = vec![[0., 0.2], [2., 2.6]];
    m.tuning = Some(Tuning {
        name: "Low one".into(),
        points,
    });
    let right = |key: f32| (0.2 + (key - 35.) / 12. * 1.2) / 5.;
    let s = song(vec![melody(
        vec![held, note(2400, 480, 36, 100), note(2880, 480, 48, 100)],
        vec![m],
    )]);
    let back = serde_json::to_string(&s.tracks[0].lane.sound)?;
    assert_eq!(
        serde_json::from_str::<sound::Patch>(&back)?,
        s.tracks[0].lane.sound
    );
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 190_000)?;
    let (pitch, extra) = (wire(&d, 4), wire(&d, 7));
    let from = at + 480 * TICK;
    // The first note has nowhere to glide from.
    assert!(near(pitch[from], right(48.)));
    for i in [10_000, 48_000, 90_000] {
        let part = i as f32 / 96_000.;
        let got = pitch[from + i];
        // Curves of notes are looked at every 64 frames.
        assert!((got - right(48. + 12. * part)).abs() < 1e-3, "{i} {got}");
        assert!((extra[from + i] - part * 0.5).abs() < 1e-3, "{i}");
    }
    // Fifty milliseconds from where the last one was.
    let from = at + 2880 * TICK;
    for (i, key) in [
        (0, 36.),
        (600, 39.),
        (1_200, 42.),
        (2_400, 48.),
        (9_000, 48.),
    ] {
        let got = pitch[from + i];
        assert!((got - right(key)).abs() < 2e-3, "{i} {got} {}", right(key));
    }
    Ok(())
}

#[test]
fn gear_that_plays_back_sounds_in_time() -> Result<()> {
    let notes: Vec<Note> = [480, 1000, 1700].map(|t| note(t, 200, 60, 100)).into();
    for (late, input) in [(0usize, 1usize), (777, 1)] {
        let m = synth(&[
            ("Return", Jack::code(Some(Mono(input as u8)))),
            ("Delay", late as f32),
        ]);
        let s = song(vec![
            guide(180_000, 6_000, vec![]),
            melody(notes.clone(), vec![m]),
        ]);
        let d = taped(8, 2, 256);
        // It sounds for as long as the gate is up, after some time.
        let mut line = std::collections::VecDeque::from(vec![0.; late]);
        d.bench().gear = Some(Box::new(move |out, ins| {
            line.push_back(out[5] * 0.25);
            ins[input] += line.pop_front().unwrap_or(0.);
        }));
        let at = heard(&d, &s, 0, false, 150_000)?;
        let mix = pair(&d, 0);
        for n in 0..140_000 {
            let click = if n % 6_000 == 0 { 0.5 } else { 0. };
            let on = notes.iter().any(|x| {
                let from = x.tick as usize * TICK;
                (from..from + 200 * TICK).contains(&n)
            });
            let want = click + if on { 0.25 } else { 0. };
            assert!(near(mix[at + n][0], want), "{late} {n} {:?}", mix[at + n]);
        }
        // What comes back is only there in real time.
        assert_eq!(bay::needs(&s), ["Gear"]);
    }
    Ok(())
}

#[test]
fn a_held_note_goes_on_through_an_edit_and_ends_with_the_device() -> Result<()> {
    let mut s = song(vec![melody(vec![note(0, 3000, 60, 100)], vec![synth(&[])])]);
    let d = taped(8, 2, 256);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    d.run(40_100);
    let mut gain = Module::new(Kind::Gain);
    gain.id = 9;
    s.tracks[0].lane.sound.modules.push(gain);
    assert!(p.replace_graph(&s, false)?);
    d.run(40_000);
    let at = zero(&p);
    let (pitch, gate) = (wire(&d, 4), wire(&d, 5));
    assert_eq!(starts(&gate), [at], "it was struck again");
    assert!(pitch[at..].iter().all(|x| near(*x, 0.4)));
    drop(p);
    // Deactivated, it lets go of the gate and sends nothing more.
    s.tracks[0].lane.sound.modules[0].off = true;
    let from = wire(&d, 5).len();
    let p = play(&rig, &s)?;
    d.run(20_000);
    for c in 4..8 {
        assert!(wire(&d, c)[from + 512..].iter().all(|x| *x == 0.), "{c}");
    }
    drop(p);
    Ok(())
}

#[test]
fn a_knob_leaves_as_a_voltage_on_the_frames_of_its_curve() -> Result<()> {
    let knob = |more: &[(&str, f32)]| {
        let mut all = vec![("Volts to", to(3)), ("Range", 1.)];
        all.extend(more);
        made(Kind::VoltOut, 5, &all)
    };
    let value = Param::Module {
        module: 5,
        kind: Kind::VoltOut,
        param: 0,
    };
    let curve = Curve {
        param: value,
        label: String::new(),
        points: vec![
            Point::new(1_600, 0., Shape::Linear),
            Point::new(33_600, 1., Shape::Hold),
            Point::new(48_000, 0.25, Shape::Hold),
        ],
    };
    let level = |n: usize| match n {
        0..1_600 => 0.,
        1_600..33_600 => (n - 1_600) as f32 / 32_000.,
        33_600..48_000 => 1.,
        _ => 0.25,
    };
    for (set, turn) in [
        (vec![], Box::new(|x| x) as Box<dyn Fn(f32) -> f32>),
        (
            vec![("Goes", 1.), ("Range", 0.5), ("Offset", 0.1)],
            Box::new(|x| (x * 2. - 1.) * 0.5 + 0.1),
        ),
    ] {
        let mut t = guide(
            90_000,
            6_000,
            vec![made(Kind::TruePeak, 1, &[]), knob(&set)],
        );
        t.lane.curves = vec![curve.clone()];
        let s = song(vec![t]);
        let d = taped(6, 2, 256);
        let at = heard(&d, &s, 0, false, 80_000)?;
        let volts = wire(&d, 3);
        for n in 0..70_000 {
            // Curves are looked at every sixteen frames, and cross a step in
            // sixty-four.
            if [1_600, 33_600, 48_000]
                .iter()
                .any(|x| n + 16 > *x && n < x + 80)
            {
                continue;
            }
            let (got, want) = (volts[at + n], turn(level(n)));
            assert!((got - want).abs() < 1e-4, "{n} {got} {want}");
        }
        assert!(near(volts[at + 48_064], turn(0.25)));
        assert!(near(pair(&d, 0)[at + 6_000][0], 0.5));
    }
    // Slowly: most of the way after one time constant.
    let mut t = guide(90_000, 6_000, vec![knob(&[("Smooth", 100.)])]);
    t.lane.curves = vec![Curve {
        points: vec![
            Point::new(0, 0., Shape::Hold),
            Point::new(16_000, 1., Shape::Hold),
        ],
        ..curve
    }];
    let d = taped(6, 2, 256);
    let at = heard(&d, &song(vec![t]), 0, false, 60_000)?;
    let volts = wire(&d, 3);
    assert_eq!(volts[at + 15_000], 0.);
    assert!((volts[at + 16_000 + 4_800] - 0.632).abs() < 4e-3);
    Ok(())
}

/// An oscillator that is wrong by a factor and an offset, a little bent on top
/// and never quite silent.
fn oscillator(d: &Double, hertz: bool, gain: f32, offset: f32, bent: f32) {
    let (mut phase, mut at) = (0f64, 0usize);
    d.bench().gear = Some(Box::new(move |out, ins| {
        let volts = out[4] * 5. * gain + offset;
        let volts = volts + bent * volts * volts;
        let hz = match hertz {
            true => 65.406 * volts.max(0.),
            false => 65.406 * volts.exp2(),
        };
        phase = (phase + hz as f64 / RATE as f64).fract();
        at += 1;
        let hiss = noise(at) * 2e-4;
        // Its gate opens it, and its wave has overtones.
        let wave = |n: f64| (phase * n * std::f64::consts::TAU).sin() as f32;
        ins[1] += hiss + out[5] * 0.2 * (wave(1.) + 0.5 * wave(2.) + 0.3 * wave(3.));
    }));
}
fn task(hertz: bool) -> Task {
    Task {
        pitch: Mono(4),
        gate: Some((Mono(5), 5.)),
        back: Mono(1),
        full: 5.,
        scale: Scale {
            hertz,
            base: 36.,
            cents: 0.,
            stretch: 1.,
        },
    }
}
fn measure(d: &Double, task: Task) -> Result<Found> {
    let rig = d.rig();
    let mut c = Calibration::start(&rig, task)?;
    let until = Instant::now() + Duration::from_secs(120);
    let mut last = 0.;
    loop {
        if let Some(found) = c.poll() {
            return found;
        }
        let now = c.progress();
        assert!(now >= last && now <= 1., "{last} {now}");
        last = now;
        ensure!(Instant::now() < until, "no end");
        d.turn();
        thread::sleep(Duration::from_micros(50));
    }
}

/// After a calibration, no pitch in the range is wrong by more than two cents.
#[test]
fn a_calibration_makes_up_for_gain_and_offset() -> Result<()> {
    for (hertz, gain, offset, bent) in [
        (false, 0.97, 0.13, 0.),
        (false, 1.04, -0.05, 0.002),
        (true, 0.93, 0.02, 0.),
    ] {
        let d = Double::new(8, 4);
        d.bench().block = 512;
        oscillator(&d, hertz, gain, offset, bent);
        let found = measure(&d, task(hertz))?;
        assert!(found.before > 50., "{found:?}");
        assert!(found.after < 2., "{found:?}");
        assert_eq!(d.bench().allocated, 0);
        let t = Tuning {
            name: "x".into(),
            points: found.points,
        };
        assert!(t.valid());
        // By the oscillator's own rule, and not only by what was heard.
        let scale = task(hertz).scale;
        for key in 30..90 {
            let want = scale.volts(key as f32);
            if want > t.points.last().unwrap()[0] || want < t.points[0][0] {
                continue;
            }
            let volts = t.correct(want) * gain + offset;
            let volts = volts + bent * volts * volts;
            let cents = (scale.key(volts) - key as f32) * 100.;
            assert!(cents.abs() < 2., "{hertz} {key} {cents}");
        }
    }
    Ok(())
}

#[test]
fn a_calibration_can_be_ended_and_says_what_is_wrong() -> Result<()> {
    let d = taped(8, 4, 512);
    oscillator(&d, false, 1., 0., 0.);
    let rig = d.rig();
    let mut c = Calibration::start(&rig, task(false))?;
    for _ in 0..200 {
        assert!(c.poll().is_none());
        d.turn();
        thread::sleep(Duration::from_micros(200));
    }
    assert!(wire(&d, 5).contains(&1.));
    // The speakers hear nothing of it.
    assert!(quiet(&pair(&d, 0)));
    drop(c);
    let from = wire(&d, 4).len();
    (0..40).for_each(|_| drop(d.turn()));
    for c in [4, 5] {
        assert!(wire(&d, c)[from + 512..].iter().all(|x| *x == 0.), "{c}");
    }
    // Without gear there is no table.
    let d = Double::new(8, 4);
    d.bench().block = 1_024;
    let e = measure(&d, task(false)).unwrap_err().to_string();
    assert!(e.contains("Check the cables"), "{e}");
    let bad = Task {
        back: Mono(9),
        ..task(false)
    };
    assert!(Calibration::start(&d.rig(), bad).is_err());
    Ok(())
}

#[test]
fn played_voltages_are_the_same_on_every_number_of_threads() -> Result<()> {
    let voice = |i: u8| {
        let notes = (0..8).map(|n| note(n * 240, 240, 40 + (n as u8 * 5 + i) % 24, 100));
        let set = [
            ("Pitch to", to(i * 2)),
            ("Gate to", to(i * 2 + 1)),
            ("Glide", 30.),
        ];
        let mut t = melody(notes.collect(), vec![made(Kind::VoltSynth, 1, &set)]);
        t.lane.name = format!("T{i}");
        t
    };
    let mut section = Section::default();
    section.main.jack = Pair(8);
    let s = song((0..4).map(voice).collect());
    let mut first: Option<Vec<f32>> = None;
    for threads in [1, 2, 3, 4, 8] {
        let d = taped(10, 2, 256);
        let rig = d.rig();
        rig.wire(section);
        pool::FORCED.set(threads);
        let p = play(&rig, &s)?;
        d.run(60_000);
        let at = zero(&p) * 10;
        let tape = d.bench().tape.clone().unwrap()[at..at + 50_000 * 10].to_vec();
        assert!(tape.iter().any(|x| *x != 0.));
        match &first {
            None => first = Some(tape),
            Some(want) => assert!(*want == tape, "{threads}"),
        }
    }
    pool::FORCED.set(0);
    Ok(())
}

/// What comes in moves the voltage that goes out, a fixed time later.
#[test]
fn a_voltage_that_comes_in_moves_a_setting() -> Result<()> {
    use crate::audio::{
        automation::Owner,
        modulation::{self, Home, Kind as Mover, Modulator},
    };
    const STEP: usize = 30_000;
    // How it reads, what comes in, gain, offset, and what the voltage becomes.
    type Case = (f32, fn(usize) -> f32, f32, f32, f32);
    let cases: [Case; 4] = [
        (0., |_| 0.4, 1., 0., 0.45),
        (0., |_| -0.4, 1., 0., 0.05),
        (0., |_| 0.2, 2., -0.2, 0.35),
        // As loud as it is, whichever way it goes.
        (1., |n| if n % 2 == 0 { 0.4 } else { -0.4 }, 1., 0., 0.45),
    ];
    for (reads, wave, gain, offset, want) in cases {
        let knob = made(
            Kind::VoltOut,
            5,
            &[("Volts to", to(3)), ("Range", 1.), ("Value", 0.25)],
        );
        let mut s = song(vec![guide(100_000, 6_000, vec![knob])]);
        let owner = Owner::Track(0);
        let m = Modulator::new(Mover::VoltIn, Home::Track).with(&[
            ("Input", to(1)),
            ("Reads", reads),
            ("Gain", gain),
            ("Offset", offset),
            ("Smooth", 0.05),
        ]);
        let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
        let value = Param::Module {
            module: 5,
            kind: Kind::VoltOut,
            param: 0,
        };
        modulation::assign(&mut s, owner, id, 0, &value, 0.5)?;
        assert_eq!(bay::needs(&s), ["Guide"]);
        let d = taped(6, 2, 256);
        let mut at = 0;
        d.bench().gear = Some(Box::new(move |_, ins| {
            ins[1] += if at >= STEP { wave(at) } else { 0. };
            at += 1;
        }));
        let from = heard(&d, &s, 0, false, 90_000)?;
        assert!(from + 5_000 < STEP);
        let volts = wire(&d, 3);
        let before = 0.25 + offset * 0.5;
        // It moves once the queue to the speakers has run dry of what was made
        // before, give or take the block that a curve is laid over.
        let turn = STEP + bay::latency(0, Rate::FILE);
        for (n, &got) in volts[..80_000].iter().enumerate().skip(from + BLOCK) {
            if n + BLOCK < turn {
                assert!((got - before).abs() < 1e-3, "{n} {got} {before}");
            } else if n > turn + 2 * BLOCK {
                assert!((got - want).abs() < 2e-3, "{n} {got} {want}");
            }
        }
        // Without a device it stands at nothing, and no export can do without.
        let dir = tempdir()?;
        let e = export(&s, &dir.path().join("mix.wav")).unwrap_err();
        assert!(e.to_string().contains("real time"), "{e}");
    }
    Ok(())
}

/// A sound that moves the knob does so on every single frame.
#[test]
fn a_sound_moves_a_voltage_on_every_frame() -> Result<()> {
    use crate::audio::{
        automation::{Owner, Param},
        modulation::{self, Home, Kind as Mover, Modulator},
        routing,
    };
    let set = [("Volts to", to(4)), ("Smooth", 0.1), ("Value", 0.5)];
    let knob = made(Kind::VoltOut, 3, &set);
    let place = knob.kind.specs().iter().position(|s| s.name == "Value");
    let value = Param::Module {
        module: 3,
        kind: Kind::VoltOut,
        param: place.context("no knob")? as u8,
    };
    let mut other = track("Mover", 90_000, |n| [0.9, -0.9, 0.9, 0.][n as usize % 4]);
    other.lane.routing.output = Output::Off;
    let mut s = song(vec![guide(90_000, 6_000, vec![knob]), other]);
    let mut m = Modulator::new(Mover::Signal, Home::Track).with(&[("Listen to", 1.)]);
    if let routing::Key::Track(id) = routing::track_key(&mut s, 1)? {
        m.key = id;
    }
    let to = Owner::Track(0);
    let all = modulation::all_mut(&mut s, to).context("no place")?;
    let id = all.add(m)?;
    modulation::assign(&mut s, to, id, 0, &value, 0.4)?;
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 60_000)?;
    let x = &wire(&d, 4)[at + 10_000..at + 40_000];
    let (low, high) = x
        .iter()
        .fold((1f32, -1f32), |a, x| (a.0.min(*x), a.1.max(*x)));
    // The two sides of that track make a quarter of it together.
    let wide = 1.8 / 4. * 0.4 * 0.5;
    assert!((high - low - wide).abs() < 1e-3, "{low} {high}");
    let first = x.iter().position(|x| near(*x, low)).context("never low")?;
    for (n, x) in x.iter().enumerate().skip(first) {
        let want = [low, high, (low + high) / 2., high][(n - first) % 4];
        assert!((x - want).abs() < 1e-4, "{n} {x} {want}");
    }
    Ok(())
}
