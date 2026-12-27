// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur, the offset, the band clipper and both passive equalizers.
use super::{super::picture::handles, *};

/// Answer to a click on both sides.
fn click(m: Module, frames: usize) -> Vec<f32> {
    let mut x = vec![0.; frames * 2];
    (x[0], x[1]) = (1., 1.);
    render(&patch(vec![m]), &x)
}
fn left(y: &[f32]) -> Vec<f32> {
    y.iter().step_by(2).copied().collect()
}
fn power(y: &[f32]) -> f64 {
    y.iter().map(|v| (*v as f64).powi(2)).sum()
}

#[test]
fn a_blur_smears_a_click_without_an_echo_and_keeps_the_level() {
    for size in [10., 30., 120.] {
        let m = named(Kind::Blur, &[("Mix", 1.), ("Size", size), ("Density", 1.)]);
        let y = left(&click(m.clone(), 48_000));
        let all = power(&y);
        // No single moment stands out, and there is something everywhere.
        let most = y.iter().fold(0f32, |a, v| a.max(v.abs())) as f64;
        assert!(most * most < 0.12 * all, "{size}: {}", most * most / all);
        let span = (size * 48.) as usize;
        let empty = y[span / 4..span].chunks(span / 40);
        let empty = empty.filter(|c| power(c) < 1e-5 * all).count();
        assert_eq!(empty, 0, "{size}");
        // It takes about as long as it is large.
        let middle: f64 = y
            .iter()
            .enumerate()
            .map(|(i, v)| i as f64 * (*v as f64).powi(2))
            .sum();
        let middle = middle / all / 48.;
        let size = size as f64;
        assert!(
            (0.4 * size..1.6 * size).contains(&middle),
            "{size}: {middle}"
        );
        measure!(
            "blur {size} ms: middle of the answer {middle:.1} ms, highest part {:.1} dB",
            db(most / all.sqrt())
        );
    }
    // As loud as what comes in, with little and with much going round.
    let x = noise(96_000);
    for back in [0., 0.5, 0.9] {
        let m = named(
            Kind::Blur,
            &[("Mix", 1.), ("Feedback", back), ("Damping", 0.)],
        );
        let y = render(&patch(vec![m]), &x);
        let off = db(rms(&y[96_000..]) / rms(&x[96_000..]));
        assert!(off.abs() < 1.5, "{back}: {off} dB");
    }
}
#[test]
fn a_blur_lasts_longer_dulls_and_spreads_as_it_is_set() {
    let tail = |set: &[(&str, f32)]| {
        let mut m = named(Kind::Blur, &[("Mix", 1.), ("Damping", 0.)]);
        for (name, v) in set {
            let i = m.kind.specs().iter().position(|s| s.name == *name).unwrap();
            m.params[i] = *v;
        }
        click(m, 48_000)
    };
    let late = |y: &[f32]| power(&y[9600 * 2..]) / power(y);
    let (short, long) = (
        late(&tail(&[("Feedback", 0.2)])),
        late(&tail(&[("Feedback", 0.9)])),
    );
    assert!(short < 1e-4 && long > 0.1, "{short} {long}");
    // Treble goes first where it is damped.
    let bright = |y: Vec<f32>| {
        let h = magnitude(y[4800 * 2..4800 * 2 + 19_200].to_vec());
        let sum = |a: usize| (0..60).map(|i| h((a + i * 37) as f64).powi(2)).sum::<f64>();
        10. * (sum(9000) / sum(300)).log10()
    };
    let open = bright(tail(&[("Feedback", 0.8)]));
    let dull = bright(tail(&[("Feedback", 0.8), ("Damping", 1.)]));
    assert!(dull < open - 12., "{open} {dull}");
    // The same on both sides goes apart, and together again without width.
    let sides = |y: &[f32]| {
        let side: Vec<f32> = y.chunks(2).map(|f| f[0] - f[1]).collect();
        power(&side) / power(y)
    };
    assert!(sides(&tail(&[])) > 0.3);
    assert_eq!(sides(&tail(&[("Width", 0.)])), 0.);
}

#[test]
fn an_offset_adds_a_constant_to_either_side() {
    let x = noise(2000);
    let added = |set: &[(&str, f32)]| {
        let y = render(&patch(vec![named(Kind::Offset, set)]), &x);
        let off = [0, 1].map(|ch| y[ch] - x[ch]);
        for (a, b) in y
            .iter()
            .zip(&x)
            .enumerate()
            .map(|(i, (a, b))| (a - b, off[i % 2]))
        {
            assert!((a - b).abs() < 1e-6);
        }
        off.map(|v| (v * 1000.).round() / 1000.)
    };
    assert_eq!(added(&[("Left", 0.25), ("Right", -0.5)]), [0.25, 0.25]);
    let apart = [("Left", 0.25), ("Right", -0.5), ("Link", 0.)];
    assert_eq!(added(&apart), [0.25, -0.5]);
    // Without one the sound is not touched at all.
    assert_eq!(render(&patch(vec![with(Kind::Offset, &[])]), &x), x);
    // A curve that treats both halves of a wave alike makes no even overtones
    // until the wave stands off its middle.
    let drive = with(Kind::Drive, &[(1, 12.)]);
    let second = |m: Vec<Module>| {
        let y = render(&patch(m), &sine(500., 0.5, 48_000));
        let at = |hz: f64| tone(&y, hz, 24_000..43_200).0;
        db(at(1000.) / at(500.))
    };
    let even = second(vec![drive.clone()]);
    let odd = second(vec![named(Kind::Offset, &[("Left", 0.2)]), drive]);
    assert!(even < -80. && odd > -20., "{even} {odd}");
}

