// SPDX-License-Identifier: GPL-3.0-or-later
//! What every module does, measured from outside through small patches.
use super::*;
use std::f32::consts::PI;

mod second;

/// One module between two test signals and the output.
struct Bench {
    patch: Patch,
    node: u16,
    bpm: u32,
}
impl Bench {
    /// `left` and `right` are the inputs that hear the two test signals.
    fn new(kind: Kind, set: &[(&str, f32)], left: &[usize], right: &[usize]) -> Self {
        let mut patch = Patch {
            enabled: true,
            ..Patch::default()
        };
        patch.add(Node::new(Kind::Sides)).unwrap();
        patch.add(Node::new(Kind::Output)).unwrap();
        let mut n = Node::new(kind);
        for (name, v) in set {
            let at = kind.info().params.iter().position(|s| s.name == *name);
            n.params[at.expect(name)] = *v;
        }
        patch.add(n).unwrap();
        let mut b = Self {
            patch,
            node: 2,
            bpm: 120,
        };
        for (output, ins) in [(0, left), (1, right)] {
            for &input in ins {
                b.wire(0, output, 2, input as u8, 1.);
            }
        }
        b
    }
    fn wire(&mut self, from: u16, output: u8, to: u16, input: u8, amount: f32) {
        let c = Cable {
            from,
            output,
            to,
            input,
            amount,
        };
        self.patch.connect(c).unwrap();
    }
    /// A steady value at an input.
    fn with(mut self, input: usize, value: f32) -> Self {
        let mut n = Node::new(Kind::Constant);
        n.params[0] = value;
        let i = self.patch.add(n).unwrap();
        self.wire(self.patch.nodes[i].id, 0, 2, input as u8, 1.);
        self
    }
    fn at(mut self, bpm: u32) -> Self {
        self.bpm = bpm;
        self
    }
    fn run(&self, output: usize, left: &[f32], right: &[f32]) -> [Vec<f32>; 2] {
        self.notes(output, left, right, &[])
    }
    fn notes(
        &self,
        output: usize,
        left: &[f32],
        right: &[f32],
        events: &[(usize, u8, u8)],
    ) -> [Vec<f32>; 2] {
        let mut p = self.patch.clone();
        p.connect(Cable {
            from: self.node,
            output: output as u8,
            to: 1,
            input: 0,
            amount: 1.,
        })
        .unwrap();
        let mut pcm: Vec<f32> = (left.iter().enumerate())
            .flat_map(|(i, l)| [*l, right.get(i).copied().unwrap_or(0.)])
            .collect();
        let mut again = pcm.clone();
        super::run(
            &mut Engine::new(&p, self.bpm).unwrap(),
            &mut pcm,
            events,
            256,
        );
        // Never a function of the block size.
        super::run(
            &mut Engine::new(&p, self.bpm).unwrap(),
            &mut again,
            events,
            83,
        );
        assert!(pcm == again, "{:?} depends on blocks", p.nodes[2].kind);
        [0, 1].map(|ch| pcm.iter().skip(ch).step_by(2).copied().collect())
    }
}
/// The left output of a module that hears one signal at its first input.
fn through(kind: Kind, set: &[(&str, f32)], x: &[f32]) -> Vec<f32> {
    let [l, _] = Bench::new(kind, set, &[0], &[]).run(0, x, &[]);
    l
}
/// The same with two signals at its first two inputs.
fn both(kind: Kind, set: &[(&str, f32)], a: &[f32], b: &[f32]) -> Vec<f32> {
    let [l, _] = Bench::new(kind, set, &[0], &[1]).run(0, a, b);
    l
}
/// A source without inputs, for so many frames.
fn source(kind: Kind, set: &[(&str, f32)], frames: usize) -> Vec<f32> {
    let [l, _] = Bench::new(kind, set, &[], &[]).run(0, &vec![0.; frames], &[]);
    l
}
fn tone(hz: f32, frames: usize) -> Vec<f32> {
    let step = hz as f64 / RATE as f64;
    (0..frames)
        .map(|i| (std::f64::consts::TAU * step * i as f64).sin() as f32)
        .collect()
}
fn ramp(frames: usize, cycles: f32) -> Vec<f32> {
    let step = cycles as f64 / frames as f64;
    (0..frames)
        .map(|i| (i as f64 * step).fract() as f32)
        .collect()
}
/// Gates that open for `on` of every `period` frames.
fn pulses(frames: usize, period: usize, on: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| if i % period < on { 1. } else { 0. })
        .collect()
}
fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}
fn db(x: f32) -> f32 {
    20. * x.max(1e-9).log10()
}
fn cycles(x: &[f32]) -> f32 {
    let up = x.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
    up as f32 * RATE / x.len() as f32
}
fn ups(x: &[f32]) -> Vec<usize> {
    (0..x.len())
        .filter(|&i| x[i] > 0.5 && (i == 0 || x[i - 1] <= 0.5))
        .collect()
}
fn same(a: &[f32], b: &[f32], tolerance: f32) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!((a - b).abs() <= tolerance, "frame {i}: {a} and not {b}");
    }
}

// ------------------------------------------------------------ oscillators

#[test]
fn oscillators_are_in_tune_and_follow_their_inputs() {
    let fixed = [("Keys", 1.), ("Tune", 9.), ("Level", 1.)];
    for kind in [
        Kind::Sine,
        Kind::Triangle,
        Kind::Saw,
        Kind::Pulse,
        Kind::Wavetable,
    ] {
        let y = source(kind, &fixed, 48000);
        near(cycles(&y), 440., 1.);
        // An octave up through the pitch input, and down for a played note.
        let b = Bench::new(kind, &fixed, &[], &[]).with(0, 1.);
        near(cycles(&b.run(0, &vec![0.; 48000], &[])[0]), 880., 1.);
        let b = Bench::new(kind, &[("Fine", 50.)], &[], &[]);
        let y = &b.notes(0, &vec![0.; 48000], &[], &[(0, 57, 100)])[0];
        near(cycles(y), 220. * 2f32.powf(0.5 / 12.), 1.);
        // Level is an amplitude and may be modulated.
        let b = Bench::new(kind, &fixed, &[], &[]).with(4, 0.25);
        let quiet = &b.run(0, &vec![0.; 4800], &[])[0];
        let loud = source(kind, &fixed, 4800);
        let scaled: Vec<_> = loud.iter().map(|x| x * 0.25).collect();
        same(quiet, &scaled, 1e-6);
        // A reset starts the cycle over, for all of them on the same value.
        let b = Bench::new(kind, &fixed, &[3], &[]);
        let y = &b.run(0, &pulses(3000, 1000, 10), &[])[0];
        same(&y[1000..2000], &y[2000..3000], 1e-6);
        // Linear frequency modulation stops at -1 and runs back below it.
        let b = Bench::new(kind, &fixed, &[1], &[]);
        let y = &b.run(0, &vec![-1.; 480], &[])[0];
        assert!(y.iter().all(|v| (v - y[0]).abs() < 1e-6));
    }
    let back = Bench::new(Kind::Sine, &fixed, &[1], &[]);
    let y = &back.run(0, &vec![-2.; 4800], &[])[0];
    let want: Vec<_> = source(Kind::Sine, &fixed, 4800)
        .iter()
        .map(|x| -x)
        .collect();
    same(y, &want, 2e-3);
    // A quarter cycle at the phase input turns sine into cosine.
    let b = Bench::new(Kind::Sine, &fixed, &[], &[]).with(2, 0.25);
    let y = &b.run(0, &vec![0.; 100], &[])[0];
    near(y[0], 1., 1e-5);

    for (down, shape) in [(1., 0.), (2., 1.), (3., 2.)] {
        let set = [
            ("Shape", shape),
            ("Down", down),
            ("Keys", 1.),
            ("Level", 1.),
        ];
        let b = Bench::new(Kind::Sub, &set, &[], &[]).with(0, 21. / 12.);
        let y = &b.run(0, &vec![0.; 96000], &[])[0];
        near(cycles(y), 880. / 2f32.powf(down), 1.);
    }
}

