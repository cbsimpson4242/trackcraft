// SPDX-License-Identifier: GPL-3.0-or-later
//! The blurs that all delays have besides their characters.
use super::{
    super::{echoes, picture},
    *,
};

const DELAYS: [Kind; 4] = [
    Kind::DelayPlus,
    Kind::DualDelay,
    Kind::PingPong,
    Kind::FourTap,
];
const HAZE: f32 = 1.;
const DROPLETS: f32 = 2.;
const COIL: f32 = 3.;
const SMOKE: f32 = 4.;
const GLIMMER: f32 = 5.;

/// A delay with nothing in the way, a time of `ms` and feedback `back`.
fn open(kind: Kind, blur: f32, back: f32, ms: f32) -> Module {
    let cuts = [("Mix", 1.), ("Low cut", 20.), ("High cut", 20_000.)];
    let mut m = named(kind, &cuts);
    for (v, s) in m.params.iter_mut().zip(kind.specs()) {
        match s.name {
            "Blur" => *v = blur,
            "Sync" => *v = 0.,
            name if name.contains("eedback") => *v = back,
            name if name.contains(" Level") || name.contains(" Pan") => *v = 0.,
            _ if s.unit == Unit::Ms => *v = ms,
            _ => {}
        }
    }
    m
}
fn heard(m: &Module, x: &[f32]) -> Vec<f32> {
    render(&patch(vec![m.clone()]), x)
}
/// The first repeat of an impulse, from the frame where it is due.
fn first(blur: f32, seconds: f64) -> Vec<f32> {
    let mut x = vec![0.; (seconds * 48_000.) as usize * 2];
    x[..2].fill(1.);
    let y = heard(&open(Kind::DelayPlus, blur, 0., 10.), &x);
    y[960..].iter().step_by(2).copied().collect()
}
/// By how many frames an answer is late at a frequency.
fn late(h: &[f32], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / 48_000.;
    let (mut all, mut held) = ([0f64; 2], [0f64; 2]);
    for (i, v) in h.iter().enumerate() {
        let (s, c) = (w * i as f64).sin_cos();
        let (re, im) = (*v as f64 * c, -*v as f64 * s);
        all = [all[0] + re, all[1] + im];
        held = [held[0] + re * i as f64, held[1] + im * i as f64];
    }
    (held[0] * all[0] + held[1] * all[1]) / (all[0].powi(2) + all[1].powi(2))
}

#[test]
fn a_coil_holds_the_bass_back() {
    // Without the cut that keeps the loop free of a constant.
    let (h, plain) = (first(COIL, 1.), first(0., 1.));
    // 48 stages of four frames with a gain of 0.72. At the very bottom each
    // takes 4 * 1.72 / 0.28 = 24.571 frames, at 3 kHz 4 * 0.4816 / 1.5184 =
    // 1.2687, and at 6 kHz 4 * 0.28 / 1.72 = 0.6512.
    for (hz, want) in [(1., 1179.4), (3000., 60.90), (6000., 31.26)] {
        let got = late(&h, hz) - late(&plain, hz);
        assert!((got - want).abs() < want * 0.004, "{hz}: {got} {want}");
    }
    let level = magnitude(h);
    for hz in [50., 440., 3100., 9000.] {
        assert!(db(level(hz)).abs() < 0.05, "{hz} {}", db(level(hz)));
    }
}

#[test]
fn droplets_are_single_echoes_that_take_nothing() {
    let h = first(DROPLETS, 5.);
    // Four allpasses of gain a half: straight through comes a sixteenth. What
    // goes once through a line has 1 - 0.25 in the place of a half.
    let lines = [2269usize, 3907, 6151, 9973];
    assert!((h[0] - 0.0625).abs() < 1e-6, "{}", h[0]);
    for n in lines {
        assert!((h[n] - 0.09375).abs() < 1e-6, "{n} {}", h[n]);
    }
    assert!((h[lines[0] + lines[1]] - 0.140625).abs() < 1e-6);
    // Between them there is nothing.
    assert!(h[1..2269].iter().all(|v| v.abs() < 1e-6));
    let level = magnitude(h);
    for hz in [50., 440., 3100., 9000.] {
        assert!(db(level(hz)).abs() < 0.05, "{hz} {}", db(level(hz)));
    }
}

#[test]
fn glimmer_adds_an_octave() {
    // Both heads are fifteen periods apart, so what they play adds up.
    let y = heard(
        &open(Kind::DelayPlus, GLIMMER, 0., 10.),
        &sine(500., 1., 96_000),
    );
    let level = |hz: f64| tone(&y, hz, 48_000..91_200).0;
    assert!((level(500.) - 0.6).abs() < 0.01, "{}", level(500.));
    assert!((level(1000.) - 0.4).abs() < 0.01, "{}", level(1000.));
    assert!(level(250.) < 0.01 && level(1500.) < 0.02);
}

