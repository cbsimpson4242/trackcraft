// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn second_phase_tools_turn_phases_as_described() {
    let t = ramp(4800, 1.);
    let y = through(Kind::PhaseCurve, &[("Curve", 0.)], &t);
    same(&y, &t, 1e-5);
    let y = through(Kind::PhaseCurve, &[("Curve", 1.)], &t);
    near(y[2400], 0.5f32.powf(0.125), 1e-4);
    let y = through(Kind::PhaseCurve, &[("Curve", -1.)], &t);
    near(y[2400], 0.5f32.powi(8), 1e-4);

    // Two cycles for three that come in, without a jump between them.
    let t3 = ramp(4800, 6.);
    let y = through(Kind::PhaseRate, &[("Times", 2.), ("Over", 3.)], &t3);
    for (a, b) in y.iter().zip(ramp(4800, 4.)) {
        let off = (a - b).abs();
        assert!(off.min(1. - off) < 1e-3, "{a} {b}");
    }
    // A reset starts the count over in the second cycle.
    let mut reset = vec![0.; 4800];
    reset[1000] = 1.;
    let y = both(Kind::PhaseRate, &[("Times", 1.), ("Over", 4.)], &t3, &reset);
    near(y[999], (t3[999] + 1.) / 4., 1e-3);
    near(y[1000], t3[1000] / 4., 1e-3);

    let y = through(Kind::PhaseFocus, &[("Zoom", 2.)], &t);
    for (i, want) in [
        (600, 0.),
        (1800, 0.25),
        (2400, 0.5),
        (3000, 0.75),
        (4500, 1.),
    ] {
        near(y[i], want, 1e-3);
    }
    let y = through(Kind::PhaseMirror, &[("Scale", 2.)], &t);
    for (i, want) in [(0, 0.), (1200, 0.5), (2400, 1.), (3600, 0.5), (4799, 0.)] {
        near(y[i], want, 1e-3);
    }
    let y = through(Kind::PhaseWave, &[("Depth", 0.1)], &t);
    for (i, want) in [(1200, 0.35), (2400, 0.5), (3600, 0.65)] {
        near(y[i], want, 1e-3);
    }

    // The lag takes the short way over the top.
    let mut x = vec![0.95; 2000];
    x[1000..].fill(0.05);
    let y = through(Kind::PhaseLag, &[("Time", 10.)], &x);
    near(y[999], 0.95, 1e-6);
    assert!(y[1010] > 0.95 && y[1200..].iter().all(|v| *v < 0.06));
    assert!(y[1000..].iter().all(|v| *v > 0.94 || *v < 0.06));
    near(y[1999], 0.05, 1e-4);

    for part in 0..4 {
        let b = Bench::new(Kind::PhaseSplit, &[("Parts", 4.)], &[0], &[]);
        let [y, _] = b.run(part, &t, &[]);
        near(y[part * 1200 + 600], 0.5, 1e-3);
        assert_eq!(y[(part * 1200 + 1900) % 4800], 0.);
        let set = [("Parts", 4.), ("After it", 1.)];
        let [y, _] = Bench::new(Kind::PhaseSplit, &set, &[0], &[]).run(part, &t, &[]);
        assert!(y[4799] > 0.99);
    }
    // No tool ever leaves the range of a phase.
    let wild: Vec<f32> = noise(2400).iter().map(|v| v * 9.).collect();
    for &kind in Kind::ALL.iter().filter(|k| k.family() == Family::Phase) {
        if kind.info().ins.len() < 2 || !kind.second() {
            continue;
        }
        let y = both(kind, &[], &wild, &wild[77..]);
        assert!(y.iter().all(|v| (0. ..1.).contains(v)), "{kind:?}");
    }
}
#[test]
fn step_ranges_lead_sequences_by_whole_steps() {
    // Steps 4 to 6 of ten, each an eighth of a beat: 3000 frames at 120.
    let set = [
        ("Steps", 10.),
        ("Length", 3.),
        ("Offset", 4.),
        ("Step", 0.125),
    ];
    let mut b = Bench::new(Kind::StepRange, &set, &[], &[]);
    let mut steps = Node::new(Kind::Steps);
    steps.params[0] = 10.;
    for (k, v) in steps.params[STEP_HEAD..].iter_mut().enumerate() {
        *v = k as f32 / 32.;
    }
    let i = b.patch.add(steps).unwrap();
    let id = b.patch.nodes[i].id;
    b.wire(2, 0, id, 0, 1.);
    b.node = id;
    let [y, _] = b.run(0, &vec![0.; 36000], &[]);
    for (i, y) in y.iter().enumerate() {
        let want = 4 + i / 3000 % 3;
        assert_eq!((y * 32.).round() as usize, want, "frame {i}");
    }
}
#[test]
fn second_sequences_play_their_patterns() {
    // Accents: off, plain, accent.
    let set = [("Length", 3.), ("Step", 0.25)];
    let mut b = Bench::new(Kind::AccentSteps, &set, &[], &[]);
    for (k, v) in [0., 1., 2.].into_iter().enumerate() {
        b.patch.nodes[2].params[STEP_HEAD + k] = v;
    }
    let long = vec![0.; 18000];
    let [plain, _] = b.run(0, &long, &[]);
    let [accent, _] = b.run(1, &long, &[]);
    assert_eq!((ups(&plain), ups(&accent)), (vec![6000], vec![12000]));
    assert_eq!(plain.iter().filter(|v| **v > 0.).count(), 3000);

    // Three pulses in each cycle of a phase, a quarter open.
    let t = ramp(9600, 2.);
    let y = through(Kind::Pulses, &[("Count", 3.), ("Width", 0.25)], &t);
    let on = y.iter().filter(|v| **v > 0.).count();
    assert!((2396..=2404).contains(&on), "{on}");
    let first: Vec<usize> = ups(&y);
    assert!(first.iter().any(|i| i.abs_diff(1600) < 2));
    // Four in a bar of the song by itself.
    let y = source(Kind::Pulses, &[], 96000);
    let ups_after: Vec<usize> = ups(&y).into_iter().filter(|i| *i > 0).collect();
    assert_eq!(ups_after, [24000, 48000, 72000]);

    // Five hits over eight steps lie one or two apart, as evenly as they go.
    let hits = |set: &[(&str, f32)], output| {
        let b = Bench::new(Kind::Spread, set, &[], &[]);
        let [y, _] = b.run(output, &vec![0.; 48000], &[]);
        let open = |k: &usize| y[k * 6000 + 100] > 0.;
        (0..8).filter(open).collect::<Vec<usize>>()
    };
    let set = [("Steps", 8.), ("Hits", 5.), ("Step", 0.25), ("Width", 0.5)];
    let five = hits(&set, 0);
    assert_eq!(five.len(), 5);
    let mut apart: Vec<usize> = five.windows(2).map(|w| w[1] - w[0]).collect();
    apart.push(8 + five[0] - five[4]);
    apart.sort_unstable();
    assert_eq!(apart, [1, 1, 2, 2, 2]);
    // The rests are all the other steps.
    let mut rests = hits(&set, 1);
    rests.extend(&five);
    rests.sort_unstable();
    assert_eq!(rests, [0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(hits(&[("Hits", 0.)], 0).is_empty());
    assert_eq!(hits(&[("Steps", 8.), ("Hits", 32.)], 0).len(), 8);
}
#[test]
fn tables_keep_what_was_written() {
    // One phase writes a sine in the first 6000 frames. The other reads twice
    // for each beat, and goes on doing so once nothing is written any more.
    let mut b = Bench::new(Kind::TableWrite, &[("Size", 4.), ("Join", 1.)], &[1], &[2]);
    let mut phasor = Node::new(Kind::BeatPhase);
    phasor.params[0] = 0.125;
    let mut gate = Node::new(Kind::BeatPhase);
    gate.params[0] = 0.5;
    for (node, output, input) in [(phasor, 0, 0), (gate, 1, 3)] {
        let i = b.patch.add(node).unwrap();
        b.wire(b.patch.nodes[i].id, output, 2, input, 1.);
    }
    let sine = |t: f32| (t * std::f32::consts::TAU).sin();
    let write = ramp(12000, 4.);
    let mut wave: Vec<f32> = write.iter().map(|t| sine(*t)).collect();
    wave[6000..].fill(9.);
    let [y, _] = b.run(0, &write, &wave);
    for (i, y) in y.iter().enumerate().skip(3100) {
        near(*y, sine((i as f32 / 3000.).fract()), 0.06);
    }
    // A phase that skips places leaves no holes behind.
    let b = Bench::new(Kind::TableWrite, &[("Size", 4.)], &[0, 1], &[2]);
    let fast: Vec<f32> = (0..200).map(|i| (i as f32 * 0.03).fract()).collect();
    let [_, _] = b.run(0, &fast, &vec![1.; 200]);
    let mut p = b.patch.clone();
    p.connect(Cable {
        from: 2,
        output: 0,
        to: 1,
        input: 0,
        amount: 1.,
    })
    .unwrap();
    let mut e = Engine::new(&p, 120).unwrap();
    let mut x: Vec<f32> = fast.iter().flat_map(|t| [*t, 1.]).collect();
    e.process(&mut x, &[], 0);
    // From now on it writes at one place and is read there: all ones.
    let mut x: Vec<f32> = (0..256).flat_map(|i| [i as f32 / 256., 1.]).collect();
    e.process(&mut x, &[], 200);
    assert!(x.iter().all(|v| *v == 1.));
}
#[test]
fn slow_waves_run_on_time() {
    // A drawn ramp follows the song: a cycle of two beats is a second.
    let set = [("Clock", 1.), ("Length", 2.)];
    let mut b = Bench::new(Kind::DrawnLfo, &set, &[], &[]);
    draw(&mut b.patch, 2, &[[0., -1., 0.], [1., 1., 0.]]);
    let [y, _] = b.run(0, &vec![0.; 60000], &[]);
    for i in (0..60000).step_by(997) {
        near(y[i], (i % 48000) as f32 / 24000. - 1., 1e-3);
    }
    let positive = at(Kind::DrawnLfo, "Range");
    b.patch.nodes[2].params[positive] = 1.;
    let [y, _] = b.run(0, &vec![0.; 30000], &[]);
    near(y[24000], 0.5, 1e-3);
    // A reset starts it over on that frame.
    let mut b = Bench::new(Kind::DrawnLfo, &[("Rate", 1.)], &[0], &[]);
    draw(&mut b.patch, 2, &[[0., 0., 0.], [1., 1., 0.]]);
    let [y, _] = b.run(0, &pulses(48000, 12000, 100), &[]);
    near(y[11999], 0.25, 1e-3);
    near(y[12000], 0., 1e-6);
    // The first table begins with a sine.
    let y = source(Kind::TableLfo, &[("Rate", 1.)], 48000);
    near(y[12000], 1., 0.01);
    near(y[36000], -1., 0.01);
}
#[test]
fn drawn_envelopes_hold_loop_and_end() {
    let shape = [[0., 0., 0.], [0.25, 1., 0.], [0.5, 0.5, 0.], [1., 0., 0.]];
    let env = |set: &[(&str, f32)], gate: &[f32], output: usize| {
        let mut b = Bench::new(Kind::DrawnEnv, set, &[0], &[]);
        draw(&mut b.patch, 2, &shape);
        b.run(output, gate, &[])[0].clone()
    };
    let hold = |on: usize, all: usize| {
        let mut g = vec![0.; all];
        g[100..100 + on].fill(1.);
        g
    };
    // 1000 frames, played through whatever the gate does.
    let ms = 1000. / 48.;
    let through = [("Length", ms), ("Held", 0.)];
    let y = env(&through, &hold(50, 2000), 0);
    assert_eq!(y[99], 0.);
    for (i, want) in [(100, 0.), (225, 0.5), (350, 1.), (600, 0.5), (850, 0.25)] {
        near(y[i], want, 2e-3);
    }
    assert_eq!(ups(&env(&through, &hold(50, 2000), 1)), [1100]);
    assert_eq!(peak(&y[1100..]), 0.);
    // Held at the third point until the gate closes, then half as long again.
    let held = [("Length", ms), ("Held", 1.), ("Hold at", 3.)];
    let y = env(&held, &hold(3000, 6000), 0);
    near(y[600], 0.5, 2e-3);
    near(y[3099], 0.5, 1e-5);
    near(y[3100 + 250], 0.25, 2e-3);
    assert_eq!(ups(&env(&held, &hold(3000, 6000), 1)), [3600]);
    // Let go early, it goes to the rest without a jump.
    let y = env(&held, &hold(250, 3000), 0);
    let worst = y.windows(2).fold(0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(worst < 0.012, "{worst}");
    assert_eq!(ups(&env(&held, &hold(250, 3000), 1)), [850]);
    // Loops from the second point to the third: 250 frames each.
    let looped = [
        ("Length", ms),
        ("Held", 2.),
        ("Hold at", 3.),
        ("Loop at", 2.),
    ];
    let y = env(&looped, &hold(3000, 6000), 0);
    for k in 0..8 {
        near(y[350 + k * 250], 1., 6e-3);
        near(y[350 + k * 250 + 125], 0.75, 6e-3);
    }
    let there = [looped[0], ("Held", 3.), looped[2], looped[3]];
    let y = env(&there, &hold(3000, 6000), 0);
    for k in 0..5 {
        near(y[350 + k * 500], 1., 6e-3);
        near(y[600 + k * 500], 0.5, 6e-3);
    }
    // In tempo: four beats at 120.
    let y = env(&[("Clock", 1.), ("Held", 0.)], &hold(9, 97000), 0);
    near(y[100 + 24000], 1., 1e-3);
    // A released voice waits for it.
    let mut p = sine();
    p.retype(1, Kind::DrawnEnv);
    let n = &mut p.nodes[1];
    (n.params[1], n.params[3]) = (100., 1.);
    let y = play(&p, 24000, &[(0, 69, 100), (9600, 69, 0)]);
    assert!(peak(&y[(9600 + 2000) * 2..(9600 + 3000) * 2]) > 0.01);
    assert_eq!(peak(&y[(9600 + 5000) * 2..]), 0.);
}