#[test]
fn a_band_clipper_holds_each_band_to_its_own_ceiling() {
    let set = [
        ("Low ceiling", -12.),
        ("Mid ceiling", -6.),
        ("High ceiling", -18.),
    ];
    for (hz, top) in [(30., -12.), (900., -6.), (15_000., -18.)] {
        for knee in [0., 1.] {
            for early in [0., 2.] {
                let mut m = named(Kind::Clipper, &set);
                (m.params[1], m.params[7], m.params[8]) = (12., knee, early);
                let y = render(&patch(vec![m]), &sine(hz, 1., 48_000));
                let got = tone(&y, hz as f64, 24_000..43_200).0 as f32;
                // The first partial of a square is 2.1 dB over its corner.
                let got = 20. * got.log10() - top;
                assert!((-0.5..2.4).contains(&got), "{hz} {knee} {early}: {got}");
            }
        }
    }
    // Below the ceilings the bands add up to the input, turned in phase only.
    let m = with(Kind::Clipper, &[]);
    let x = noise(48_000).iter().map(|v| v * 0.05).collect::<Vec<_>>();
    let y = render(&patch(vec![m.clone()]), &x);
    let off = db(rms(&y[9600..]) / rms(&x[9600..]));
    // Oversampling takes a little of what is close to half the rate.
    assert!((-0.3..0.05).contains(&off), "{off}");
    let mut click = vec![0f32; 96_000];
    (click[0], click[1]) = (0.1, 0.1);
    let y = render(&patch(vec![m]), &click);
    let h = magnitude(y.into_iter().step_by(2).collect());
    for hz in [30., 160., 700., 3500., 9000., 15_000.] {
        let got = db(h(hz) * 10.);
        assert!(got.abs() < 0.05, "{hz}: {got}");
    }
}
#[test]
fn a_loud_bass_leaves_the_treble_alone_in_a_band_clipper() {
    let (low, high) = (sine(60., 0.9, 48_000), sine(7000., 0.05, 48_000));
    let x: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
    // How much the bass moves the level of the treble: tones beside it.
    let beside = |m: Module| {
        let y = render(&patch(vec![m]), &x);
        let at = |hz: f64| tone(&y, hz, 24_000..43_200).0;
        db((at(6880.) + at(7120.)) / at(7000.))
    };
    let bands = beside(named(Kind::Clipper, &[("Low ceiling", -12.)]));
    let whole = beside(named(
        Kind::Saturator,
        &[("Curve", 3.), ("Drive", 12.), ("Output", -12.)],
    ));
    assert!(bands < -60. && whole > -30., "{bands} {whole}");
}
#[test]
fn what_a_band_clipper_folds_back_is_measured() {
    // Overtones of this tone lie between all those that are folded back.
    let hz = 4987.;
    let mut found = vec![];
    for (over, limit) in [(0., -42.), (1., -52.), (2., -60.)] {
        let mut m = with(Kind::Clipper, &[]);
        (m.params[1], m.params[9]) = (12., over);
        let y = render(&patch(vec![m]), &sine(hz, 0.7, 96_000));
        let h = |hz: f64| tone(&y, hz, 48_000..91_200).0;
        let folded = (3..60).map(|n| {
            let hz = n as f64 * hz as f64;
            let turned = (hz + 24_000.).rem_euclid(48_000.) - 24_000.;
            (hz, turned.abs())
        });
        let folded = folded.filter(|(hz, at)| *hz > 24_000. && *at > 20. && *at < 20_000.);
        let worst = folded.map(|(_, at)| h(at)).fold(0f64, f64::max);
        let worst = db(worst / h(hz as f64));
        measure!(
            "band clipper {}: folded back at most {worst:.1} dB",
            over::FACTORS[over as usize]
        );
        assert!(worst < limit, "{over}: {worst}");
        found.push(worst);
    }
    assert!(found[2] < found[0]);
}
#[test]
fn look_ahead_makes_a_band_clipper_milder_and_later() {
    let rough = |early: f32| {
        let mut m = named(Kind::Clipper, &[("Mid ceiling", -12.)]);
        m.params[8] = early;
        let late = [0, 48, 96, 240][early as usize] + 48;
        assert_eq!(m.latency(), late);
        let y = render(&patch(vec![m]), &sine(1000., 0.8, 48_000));
        let at = |hz: f64| tone(&y, hz, 24_000..43_200).0;
        db((3..12)
            .step_by(2)
            .map(|n| at(n as f64 * 1000.).powi(2))
            .sum::<f64>()
            .sqrt()
            / at(1000.))
    };
    let (off, on) = (rough(0.), rough(2.));
    assert!(on < off - 3., "{off} {on}");
}

