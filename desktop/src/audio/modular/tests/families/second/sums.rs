// SPDX-License-Identifier: GPL-3.0-or-later
//! Pitch, maths and logic.
use super::*;

fn to(kind: Kind, set: &[(&str, f32)], x: f32) -> f32 {
    through(kind, set, &[x; 4])[3]
}
#[test]
fn second_pitch_tools_find_their_notes() {
    near(
        source(Kind::FixedPitch, &[("Key", 69.), ("Cents", 50.)], 2)[1],
        9.5 / 12.,
        1e-6,
    );
    // C, E and G alone are left.
    let off: Vec<(&str, f32)> = ["C#", "D", "D#", "F", "F#", "G#", "A", "A#", "B"]
        .iter()
        .map(|n| (*n, 1.))
        .collect();
    for (key, want) in [
        (60, 60),
        (61, 60),
        (62, 60),
        (63, 64),
        (66, 67),
        (70, 72),
        (50, 48),
    ] {
        let y = to(Kind::NotePick, &off, (key as f32 - 60.) / 12.);
        near(y * 12. + 60., want as f32, 1e-4);
    }
    // The keys that are down now, of whatever octave.
    let mut b = Bench::new(Kind::NotePick, &[("Notes", 1.), ("Notes", 1.)], &[0], &[]);
    let x = vec![5.2 / 12.; 3000];
    let events = [(100, 50, 90), (1000, 65, 90), (2000, 50, 0), (2000, 65, 0)];
    let [y, _] = b.notes(0, &x, &[], &events);
    for (i, want) in [(50, 5.2), (500, 2.), (1500, 5.), (2500, 5.2)] {
        near(y[i] * 12., want, 1e-4);
    }
    b.node = 2;
    assert_eq!(ups(&b.notes(1, &x, &[], &events)[0]), [100, 1000, 2000]);

    // A pure fifth above A, and a pure third.
    let set = [("Root", 9.), ("Ratios", 0.)];
    near(
        to(Kind::RatioSnap, &set, 16.2 / 12.),
        0.75 + 1.5f32.log2(),
        1e-5,
    );
    near(
        to(Kind::RatioSnap, &set, 0.75 + 4. / 12.),
        0.75 + 1.25f32.log2(),
        1e-5,
    );
    let harmonics = [("Ratios", 4.)];
    near(
        to(Kind::RatioSnap, &harmonics, 0.35),
        5f32.log2() - 2.,
        1e-5,
    );
    near(to(Kind::RatioSnap, &harmonics, -3.), -2., 1e-6);
    let sevenths = [("Ratios", 5.)];
    near(to(Kind::RatioSnap, &sevenths, 0.8), 1.75f32.log2(), 1e-5);

    let b = Bench::new(Kind::PitchSum, &[("In 2", 1.), ("In 3", -12.)], &[], &[]);
    let b = b.with(0, 0.5).with(1, 1.).with(2, 0.25);
    near(b.run(0, &[0.; 2], &[])[0][0], 0.5 + 1. / 12. - 0.25, 1e-6);
}
#[test]
fn frequencies_and_voltages_go_both_ways() {
    near(to(Kind::HzToPitch, &[], 0.44), 0.75, 1e-4);
    near(to(Kind::PitchToHz, &[], 0.75), 0.44, 1e-4);
    near(to(Kind::PitchToHz, &[("1.0 is", 1.)], 0.75), 4.4, 1e-3);
    // The sides lie so many hertz apart.
    let set = [("1.0 is", 1.), ("Sides", 2.)];
    let [l, r] = Bench::new(Kind::PitchToHz, &set, &[0], &[]).run(0, &[0.75; 2], &[]);
    near(r[0] - l[0], 0.04, 1e-4);
    // Ten octaves to full level, so an octave is a tenth.
    near(to(Kind::PitchToDc, &[], 1.), 0.1, 1e-6);
    near(
        to(Kind::PitchToDc, &[("Root key", 48.), ("Octaves", 5.)], 0.),
        0.2,
        1e-6,
    );
    for x in [-1.5, 0., 0.7] {
        let there = to(Kind::PitchToDc, &[], x);
        near(to(Kind::DcToPitch, &[], there), x, 1e-5);
    }
    near(to(Kind::DcToPitch, &[("Snap", 1.)], 0.0502), 0.5, 1e-6);
}
#[test]
fn pitches_are_found_in_sounds() {
    let b = |output, x: &[f32]| {
        Bench::new(Kind::PitchFind, &[], &[0], &[]).run(output, x, &[])[0].clone()
    };
    for hz in [82.4f32, 220., 440., 987.] {
        // A tone with strong harmonics.
        let x: Vec<f32> = (0..24000)
            .map(|i| {
                let t = i as f32 * hz / RATE * std::f32::consts::TAU;
                (t.sin() + 0.8 * (2. * t).sin() + 0.5 * (3. * t).sin()) * 0.3
            })
            .collect();
        let y = b(0, &x);
        let cents = (y[23000] - (hz / 261.625_58).log2()) * 1200.;
        assert!(cents.abs() < 6., "{hz} Hz is {cents} cents off");
        assert_eq!(b(1, &x)[23000], 1.);
    }
    // Quiet or without a pitch, it says so and keeps the last one.
    let mut x = tone(440., 48000);
    x[24000..].fill(0.);
    assert_eq!(b(1, &x)[47000], 0.);
    near(b(0, &x)[47000], 0.75, 0.01);
}
#[test]
fn second_maths_is_right() {
    for x in [-2.5f32, -0.3, 0., 0.7, 3.] {
        let recip = if x == 0. { 0. } else { 1. / x };
        near(to(Kind::Reciprocal, &[], x), recip, 1e-5);
        near(
            to(Kind::ExpBase, &[("Base", 1.)], x),
            x.exp(),
            1e-4 * x.exp(),
        );
        near(
            to(Kind::ExpBase, &[("Base", 2.)], x * 0.5),
            10f32.powf(x * 0.5),
            1e-4 * 31.,
        );
        near(to(Kind::WholePower, &[("Power", 3.)], x), x.powi(3), 1e-4);
        near(to(Kind::Root, &[("Degree", 3.)], x), x.cbrt(), 1e-5);
        near(
            to(Kind::Root, &[("Degree", 4.)], x),
            x.abs().powf(0.25).copysign(x),
            1e-5,
        );
        let b = Bench::new(Kind::SignOf, &[], &[0], &[]);
        assert_eq!(b.run(0, &[x], &[])[0][0], x.abs());
        let sign = if x == 0. { 0. } else { x.signum() };
        assert_eq!(b.run(1, &[x], &[])[0][0], sign);
    }
    near(to(Kind::WholePower, &[("Power", -2.)], 4.), 1. / 16., 1e-6);
    assert_eq!(to(Kind::WholePower, &[("Power", -2.)], 0.), 0.);
    near(to(Kind::LogBase, &[("Base", 2.)], 100.), 2., 1e-5);
    near(to(Kind::LogBase, &[("Base", 1.)], 2.), 2f32.ln(), 1e-5);
    near(to(Kind::ToDb, &[], 0.5), -6.0206, 1e-3);
    near(to(Kind::ToDb, &[], 0.), -120., 1e-2);
    near(to(Kind::FromDb, &[], -20.), 0.1, 1e-5);
    let b = Bench::new(Kind::Product, &[], &[], &[]);
    let b = b.with(0, 3.).with(4, -2.).with(7, 0.5);
    assert_eq!(b.run(0, &[0.; 1], &[])[0][0], -3.);
    assert_eq!(source(Kind::Product, &[], 1), [0.]);
}
#[test]
fn second_logic_follows_its_truth_tables() {
    let (a, b) = ([0., 0., 1., 1.], [0., 1., 0., 1.]);
    for (kind, want) in [
        (Kind::Nand, [1., 1., 1., 0.]),
        (Kind::Nor, [1., 0., 0., 0.]),
        (Kind::Xnor, [1., 0., 0., 1.]),
    ] {
        assert_eq!(both(kind, &[], &a, &b), want, "{kind:?}");
    }
    assert_eq!(source(Kind::Button, &[("Button", 1.)], 3), [1.; 3]);
    assert_eq!(source(Kind::Button, &[], 3), [0.; 3]);
}
#[test]
fn buttons_give_one_pulse_each_time() {
    let mut p = patch(
        &[(Kind::Button, &[(1, 1.), (2, 1.)]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    // On from the start is not a press.
    p.nodes[0].params[0] = 1.;
    let mut e = Engine::new(&p, 120).unwrap();
    let mut x = [0.; 512];
    e.process(&mut x, &[], 0);
    assert_eq!(peak(&x), 0.);
    for round in 0..2u64 {
        e.tweak(0, 0, 0.);
        x.fill(0.);
        e.process(&mut x, &[], 256 + round * 512);
        assert_eq!(peak(&x), 0.);
        e.tweak(0, 0, 1.);
        x.fill(0.);
        e.process(&mut x, &[], 512 + round * 512);
        assert_eq!(x.iter().step_by(2).filter(|v| **v == 1.).count(), 48);
    }
    // A new version of the patch does not press it again.
    let mut again = Engine::new(&p, 120).unwrap();
    again.adopt(&mut e);
    x.fill(0.);
    again.process(&mut x, &[], 9000);
    assert_eq!(peak(&x), 0.);
}
#[test]
fn gates_wait_repeat_and_come_late_to_the_frame() {
    // A trigger at 130 waits for the clock at 200.
    let clock = pulses(1000, 200, 50);
    let mut hit = vec![0.; 1000];
    hit[130..140].fill(1.);
    hit[600..610].fill(1.);
    let y = both(Kind::ClockWait, &[], &hit, &clock);
    assert_eq!(ups(&y), [200, 600]);
    assert_eq!(y.iter().filter(|v| **v > 0.).count(), 100);
    // Or for the next beat of the song.
    let mut late = vec![0.; 60000];
    late[100] = 1.;
    let y = through(Kind::ClockWait, &[("Clock", 1.)], &late);
    assert_eq!(ups(&y), [24000]);

    // A thousand hertz while open: every 48 frames, from the first one.
    let mut open = vec![0.; 1000];
    open[100..340].fill(1.);
    let set = [("Rate", 1000.), ("Width", 0.25)];
    let y = through(Kind::GateRepeat, &set, &open);
    assert_eq!(ups(&y), [100, 148, 196, 244, 292]);
    assert_eq!(y.iter().filter(|v| **v > 0.).count(), 60);
    let set = [("Clock", 1.), ("Length", 0.0625)];
    let y = through(Kind::GateRepeat, &set, &vec![1.; 6000]);
    assert_eq!(ups(&y), [0, 1500, 3000, 4500]);

    let ms = |frames: f32| frames / 48.;
    let set = [("Open after", ms(100.)), ("Close after", ms(100.))];
    let y = through(Kind::GateDelay, &set, &open);
    assert_eq!(
        (ups(&y), y.iter().filter(|v| **v > 0.).count()),
        (vec![200], 240)
    );
    // Short gates come through one after the other.
    let fast = pulses(1000, 40, 10);
    let y = through(Kind::GateDelay, &set, &fast);
    for i in 100..1000 {
        assert_eq!(y[i], fast[i - 100], "frame {i}");
    }
    // A longer way shut makes it longer, a shorter one never leaves it open.
    let set = [("Open after", ms(1.)), ("Close after", ms(200.))];
    let y = through(Kind::GateDelay, &set, &open);
    assert_eq!(y.iter().filter(|v| **v > 0.).count(), 240 + 199);
    let set = [("Open after", ms(400.)), ("Close after", ms(1.))];
    let y = through(Kind::GateDelay, &set, &open);
    assert_eq!((ups(&y), y[502]), (vec![500], 0.));
}
#[test]
fn outputs_take_turns() {
    let hit = pulses(1000, 100, 5);
    let now = |set: &[(&str, f32)], reset: &[f32]| -> Vec<Option<usize>> {
        let b = Bench::new(Kind::Turns, set, &[0], &[1]);
        let all: Vec<Vec<f32>> = (0..8).map(|k| b.run(k, &hit, reset)[0].clone()).collect();
        (0..10)
            .map(|step| {
                let on: Vec<usize> = (0..8).filter(|k| all[*k][step * 100 + 50] > 0.).collect();
                assert!(on.len() <= 1);
                on.first().copied()
            })
            .collect()
    };
    let still = vec![0.; 1000];
    let want: Vec<_> = (0..10).map(|k| Some(k % 3)).collect();
    assert_eq!(now(&[("Outputs", 3.)], &still), want);
    let want: Vec<_> = (0..10).map(|k| Some(2 - k % 3)).collect();
    assert_eq!(now(&[("Outputs", 3.), ("Order", 1.)], &still), want);
    // After a reset nothing is open until the next trigger, which is the first.
    let mut reset = still.clone();
    reset[320..380].fill(1.);
    let y = now(&[("Outputs", 4.)], &reset);
    assert_eq!(y[2..6], [Some(2), None, Some(0), Some(1)]);
    let random = now(&[("Outputs", 8.), ("Order", 2.)], &still);
    assert!(random.iter().all(Option::is_some) && random[1..].iter().any(|k| *k != random[1]));
}