#[test]
fn waves_have_the_right_shapes_and_widths() {
    let set = [("Keys", 1.), ("Tune", -24.), ("Level", 1.)];
    let period = RATE / (261.625_58 / 4.);
    let saw = source(Kind::Saw, &set, 4800);
    let tri = source(Kind::Triangle, &set, 4800);
    for i in 0..4000 {
        let t = (i as f32 / period).fract();
        if (0.05..0.95).contains(&t) {
            near(saw[i], 2. * t - 1., 0.03);
        }
        near(tri[i], 1. - 4. * ((t + 0.25).fract() - 0.5).abs(), 0.01);
    }
    for width in [0.1, 0.5, 0.8] {
        let mut all = set.to_vec();
        all.push(("Width", width));
        let y = source(Kind::Pulse, &all, 48000);
        let high = y.iter().filter(|v| **v > 1. - 2. * width).count();
        near(high as f32 / 48000., width, 0.01);
        near(y.iter().sum::<f32>() / 48000., 0., 0.01);
    }
    // Every position of every wavetable sounds, at a level like the others.
    for table in 0..kinds::TABLES.len() {
        let mut last = vec![];
        for at in [0., 0.5, 1.] {
            let mut all = set.to_vec();
            all.extend([("Table", table as f32), ("Position", at)]);
            let y = source(Kind::Wavetable, &all, 4800);
            assert!(rms(&y) > 0.05 && peak(&y) < 1.3, "table {table} at {at}");
            assert!(y != last);
            last = y;
        }
    }
    // Saws on both sides, more of them wider apart.
    let set = [("Keys", 1.), ("Level", 1.), ("Spread", 1.), ("Detune", 0.3)];
    let [l, r] = Bench::new(Kind::Swarm, &set, &[], &[]).run(0, &vec![0.; 48000], &[]);
    assert!(l != r);
    near(db(rms(&l)), db(rms(&r)), 1.5);
    let one = [("Keys", 1.), ("Level", 1.), ("Saws", 1.)];
    near(cycles(&source(Kind::Swarm, &one, 48000)), 261.6, 1.);
}

#[test]
fn phase_oscillators_match_the_ones_that_count_themselves() {
    let set = [("Keys", 1.), ("Tune", 5.), ("Level", 1.)];
    type Pair = (Kind, Kind, &'static [(&'static str, f32)]);
    let pairs: [Pair; 4] = [
        (Kind::Sine, Kind::PhaseSine, &[]),
        (Kind::Saw, Kind::PhaseSaw, &[]),
        (Kind::Pulse, Kind::PhasePulse, &[("Width", 0.3)]),
        (
            Kind::Wavetable,
            Kind::PhaseTable,
            &[("Table", 3.), ("Position", 0.4)],
        ),
    ];
    for (own, led, more) in pairs {
        let mut all = set.to_vec();
        all.extend(more);
        let want = source(own, &all, 2400);
        let mut set = vec![("Level", 1.)];
        set.extend(more);
        let mut b = Bench::new(led, &set, &[], &[]);
        let mut phasor = Node::new(Kind::Phasor);
        phasor.params[..].copy_from_slice(&[5., 0., 1.]);
        let i = b.patch.add(phasor).unwrap();
        b.wire(b.patch.nodes[i].id, 0, 2, 0, 1.);
        same(&b.run(0, &vec![0.; 2400], &[])[0][8..], &want[8..], 2e-3);
    }
}

/// Power in octave bands from 100 Hz to 12.8 kHz, in dB.
fn bands(x: &[f32]) -> Vec<f32> {
    let n = 1 << 15;
    let mut sums = [0f64; 7];
    for part in x.chunks_exact(n) {
        let mut re: Vec<f64> = (part.iter().enumerate())
            .map(|(i, v)| *v as f64 * (PI as f64 * i as f64 / n as f64).sin())
            .collect();
        let mut im = vec![0.; n];
        dsp::fft(&mut re, &mut im, -1.);
        for k in 1..n / 2 {
            let hz = k as f64 * RATE as f64 / n as f64;
            let band = (hz / 100.).log2();
            if (0. ..7.).contains(&band) {
                sums[band as usize] += re[k] * re[k] + im[k] * im[k];
            }
        }
    }
    sums.iter().map(|s| 10. * s.log10() as f32).collect()
}
#[test]
fn noise_has_its_colour() {
    // White noise gains 3 dB with every octave, since octaves widen.
    for (colour, slope) in [(0., 3.), (1., 0.), (2., -3.), (3., 6.), (4., 9.)] {
        let set = [("Colour", colour), ("Level", 1.)];
        let y = source(Kind::Colour, &set, 1 << 18);
        let b = bands(&y);
        for w in b.windows(2).take(if colour > 2. { 5 } else { 6 }) {
            near(w[1] - w[0], slope, 1.2);
        }
        assert!((0.05..0.8).contains(&rms(&y)), "{colour}: {}", rms(&y));
    }
    let [l, r] = Bench::new(Kind::Colour, &[], &[], &[]).run(0, &vec![0.; 4800], &[]);
    assert!(l != r);
    let mono = Bench::new(Kind::Colour, &[("Sides", 1.)], &[], &[]);
    let [l, r] = mono.run(0, &vec![0.; 4800], &[]);
    assert!(l == r && rms(&l) > 0.1);
}

#[test]
fn samples_play_in_tune_loop_and_end() {
    let make = |set: &[(&str, f32)], ins: &[usize]| {
        let mut b = Bench::new(Kind::Sample, set, ins, &[]);
        let pcm: Vec<f32> = tone(440., 24000)
            .iter()
            .flat_map(|x| [x * 0.5; 2])
            .collect();
        b.patch.nodes[2].sample = Some(Sample::new(&pcm, 24000).unwrap());
        b.patch.check().unwrap();
        b
    };
    // 440 Hz made for 48 kHz, stored as if for 24: an octave lower.
    let b = make(&[("Level", 1.)], &[]);
    let y = &b.notes(0, &vec![0.; 48000], &[], &[(0, 60, 100)])[0];
    near(cycles(y), 220., 1.);
    near(peak(y), 0.5, 0.01);
    let y = &b.notes(0, &vec![0.; 48000], &[], &[(0, 72, 100)])[0];
    near(cycles(&y[..24000]), 440., 2.);
    assert!(peak(&y[24010..]) == 0.);
    let end = &b.notes(1, &vec![0.; 48000], &[], &[(0, 72, 100)])[0];
    assert!((23990..24010).contains(&ups(end)[0]));
    // Root key, start and end.
    let b = make(&[("Root key", 48.), ("Start", 0.25), ("End", 0.5)], &[]);
    let end = &b.notes(1, &vec![0.; 48000], &[], &[(0, 60, 100)])[0];
    near(ups(end)[0] as f32, 6000., 4.);
    // Fixed keys play as recorded, whatever the gate comes from. Both loops
    // go on for ever, and forward ones keep their pitch.
    for (style, held) in [(0., false), (1., true), (2., true)] {
        let set = [("Keys", 1.), ("Loop", style), ("Level", 1.)];
        let b = make(&set, &[0]);
        let y = &b.run(0, &vec![1.; 150_000], &[])[0];
        assert_eq!(peak(&y[120_000..]) > 0.4, held, "loop {style}");
        near(cycles(&y[..48000]), 220., 1.);
    }
    // Without a recording there is nothing to hear.
    let b = Bench::new(Kind::Sample, &[], &[0], &[]);
    assert_eq!(peak(&b.run(0, &vec![1.; 480], &[])[0]), 0.);
}

// ------------------------------------------------------------------ phase

