// SPDX-License-Identifier: GPL-3.0-or-later
//! Mixing and levels.
use super::*;

#[test]
fn bands_add_up_flat() {
    let x = click(48000, 1.);
    let parts = |kind: Kind, set: &[(&str, f32)], count: usize| -> Vec<Vec<f32>> {
        let b = Bench::new(kind, set, &[0], &[]);
        (0..count).map(|k| b.run(k, &x, &[])[0].clone()).collect()
    };
    let two = parts(Kind::TwoBands, &[("Split", 1000.)], 2);
    let three = parts(Kind::ThreeBands, &[("Lower", 200.), ("Upper", 3000.)], 3);
    for all in [&two, &three] {
        let sum: Vec<f32> = (0..48000).map(|i| all.iter().map(|b| b[i]).sum()).collect();
        for hz in [30., 200., 700., 1000., 3000., 12000.] {
            close(size(answer(&sum, hz)), 0., 0.02, &format!("sum at {hz}"));
        }
    }
    // Both halves are 6 dB down where they meet, and fall by 24 dB an octave.
    close(size(answer(&two[0], 1000.)), -6.02, 0.05, "low");
    close(size(answer(&two[1], 1000.)), -6.02, 0.05, "high");
    let fall = size(answer(&two[0], 4000.)) - size(answer(&two[0], 8000.));
    assert!((23. ..28.).contains(&fall), "{fall}");
    close(size(answer(&three[1], 800.)), 0., 0.2, "middle");
    assert!(size(answer(&three[1], 20.)) < -70. && size(answer(&three[2], 200.)) < -80.);
}
#[test]
fn scans_fade_from_place_to_place() {
    let level = |place: f32, set: &[(&str, f32)]| {
        let mut b = Bench::new(Kind::ScanIn, set, &[], &[]);
        for k in 0..8 {
            b = b.with(k, (k + 1) as f32);
        }
        b.with(8, place).run(0, &[0.; 8], &[])[0][4]
    };
    let four = [("Inputs", 4.)];
    for (place, want) in [
        (0., 1.),
        (1. / 3., 2.),
        (0.5, 2.5),
        (1., 4.),
        (2., 4.),
        (-1., 1.),
    ] {
        near(level(place, &four), want, 1e-5);
    }
    let round = [("Inputs", 4.), ("Ends", 1.)];
    for (place, want) in [(0., 1.), (0.25, 2.), (0.875, 2.5), (1., 1.)] {
        near(level(place, &round), want, 1e-5);
    }
    // Out of the same places it goes, and nothing is lost on the way.
    let out = |place: f32, k: usize| {
        let b = Bench::new(Kind::ScanOut, &[("Outputs", 3.)], &[], &[]);
        b.with(0, 1.).with(1, place).run(k, &[0.; 8], &[])[0][4]
    };
    for (place, want) in [
        (0., [1., 0., 0.]),
        (0.25, [0.5, 0.5, 0.]),
        (1., [0., 0., 1.]),
    ] {
        for (k, want) in want.into_iter().enumerate() {
            near(out(place, k), want, 1e-6);
        }
    }
    // Even power halfway.
    let even = [("Inputs", 2.), ("Law", 1.)];
    near(level(0.5, &even), 3. * 0.5f32.sqrt(), 1e-5);
}
#[test]
fn sides_switches_and_values_do_as_they_say() {
    let set = [("Left", 6.), ("Right", -6.)];
    let [l, r] = Bench::new(Kind::SideGains, &set, &[0], &[]).run(0, &[1.; 4], &[]);
    near(l[0], 1.9953, 1e-3);
    near(r[0], 0.5012, 1e-3);
    near(source(Kind::DbValue, &[("Level", -20.)], 4)[0], 0.1, 1e-6);
    let y = both(
        Kind::OnSwitch,
        &[("Fade", 1.)],
        &[1.; 200],
        &pulses(200, 100, 5),
    );
    // Each trigger flips it, over 48 frames.
    assert_eq!((y[0], y[99], y[160]), (0., 0., 1.));
    near(y[124], 25. / 48., 1e-3);
    assert_eq!(
        through(Kind::OnSwitch, &[("Signal", 1.)], &[1.; 9]),
        [0.; 9]
    );
    near(
        source(Kind::Pad, &[("X", 0.25), ("Range", 1.)], 4)[0],
        -0.5,
        1e-6,
    );
}
#[test]
fn stacks_can_be_mixed_copy_by_copy() {
    // One module puts out a constant for every copy.
    let level = |kind: Kind, set: &[(&str, f32)], stack: u8| {
        let mut b = Bench::new(kind, set, &[], &[]).with(0, 1.);
        b.patch.stack = stack;
        b.patch.voices = 1;
        let [l, r] = b.notes(0, &vec![0.; 1000], &[], &[(0, 60, 100)]);
        // A stack plays at the level of one.
        let gain = (stack as f32).sqrt();
        (l[900] * gain, r[900] * gain)
    };
    near(level(Kind::StackMix, &[], 4).0, 4., 1e-3);
    let set = [("Level 2", 0.5), ("Copy 3", 1.), ("Pan 1", 1.)];
    let (l, r) = level(Kind::StackMix, &set, 3);
    near(l, 0.5, 1e-3);
    near(r, 1.5, 1e-3);
    // One alone silences the others, unless it is not in play.
    near(level(Kind::StackMix, &[("Copy 2", 2.)], 4).0, 1., 1e-3);
    near(level(Kind::StackMix, &[("Copy 8", 2.)], 4).0, 4., 1e-3);
    near(level(Kind::StackGate, &[("Copy 1", 1.)], 4).0, 3., 1e-3);
}
#[test]
fn many_voices_become_one() {
    // Three notes give their pitches, half an octave apart and one below.
    let take = |how: f32, output: u8| {
        let mut b = Bench::new(Kind::Flatten, &[("Take", how)], &[], &[]);
        let i = b.patch.add(Node::new(Kind::PitchIn)).unwrap();
        let id = b.patch.nodes[i].id;
        b.wire(id, 0, 2, 0, 1.);
        let events = [(0, 66, 100), (10, 48, 100), (20, 72, 100), (400, 48, 0)];
        b.notes(output as usize, &vec![0.; 4000], &[], &events)[0].clone()
    };
    for (how, want) in [(0., 1.), (1., 0.5), (2., 0.5 / 3.), (3., -1.), (4., 1.)] {
        near(take(how, 0)[300], want, 1e-5);
    }
    // The count, and what is left once one of them has gone.
    let count = take(0., 1);
    assert_eq!(
        (count[5], count[15], count[300], count[3900]),
        (1., 2., 3., 2.)
    );
    near(take(3., 0)[3900], 0.5, 1e-5);
    // It runs once, so what follows does, too.
    let b = Bench::new(Kind::Flatten, &[], &[0], &[]);
    assert!(!b.patch.voiced()[2]);
}
#[test]
fn averages_and_peaks_keep_exact_time() {
    let mut x = vec![0.; 4000];
    x[100..200].fill(1.);
    let set = [("Time", 100. / 48.)];
    let y = through(Kind::Average, &set, &x);
    for (i, want) in [(99, 0.), (149, 0.5), (199, 1.), (249, 0.5), (299, 0.)] {
        near(y[i], want, 1e-6);
    }
    assert_eq!(peak(&y[299..]), 0.);
    // The power of a sine is that of a steady half.
    let set = [("Time", 100.), ("Of", 1.)];
    near(
        through(Kind::Average, &set, &tone(100., 9600))[9599],
        0.5f32.sqrt(),
        1e-3,
    );

    let mut x = vec![0.; 3000];
    x[100] = -1.;
    x[700] = 0.5;
    let set = [("Hold", 10.), ("Release", 1.), ("Of", 1.)];
    let y = through(Kind::PeakHold, &set, &x);
    assert_eq!(
        (y[99], y[100], y[580], y[700], y[1100]),
        (0., 1., 1., 0.5, 0.5)
    );
    assert!(y[640] < 0.01 && y[1300] < 0.01);
    assert_eq!(
        through(Kind::PeakHold, &[], &x)[600],
        0.,
        "negative peaks do not count"
    );
}
#[test]
fn values_wander_down_the_line() {
    let x: Vec<f32> = (0..1000).map(|i| (i / 100) as f32).collect();
    let clock = pulses(1000, 100, 10);
    for k in 0..8 {
        let b = Bench::new(Kind::ShiftLine, &[], &[0], &[1]);
        let [y, _] = b.run(k, &x, &clock);
        for step in 0..10 {
            assert_eq!(
                y[step * 100 + 50],
                step.saturating_sub(k) as f32,
                "{k} {step}"
            );
        }
    }
    // Round a loop of four, the first value comes back.
    let b = Bench::new(
        Kind::ShiftLine,
        &[("Length", 4.), ("Round", 1.)],
        &[0],
        &[1],
    );
    let one: Vec<f32> = (0..1000).map(|i| if i < 100 { 1. } else { 0. }).collect();
    let [y, _] = b.run(0, &one, &clock);
    let on: Vec<usize> = (0..10).filter(|k| y[k * 100 + 50] == 1.).collect();
    assert_eq!(on, [0, 4, 8]);
}
#[test]
fn curves_and_ranges_bend_levels() {
    let to = |kind, set: &[(&str, f32)], x: f32| through(kind, set, &[x])[0];
    near(to(Kind::Bender, &[("Bend", 0.)], 0.3), 0.3, 1e-6);
    near(
        to(Kind::Bender, &[("Bend", -1.)], 0.5),
        0.5f32.powi(8),
        1e-5,
    );
    assert_eq!(to(Kind::Bender, &[], -0.5), 0.);
    let ways = [("Bend", 0.5), ("Range", 1.)];
    near(
        to(Kind::Bender, &ways, -0.5),
        -to(Kind::Bender, &ways, 0.5),
        1e-6,
    );
    for (x, want) in [(0., 0.), (0.5, 0.5), (1., 1.)] {
        near(to(Kind::SCurve, &[("Bend", 1.)], x), want, 1e-6);
    }
    assert!((to(Kind::SCurve, &[("Bend", 1.)], 0.7) - 0.5).abs() < 0.01);
    assert!(to(Kind::SCurve, &[("Bend", -1.)], 0.6) > 0.85);
    let set = [("From", -40.), ("To", 0.)];
    for (x, want) in [(0., 0.01), (0.5, 0.1), (1., 1.), (2., 1.)] {
        near(to(Kind::DbRange, &set, x), want, 1e-4);
    }
    assert_eq!(to(Kind::Polarity, &[], -1.), 0.);
    assert_eq!(to(Kind::Polarity, &[("To", 1.)], 0.25), -0.5);
    // Velocity scales by as much as is asked for.
    let gain = |amount: f32| {
        let b = Bench::new(Kind::VeloGain, &[("Amount", amount)], &[], &[]).with(0, 1.);
        b.notes(0, &vec![0.; 600], &[], &[(0, 60, 64)])[0][500]
    };
    near(gain(1.), 64. / 127., 1e-4);
    near(gain(0.5), 0.5 + 32. / 127., 1e-4);
}
#[test]
fn copies_know_their_place_and_read_outs_pass_on() {
    let mut b = Bench::new(Kind::VoiceInfo, &[], &[], &[]);
    (b.patch.voices, b.patch.stack) = (1, 4);
    let of = |output| b.notes(output, &vec![0.; 200], &[], &[(0, 60, 100)])[0][150] * 2.;
    // Four copies count from zero: six in all, and four times four.
    near(of(3), 6., 1e-4);
    near(of(4), 16., 1e-4);
    for unit in 0..7 {
        let x = [0.25, -3., 0., 7.];
        assert_eq!(through(Kind::Readout, &[("Unit", unit as f32)], &x), x);
    }
}
