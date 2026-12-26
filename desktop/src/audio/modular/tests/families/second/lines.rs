// SPDX-License-Identifier: GPL-3.0-or-later
//! Delays and shapers.
use super::*;

/// A patch that hears the left test signal at every node of a list, with one
/// writer and one reader of the same number, summed from the reader only.
fn pair(writer: Kind, reader: Kind, set: &[(&str, f32)]) -> Bench {
    let mut b = Bench::new(reader, set, &[], &[]);
    let i = b.patch.add(Node::new(writer)).unwrap();
    let id = b.patch.nodes[i].id;
    b.wire(0, 0, id, 0, 1.);
    b
}
#[test]
fn lines_are_as_long_as_they_say_to_the_frame() {
    let x = click(30000, 1.);
    for (ms, frames) in [(1., 48), (250., 12000), (0.02, 1)] {
        let set = [("Time", ms)];
        let [y, _] = pair(Kind::LineIn, Kind::LineOut, &set).run(0, &x, &[]);
        assert_eq!((y[frames], peak(&y)), (1., 1.), "{ms} ms");
        assert_eq!(y.iter().filter(|v| **v != 0.).count(), 1, "{ms} ms");
    }
    // Half a beat at 90 is a third of a second.
    let set = [("Clock", 1.), ("Length", 0.5)];
    let [y, _] = pair(Kind::LineIn, Kind::LineOut, &set)
        .at(90)
        .run(0, &x, &[]);
    assert_eq!(y[16000], 1.);
    // Twenty seconds.
    let [y, _] =
        pair(Kind::LineIn, Kind::LineOut, &[("Time", 20000.)]).run(0, &click(960_010, 1.), &[]);
    assert_eq!((y[960_000], peak(&y)), (1., 1.));
    // A reader of another number hears nothing.
    let set = [("Number", 2.), ("Time", 1.)];
    let [y, _] = pair(Kind::LineIn, Kind::LineOut, &set).run(0, &x, &[]);
    assert_eq!(peak(&y), 0.);
}
#[test]
fn lines_carry_loops_and_many_readers() {
    // In, line of 100 frames, back at a half. No Loop in is needed.
    let mut p = patch(
        &[
            (Kind::Input, &[]),
            (Kind::LineIn, &[]),
            (Kind::LineOut, &[(2, 100. / 48.)]),
            (Kind::LineOut, &[(2, 30. / 48.)]),
            (Kind::Output, &[]),
        ],
        &[
            (0, 0, 1, 0, 1.),
            (2, 0, 1, 0, 0.5),
            (2, 0, 4, 0, 1.),
            (3, 0, 4, 0, 1.),
        ],
    );
    let mut x = vec![0.; 1000];
    x[..2].fill(1.);
    let y = effect(&p, &x);
    for (i, f) in y.chunks(2).enumerate() {
        let want = match i {
            30 | 100 => 1.,
            130 | 200 => 0.5,
            230 | 300 => 0.25,
            330 | 400 => 0.125,
            430 => 0.0625,
            _ => 0.,
        };
        assert_eq!(f, [want; 2], "frame {i}");
    }
    // However hard the loop is driven, it stays in bounds, and block sizes do
    // not matter.
    p.cables[1].amount = -8.;
    let x = noise(9000);
    let whole = effect(&p, &x);
    assert!(peak(&whole) <= RAIL);
    let mut parts = x.clone();
    run(&mut Engine::new(&p, 120).unwrap(), &mut parts, &[], 19);
    assert_eq!(parts, whole);
}
#[test]
fn recordings_play_back_as_they_went_in() {
    let mut p = patch(
        &[
            (Kind::Input, &[]),
            (Kind::Trigger, &[(0, 1000. / 48.)]),
            (Kind::Recorder, &[]),
            (Kind::TakeOut, &[(8, 1.), (7, 1.)]),
            (Kind::Output, &[]),
        ],
        // The right side opens the gate for 1000 frames.
        &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 1.), (3, 0, 4, 0, 1.)],
    );
    p.nodes[1].params[0] = 1000. / 48.;
    let i = p.add(Node::new(Kind::Sides)).unwrap();
    let sides = p.nodes[i].id;
    let wire = |p: &mut Patch, from, output, to, input| {
        p.connect(Cable {
            from,
            output,
            to,
            input,
            amount: 1.,
        })
        .unwrap()
    };
    p.cables.retain(|c| c.from != 0);
    wire(&mut p, sides, 0, 2, 0);
    wire(&mut p, sides, 1, 1, 0);
    let wave = |i: usize| (i as f32 * 0.05).sin() * 0.5;
    let left: Vec<f32> = (0..8000).map(wave).collect();
    let mut x: Vec<f32> = left.iter().flat_map(|l| [*l, 0.]).collect();
    // It opens at frame 100.
    x[100 * 2 + 1] = 1.;
    let play = |p: &Patch, events: &[(usize, u8, u8)]| {
        let mut y = x.clone();
        run(&mut Engine::new(p, 120).unwrap(), &mut y, events, 256);
        y.iter().step_by(2).copied().collect::<Vec<f32>>()
    };
    // A note at 4000 plays the take from its start. The last frames fade.
    let y = play(&p, &[(4000, 60, 100)]);
    assert_eq!(peak(&y[..4000]), 0.);
    for k in 0..900 {
        near(y[4000 + k], wave(100 + k), 1e-5);
    }
    assert_eq!(peak(&y[5001..]), 0.);
    // Backwards, from the end.
    p.nodes[3].params[6] = 1.;
    let y = play(&p, &[(4000, 60, 100)]);
    for k in 0..900 {
        near(y[4000 + k], wave(1099 - k), 1e-5);
    }
    p.nodes[3].params[6] = 0.;
    // Going round, it never ends while the note is held.
    p.nodes[3].params[5] = 1.;
    let y = play(&p, &[(4000, 60, 100)]);
    for k in [0, 500, 1500, 2500, 3500] {
        near(y[4000 + k], wave(100 + k % 1000), 1e-4);
    }
    p.nodes[3].params[5] = 0.;
    // With the keys an octave up it runs twice as fast.
    p.nodes[3].params[8] = 0.;
    let y = play(&p, &[(4000, 72, 100)]);
    for k in 0..400 {
        near(y[4000 + k], wave(100 + 2 * k), 1e-3);
    }
    assert_eq!(peak(&y[4502..]), 0.);
    // Read by a phase of its own: once in a quarter beat, 6000 frames.
    let mut phase = Node::new(Kind::BeatPhase);
    phase.params[0] = 0.25;
    let i = p.add(phase).unwrap();
    let id = p.nodes[i].id;
    wire(&mut p, id, 0, 3, 2);
    let y = play(&p, &[(2000, 60, 100)]);
    for i in (2100..5900).step_by(100) {
        near(y[i], wave(100 + i / 6), 0.03);
    }
}
#[test]
fn recorders_go_on_go_round_and_clear() {
    // The left signal is recorded while the right one is high.
    let run_on = |set: &[(&str, f32)], x: &[f32], gate: &[f32], output| {
        Bench::new(Kind::Recorder, set, &[0], &[1]).run(output, x, gate)[0].clone()
    };
    let gate = pulses(6000, 2000, 480);
    let ones = vec![1.; 6000];
    let set = [("Length", 20.)];
    // 480 of 960 frames each time, from the start again.
    let place = run_on(&set, &ones, &gate, 1);
    for i in [479, 1500, 2479, 4479] {
        near(place[i], 0.5, 1e-3);
    }
    let on = [set[0], ("Mode", 1.)];
    let place = run_on(&on, &ones, &gate, 1);
    near(place[1500], 0.5, 1e-3);
    // Full after the second time: it stops, and the third adds nothing.
    let running = run_on(&on, &ones, &gate, 2);
    assert_eq!(running.iter().filter(|v| **v > 0.).count(), 960);
    // Round and round while open.
    let round = [("Length", 10.), ("Mode", 2.)];
    let place = run_on(&round, &ones, &vec![1.; 6000], 1);
    near(place[700], 221. / 480., 3e-3);
    assert_eq!(run_on(&round, &ones, &vec![1.; 6000], 2)[5000], 1.);
}
#[test]
fn choruses_flangers_and_phasers_move_copies() {
    // Half and half with one copy that stands still is a comb.
    let set = [("Depth", 0.), ("Mix", 1.), ("Feedback", 0.), ("Time", 2.)];
    let y = through(Kind::Flanger, &set, &click(4800, 1.));
    let first = y.iter().position(|v| v.abs() > 0.5).unwrap();
    assert_eq!((first, y[96]), (96, 1.));
    let minus = [set[0], set[1], set[2], set[3], ("Style", 1.)];
    near(
        through(Kind::Flanger, &minus, &click(4800, 1.))[96],
        -1.,
        1e-6,
    );
    // Through zero at rest, wet and dry fall on each other.
    let zero = [set[0], ("Mix", 0.5), set[2], set[3], ("Style", 2.)];
    let y = through(Kind::Flanger, &zero, &click(4800, 1.));
    near(y[96], 1., 1e-6);
    // Feedback repeats at every multiple of the time.
    let back = [set[0], set[1], ("Feedback", 0.5), set[3]];
    let y = through(Kind::Flanger, &back, &click(4800, 1.));
    for (k, want) in [(1, 1.), (2, 0.5), (3, 0.25)] {
        near(y[96 * k], want, 1e-5);
    }
    // A chorus at rest is a plain delay of 7 ms, and spreads once it moves.
    let still = [("Depth", 0.), ("Mix", 1.)];
    let y = through(Kind::Chorus, &still, &click(4800, 1.));
    near(y[336], 1., 1e-3);
    let hum = tone(440., 48000);
    for style in 0..4 {
        let set = [("Style", style as f32), ("Depth", 0.8), ("Mix", 1.)];
        let [l, r] = Bench::new(Kind::Chorus, &set, &[0], &[]).run(0, &hum, &[]);
        assert!(
            peak(&l) < 2.
                && l[9600..]
                    .iter()
                    .zip(&r[9600..])
                    .any(|(a, b)| (a - b).abs() > 0.1)
        );
    }
    // A phaser of so many stages has half as many notches.
    for (style, stages) in [(0, 4), (1, 6), (2, 8), (3, 12)] {
        let set = [("Style", style as f32), ("Depth", 0.), ("Feedback", 0.)];
        let b = Bench::new(Kind::Phaser, &set, &[0], &[]);
        let [y, _] = b.run(0, &click(24000, 1.), &[]);
        let level: Vec<f64> = (0..3000)
            .map(|k| 20. * 1000f64.powf(k as f64 / 3000.))
            .map(|hz| size(answer(&y[..4800], hz)))
            .collect();
        let dips = level
            .windows(3)
            .filter(|w| w[1] < w[0] && w[1] <= w[2] && w[1] < -15.);
        assert_eq!(dips.count(), stages / 2, "{stages} stages");
    }
}
#[test]
fn frequencies_move_by_hertz_and_pitches_by_semitones() {
    let x = tone(1000., 48000);
    let level = |y: &[f32], hz: f64| {
        let (re, im) = answer(&y[24000..], hz);
        re.hypot(im) * 2. / 24000.
    };
    let set = [("Shift", 0.5), ("Range", 1.)];
    let b = Bench::new(Kind::FreqShift, &set, &[0], &[]);
    let [up, _] = b.run(0, &x, &[]);
    let [down, _] = b.run(1, &x, &[]);
    for (y, there, gone) in [(&up, 1050., 950.), (&down, 950., 1050.)] {
        close(level(y, there), 1., 0.02, "shifted");
        close(level(y, gone), 0., 0.02, "mirror");
        close(level(y, 1000.), 0., 0.02, "what came in");
    }
    // By tempo: two beats a second at 120.
    let set = [("Shift", 1.), ("Range", 4.), ("Length", 0.25)];
    let [up, _] = Bench::new(Kind::FreqShift, &set, &[0], &[]).run(0, &x, &[]);
    close(level(&up, 1008.), 1., 0.02, "by tempo");

    // Where grains hold whole cycles the pitch is exact. Elsewhere each new
    // grain may add or drop part of one.
    for (by, off) in [
        (12., 0.001),
        (-12., 0.001),
        (24., 0.001),
        (7., 0.03),
        (0., 0.001),
    ] {
        let ratio = 2f32.powf(by / 12.);
        let y = through(Kind::PitchShift, &[("Semitones", by)], &tone(480., 96000));
        let found = cycles(&y[48000..]);
        assert!((found / (480. * ratio) - 1.).abs() < off, "{by}: {found}");
        assert!(
            (0.4..0.8).contains(&rms(&y[48000..])),
            "{by}: {}",
            rms(&y[48000..])
        );
    }
    // At rest it is the sound itself, two frames late.
    let x = noise(500);
    let y = through(Kind::PitchShift, &[("Semitones", 0.)], &x);
    same(&y[2..], &x[..x.len() - 2], 1e-5);
}