#[test]
fn phase_tools_turn_phases_as_described() {
    let t = ramp(1000, 1.);
    let map = |kind, set: &[(&str, f32)], f: &dyn Fn(f32) -> f32| {
        let want: Vec<_> = t.iter().map(|t| f(*t)).collect();
        same(&through(kind, set, &t), &want, 1e-3);
    };
    map(Kind::Bend, &[("Bend", 0.)], &|t| t);
    map(Kind::Bend, &[("Bend", 0.5)], &|t| {
        if t < 0.255 {
            t / 0.51
        } else {
            0.5 + (t - 0.255) / 1.49
        }
    });
    map(Kind::Pinch, &[("Pinch", 0.)], &|t| t);
    map(Kind::Pinch, &[("Pinch", 0.4)], &|t| {
        if t < 0.5 {
            2. * t * t
        } else {
            1. - 2. * (1. - t) * (1. - t)
        }
    });
    map(Kind::Reverse, &[], &|t| (1. - t).fract());
    map(Kind::PhaseShift, &[("Shift", 0.25)], &|t| {
        (t + 0.25).fract()
    });
    // Whole numbers of cycles fold at the same places as the input.
    let y = through(Kind::PhaseScale, &[("Scale", 3.)], &t);
    let want: Vec<_> = t.iter().map(|t| (t * 3.).fract()).collect();
    let miss = |a: f32, b: f32| ((a - b).abs()).min(1. - (a - b).abs());
    assert!(y.iter().zip(&want).all(|(a, b)| miss(*a, *b) < 1e-3));
    let y = through(Kind::Formant, &[("Ratio", 4.)], &t);
    near(y[100], 0.4, 1e-3);
    assert!(y[251..].iter().all(|y| *y == 0.));
    let [window, _] = Bench::new(Kind::Formant, &[], &[0], &[]).run(1, &t, &[]);
    near(window[0], 0., 1e-3);
    near(window[500], 1., 1e-3);
    let wide: Vec<f32> = (0..100).map(|i| i as f32 * 0.37 - 20.).collect();
    let want: Vec<_> = wide.iter().map(|x| x.rem_euclid(1.)).collect();
    same(&through(Kind::Wrap, &[], &wide), &want, 1e-4);
    // From the trigger on the phase counts from zero.
    let mut hit = vec![0.; 1000];
    hit[300..310].fill(1.);
    let y = both(Kind::PhaseReset, &[], &t, &hit);
    near(y[299], 0.299, 1e-3);
    near(y[300], 0., 1e-3);
    near(y[700], 0.4, 1e-3);
    // A phasor turns once for every period of its note.
    let y = source(Kind::Phasor, &[("Keys", 1.), ("Tune", 9.)], 48000);
    let wraps = y.windows(2).filter(|w| w[1] < w[0]).count();
    near(wraps as f32, 440., 1.);
    assert!(y.iter().all(|t| (0. ..1.).contains(t)));
}

// -------------------------------------------------------------- envelopes

#[test]
fn envelopes_take_the_time_they_say() {
    let gate = pulses(48000, 48000, 24000);
    let set = [
        ("Attack", 100.),
        ("Decay", 200.),
        ("Sustain", 0.5),
        ("Release", 300.),
    ];
    for curve in [-0.8, 0., 0.6, 1.] {
        let mut all = set.to_vec();
        all.push(("Curve", curve));
        let y = through(Kind::Adsr, &all, &gate);
        near(y[4799], 1., 1e-6);
        assert!(y[4798] < 1. && y[4800] < 1.);
        near(y[4800 + 9600 - 1], 0.5, 1e-5);
        assert!(y[4800 + 9500] > 0.5);
        assert!(y[15000..24000].iter().all(|v| (v - 0.5).abs() < 1e-5));
        assert!(y[24000 + 14300] > 0.);
        assert_eq!(y[24000 + 14399], 0.);
        // Above zero the curve hurries at first.
        let half = y[2399];
        assert!((half - 0.5).abs() < 1e-3 || (half > 0.5) == (curve > 0.));
    }
    let y = through(Kind::Adsr, &[("Attack", 100.), ("Curve", 0.)], &gate);
    near(y[1199], 0.25, 1e-4);

    let all = [
        ("Attack", 10.),
        ("Hold", 50.),
        ("Decay", 20.),
        ("Sustain", 0.25),
        ("Release", 10.),
        ("Fall curve", 0.),
    ];
    let y = through(Kind::Ahdsr, &all, &gate);
    assert!(y[480..480 + 2400 - 1].iter().all(|v| *v == 1.));
    near(y[480 + 2400 + 479], 0.625, 1e-3);
    near(y[480 + 2400 + 960], 0.25, 1e-4);
    assert_eq!(y[24000 + 480], 0.);

    // One shot, whether the gate is long or short, and round and round.
    let short = pulses(48000, 48000, 10);
    let set = [("Attack", 10.), ("Decay", 20.), ("Curve", 0.)];
    for gate in [&gate, &short] {
        let y = through(Kind::Ad, &set, gate);
        near(y[479], 1., 1e-6);
        near(y[480 + 480 - 1], 0.5, 1e-3);
        assert!(y[1440..].iter().all(|v| *v == 0.));
        let [end, _] = Bench::new(Kind::Ad, &set, &[0], &[]).run(1, gate, &[]);
        assert_eq!(ups(&end), [1439]);
    }
    let mut round = set.to_vec();
    round.push(("Repeat", 1.));
    let y = through(Kind::Ad, &round, &gate);
    let tops = (1..24000).filter(|&i| y[i] == 1.).count();
    near(tops as f32, 24000. / 1440., 1.);
    assert!(y[26000..].iter().all(|v| *v == 0.));

    let y = through(Kind::Ar, &[("Attack", 10.), ("Release", 10.)], &gate);
    assert!(y[479..24000].iter().all(|v| *v == 1.) && y[24480] == 0.);

    let set = [("Decay", 500.), ("Damping", 10.)];
    let [y, _] =
        Bench::new(Kind::Pluck, &set, &[0], &[])
            .with(1, 0.5)
            .run(0, &vec![1.; 48000], &[]);
    assert_eq!(y[0], 0.5);
    near(db(y[24000] / y[0]), -60., 2.);
    let y = through(Kind::Pluck, &set, &pulses(48000, 48000, 4800));
    assert!(y[4700] > 0.2 && y[4800 + 480] < 1e-3);
}

#[test]
fn lags_and_slopes_arrive_on_time() {
    let step: Vec<f32> = (0..9600).map(|i| if i < 4800 { 1. } else { 0. }).collect();
    let y = through(Kind::Lag, &[("Time", 50.)], &step);
    assert!(y[2399] > 0.9998 && y[240] < 0.65 && y[4800 + 2400] < 2e-4);
    let y = through(Kind::Slope, &[("Rise", 10.), ("Fall", 50.)], &step);
    near(y[239], 0.5, 1e-3);
    near(y[479], 1., 1e-4);
    near(y[4800 + 1199], 0.5, 1e-3);
}

// ----------------------------------------------------- clocks and random

#[test]
fn clocks_keep_time_with_the_song() {
    // A sixteenth at 120 is 6000 frames.
    let set = [("Length", 0.25), ("Width", 0.25)];
    let y = source(Kind::Clock, &set, 48000);
    assert_eq!(ups(&y), [0, 6000, 12000, 18000, 24000, 30000, 36000, 42000]);
    near(y.iter().sum::<f32>(), 12000., 8.);
    let mut swung = set.to_vec();
    swung.push(("Swing", 0.5));
    let y = source(Kind::Clock, &swung, 24000);
    for (at, want) in ups(&y).iter().zip([0, 9000, 12000, 21000]) {
        near(*at as f32, want as f32, 1.);
    }
    let y = source(Kind::Clock, &[("Clock", 1.), ("Rate", 10.)], 48000);
    near(ups(&y).len() as f32, 10., 0.);
    // A reset starts the tick over, and the rate input counts octaves.
    let mut hit = vec![0.; 24000];
    hit[3000] = 1.;
    let y = through(Kind::Clock, &set, &hit);
    assert_eq!(ups(&y)[1..], [3000, 9000, 15000, 21000]);
    let b = Bench::new(Kind::Clock, &set, &[], &[]).with(1, 1.);
    assert_eq!(ups(&b.run(0, &vec![0.; 12000], &[])[0]).len(), 4);

    let clock = pulses(48000, 1000, 100);
    let y = through(Kind::Divide, &[("By", 3.)], &clock);
    assert_eq!(ups(&y)[..4], [0, 3000, 6000, 9000]);
    let y = through(Kind::Times, &[("Times", 4.)], &clock);
    let at = ups(&y);
    assert_eq!(at[..2], [0, 1000]);
    assert_eq!(at[1..9], [1000, 1250, 1500, 1750, 2000, 2250, 2500, 2750]);

    let y = source(Kind::BeatPhase, &[("Length", 2.), ("Offset", 0.25)], 48000);
    near(y[0], 0.25, 1e-6);
    near(y[24000], 0.75, 1e-6);
    near(y[36000 + 480], 0.01, 1e-5);
    // Two bars of 4/4 at 120 last four seconds.
    let y = source(Kind::BarPhase, &[("Bars", 2.)], 48000);
    near(y[47999], 0.25, 1e-4);
    let mut e = {
        let mut p = Bench::new(Kind::BarPhase, &[], &[], &[]).patch;
        let wire = |from, output, to| Cable {
            from,
            output,
            to,
            input: 0,
            amount: 1.,
        };
        p.connect(wire(2, 0, 1)).unwrap();
        Engine::new(&p, 120).unwrap()
    };
    // Five beats into a section in 3/4 that starts with bar 5.
    e.section(crate::session::Section {
        beats: 16.,
        frame: 384_000,
        end: u64::MAX,
        bpm: 60.into(),
        to: 60.into(),
        exact: 384_000.,
        meter: 3,
        bar: 5,
        ..Default::default()
    });
    let mut x = [0.; 2];
    e.process(&mut x, &[], 384_000 + 48000 * 5);
    near(x[0], 2. / 3., 1e-5);

    for (output, want) in [(0, 1.), (1, 0.5), (3, 2.)] {
        let [y, _] = Bench::new(Kind::Transport, &[], &[], &[]).run(output, &[0.; 12001], &[]);
        near(y[12000], want, 1e-5);
    }
    let [start, _] = Bench::new(Kind::Transport, &[], &[], &[]).run(2, &[0.; 4800], &[]);
    assert!(start[..48].iter().all(|v| *v == 1.) && start[48..].iter().all(|v| *v == 0.));
}