#[test]
fn smoke_takes_treble_and_moves_to_a_side() {
    let x = noise(48_000 * 6);
    let y = heard(&open(Kind::DelayPlus, SMOKE, 0., 10.), &x);
    let plain = heard(&open(Kind::DelayPlus, 0., 0., 10.), &x);
    let band = |y: &[f32], hz: f64| {
        let mut cell = kit::Cell::default();
        cell.band(Rate::FILE, hz, 2.);
        let part = y.iter().step_by(2);
        let part: Vec<f32> = part.map(|v| cell.run(0, *v as f64) as f32).collect();
        rms(&part[24_000..])
    };
    // At 10 kHz the filter leaves 0.4 and what passes a cut at 2600 Hz.
    let bass = db(band(&y, 200.) / band(&plain, 200.));
    let treble = db(band(&y, 10_000.) / band(&plain, 10_000.));
    assert!(bass.abs() < 1., "{bass}");
    assert!((-8.5..-5.).contains(&(treble - bass)), "{treble} {bass}");
    // What was on one side only is on both after two seconds, when the turn is
    // at its widest: 0.6, whose sine is 0.565.
    let left: Vec<f32> = sine(300., 1., 48_000 * 4)
        .chunks_exact(2)
        .flat_map(|f| [f[0], 0.])
        .collect();
    let y = heard(&open(Kind::DelayPlus, SMOKE, 0., 10.), &left);
    let at = 48_000. / 0.11 / 4.;
    let part = &y[(at as usize - 2400) * 2..(at as usize + 2400) * 2];
    let side = |ch: usize| rms(&part.iter().skip(ch).step_by(2).copied().collect::<Vec<_>>());
    let share = side(1) / side(0).hypot(side(1));
    assert!((share - 0.565).abs() < 0.03, "{share}");
}

#[test]
fn haze_wavers_and_the_others_stand_still() {
    // The level of a tone that comes out of allpasses that move.
    let wobble = |blur: f32| {
        let m = open(Kind::DelayPlus, blur, 0.6, 210.);
        let y = heard(&m, &sine(700., 0.3, 48_000 * 10));
        let level: Vec<f64> = y[192_000..].chunks(4800).map(rms).collect();
        let most = level.iter().fold(0f64, |a, v| a.max(*v));
        db(most / level.iter().fold(f64::MAX, |a, v| a.min(*v)))
    };
    let (still, haze) = (wobble(COIL), wobble(HAZE));
    assert!(still < 0.1, "{still}");
    assert!(haze > 1., "{haze}");
}

/// None of them makes a loop louder, none lets it die at once, and with the
/// boost the limiter holds all of them.
#[test]
fn no_blur_runs_away_and_each_dissolves() {
    for kind in DELAYS {
        let spread = |blur: f32| {
            let mut x = vec![0.; 48_000 * 2 * 2];
            x[..2].fill(1.);
            let y = heard(&open(kind, blur, 0.7, 400.), &x);
            let part = &y[(19_200 * 2 - 10) * 2..(19_200 * 3 - 10) * 2];
            peak(part) as f64 / (rms(part) * (part.len() as f64).sqrt())
        };
        // Noise with little above 3 kHz, as haze takes some of the very top.
        let mut low = [[0f32; 2]; 2];
        let mut soft = noise(48_000 * 8);
        for (i, v) in soft.iter_mut().enumerate() {
            let cell = &mut low[i % 2];
            cell[0] += (*v - cell[0]) * 0.32;
            cell[1] += (cell[0] - cell[1]) * 0.32;
            *v = cell[1];
        }
        let plain = spread(0.);
        assert!(plain > 0.6, "{kind:?} {plain}");
        for blur in [HAZE, DROPLETS, COIL, SMOKE, GLIMMER] {
            let part = spread(blur);
            assert!(part < 0.5, "{kind:?} {blur} {part}");
            let level = |blur: f32| {
                let y = heard(&open(kind, blur, 0.7, 60.), &soft);
                // Droplets takes half a second for each round.
                rms(&y[48_000 * 8..])
            };
            let off = db(level(blur) / level(0.));
            let most = if blur < SMOKE { -1.0..1.0 } else { -6.0..0.5 };
            assert!(most.contains(&off), "{kind:?} {blur} {off}");

            let mut x = noise(48_000 * 12);
            x[9600..].fill(0.);
            let mut m = open(kind, blur, 0.98, 150.);
            let y = heard(&m, &x);
            let end = peak(&y[y.len() - 48_000..]);
            assert!(end < peak(&y[9600..57_600]), "{kind:?} {blur} {end}");
            let boost = kind.specs().iter().position(|s| s.name == "Loop boost");
            m.params[boost.unwrap()] = 6.;
            let y = heard(&m, &x);
            let taps = if kind == Kind::FourTap { 4. } else { 1. };
            let end = peak(&y[y.len() / 2..]);
            let most = taps * echoes::ceiling() * 2.2;
            assert!(end < most && end > 0.03, "{kind:?} {blur} {end}");
        }
    }
}

#[test]
fn a_blur_takes_the_place_of_the_character() {
    let x = noise(24_000);
    for kind in DELAYS {
        let at = echoes::character(kind);
        assert_eq!(kind.specs()[at].name, "Character");
        assert_eq!(kind.specs()[echoes::blur(kind)].name, "Blur");
        let mut m = open(kind, DROPLETS, 0.5, 50.);
        let y = heard(&m, &x);
        assert!(picture::idle(&m, at));
        m.params[at] = 2.;
        assert_eq!(heard(&m, &x), y, "{kind:?}");
        m.params[echoes::blur(kind)] = 0.;
        assert!(!picture::idle(&m, at));
        assert_ne!(heard(&m, &x), y, "{kind:?}");
    }
}

/// Going from one to the other and back while it plays is a short fade.
#[test]
fn changing_the_blur_does_not_click() {
    let m = open(Kind::DelayPlus, 0., 0.5, 30.);
    let at = echoes::blur(Kind::DelayPlus);
    let mut rack = Rack::new(&patch(vec![m]), 120).unwrap();
    let mut y = sine(200., 0.5, 48_000 * 3);
    for (i, b) in y.chunks_mut(480).enumerate() {
        if i % 60 == 59 {
            rack.set(0, at, ((i / 60 + 1) % 6) as f32);
        }
        rack.process(b, i as u64 * 240);
    }
    // A sine of 200 Hz and what is an octave above it move by 0.052 of their
    // height in a frame at the most.
    let y: Vec<f32> = y.iter().step_by(2).copied().collect();
    let step = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    assert!(step < 0.06, "{step}");
}
