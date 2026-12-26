// SPDX-License-Identifier: GPL-3.0-or-later
//! Aliasing, oversampling, stacks, silence and speed. Run with `--nocapture`
//! to see the figures.
use super::*;
use std::time::Instant;

pub(super) const SIZE: usize = 1 << 15;
/// Energy that belongs to no harmonic of `hz`, in dB below all of the sound.
/// Counts what lies under 19 kHz.
pub(super) fn aliasing(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (vec![0.; SIZE], vec![0.; SIZE]);
    for (i, r) in re.iter_mut().enumerate() {
        // Blackman-Harris: everything 6 bins away is 92 dB down.
        let t = std::f64::consts::TAU * i as f64 / SIZE as f64;
        let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2. * t).cos() - 0.01168 * (3. * t).cos();
        *r = x[i] as f64 * w;
    }
    dsp::fft(&mut re, &mut im, -1.);
    let bin = 48000. / SIZE as f64;
    let (mut all, mut bad) = (0., 0.);
    for k in 8..(19000. / bin) as usize {
        let e = re[k] * re[k] + im[k] * im[k];
        let f = k as f64 * bin / hz;
        all += e;
        if f < 0.5 || (f - f.round()).abs() * hz > 7. * bin {
            bad += e;
        }
    }
    10. * (bad / all).max(1e-30).log10()
}
/// One node played by a constant pitch, straight to the output.
pub(super) fn voice(kind: Kind, set: &[(usize, f32)], hz: f64, oversample: u8) -> Vec<f32> {
    let mut p = patch(
        &[(Kind::Constant, &[]), (kind, set), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
    );
    p.nodes[0].params[0] = (hz / 261.625_58).log2() as f32;
    p.oversample = oversample;
    let y = play(&p, SIZE + 512, &[]);
    y[1024..].iter().step_by(2).copied().collect()
}

#[test]
fn oscillators_hardly_alias() {
    // Bins that no harmonic lands on after folding.
    let pitches = [113, 451, 1351, 3001, 5003].map(|k| k as f64 * 48000. / SIZE as f64);
    println!("aliasing below 19 kHz in dB at {pitches:.0?} Hz");
    type Case = (Kind, &'static [(usize, f32)], f64);
    let limits: [Case; 7] = [
        (Kind::Sine, &[], -90.),
        (Kind::Triangle, &[], -90.),
        (Kind::Saw, &[], -80.),
        (Kind::Pulse, &[(4, 0.3)], -80.),
        (Kind::Wavetable, &[(5, 0.8)], -80.),
        (Kind::Wavetable, &[(4, 7.), (5, 0.45)], -80.),
        (Kind::Sub, &[(0, 2.)], -80.),
    ];
    for (kind, set, limit) in limits {
        let all = pitches.map(|hz| {
            let real = if kind == Kind::Sub { hz / 2. } else { hz };
            aliasing(&voice(kind, set, hz, 1), real)
        });
        println!("{:14} {all:.0?}", kind.name());
        assert!(all.iter().all(|a| *a < limit), "{kind:?}: {all:.1?}");
    }
    let old = [2., 3.].map(|shape| {
        pitches.map(|hz| aliasing(&voice(Kind::Oscillator, &[(0, shape)], hz, 1), hz))
    });
    println!(
        "Oscillator, for comparison: saw {:.0?}, pulse {:.0?}",
        old[0], old[1]
    );
}

/// Hard distortion of a high tone, at each rate.
#[test]
fn oversampling_lowers_what_distortion_folds_back() {
    let hz = 3001. * 48000. / SIZE as f64;
    let at = |oversample| {
        let mut p = patch(
            &[
                (Kind::Constant, &[]),
                (Kind::Sine, &[(2, 1.)]),
                (Kind::Shape, &[(1, 24.)]),
                (Kind::Output, &[]),
            ],
            &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.), (2, 0, 3, 0, 1.)],
        );
        p.nodes[0].params[0] = (hz / 261.625_58).log2() as f32;
        p.oversample = oversample;
        let y = play(&p, SIZE + 512, &[]);
        let y: Vec<f32> = y[1024..].iter().step_by(2).copied().collect();
        aliasing(&y, hz)
    };
    let all = [1, 2, 4].map(at);
    println!("saturated 4.4 kHz sine at 1, 2 and 4 times: {all:.0?} dB");
    assert!(all[1] < all[0] - 8. && all[2] < all[1] - 8. && all[2] < -45.);
}