#[test]
fn chance_and_dice_are_fair_and_repeat() {
    let clock = pulses(400_000, 100, 50);
    let set = [("Low", 1.), ("High", 6.), ("Sides", 6.)];
    let y = through(Kind::Dice, &set, &clock);
    let mut seen = [0; 6];
    for (i, v) in y.iter().enumerate().step_by(100) {
        assert!(v.fract().abs() < 1e-5, "{v}");
        assert!(y[i..i + 100].iter().all(|w| w == v));
        seen[v.round() as usize - 1] += 1;
    }
    assert!(seen.iter().all(|n| (500..840).contains(n)), "{seen:?}");
    assert_eq!(y, through(Kind::Dice, &set, &clock));
    // Every voice throws its own.
    let b = Bench::new(Kind::Dice, &[], &[], &[]);
    let y = &b.notes(
        0,
        &[0.; 400],
        &[],
        &[(0, 60, 9), (200, 60, 0), (200, 62, 9)],
    )[0];
    assert!(y[10] == y[150] && y[10] != y[399]);

    for want in [0., 0.25, 0.9, 1.] {
        let set = [("Chance", want)];
        let yes = through(Kind::Chance, &set, &clock);
        let [no, _] = Bench::new(Kind::Chance, &set, &[0], &[]).run(1, &clock, &[]);
        near(ups(&yes).len() as f32 / 4000., want, 0.03);
        for ((a, b), c) in yes.iter().zip(&no).zip(&clock) {
            assert_eq!(a + b, *c);
        }
    }

    // Ten new values a second, smooth in between or in steps.
    let y = source(Kind::Drift, &[("Rate", 10.)], 48000);
    let turn = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    assert!(turn < 2. * 1.5 / 4800. * 1.01 && peak(&y) > 0.3 && peak(&y) <= 1.);
    let set = [("Rate", 10.), ("Smooth", 0.), ("Range", 1.)];
    let y = source(Kind::Drift, &set, 48000);
    let steps = y.windows(2).filter(|w| w[0] != w[1]).count();
    assert!((8..=10).contains(&steps) && y.iter().all(|v| (0. ..=1.).contains(v)));
}

// ---------------------------------------------------------------- filters

/// Gain in dB of a module at a frequency, once it has settled.
fn gain(kind: Kind, set: &[(&str, f32)], output: usize, hz: f32) -> f32 {
    let x: Vec<_> = tone(hz, 48000).iter().map(|x| x * 0.1).collect();
    let [y, _] = Bench::new(kind, set, &[0], &[]).run(output, &x, &[]);
    db(rms(&y[24000..]) / rms(&x[24000..]))
}
#[test]
fn filters_pass_and_stop_what_they_should() {
    let set = [("Cutoff", 1000.)];
    let at = |output, hz| gain(Kind::Svf, &set, output, hz);
    near(at(0, 50.), 0., 0.1);
    near(at(0, 1000.), -3., 0.1);
    near(at(0, 8000.), -36.5, 1.5);
    near(at(2, 1000.), -3., 0.1);
    near(at(2, 125.), -36., 1.);
    near(at(1, 1000.), 0., 0.1);
    assert!(at(1, 100.) < -14. && at(3, 1000.) < -60.);
    near(at(3, 100.), 0., 0.2);
    let steep = [("Cutoff", 1000.), ("Slope", 1.)];
    let at = |output, hz| gain(Kind::Svf, &steep, output, hz);
    near(at(0, 50.), 0., 0.1);
    near(at(0, 1000.), -3., 0.2);
    near(at(0, 4000.), -48.5, 1.5);
    near(at(2, 1000.), -3., 0.2);
    near(at(2, 250.), -48., 1.);
    let sharp = [("Cutoff", 1000.), ("Resonance", 0.9)];
    assert!(gain(Kind::Svf, &sharp, 0, 1000.) > 12.);
    // The cutoff input counts octaves.
    let x = tone(2000., 48000);
    let b = Bench::new(Kind::Svf, &set, &[0], &[]).with(1, 1.);
    near(db(rms(&b.run(0, &x, &[])[0][24000..]) / rms(&x)), -3., 0.1);

    let ladder = |mode, r, hz| {
        let set = [("Cutoff", 1000.), ("Mode", mode), ("Resonance", r)];
        gain(Kind::Ladder, &set, 0, hz)
    };
    near(ladder(0., 0., 50.), 0., 0.2);
    near(ladder(0., 0., 1000.), -12., 0.3);
    near(ladder(0., 0., 8000.), -75.8, 1.);
    near(ladder(1., 0., 8000.), -36.5, 1.5);
    near(ladder(3., 0., 1000.), -12., 0.3);
    assert!(ladder(3., 0., 100.) < -70. && ladder(2., 0., 60.) < -15.);
    assert!(ladder(0., 0.85, 1000.) > ladder(0., 0.85, 200.) + 6.);
    // At full resonance a click rings on at the cutoff.
    let mut x = vec![0.; 96000];
    x[0] = 1.;
    let y = through(Kind::Ladder, &[("Cutoff", 440.), ("Resonance", 1.)], &x);
    assert!(rms(&y[48000..]) > 0.05);
    near(cycles(&y[48000..]), 440., 6.);

    let set = [("Cutoff", 1000.)];
    near(gain(Kind::OnePole, &set, 0, 1000.), -3., 0.1);
    near(gain(Kind::OnePole, &set, 1, 1000.), -3., 0.1);
    near(gain(Kind::OnePole, &set, 1, 125.), -18., 0.3);
    // Flat on its own; notches where half of it comes back upside down.
    for hz in [100., 900., 6000.] {
        let set = [("Centre", 900.), ("Mix", 1.)];
        near(gain(Kind::AllPass, &set, 0, hz), 0., 0.05);
    }
    let set = [("Centre", 900.), ("Stages", 2.), ("Mix", 0.5)];
    assert!(gain(Kind::AllPass, &set, 0, 900.) < -50.);
    near(gain(Kind::AllPass, &set, 0, 60.), 0., 0.3);

    let vowel = |v, hz| gain(Kind::Vowel, &[("Vowel", v)], 0, hz);
    assert!(vowel(2., 290.) > vowel(2., 650.) + 8. && vowel(0., 650.) > vowel(0., 290.) + 6.);
    let x = vec![0.5; 96000];
    let y = through(Kind::DcBlock, &[], &x);
    near(y[0], 0.5, 1e-3);
    near(y[95999], 0., 1e-4);
    near(gain(Kind::DcBlock, &[], 0, 200.), 0., 0.1);
}

