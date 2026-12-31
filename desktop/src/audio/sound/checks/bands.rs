// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::bands, *};

fn isolator(set: &[(&str, f32)]) -> Patch {
    patch(vec![named(Kind::Isolator, set)])
}

#[test]
fn centred_isolators_are_flat_and_the_linear_one_is_the_input() {
    let mut worst = 0f64;
    for slope in 0..3 {
        for (low, high) in [(250., 2500.), (80., 900.), (1000., 1100.), (60., 11000.)] {
            let set = [
                ("Slope", slope as f32),
                ("Low cross", low),
                ("High cross", high),
            ];
            let h = spectrum(&isolator(&set), 24000);
            for i in 0..60 {
                let hz = 20. * 1000f64.powf(i as f64 / 59.);
                let off = db(h(hz)).abs();
                worst = worst.max(off);
                assert!(off < 0.01, "slope {slope} {low}/{high} {hz:.0} Hz: {off}");
            }
        }
    }
    measure!("isolator flat within {worst:.5} dB when centred, any slope");
    // The linear one gives the input back, late as stated.
    let p = isolator(&[("Phase", 1.)]);
    let late = p.latency();
    let x = noise(20000);
    let y = render(&p, &x);
    let worst = y[late * 2..].iter().zip(&x);
    let worst = worst.map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    measure!(
        "linear isolator returns the input within {:.0} dB, {late} frames late",
        db(worst as f64)
    );
    assert!(late > 0 && worst < 2e-6, "{worst}");
}

#[test]
fn kills_leave_nothing_and_slopes_are_as_steep_as_named() {
    for phase in [0., 1.] {
        let set = [
            ("Phase", phase),
            ("Kill low", 1.),
            ("Kill mid", 1.),
            ("Kill high", 1.),
        ];
        assert_eq!(peak(&render(&isolator(&set), &noise(9000))), 0.);
    }
    // The bottom of a gain is silence, too.
    let set = [("Low", -60.), ("Mid", -60.), ("High", -60.)];
    assert_eq!(peak(&render(&isolator(&set), &noise(9000))), 0.);
    for (slope, want) in [(0., 12.), (1., 24.), (2., 48.)] {
        let set = [("Slope", slope), ("Kill mid", 1.), ("Kill high", 1.)];
        let h = spectrum(&isolator(&set), 48000);
        assert!(db(h(40.)).abs() < 0.25, "{}", db(h(40.)));
        assert!((db(h(250.)) + 6.02).abs() < 0.05, "{}", db(h(250.)));
        let fall = db(h(1000.)) - db(h(2000.));
        measure!("isolator {want} dB slope falls {fall:.1} dB in an octave");
        assert!((fall - want).abs() < want * 0.12, "{want} {fall}");
        // A killed band is as deep as its neighbours are far.
        let set = [("Slope", slope), ("Kill low", 1.)];
        let h = spectrum(&isolator(&set), 48000);
        assert!(db(h(4000.)).abs() < 0.35);
        assert!(db(h(31.25)) < -2.7 * want, "{}", db(h(31.25)));
    }
    // What the page draws is what is heard.
    let m = named(Kind::Isolator, &[("Kill mid", 1.), ("Kill high", 1.)]);
    let h = spectrum(&patch(vec![m.clone()]), 48000);
    for hz in [100., 250., 500., 1000.] {
        let drawn = db(bands::shape(Kind::Isolator, &m.params, 0, hz, Rate::FILE));
        assert!((db(h(hz)) - drawn).abs() < 0.05, "{hz}");
    }
}

#[test]
fn changing_the_slope_or_a_crossover_does_not_click() {
    let x = sine(250., 0.5, 24000);
    let mut rack = Rack::new(&isolator(&[]), 120).unwrap();
    let mut y = x.clone();
    for (i, b) in y.chunks_mut(512).enumerate() {
        match i {
            20 => rack.set(0, 8, 2.),
            30 => rack.set(0, 8, 0.),
            40 => rack.set(0, 6, 900.),
            50 => rack.set(0, 7, 900.),
            _ => {}
        }
        rack.process(b, i as u64 * 256);
    }
    let left: Vec<f32> = y.iter().step_by(2).skip(3000).copied().collect();
    let bend = left.windows(4);
    let bend = bend.map(|w| (w[3] - 3. * w[2] + 3. * w[1] - w[0]).abs());
    let bend = bend.fold(0f32, f32::max);
    // The tone itself bends by 1.8e-5, and a step to the other phase by one.
    assert!(bend < 2e-3, "{bend}");
}