// ------------------------------------------------------------------ shapers

/// Output for a steady level, after everything has settled.
fn steady(kind: Kind, set: &[(&str, f32)], level: f32) -> f32 {
    *through(kind, set, &vec![level; 4800]).last().unwrap()
}
#[test]
fn diodes_hold_what_physics_says() {
    let set = [("Drive", 0.), ("Cutoff", 20000.)];
    for level in [-8., -1., -0.2, 0., 0.05, 0.5, 2., 8.] {
        // At rest the current through the diodes is what the resistor lets in.
        let v = steady(Kind::DiodeClip, &set, level) as f64;
        let flow = v + 0.01 * (v / 0.25).sinh();
        close(flow, level as f64, 1e-4 * (1. + level.abs() as f64), "law");
    }
    // Small signals meet a low-pass at the cutoff.
    let set = [("Drive", 0.), ("Cutoff", 2000.)];
    let level = |hz| gain_of(Kind::DiodeClip, &set, 0, hz);
    assert!(level(100.) > -0.6 && level(16000.) < level(2000.) - 12.);
    // Bias makes it lean without moving silence.
    let set = [("Bias", 0.5)];
    near(steady(Kind::DiodeClip, &set, 0.), 0., 1e-4);
    let y = through(Kind::DiodeClip, &set, &tone(100., 9600));
    let (up, down) = y[4800..]
        .iter()
        .fold((0f32, 0f32), |(a, b), v| (a.max(*v), b.min(*v)));
    assert!(up < -down - 0.1, "{up} {down}");
}
#[test]
fn second_shapers_bend_levels_as_drawn() {
    let halves = [("Upper", 0.5), ("Lower", -1.)];
    assert_eq!(steady(Kind::Halves, &halves, 0.8), 0.4);
    assert_eq!(steady(Kind::Halves, &halves, -0.8), 0.8);

    // Loud levels bend towards one, quiet ones are lifted or sunk.
    let set = [
        ("Loud from", -6.),
        ("Loud", 1.),
        ("Quiet to", -20.),
        ("Quiet", 0.),
    ];
    let knees =
        |quiet: f32, x: f32| steady(Kind::Knees, &[set[0], set[1], set[2], ("Quiet", quiet)], x);
    near(knees(0., 0.3), 0.3, 1e-6);
    assert!((0.9..1.).contains(&knees(0., 3.)) && knees(0., -3.) == -knees(0., 3.));
    near(knees(1., 0.01), 0.1 * 0.1f32.powf(0.2), 1e-4);
    near(knees(-1., 0.05), 0.1 * 0.5f32.powi(4), 1e-4);
    near(knees(1., 0.1), 0.1, 1e-4);
    assert_eq!(knees(1., 0.), 0.);

    // A drawn step, whichever way levels below zero go.
    let drawn = |below: f32, x: f32| {
        let mut b = Bench::new(Kind::DrawnShape, &[("Below zero", below)], &[0], &[]);
        draw(
            &mut b.patch,
            2,
            &[[0., -0.5, 0.], [0.5, 0.25, 0.], [1., 0.75, 0.]],
        );
        *b.run(0, &[x; 64], &[])[0].last().unwrap()
    };
    assert_eq!(drawn(0., 0.), 0.);
    near(drawn(0., 1.), 0.5, 1e-6);
    near(drawn(0., -1.), -0.75, 1e-6);
    near(drawn(0., 0.5), 0.25, 1e-6);
    near(drawn(1., 0.5), 0.75, 1e-6);
    near(drawn(1., -0.5), -0.75, 1e-6);
    assert_eq!(drawn(2., -0.5), 0.);

    for colour in 0..5 {
        let set = [("Colour", colour as f32), ("Drive", 0.7)];
        assert_eq!(steady(Kind::Character, &set, 0.), 0.);
        for x in [0.01, 0.3, 1.] {
            let y = steady(Kind::Character, &set, x);
            near(steady(Kind::Character, &set, -x), -y, 1e-5);
            assert!(y.abs() <= 1.3);
        }
        assert!(
            steady(Kind::Character, &set, 0.01) > 0.05,
            "quiet parts come up"
        );
    }
}
#[test]
fn smooth_shapers_fold_back_less() {
    use crate::audio::modular::tests::quality::{aliasing, SIZE};
    let hz = 3001. * 48000. / SIZE as f64;
    let x: Vec<f32> = (0..SIZE + 512)
        .map(|i| (std::f64::consts::TAU * hz * i as f64 / 48000.).sin() as f32)
        .collect();
    for colour in 0..5 {
        let at = |smooth: f32| {
            let set = [
                ("Colour", colour as f32),
                ("Drive", 0.4),
                ("Smooth", smooth),
            ];
            aliasing(&through(Kind::Character, &set, &x)[512..], hz)
        };
        let (plain, smooth) = (at(0.), at(1.));
        println!("colour {colour}: {plain:.0} dB, smooth {smooth:.0} dB");
        assert!(smooth < plain - 10., "{colour}: {plain} {smooth}");
    }
}