#[test]
fn a_struck_comb_is_a_string_in_tune() {
    let mut x = vec![0.; 48000];
    x[0] = 1.;
    for damping in [0., 0.3, 0.6] {
        for (tune, hz) in [(-12., 130.8128), (9., 440.), (24., 1046.502)] {
            let set = [
                ("Tune", tune),
                ("Keys", 1.),
                ("Feedback", 0.99),
                ("Damping", damping),
            ];
            let y = through(Kind::Comb, &set, &x);
            // The strongest bin near the note, with its neighbours.
            let n = 1 << 15;
            let mut re: Vec<f64> = (0..n)
                .map(|i| y[i] as f64 * (0.5 - 0.5 * (2. * PI as f64 * i as f64 / n as f64).cos()))
                .collect();
            let mut im = vec![0.; n];
            dsp::fft(&mut re, &mut im, -1.);
            let level = |k: usize| (re[k] * re[k] + im[k] * im[k]).sqrt().ln();
            let near_bin = (hz * n as f64 / RATE as f64) as usize;
            let k = (near_bin - 3..near_bin + 5)
                .max_by(|a, b| level(*a).total_cmp(&level(*b)))
                .unwrap();
            let (a, b, c) = (level(k - 1), level(k), level(k + 1));
            let peak = k as f64 + 0.5 * (a - c) / (a - 2. * b + c);
            let cents = 1200. * (peak * RATE as f64 / n as f64 / hz).log2();
            assert!(
                cents.abs() < 4.,
                "{hz} Hz, damping {damping}: {cents} cents"
            );
        }
    }
}

// --------------------------------------------------------------- shapers

#[test]
fn shapers_bend_levels_as_drawn() {
    let x: Vec<f32> = (-100..=100).map(|i| i as f32 / 50.).collect();
    let map = |kind, set: &[(&str, f32)], f: &dyn Fn(f32) -> f32, off: f32| {
        let want: Vec<_> = x.iter().map(|x| f(*x)).collect();
        same(&through(kind, set, &x), &want, off);
    };
    map(Kind::Shape, &[("Drive", 0.)], &f32::tanh, 1e-5);
    let soft = |x: f32| 2. * x / (1. + (2. * x).abs());
    map(
        Kind::Shape,
        &[("Curve", 1.), ("Drive", 6.0206)],
        &soft,
        1e-4,
    );
    // Silence stays silent with any bias, and mix brings back the input.
    for curve in 0..5 {
        let set = [("Curve", curve as f32), ("Bias", 0.5)];
        assert_eq!(through(Kind::Shape, &set, &[0.; 4]), [0.; 4]);
        let y = through(Kind::Shape, &set, &x);
        assert!(y.windows(2).all(|w| w[1] >= w[0]));
    }
    map(Kind::Shape, &[("Mix", 0.)], &|x| x, 1e-6);
    let fold = |x: f32| {
        let v = (2. * x + 1.).rem_euclid(4.);
        if v < 2. {
            v - 1.
        } else {
            3. - v
        }
    };
    map(Kind::Fold, &[("Folds", 2.)], &fold, 1e-5);
    map(Kind::Rectify, &[], &f32::abs, 0.);
    map(Kind::Rectify, &[("Mode", 1.)], &|x| x.max(0.), 0.);
    map(Kind::Rectify, &[("Mode", 2.)], &|x| x.min(0.), 0.);
    map(
        Kind::Crush,
        &[("Bits", 3.)],
        &|x| (x * 4.).round() / 4.,
        1e-6,
    );
    map(
        Kind::Clip,
        &[("Ceiling", 0.5)],
        &|x| x.clamp(-0.5, 0.5),
        1e-6,
    );
    let y = through(Kind::Clip, &[("Knee", 0.5)], &x);
    assert!(y.windows(2).all(|w| w[1] >= w[0]) && peak(&y) < 1.);
    near(y[125], 0.5, 1e-6);
    // Every eighth sample is kept at 6 kHz.
    let saw = ramp(4800, 3.);
    let y = through(Kind::Crush, &[("Bits", 16.), ("Rate", 6000.)], &saw);
    let changes = y.windows(2).filter(|w| w[0] != w[1]).count();
    near(changes as f32, 600., 2.);
    // A full sine becomes its third harmonic alone.
    let set = [("1st", 0.), ("2nd", 0.), ("3rd", 1.)];
    let y = through(Kind::Harmonics, &set, &tone(500., 48000));
    let want: Vec<_> = tone(1500., 48000).iter().map(|x| -x).collect();
    same(&y, &want, 1e-3);
    assert_eq!(through(Kind::Harmonics, &[("4th", 1.)], &[0.; 4]), [0.; 4]);
}

// ---------------------------------------------------------------- delays

#[test]
fn delays_last_as_long_as_they_say() {
    let mut x = vec![0.; 48000];
    x[0] = 1.;
    let y = through(Kind::ShortDelay, &[("Time", 10.), ("Feedback", 0.5)], &x);
    near(y[480], 1., 1e-6);
    near(y[960], 0.5, 1e-6);
    assert_eq!(y[..480], [0.; 480]);
    // A third of a frame spreads over its neighbours.
    let y = through(Kind::ShortDelay, &[("Time", 10. + 1. / 144.)], &x);
    near(y[478..484].iter().sum::<f32>(), 1., 1e-3);
    let middle: f32 = (478..484).map(|i| i as f32 * y[i]).sum();
    near(middle, 480.333, 0.01);
    let b = Bench::new(Kind::ShortDelay, &[("Depth", 5.)], &[0], &[]).with(1, 1.);
    near(b.run(0, &x, &[])[0][720], 1., 1e-3);

    let set = [
        ("Time", 500.),
        ("Mix", 1.),
        ("Damping", 0.),
        ("Feedback", 0.5),
    ];
    let y = through(Kind::LongDelay, &set, &x);
    near(y[24000], 1., 1e-6);
    // Three beats at 90 are two seconds; 30 seconds fit as well.
    let mut x = vec![0.; 48000 * 31];
    x[0] = 1.;
    let set = [("Clock", 1.), ("Length", 3.), ("Mix", 1.)];
    let [y, _] = Bench::new(Kind::LongDelay, &set, &[0], &[])
        .at(90)
        .run(0, &x, &[]);
    near(y[96000], 1., 1e-6);
    let set = [("Time", 30000.), ("Mix", 1.)];
    let y = through(Kind::LongDelay, &set, &x);
    assert_eq!(ups(&y), [48000 * 30]);
    // Echoes change sides.
    let set = [
        ("Time", 100.),
        ("Style", 1.),
        ("Mix", 1.),
        ("Damping", 0.),
        ("Feedback", 0.5),
    ];
    let [l, r] = Bench::new(Kind::LongDelay, &set, &[0], &[]).run(0, &x[..48000], &[]);
    near(l[4800], 1., 1e-6);
    near(r[9600], 0.5, 1e-6);
    near(l[14400], 0.25, 1e-6);
    assert_eq!((r[4800], l[9600]), (0., 0.));

    // All-pass: every frequency keeps its level.
    let y = through(Kind::Diffuser, &[("Time", 5.), ("Gain", 0.5)], &x[..48000]);
    near(y[0], -0.5, 1e-6);
    near(y[240], 0.75, 1e-6);
    near(y[480], 0.375, 1e-6);
    near(y.iter().map(|v| v * v).sum::<f32>(), 1., 1e-4);
}