#[test]
fn three_bands_add_up_and_stay_apart() {
    let x = noise(20000);
    let m = named(Kind::BandSplit, &[("Phase", 1.)]);
    assert_eq!((m.chains.len(), m.kind.parts().len()), (3, 3));
    let late = m.latency();
    let y = render(&patch(vec![m]), &x);
    let worst = y[late * 2..].iter().zip(&x);
    let worst = worst.map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 2e-6, "{worst}");
    for slope in 0..3 {
        let m = named(Kind::BandSplit, &[("Slope", slope as f32)]);
        assert_eq!(m.latency(), 0);
        let h = spectrum(&patch(vec![m]), 24000);
        for hz in [30., 120., 250., 700., 2500., 9000., 18000.] {
            assert!(db(h(hz)).abs() < 0.01, "{slope} {hz}: {}", db(h(hz)));
        }
    }
    // Each chain gets its own band, with a device of its own latency in one.
    for (part, hz) in [(0, 60.), (1, 800.), (2, 9000.)] {
        let mut m = named(Kind::BandSplit, &[("Slope", 2.)]);
        for (i, chain) in m.chains.iter_mut().enumerate() {
            if i != part {
                chain.push(named(Kind::Isolator, &[("Phase", 1.), ("Kill low", 1.)]));
                chain.push(with(Kind::Gain, &[(0, -60.)]));
                chain.push(with(Kind::Gain, &[(0, -60.)]));
            }
        }
        let p = patch(vec![m]);
        for tone in [60., 800., 9000.] {
            let level = gain(&p, tone);
            if tone == hz {
                assert!(level.abs() < 0.3, "{part} {tone} {level}");
            } else {
                assert!(level < -45., "{part} {tone} {level}");
            }
        }
    }
}

#[test]
fn tilt_turns_about_its_pivot_and_the_emphasis_lifts_its_octaves() {
    for tilt in [-9f32, 4.] {
        let p = patch(vec![named(
            Kind::Tilt,
            &[("Tilt", tilt), ("Pivot", 1000.), ("Slope", 0.7)],
        )]);
        let h = spectrum(&p, 48000);
        assert!(db(h(1000.)).abs() < 0.05, "{}", db(h(1000.)));
        assert!((db(h(25.)) + tilt as f64).abs() < 0.1, "{}", db(h(25.)));
        assert!((db(h(18000.)) - tilt as f64).abs() < 0.2);
        // Mirrored: as far down below as up above.
        assert!((db(h(500.)) + db(h(2000.))).abs() < 0.05);
    }
    let x = noise(4000);
    for kind in [Kind::Tilt, Kind::Emphasis] {
        let y = render(&patch(vec![with(kind, &[])]), &x);
        let worst = y.iter().zip(&x).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0f32, f32::max) < 1e-6, "{kind:?}");
    }
    let set = [("Frequency", 1000.), ("Gain", 12.), ("Octaves", 2.)];
    let h = spectrum(&patch(vec![named(Kind::Emphasis, &set)]), 48000);
    assert!((db(h(1000.)) - 12.).abs() < 0.05);
    // Half of the gain at the edges, two octaves apart.
    assert!((db(h(500.)) - 6.).abs() < 0.3 && (db(h(2000.)) - 6.).abs() < 0.3);
    assert!(db(h(30.)).abs() < 0.1);
    // Alone, only the region is left.
    let set = [("Frequency", 1000.), ("Octaves", 0.5), ("Listen", 1.)];
    let h = spectrum(&patch(vec![named(Kind::Emphasis, &set)]), 48000);
    assert!(db(h(1000.)).abs() < 0.05 && db(h(100.)) < -25. && db(h(9000.)) < -20.);
}