fn heard(m: &Module) -> impl Fn(f64) -> f64 {
    let h = spectrum(&patch(vec![m.clone()]), 48_000);
    move |hz| db(h(hz))
}
#[test]
fn a_passive_equalizer_raises_and_lowers_the_same_bass() {
    let set =
        |boost: f32, cut: f32| named(Kind::Passive, &[("Low boost", boost), ("Low cut", cut)]);
    let (up, down, both) = (
        heard(&set(10., 0.)),
        heard(&set(0., -10.)),
        heard(&set(10., -10.)),
    );
    assert!((up(20.) - 10.).abs() < 0.3 && up(60.) > 7. && up(5000.).abs() < 0.1);
    assert!((down(20.) + 10.).abs() < 0.1 && down(5000.).abs() < 0.1);
    // Together: still some bass, and a dip above it that neither has alone.
    let hz: Vec<f64> = (0..90).map(|i| 20. * 1.06f64.powi(i)).collect();
    let (at, dip) = hz
        .iter()
        .map(|hz| (*hz, both(*hz)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    assert!((150. ..400.).contains(&at) && dip < -3., "{at} {dip}");
    assert!(both(20.) > -0.5 && both(5000.).abs() < 0.2, "{}", both(20.));
    // The frequency moves all of it.
    let mut lower = set(10., -10.);
    lower.params[1] = 0.;
    let lower = heard(&lower);
    assert!((lower(at / 3.) - dip).abs() < 0.3);
}
#[test]
fn a_passive_equalizer_lifts_a_peak_and_lowers_the_top() {
    for (n, hz) in [3e3, 4e3, 5e3, 8e3, 1e4, 1.2e4, 1.6e4]
        .into_iter()
        .enumerate()
    {
        let one = |width: f32| {
            let set = [
                ("Peak freq", n as f32),
                ("Peak boost", 9.),
                ("Peak width", width),
            ];
            heard(&named(Kind::Passive, &set))
        };
        let (narrow, wide) = (one(0.), one(1.));
        assert!((narrow(hz) - 9.).abs() < 0.2, "{hz}: {}", narrow(hz));
        assert!((wide(hz) - 9.).abs() < 0.2, "{hz}: {}", wide(hz));
        assert!(narrow(hz / 2.) < 2. && wide(hz / 2.) > 4., "{hz}");
    }
    for (n, hz) in [5e3, 1e4, 2e4].into_iter().enumerate() {
        let m = named(
            Kind::Passive,
            &[("High freq", n as f32), ("High cut", -12.)],
        );
        let h = heard(&m);
        assert!((h(hz) + 6.).abs() < 0.5, "{hz}: {}", h(hz));
        assert!(h(100.).abs() < 0.1);
    }
}
#[test]
fn a_mid_equalizer_has_two_peaks_with_a_dip_between_them() {
    let m = named(
        Kind::Mids,
        &[
            ("Low boost", 8.),
            ("Low freq", 0.),
            ("High boost", 6.),
            ("High freq", 4.),
        ],
    );
    let h = heard(&m);
    assert!((h(200.) - 8.).abs() < 0.3 && (h(5000.) - 6.).abs() < 0.3);
    let mut dip = m.clone();
    dip.params[4] = -9.;
    let d = heard(&dip);
    assert!((d(1000.) - h(1000.) + 9.).abs() < 0.1);
    assert!(d(200.) > 5. && d(1000.) < -5. && d(5000.) > 3.5);
    let shown: Vec<f32> = handles(&dip).iter().map(|h| h.x).collect();
    assert_eq!(shown, [200., 1000., 5000.]);
}
#[test]
fn passive_equalizers_at_rest_change_nothing_and_move_without_a_step() {
    let x = noise(4000);
    for kind in [Kind::Passive, Kind::Mids] {
        let y = render(&patch(vec![with(kind, &[])]), &x);
        let worst = x
            .iter()
            .zip(&y)
            .fold(0f32, |a, (x, y)| a.max((x - y).abs()));
        assert!(worst < 1e-4, "{kind:?} {worst}");
        // From one frequency of the list to another.
        let mut m = with(kind, &[]);
        m.params[2] = 9.;
        let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
        let mut y = sine(50., 0.3, 12_000);
        for (i, b) in y.chunks_mut(256).enumerate() {
            if i == 40 {
                rack.set(0, 1, 0.);
            }
            rack.process(b, i as u64 * 128);
        }
        let bend = y.chunks(2).collect::<Vec<_>>();
        let bend = bend[1000..]
            .windows(3)
            .map(|w| (w[2][0] - 2. * w[1][0] + w[0][0]).abs());
        let most = bend.fold(0f32, f32::max);
        assert!(most < 2e-4, "{kind:?} {most}");
    }
}