#[test]
fn a_loop_is_one_sample_long() {
    let wire = |from, output, to, input, amount| Cable {
        from,
        output,
        to,
        input,
        amount,
    };
    // Input, sum, output, loop in and out: each round loses half.
    let mut p = patch(
        &[
            (Kind::Input, &[]),
            (Kind::Merge, &[]),
            (Kind::Output, &[]),
            (Kind::Send, &[(0, 3.)]),
            (Kind::Return, &[(0, 3.)]),
        ],
        &[
            (0, 0, 1, 0, 1.),
            (1, 0, 2, 0, 1.),
            (1, 0, 3, 0, 0.5),
            (4, 0, 1, 1, 1.),
        ],
    );
    let mut x = vec![0.; 200];
    x[..2].fill(1.);
    let y = effect(&p, &x);
    for i in 0..20 {
        near(y[i * 2], 0.5f32.powi(i as i32), 1e-7);
        near(y[i * 2 + 1], 0.5f32.powi(i as i32), 1e-7);
    }
    // The other number leads nowhere, and without a pair the loop is refused.
    p.nodes[4].params[0] = 4.;
    let y = effect(&p, &x);
    assert_eq!((y[0], y[2]), (1., 0.));
    p.remove(4);
    p.remove(3);
    let i = p.add(Node::new(Kind::Lag)).unwrap();
    let id = p.nodes[i].id;
    p.connect(wire(1, 0, id, 0, 1.)).unwrap();
    let e = p.connect(wire(id, 0, 1, 1, 1.)).unwrap_err();
    assert!(e.to_string().contains("Loop in"), "{e}");
    assert!(p.valid());

    // Outside a loop the pair is still one sample, with any order of nodes.
    for swap in [false, true] {
        let mut kinds = [Kind::Return, Kind::Send];
        if swap {
            kinds.reverse();
        }
        let (r, s) = if swap { (3, 2) } else { (2, 3) };
        let p = patch(
            &[
                (Kind::Input, &[]),
                (Kind::Output, &[]),
                (kinds[0], &[]),
                (kinds[1], &[]),
            ],
            &[(0, 0, s, 0, 1.), (r, 0, 1, 0, 1.)],
        );
        let x = noise(300);
        let y = effect(&p, &x);
        assert_eq!(y[2..], x[..x.len() - 2]);
        assert_eq!(y[..2], [0., 0.]);
    }
    // Every voice has a loop of its own.
    let p = patch(
        &[
            (Kind::Note, &[]),
            (Kind::Merge, &[]),
            (Kind::Send, &[]),
            (Kind::Return, &[]),
            (Kind::Output, &[]),
        ],
        &[
            (0, 2, 1, 0, 0.001),
            (3, 0, 1, 1, 1.),
            (1, 0, 2, 0, 1.),
            (1, 0, 4, 0, 1.),
        ],
    );
    assert_eq!(p.voiced(), [true, true, true, true, false]);
    let y = play(&p, 200, &[(0, 60, 127), (100, 64, 127)]);
    near(y[99 * 2], 0.1, 1e-4);
    near(y[199 * 2], 0.3, 1e-3);
}

// ------------------------------------------------------- mixing and level

#[test]
fn mixers_and_switches_route_signals() {
    let (a, b) = (vec![0.25; 8], vec![-0.5; 8]);
    let set = [("Level 1", 2.), ("Level 2", 0.5)];
    assert_eq!(both(Kind::Mixer2, &set, &a, &b), [0.25; 8]);
    let mut mix = Bench::new(Kind::Mixer8, &[("Level 8", 0.5)], &[0, 2], &[7]);
    assert_eq!(mix.run(0, &a, &b)[0], [0.25; 8]);
    mix = Bench::new(Kind::Merge, &[], &[0, 1, 2, 3, 4], &[5]);
    assert_eq!(mix.run(0, &a, &b)[0], [0.75; 8]);
    same(
        &both(Kind::Blend, &[("Blend", 0.25)], &a, &b),
        &[0.0625; 8],
        1e-6,
    );
    let even = both(Kind::Blend, &[("Law", 1.)], &a, &a);
    near(even[0], 0.25 * 2f32.sqrt(), 1e-5);

    // The input carries both sides from here on.
    let run = |kind, set: &[(usize, f32)], output: u8, x: &[f32]| {
        let p = patch(
            &[(Kind::Input, &[]), (kind, set), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.), (1, output, 2, 0, 1.)],
        );
        effect(&p, x)
    };
    let x = [0.5, 0.1, -0.2, 0.4];
    assert_eq!(run(Kind::Split, &[], 0, &x), [0.5, 0.5, -0.2, -0.2]);
    assert_eq!(run(Kind::Split, &[], 1, &x), [0.1, 0.1, 0.4, 0.4]);
    same(&run(Kind::MidSide, &[], 0, &x), &[0.3, 0.3, 0.1, 0.1], 1e-6);
    same(
        &run(Kind::MidSide, &[], 1, &x),
        &[0.2, 0.2, -0.3, -0.3],
        1e-6,
    );
    same(
        &run(Kind::Width, &[(0, 0.)], 0, &x),
        &[0.3, 0.3, 0.1, 0.1],
        1e-6,
    );
    same(&run(Kind::Width, &[(0, 1.)], 0, &x), &x, 1e-6);
    for (take, give) in [
        (Kind::Split, Kind::Join),
        (Kind::MidSide, Kind::FromMidSide),
    ] {
        let p = patch(
            &[
                (Kind::Input, &[]),
                (take, &[]),
                (give, &[]),
                (Kind::Output, &[]),
            ],
            &[
                (0, 0, 1, 0, 1.),
                (1, 0, 2, 0, 1.),
                (1, 1, 2, 1, 1.),
                (2, 0, 3, 0, 1.),
            ],
        );
        same(&effect(&p, &x), &x, 1e-6);
    }

    let number: Vec<f32> = (0..8).map(|i| i as f32).collect();
    let mut pick = Bench::new(Kind::Select, &[], &[8], &[]);
    for k in 0..8 {
        pick = pick.with(k, k as f32 / 10.);
    }
    let want: Vec<_> = (0..8).map(|i| i as f32 / 10.).collect();
    same(&pick.run(0, &number, &[])[0], &want, 1e-6);
    let route = Bench::new(Kind::Route, &[], &[1], &[]).with(0, 0.5);
    for k in 0..8 {
        let mut want = vec![0.; 8];
        want[k] = 0.5;
        assert_eq!(route.run(k, &number, &[])[0], want);
    }
}

#[test]
fn levels_scale_and_hold() {
    let x: Vec<f32> = (-10..=10).map(|i| i as f32 / 10.).collect();
    let scaled = |by: f32| x.iter().map(|x| x * by).collect::<Vec<_>>();
    same(
        &through(Kind::Gain, &[("Gain", 6.0206)], &x),
        &scaled(2.),
        1e-4,
    );
    same(
        &through(Kind::Attenuverter, &[("Amount", -0.5)], &x),
        &scaled(-0.5),
        1e-6,
    );
    let up: Vec<_> = x.iter().map(|x| x + 0.3).collect();
    same(&through(Kind::Bias, &[("Offset", 0.3)], &x), &up, 1e-6);
    assert_eq!(peak(&through(Kind::Vca, &[], &x)), 0.);
    let half = Bench::new(Kind::Vca, &[], &[0], &[]).with(1, 0.5);
    same(&half.run(0, &x, &[])[0], &scaled(0.5), 1e-6);
    // Exponential: half the level is 30 dB down, and the ends are exact.
    let set = [("Response", 1.)];
    for (level, want, off) in [(0., 0., 0.), (0.5, 0.0303, 1e-3), (1., 1., 1e-5)] {
        let b = Bench::new(Kind::Vca, &set, &[0], &[]).with(1, level);
        same(&b.run(0, &x, &[])[0], &scaled(want), off);
    }
    let b: Vec<f32> = x.iter().map(|x| 1. - x).collect();
    let ring: Vec<_> = x.iter().zip(&b).map(|(a, b)| a * b).collect();
    same(&both(Kind::Ring, &[], &x, &b), &ring, 1e-6);
    let am: Vec<_> = x.iter().zip(&b).map(|(a, b)| a * (0.5 + 0.5 * b)).collect();
    same(&both(Kind::Ring, &[("Depth", 0.5)], &x, &b), &am, 1e-6);
    let gate = pulses(21, 10, 5);
    let y = both(Kind::TrackHold, &[], &x, &gate);
    for (i, y) in y.iter().enumerate() {
        let from = if i % 10 < 5 { i } else { i / 10 * 10 + 4 };
        assert_eq!(*y, x[from]);
    }
    for kind in [Kind::Meter, Kind::Scope] {
        assert_eq!(through(kind, &[], &x), x);
    }
    for (velocity, curve, want) in [
        (127, 0., 0.9),
        (1, 0., 0.105),
        (64, 0., 0.503),
        (64, 1., 0.7737),
    ] {
        let set = [("Low", 0.1), ("High", 0.9), ("Curve", curve)];
        let b = Bench::new(Kind::Velocity, &set, &[], &[]);
        near(
            b.notes(0, &[0.; 9], &[], &[(0, 60, velocity)])[0][5],
            want,
            2e-3,
        );
    }
}