#[test]
fn oversampled_patches_sound_like_plain_ones() {
    // Times, tempo and pitch stay as they are. Levels hardly move.
    let loud = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let heard = |i: &(usize, &&str)| !preset_is_notes(i.0);
    for (i, name) in PRESETS.iter().enumerate().filter(heard) {
        let mut p = Patch::preset(i);
        let input = noise(48000);
        let events = [(0, 60, 100), (24000, 60, 0)];
        let render = |p: &Patch| {
            let mut out = if preset_is_effect(i) {
                input.clone()
            } else {
                vec![0.; 96000]
            };
            run(&mut Engine::new(p, 120).unwrap(), &mut out, &events, 256);
            assert!(out.iter().all(|x| x.is_finite()));
            out
        };
        p.oversample = 1;
        let plain = render(&p);
        for times in [2, 4] {
            p.oversample = times;
            let more = render(&p);
            let off = 20. * (loud(&more) / loud(&plain)).log10();
            if off.abs() > 2. {
                println!("{name} at {times}x: {off:.1} dB");
            }
            assert!(off.abs() < 4., "{name} at {times}x: {off} dB");
        }
    }
    // An impulse arrives within a few samples.
    let mut p = patch(
        &[(Kind::Input, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    p.oversample = 4;
    let mut x = vec![0.; 200];
    x[..2].fill(1.);
    let y = effect(&p, &x);
    let top = (0..100).max_by(|a, b| y[a * 2].abs().total_cmp(&y[b * 2].abs()));
    assert!(top.unwrap() < 8, "{top:?}");
}

#[test]
fn stacks_multiply_detune_and_spread_voices() {
    let mut p = sine();
    p.voices = 4;
    let one = play(&p, HALF, &[(0, 69, 100)]);
    p.stack = 4;
    // In step, four copies at half the level are twice as loud.
    let four = play(&p, HALF, &[(0, 69, 100)]);
    for (a, b) in one.iter().zip(&four) {
        near(a * 2., *b, 1e-4);
    }
    let mut e = Engine::new(&p, 120).unwrap();
    e.process(&mut [0.; 8], &[(0, 60, 9), (1, 64, 9)], 0);
    assert_eq!(e.keys().iter().filter(|k| k.0).count(), 8);
    e.process(&mut vec![0.; 48000], &[(0, 60, 0), (0, 64, 0)], 4);
    assert!(!e.sounding());
    // A fifth note takes the place of all copies of the first.
    e.process(
        &mut [0.; 20],
        &[(0, 60, 9), (1, 61, 9), (2, 62, 9), (3, 63, 9), (4, 64, 9)],
        0,
    );
    let mut keys: Vec<_> = e.keys().iter().map(|k| k.1).collect();
    keys.sort_unstable();
    assert_eq!(keys[..4], [61; 4]);
    assert_eq!(keys[12..], [64; 4]);
    // Two copies, a semitone apart and hard to the sides.
    (p.stack, p.detune, p.spread) = (2, 50., 1.);
    let y = play(&p, 48000, &[(0, 69, 100)]);
    let side = |ch| {
        let one: Vec<f32> = y.chunks(2).flat_map(|f| [f[ch]; 2]).collect();
        pitch(&one)
    };
    near(side(0), 440. * 2f32.powf(-0.5 / 12.), 1.);
    near(side(1), 440. * 2f32.powf(0.5 / 12.), 1.);
    // One voice at a time falls back to the older key with all its copies.
    (p.voices, p.detune) = (1, 0.);
    let y = play(
        &p,
        72000,
        &[(0, 57, 100), (HALF, 69, 100), (2 * HALF, 69, 0)],
    );
    near(pitch(&y[HALF * 2..HALF * 4]), 440., 3.);
    near(pitch(&y[HALF * 4..]), 220., 3.);
    p.voices = 32;
    p.stack = 3;
    assert!(p.check().unwrap_err().to_string().contains("64"));
}

/// Every module after a click and a minute of nothing.
#[test]
fn silence_leaves_no_tiny_numbers() {
    for &kind in Kind::ALL {
        let info = kind.info();
        if kind.single() && kind != Kind::LongDelay || info.ins.is_empty() {
            continue;
        }
        let mut p = patch(&[(Kind::Input, &[]), (Kind::Output, &[]), (kind, &[])], &[]);
        for input in 0..info.ins.len() {
            let wire = Cable {
                from: 0,
                output: 0,
                to: 2,
                input: input as u8,
                amount: 1.,
            };
            p.connect(wire).unwrap();
        }
        p.connect(Cable {
            from: if info.outs.is_empty() { 0 } else { 2 },
            output: 0,
            to: 1,
            input: 0,
            amount: 1.,
        })
        .unwrap();
        let mut e = Engine::new(&p, 120).unwrap();
        let mut x = vec![0.; 512];
        x[..64].fill(0.9);
        for block in 0..4000 {
            e.process(&mut x, &[], block * 256);
            x.fill(0.);
            if block % 50 == 0 {
                assert!(e.cells().all(|c| !c.denormal()), "{kind:?} at {block}");
            }
        }
    }
}

/// Sixty nodes, most of them once for each of sixteen voices.
fn heavy() -> Patch {
    use Kind::*;
    let mut p = Patch {
        enabled: true,
        voices: 16,
        ..Patch::default()
    };
    let mut add = |kind| p.add(Node::new(kind)).unwrap() as u16;
    let wire = |p: &mut Patch, from, output, to, input, amount| {
        p.connect(Cable {
            from,
            output,
            to,
            input,
            amount,
        })
        .unwrap()
    };
    let out = add(Output);
    let mut wires = vec![];
    let mix = add(Mixer8);
    let hall = add(Reverb);
    let echo = add(LongDelay);
    wires.extend([
        (mix, 0, echo, 0, 0.3),
        (echo, 0, hall, 0, 1.),
        (hall, 0, out, 0, 1.),
    ]);
    // Eight layers of seven nodes with everything modulated.
    for layer in 0..8 {
        let osc = add([Saw, Pulse, Wavetable, Triangle][layer % 4]);
        let lfo = add(Drift);
        let sweep = add(Adsr);
        let filter = add([Svf, Ladder][layer % 2]);
        let loud = add(Adsr);
        let vca = add(Vca);
        let drive = add(Shape);
        wires.extend([
            (lfo, 0, osc, if layer % 4 < 3 { 5 } else { 1 }, 0.1),
            (osc, 0, filter, 0, 1.),
            (sweep, 0, filter, 1, 3.),
            (lfo, 0, filter, 1, 0.5),
            (filter, 0, vca, 0, 1.),
            (loud, 0, vca, 1, 1.),
            (vca, 0, drive, 0, 1.),
            (drive, 0, mix, layer as u8, 0.2),
        ]);
    }
    for (from, output, to, input, amount) in wires {
        let input = if input == 5 && p.node(to).unwrap().kind.info().ins.len() < 6 {
            1
        } else {
            input
        };
        wire(&mut p, from, output, to, input, amount);
    }
    p
}
#[test]
fn sixty_nodes_with_sixteen_voices_leave_room() {
    let p = heavy();
    assert_eq!(p.nodes.len(), 60);
    assert!(p.voiced().iter().filter(|v| **v).count() >= 48);
    let mut e = Engine::new(&p, 120).unwrap();
    let notes: Vec<_> = (0..16).map(|i| (0, 40 + i * 2, 100)).collect();
    let mut x = [0.; 512];
    e.process(&mut x, &notes, 0);
    assert!(e.keys().iter().all(|k| k.0));
    // The best of many short stretches, as other work shares the machine.
    let (tries, blocks) = if cfg!(debug_assertions) {
        (2, 2)
    } else {
        (80, 10)
    };
    let took = (0..tries)
        .map(|n| {
            let now = Instant::now();
            for b in 0..blocks {
                e.process(&mut x, &[], (n * blocks + b + 1) * 256);
            }
            now.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min);
    assert!(e.keys().iter().all(|k| k.0) && peak(&x) > 0.01);
    let times = blocks as f64 * 256. / 48000. / took;
    println!("60 nodes, 16 voices: {times:.1} times faster than they play");
    if !cfg!(debug_assertions) {
        assert!(times > 1.3, "only {times:.1} times realtime");
    }
}

/// Three hundred nodes, nearly all of them once for each of sixteen voices:
/// forty layers of both parts of the modules, with everything modulated.
pub(in crate::audio) fn serious(forty: usize) -> Patch {
    use Kind::*;
    let mut p = Patch {
        enabled: true,
        voices: 16,
        ..Patch::default()
    };
    let mut add = |kind| p.add(Node::new(kind)).unwrap() as u16;
    let mut wires = vec![];
    let out = add(Output);
    let hall = add(Reverb);
    let wide = add(Chorus);
    let sum = add(Merge);
    wires.extend([
        (sum, 0, wide, 0, 0.05),
        (wide, 0, hall, 0, 1.),
        (hall, 0, out, 0, 1.),
    ]);
    let mixers: Vec<u16> = (0..5).map(|_| add(Mixer8)).collect();
    for (k, m) in mixers.iter().enumerate() {
        wires.push((*m, 0, sum, k as u8, 1.));
    }
    for layer in 0..forty {
        let osc = add([
            Saw, Trio, Wavetable, PhaseWarp, Pulse, Swarm, Triangle, DrawnWave,
        ][layer % 8]);
        let lfo = add([Drift, DrawnLfo][layer % 2]);
        let env = add(Adsr);
        let bend = add([Bender, Lerp, Clamp][layer % 3]);
        let filter = add([Svf, PoleMix, Ladder, SallenKey][layer % 4]);
        let drive = add([Shape, Halves, Gain, DiodeClip][layer % 4]);
        let vca = add([Vca, PassGate][layer % 2]);
        wires.extend([
            (lfo, 0, osc, 1, 0.01),
            (osc, 0, filter, 0, 1.),
            (env, 0, bend, 0, 1.),
            (bend, 0, filter, 1, 3.),
            (lfo, 0, filter, 1, 0.5),
            (filter, 0, drive, 0, 1.),
            (drive, 0, vca, 0, 1.),
            (env, 0, vca, 1, 1.),
            (vca, 0, mixers[layer / 8], (layer % 8) as u8, 0.2),
        ]);
    }
    for (from, output, to, input, amount) in wires {
        p.cables.push(Cable {
            from,
            output,
            to,
            input,
            amount,
        });
    }
    while p.nodes.len() < 300 && forty == 40 {
        p.add(Node::new(Macro)).unwrap();
    }
    p.check().unwrap();
    p
}
#[test]
fn three_hundred_nodes_with_sixteen_voices_are_measured() {
    let p = serious(40);
    assert_eq!(p.nodes.len(), 300);
    assert!(p.voiced().iter().filter(|v| **v).count() >= 240);
    let now = Instant::now();
    let mut e = Engine::new(&p, 120).unwrap();
    println!("300 nodes are prepared in {:?}", now.elapsed());
    let notes: Vec<_> = (0..16).map(|i| (0, 40 + i * 2, 100)).collect();
    let mut x = [0.; 512];
    e.process(&mut x, &notes, 0);
    let (tries, blocks) = if cfg!(debug_assertions) {
        (2, 2)
    } else {
        (40, 5)
    };
    let took = (0..tries)
        .map(|n| {
            let now = Instant::now();
            for b in 0..blocks {
                e.process(&mut x, &[], (n * blocks + b + 1) * 256);
            }
            now.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min);
    assert!(e.keys().iter().all(|k| k.0) && peak(&x) > 0.001);
    let times = blocks as f64 * 256. / 48000. / took;
    println!("300 nodes, 16 voices: {times:.2} times as fast as they play");
    // Nothing is claimed about real time here, only that nothing explodes.
    if !cfg!(debug_assertions) {
        assert!(times > 0.1, "only {times:.2} times realtime");
    }
}