// ----------------------------------------------------------------- pitch

#[test]
fn pitches_move_in_octaves_and_scales() {
    let x: Vec<f32> = (-24..24).map(|i| i as f32 / 12.).collect();
    let map = |kind, set: &[(&str, f32)], f: &dyn Fn(f32) -> f32| {
        let want: Vec<_> = x.iter().map(|x| f(*x)).collect();
        same(&through(kind, set, &x), &want, 1e-5);
    };
    let set = [("Semitones", 7.), ("Cents", -50.)];
    map(Kind::Transpose, &set, &|x| x + 6.5 / 12.);
    map(Kind::Ratio, &[("Times", 3.), ("Over", 2.)], &|x| {
        x + 1.5f32.log2()
    });
    map(Kind::Octave, &[("Octaves", -2.)], &|x| x - 2.);
    map(Kind::KeyTrack, &[("Centre", 72.), ("Amount", 0.5)], &|x| {
        (x - 1.) * 0.5
    });
    let snap = |kind: usize, root: f32, semis: f32| {
        (to_scale_of(semis / 12., root, kind) * 12.).round() as i32
    };
    let major = |i: i32| [0, 2, 4, 5, 7, 9, 11].contains(&i.rem_euclid(12));
    for i in -30..30 {
        let y = snap(1, 0., i as f32);
        assert!(major(y) && (y - i).abs() <= 1);
        assert!(!major(i) || y == i);
        let y = snap(1, 2., i as f32);
        assert!(major(y - 2) && (y - i).abs() <= 1);
        assert_eq!(snap(0, 3., i as f32 + 0.4), i);
        assert_eq!(snap(12, 0., i as f32).rem_euclid(12), 0);
    }
    // Every scale has its root and as many notes as its name says.
    let count = |k| (0..12).filter(|&i| snap(k, 0., i as f32) == i).count();
    let counts: Vec<_> = (0..kinds::SCALES.len()).map(count).collect();
    assert_eq!(counts, [12, 7, 7, 7, 7, 7, 7, 7, 5, 5, 6, 6, 1, 2]);
    map(Kind::Scale, &[("Scale", 9.)], &|x| to_scale_of(x, 0., 9));

    let step: Vec<f32> = (0..9600).map(|i| if i < 100 { 0. } else { 1. }).collect();
    let y = through(Kind::Glide, &[("Time", 100.), ("Shape", 1.)], &step);
    near(y[100 + 2400], 0.5, 1e-3);
    near(y[100 + 4800], 1., 1e-6);
    let y = through(Kind::Glide, &[("Time", 100.)], &step);
    assert!(y[99] == 0. && y[100 + 1000] > 0.8 && y[100 + 4900] > 0.9998);
    // No slide into the first pitch.
    assert_eq!(through(Kind::Glide, &[("Time", 100.)], &[0.5; 4]), [0.5; 4]);

    let b = Bench::new(Kind::PitchIn, &[], &[], &[]);
    near(
        b.notes(0, &[0.; 9], &[], &[(0, 67, 9)])[0][5],
        7. / 12.,
        1e-6,
    );
}
fn to_scale_of(pitch: f32, root: f32, kind: usize) -> f32 {
    super::super::run::to_scale(pitch, root, kind)
}

// ------------------------------------------------------- maths and logic

#[test]
fn maths_is_right() {
    let a: Vec<f32> = (0..200).map(|i| i as f32 * 0.037 - 3.7).collect();
    let b: Vec<f32> = (0..200)
        .map(|i| ((i * 7919) % 200) as f32 * 0.02 - 2.)
        .collect();
    let pair = |kind, f: &dyn Fn(f32, f32) -> f32, off: f32| {
        let want: Vec<_> = a.iter().zip(&b).map(|(a, b)| f(*a, *b)).collect();
        same(&both(kind, &[], &a, &b), &want, off);
    };
    pair(Kind::Add, &|a, b| a + b, 1e-6);
    pair(Kind::Subtract, &|a, b| a - b, 1e-6);
    pair(Kind::Multiply, &|a, b| a * b, 1e-6);
    pair(Kind::Minimum, &f32::min, 0.);
    pair(Kind::Maximum, &f32::max, 0.);
    pair(
        Kind::Quotient,
        &|a, b| if b == 0. { 0. } else { a / b },
        1e-3,
    );
    pair(
        Kind::Power,
        &|a, b| a.abs().powf(b.max(0.)).copysign(a),
        1e-4,
    );
    pair(
        Kind::Modulo,
        &|a, b| if b == 0. { 0. } else { a.rem_euclid(b) },
        1e-5,
    );
    let single = |kind, set: &[(&str, f32)], f: &dyn Fn(f32) -> f32, off: f32| {
        let want: Vec<_> = a.iter().map(|a| f(*a)).collect();
        same(&through(kind, set, &a), &want, off);
    };
    // The second input falls back to the setting.
    single(Kind::Add, &[("B", 0.5)], &|a| a + 0.5, 1e-6);
    single(Kind::Multiply, &[], &|a| a, 0.);
    single(Kind::Absolute, &[], &f32::abs, 0.);
    single(Kind::Negate, &[], &|a| -a, 0.);
    single(Kind::Exponent, &[], &f32::exp2, 1e-5);
    single(Kind::Logarithm, &[], &|a| a.abs().max(1e-7).log2(), 1e-5);
    single(Kind::SineOf, &[], &|a| (a * 2. * PI).sin(), 1e-5);
    single(Kind::TanhOf, &[], &f32::tanh, 1e-5);
    let to = |mode| [("To", mode), ("Step", 0.25)];
    single(Kind::Round, &to(0.), &|a| (a * 4.).round() / 4., 1e-6);
    single(Kind::Round, &to(1.), &|a| (a * 4.).floor() / 4., 1e-6);
    single(Kind::Round, &to(2.), &|a| (a * 4.).ceil() / 4., 1e-6);
    single(Kind::Round, &to(3.), &|a| (a * 4.).trunc() / 4., 1e-6);
    single(Kind::Clamp, &[], &|a| a.clamp(0., 1.), 0.);
    // Limits in the wrong order still are limits.
    let wrong = [("Low", 1.), ("High", -1.)];
    single(Kind::Clamp, &wrong, &|a| a.clamp(-1., 1.), 0.);
    let set = [("To low", 10. - 3.), ("To high", -1.)];
    single(Kind::MapRange, &set, &|a| 7. - 8. * (a + 1.) / 2., 1e-4);
    let mut held = set.to_vec();
    held.push(("Limit", 1.));
    single(
        Kind::MapRange,
        &held,
        &|a| 7. - 8. * ((a + 1.) / 2.).clamp(0., 1.),
        1e-4,
    );
    let y = both(Kind::Lerp, &[("At", 0.25)], &a, &b);
    let want: Vec<_> = a.iter().zip(&b).map(|(a, b)| a + (b - a) * 0.25).collect();
    same(&y, &want, 1e-5);
    assert_eq!(source(Kind::Constant, &[("Value", -7.5)], 3), [-7.5; 3]);
    let (a, b) = ([1., 2., 3.], [2., 2., 2.]);
    for (is, want) in [
        (0., [0., 0., 1.]),
        (1., [0., 1., 1.]),
        (2., [1., 0., 0.]),
        (3., [1., 1., 0.]),
        (4., [0., 1., 0.]),
        (5., [1., 0., 1.]),
    ] {
        assert_eq!(both(Kind::Relation, &[("Is", is)], &a, &b), want);
    }
}

#[test]
fn logic_follows_its_truth_tables() {
    let (a, b) = ([0., 0., 1., 1.], [0., 1., 0., 1.]);
    assert_eq!(both(Kind::And, &[], &a, &b), [0., 0., 0., 1.]);
    assert_eq!(both(Kind::Or, &[], &a, &b), [0., 1., 1., 1.]);
    assert_eq!(both(Kind::Xor, &[], &a, &b), [0., 1., 1., 0.]);
    assert_eq!(through(Kind::Not, &[], &a), [1., 1., 0., 0.]);
    // Set, stay, reset, both.
    let (set, reset) = ([0., 1., 0., 0., 0., 1.], [0., 0., 0., 1., 0., 1.]);
    assert_eq!(
        both(Kind::Latch, &[], &set, &reset),
        [0., 1., 1., 0., 0., 0.]
    );
    let (hit, reset) = ([1., 1., 0., 1., 0., 1., 0.], [0., 0., 0., 0., 0., 0., 1.]);
    let y = both(Kind::FlipFlop, &[], &hit, &reset);
    assert_eq!(y, [1., 1., 1., 0., 0., 1., 0.]);
    let [inverse, _] = Bench::new(Kind::FlipFlop, &[], &[0], &[1]).run(1, &hit, &reset);
    assert_eq!(inverse, [0., 0., 0., 1., 1., 0., 1.]);

    let clock = pulses(100, 10, 5);
    let count = Bench::new(Kind::Counter, &[("Length", 4.)], &[0], &[1]);
    let mut reset = vec![0.; 100];
    reset[75] = 1.;
    let [y, _] = count.run(0, &clock, &reset);
    let at: Vec<_> = (0..10).map(|i| y[i * 10]).collect();
    assert_eq!(at, [0., 1., 2., 3., 0., 1., 2., 3., 0., 1.]);
    let [y, _] = count.run(1, &clock, &[]);
    assert_eq!(y[30], 0.75);
    let [carry, _] = count.run(2, &clock, &[]);
    assert_eq!(ups(&carry), [40, 80]);

    let long = pulses(4800, 2400, 1200);
    let y = through(Kind::Trigger, &[("Length", 1.)], &long);
    near(y.iter().sum::<f32>(), 96., 0.);
    assert_eq!(ups(&y), [0, 2400]);
    let y = through(Kind::GateLength, &[("Length", 25.)], &pulses(4800, 2400, 2));
    assert_eq!(y.iter().sum::<f32>(), 2400.);
    let x = [0., 0.5, 0.65, 0.5, 0.45, 0.39, 0.5, 0.7];
    let y = through(Kind::Schmitt, &[], &x);
    assert_eq!(y, [0., 0., 1., 1., 1., 0., 0., 1.]);
}

// -------------------------------------------------------------- sequences

#[test]
fn sequences_step_with_the_song_or_a_phase() {
    let steps = |kind: Kind, set: &[(&str, f32)], values: &[f32], ins: &[usize]| {
        let mut b = Bench::new(kind, set, ins, &[]);
        let p = &mut b.patch.nodes[2].params;
        p[STEP_HEAD..][..values.len()].copy_from_slice(values);
        b
    };
    let values: Vec<f32> = (0..8).map(|i| i as f32 / 8.).collect();
    // Half a beat each at 120: 12000 frames.
    let set = [("Length", 8.), ("Step", 0.5)];
    let b = steps(Kind::Steps, &set, &values, &[]);
    let y = &b.run(0, &vec![0.; 12000 * 9], &[])[0];
    for (i, v) in values.iter().enumerate() {
        near(y[i * 12000 + 1], *v, 0.);
        near(y[i * 12000 + 11998], *v, 0.);
    }
    near(y[12000 * 8 + 1], 0., 0.);
    // The phase runs through the whole length, forwards and back.
    let b = steps(Kind::Steps, &[("Length", 8.)], &values, &[0]);
    let t = ramp(800, 1.);
    let y = &b.run(0, &t, &[])[0];
    for i in 0..800 {
        near(y[i], values[(t[i] * 8.) as usize], 0.);
    }
    let back: Vec<_> = t.iter().map(|t| 0.999 - t).collect();
    let y = &b.run(0, &back, &[])[0];
    assert_eq!((y[0], y[799]), (values[7], values[0]));
    let b = steps(
        Kind::Steps,
        &[("Length", 8.), ("Smooth", 1.)],
        &values,
        &[0],
    );
    let y = &b.run(0, &t, &[])[0];
    near(y[50], (values[0] + values[1]) / 2., 1e-3);
    // Lines join the points of an array.
    let b = steps(Kind::Array, &[("Length", 8.), ("Join", 1.)], &values, &[0]);
    let y = &b.run(0, &t, &[])[0];
    near(y[325], 3.25 / 8., 1e-3);

    let tune = [0., 12., -5., 7.];
    let b = steps(Kind::PitchSteps, &[("Length", 4.)], &tune, &[0]);
    let y = &b.run(0, &ramp(400, 1.), &[])[0];
    for (i, v) in tune.iter().enumerate() {
        near(y[i * 100 + 50], v / 12., 1e-6);
    }
    // Off, on, tied to the next, on.
    let b = steps(Kind::GateSteps, &[("Length", 4.)], &[0., 1., 2., 1.], &[0]);
    let y = &b.run(0, &ramp(400, 1.), &[])[0];
    let on: Vec<_> = (0..8).map(|i| y[i * 50 + 25]).collect();
    assert_eq!(on, [0., 0., 1., 0., 1., 1., 1., 0.]);

    let odds = [0., 1., 0.5, 0.25];
    let set = [("Length", 4.), ("Step", 0.0625)];
    let b = steps(Kind::ChanceSteps, &set, &odds, &[]);
    let frames = 1500 * 4 * 300;
    let [y, _] = b.run(0, &vec![0.; frames], &[]);
    for (i, want) in odds.iter().enumerate() {
        let hits = (0..300).filter(|n| y[1500 * (n * 4 + i) + 100] == 1.);
        near(hits.count() as f32 / 300., *want, 0.09);
    }
    // The same place in the song always decides the same way.
    assert_eq!(b.run(0, &vec![0.; 48000], &[])[0], y[..48000]);
}

// ------------------------------------------------------------ in and out

#[test]
fn notes_and_knobs_reach_the_patch() {
    let events = [(0, 60, 100), (4800, 60, 0), (6000, 62, 80)];
    let b = Bench::new(Kind::GateIn, &[], &[], &[]);
    let y = &b.notes(0, &vec![0.; 9600], &[], &events)[0];
    assert!(y[..4800].iter().all(|v| *v == 1.) && y[5900] == 0. && y[6000] == 1.);
    let y = &b.notes(1, &vec![0.; 9600], &[], &events)[0];
    assert_eq!(ups(y), [0, 6000]);
    assert_eq!(y[..200].iter().sum::<f32>(), 48.);

    // The knob, over either range, and its slow start after a change.
    for (range, value, want) in [(0., 0.25, 0.25), (1., 0.25, -0.5)] {
        let y = source(Kind::Macro, &[("Range", range), ("Value", value)], 4);
        assert_eq!(y, [want; 4]);
    }

    // Expression slides towards what the note says, and changes at once.
    let p = patch(
        &[(Kind::Expression, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.), (0, 1, 1, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    let touch = Touch {
        bend: 0.25,
        slide: 0.5,
        pressure: 1.,
        frames: 1000.,
        ..Touch::default()
    };
    e.touch(60, touch);
    let mut x = vec![0.; 4000];
    e.process(&mut x[..1000], &[(0, 60, 100)], 0);
    e.process(&mut x[1000..], &[], 500);
    near(x[0], 0.25, 1e-6);
    near(x[1000], 0.25 + 0.5 * 1.5, 1e-3);
    near(x[3000], 1.75, 1e-6);
    let only = Touch {
        timbre: 1.,
        ..Touch::default()
    };
    e.express(60, only);
    e.process(&mut x[..2], &[], 2000);
    assert_eq!(x[0], 0.);
    // The next note on the key says nothing of the kind.
    e.process(&mut x[..2], &[(0, 60, 100)], 2001);
    assert_eq!(x[0], 0.);

    let p = patch(
        &[(Kind::Release, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    e.process(&mut x[..2], &[(0, 60, 100)], 0);
    assert_eq!(x[0], 0.5);
    e.release(60, 0.9);
    e.process(&mut x[..2], &[], 1);
    near(x[0], 0.9, 1e-3);

    // A sidechain plays what it was fed, and then nothing.
    let p = patch(
        &[(Kind::Sidechain, &[(0, 7.)]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    assert_eq!(e.listens_to(), [crate::audio::plugins::Tap::track(7).unwrap()]);
    let key = noise(100);
    e.feed_all(&key);
    let mut y = vec![0.; 400];
    e.process(&mut y[..100], &[], 0);
    e.process(&mut y[100..], &[], 50);
    assert_eq!((&y[..200], peak(&y[200..])), (&key[..], 0.));
}
