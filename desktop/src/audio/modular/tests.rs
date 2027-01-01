// SPDX-License-Identifier: GPL-3.0-or-later
//! Behaviour of whole patches. The first half came with the first release and
//! still holds; `families` measures every module, `playing` the changes made
//! while a patch sounds.
use super::{dsp::random, engine::RAIL, *};
use crate::session::Rate;

pub(in crate::audio) mod compat;
mod families;
mod playing;
pub(in crate::audio) mod quality;

const HALF: usize = 24000;
const RATE: f32 = Rate::FILE.f32();
fn near(a: f32, b: f32, tolerance: f32) {
    assert!(
        (a - b).abs() <= tolerance,
        "{a} is not within {tolerance} of {b}"
    );
}
/// Nodes are addressed by position.
fn patch(nodes: &[(Kind, &[(usize, f32)])], cables: &[(u16, u8, u16, u8, f32)]) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for (kind, set) in nodes {
        let mut n = Node::new(*kind);
        for &(i, v) in *set {
            n.params[i] = v;
        }
        p.add(n).unwrap();
    }
    for &(from, output, to, input, amount) in cables {
        p.connect(Cable {
            from,
            output,
            to,
            input,
            amount,
        })
        .unwrap();
    }
    p
}
/// Events carry absolute frames.
fn run(e: &mut Engine, pcm: &mut [f32], events: &[(usize, u8, u8)], block: usize) {
    for (i, b) in pcm.chunks_mut(block * 2).enumerate() {
        let at = i * block;
        let list: Vec<_> = events
            .iter()
            .filter(|v| (at..at + b.len() / 2).contains(&v.0))
            .map(|v| ((v.0 - at) as u16, v.1, v.2))
            .collect();
        e.process(b, &list, at as u64);
    }
}
fn play(p: &Patch, frames: usize, events: &[(usize, u8, u8)]) -> Vec<f32> {
    let mut out = vec![0.; frames * 2];
    run(&mut Engine::new(p, 120).unwrap(), &mut out, events, 256);
    out
}
fn effect(p: &Patch, input: &[f32]) -> Vec<f32> {
    let mut out = input.to_vec();
    run(&mut Engine::new(p, 120).unwrap(), &mut out, &[], 256);
    out
}
fn noise(frames: usize) -> Vec<f32> {
    (0..frames * 2).map(|i| random(9, i as u64) * 0.8).collect()
}
fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0f32, |a, x| a.max(x.abs()))
}
/// Rising zero crossings per second on the left.
fn pitch(v: &[f32]) -> f32 {
    let left: Vec<_> = v.iter().step_by(2).collect();
    let n = left.windows(2).filter(|w| *w[0] < 0. && *w[1] >= 0.);
    n.count() as f32 * RATE / left.len() as f32
}
fn sine() -> Patch {
    patch(
        &[
            (Kind::Oscillator, &[(4, 0.5)]),
            (Kind::Envelope, &[(0, 1.), (2, 1.), (3, 50.)]),
            (Kind::Amp, &[]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 1.), (2, 0, 3, 0, 1.)],
    )
}

#[test]
fn inactive_patches_are_bit_exact() {
    fn send<T: Send>() {}
    send::<Engine>();
    let mut x = noise(600);
    x[5] = f32::NAN;
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let mut off = Patch::preset(0);
    off.enabled = false;
    let loose = patch(&[(Kind::Oscillator, &[]), (Kind::Output, &[])], &[]);
    for p in [Patch::default(), off, loose] {
        let mut y = x.clone();
        let mut e = Engine::new(&p, 120).unwrap();
        e.process(&mut y, &[(0, 60, 100), (900, 60, 0)], 0);
        assert_eq!(bits(&y), bits(&x));
    }
    // A plain wire through an active patch is transparent too.
    x[5] = 0.;
    let p = patch(
        &[(Kind::Input, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    assert_eq!(effect(&p, &x), x);
}

#[test]
fn notes_play_in_tune_and_end() {
    let p = sine();
    for (key, hz) in [(69, 440.), (57, 220.), (81, 880.)] {
        let y = play(&p, 48000, &[(0, key, 100)]);
        near(pitch(&y), hz, 1.5);
        near(peak(&y[HALF..]), 0.5, 0.01);
    }
    let y = play(&p, 48000, &[(100, 69, 100), (HALF, 69, 0)]);
    assert_eq!(peak(&y[..200]), 0.);
    // 50 ms of release, then nothing at all.
    assert!(peak(&y[HALF * 2 + 200..HALF * 2 + 800]) > 0.05);
    assert_eq!(peak(&y[(HALF + 4800) * 2..]), 0.);
    let mut e = Engine::new(&p, 120).unwrap();
    e.process(&mut [0.; 64], &[(0, 69, 100), (32, 69, 0)], 0);
    assert!(e.sounding());
    e.process(&mut vec![0.; 9600], &[], 32);
    assert!(!e.sounding());
}

#[test]
fn voices_add_up_steal_and_fall_back() {
    let mut p = sine();
    let one = play(&p, HALF, &[(0, 60, 100)]);
    let other = play(&p, HALF, &[(0, 67, 100)]);
    let both = play(&p, HALF, &[(0, 60, 100), (0, 67, 100)]);
    for ((a, b), c) in one.iter().zip(&other).zip(&both) {
        near(a + b, *c, 1e-5);
    }
    // Two voices: the third note takes the first one's place.
    p.voices = 2;
    let y = play(&p, 48000, &[(0, 60, 100), (0, 72, 100), (9600, 69, 100)]);
    assert!(peak(&y) <= 1.001);
    let mut e = Engine::new(&p, 120).unwrap();
    e.process(&mut [0.; 8], &[(0, 60, 9), (1, 72, 9), (2, 69, 9)], 0);
    let keys: Vec<_> = e.keys().iter().map(|v| v.1).collect();
    assert_eq!(keys, [69, 72]);
    // One voice: releasing the newer key returns to the older.
    p.voices = 1;
    let y = play(
        &p,
        72000,
        &[(0, 57, 100), (HALF, 69, 100), (2 * HALF, 69, 0)],
    );
    near(pitch(&y[..HALF * 2]), 220., 3.);
    near(pitch(&y[HALF * 2..HALF * 4]), 440., 3.);
    near(pitch(&y[HALF * 4..]), 220., 3.);
    p.glide_ms = 1000.;
    let y = play(&p, 72000, &[(0, 57, 100), (HALF, 69, 100)]);
    let early = pitch(&y[HALF * 2..HALF * 2 + 4800]);
    assert!((230. ..430.).contains(&early), "{early}");
    near(pitch(&y[HALF * 4..]), 440., 3.);
}

#[test]
fn repeated_and_late_events_never_hang() {
    let p = sine();
    let mut e = Engine::new(&p, 120).unwrap();
    // A second strike of a held key reuses its voice.
    e.process(&mut [0.; 512], &[(0, 60, 100), (100, 60, 90)], 0);
    assert_eq!(e.keys().iter().filter(|v| v.0).count(), 1);
    // Offsets past the block and unknown keys are harmless.
    e.process(&mut [0.; 512], &[(9999, 60, 0), (9999, 200, 1)], 256);
    e.process(&mut vec![0.; 19200], &[], 512);
    assert!(!e.sounding());
    e.process(&mut [], &[(0, 60, 100)], 0);
    assert!(e.sounding());
    // Without any envelope a release still ends the voice.
    let p = patch(
        &[(Kind::Oscillator, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let y = play(&p, 9600, &[(0, 60, 100), (4800, 60, 0)]);
    assert!(peak(&y[9000..9600]) > 0.4);
    assert_eq!(peak(&y[(4800 + 961) * 2..]), 0.);
}

#[test]
fn reset_repeats_the_same_sound() {
    for (i, name) in PRESETS.iter().enumerate() {
        let p = Patch::preset(i);
        let mut e = Engine::new(&p, 120).unwrap();
        let input = noise(6000);
        let notes = [(0, 60, 100), (500, 64, 80), (3000, 60, 0)];
        let mut a = input.clone();
        run(&mut e, &mut a, &notes, 256);
        e.reset();
        assert!(!e.sounding());
        let mut b = input.clone();
        run(&mut e, &mut b, &notes, 256);
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn rendering_does_not_depend_on_block_size() {
    let notes = [(3, 48, 100), (700, 55, 80), (701, 60, 90), (2500, 48, 0)];
    for (i, name) in PRESETS.iter().enumerate() {
        let p = Patch::preset(i);
        let input = noise(4000);
        let render = |block| {
            let mut out = input.clone();
            run(&mut Engine::new(&p, 97).unwrap(), &mut out, &notes, block);
            out
        };
        let whole = render(256);
        assert_eq!(whole, render(1), "{name}");
        assert_eq!(whole, render(131), "{name}");
    }
}

#[test]
fn factory_patches_are_valid_and_audible() {
    for (i, name) in PRESETS.iter().enumerate() {
        let p = Patch::preset(i);
        p.check().unwrap();
        assert_eq!(p.clone().tidy(), 0, "{name}");
        if preset_is_notes(i) {
            assert!(p.speaks() && !p.active(), "{name}");
            continue;
        }
        assert!(p.active(), "{name}");
        let quiet = play(&p, 48000, &[]);
        assert_eq!(peak(&quiet), 0., "{name}");
        if !preset_is_effect(i) {
            let chord = [(0, 48, 110), (0, 55, 110), (0, 60, 110), (0, 64, 110)];
            let y = play(&p, 96000, &chord);
            assert!(peak(&y) > 0.05 && peak(&y) < 2., "{name}: {}", peak(&y));
            let one = play(&p, 96000, &[(0, 48, 100), (HALF, 48, 0)]);
            assert!(peak(&one) > 0.03, "{name}: {}", peak(&one));
        } else {
            let x = noise(48000);
            let y = effect(&p, &x);
            assert!(peak(&y) > 0.1 && peak(&y) < 3., "{name}: {}", peak(&y));
            assert!(x != y, "{name}");
        }
    }
    assert_eq!(Patch::preset(99), Patch::default());
}

#[test]
fn nodes_shape_audio_as_labelled() {
    let through = |kind, set: &[(usize, f32)], x: &[f32]| {
        let p = patch(
            &[(Kind::Input, &[]), (kind, set), (Kind::Output, &[])],
            &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
        );
        effect(&p, x)
    };
    let tone = |hz: f32| -> Vec<f32> {
        (0..48000)
            .flat_map(|i| {
                let t = hz as f64 * i as f64 / RATE as f64;
                [(std::f64::consts::TAU * t).sin() as f32 * 0.5; 2]
            })
            .collect()
    };
    let level = |mode, hz| {
        let y = through(Kind::Filter, &[(0, mode), (1, 1000.)], &tone(hz));
        20. * (peak(&y[48000..]) / 0.5).log10()
    };
    near(level(0., 100.), 0., 0.2);
    near(level(0., 1000.), -3., 0.2);
    assert!(level(0., 10000.) < -35. && level(2., 100.) < -35.);
    near(level(1., 1000.), 0., 0.2);
    near(level(2., 10000.), 0., 0.2);
    assert!(level(3., 1000.) < -35.);
    // An impulse returns after exactly the delay time, then at feedback.
    let mut x = vec![0.; 9600];
    x[..2].fill(1.);
    let set = [(1, 10.), (3, 0.5), (4, 0.), (5, 1.)];
    let y = through(Kind::Delay, &set, &x);
    near(y[960], 1., 1e-3);
    near(y[1920], 0.5, 1e-3);
    near(y[480], 0., 1e-6);
    // Two beats at 120 are a second.
    let mut x = vec![0.; 100000];
    x[..2].fill(1.);
    let y = through(Kind::Delay, &[(0, 1.), (2, 2.), (3, 0.), (5, 1.)], &x);
    assert!(y[96000] > 0.5 && peak(&y[..96000]) == 0.);
    let mut x = vec![0.; 48000 * 6];
    x[..2].fill(1.);
    let y = through(Kind::Reverb, &[(2, 1.)], &x);
    let energy = |s: usize| y[s * 48000..][..48000].iter().map(|v| v * v).sum::<f32>();
    assert!(energy(0) > energy(2) && energy(2) > energy(5) && energy(1) > 0.);
    assert!(y.chunks(2).any(|f| f[0] != f[1]));
    let hard = through(Kind::Drive, &[(0, 1.), (1, 20.)], &tone(200.));
    near(peak(&hard), 1., 1e-6);
    let left = through(Kind::Pan, &[(0, -1.)], &tone(200.));
    assert!(left.chunks(2).all(|f| f[1] == 0.) && peak(&left) > 0.4);
    let y = through(Kind::Follower, &[(0, 1.)], &vec![0.25; 48000]);
    near(y[40000], 0.25, 1e-3);
    let y = through(Kind::Quantize, &[(0, 2.)], &[0.3, 0.7]);
    assert_eq!(y, [0.5, 0.5]);
    let y = through(Kind::Compare, &[(0, 0.2)], &[0.3, 0.1]);
    assert_eq!(y, [1., 0.]);
    for (op, want) in [(0., 0.75), (1., 0.25), (2., 0.125), (3., 0.25), (4., 0.5)] {
        let y = through(Kind::Math, &[(0, op), (1, 0.25)], &[0.5, 0.5]);
        assert_eq!(y, [want, want]);
    }
    let y = through(Kind::Slew, &[(0, 100.)], &vec![1.; 24000]);
    assert!(y[0] < 0.01 && y[2000] < y[4000] && y[23999] > 0.999);
}

#[test]
fn switched_off_nodes_step_aside() {
    let x = noise(500);
    let mut p = Patch::preset(6);
    p.nodes[2].on = false;
    assert_eq!(effect(&p, &x), x);
    p.nodes[0].on = false;
    assert_eq!(peak(&effect(&p, &x)), 0.);
    let mut p = sine();
    p.nodes[1].on = false;
    assert_eq!(peak(&play(&p, 5000, &[(0, 60, 100)])), 0.);
}

#[test]
fn modulation_follows_notes_and_the_timeline() {
    // Velocity reaches the output through a cable at half strength.
    let p = patch(
        &[(Kind::Note, &[]), (Kind::Output, &[])],
        &[(0, 2, 1, 0, 0.5)],
    );
    let y = play(&p, 100, &[(0, 60, 127)]);
    near(y[100], 0.5, 1e-6);
    // Held randomness differs between notes and stays put within one.
    let p = patch(
        &[(Kind::Noise, &[]), (Kind::Hold, &[]), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.)],
    );
    let y = play(&p, 1000, &[(0, 60, 1), (500, 60, 0), (500, 60, 1)]);
    assert!(y[20] == y[900] && y[20] != y[1100]);
    // One square cycle per beat, wherever playback starts.
    let set = [(0, 3.), (1, 1.), (3, 1.)];
    let p = patch(
        &[(Kind::Lfo, &set), (Kind::Output, &[])],
        &[(0, 0, 1, 0, 1.)],
    );
    let mut e = Engine::new(&p, 120).unwrap();
    let mut y = [0.; 4];
    e.process(&mut y, &[], 24000 * 7 + 100);
    assert_eq!(y, [1.; 4]);
    e.process(&mut y, &[], 24000 * 3 + 12100);
    assert_eq!(y, [-1.; 4]);
    assert_eq!(p.voiced(), [false, false]);
}

#[test]
fn loops_need_a_delay() {
    let wire = |from, to, input| Cable {
        from,
        output: 0,
        to,
        input,
        amount: 1.,
    };
    let mut p = patch(
        &[
            (Kind::Input, &[]),
            (Kind::Mixer, &[]),
            (Kind::Amp, &[]),
            (Kind::Output, &[]),
        ],
        &[(0, 0, 1, 0, 1.), (1, 0, 2, 0, 1.), (2, 0, 3, 0, 1.)],
    );
    let before = p.clone();
    assert!(p.connect(wire(2, 1, 1)).is_err());
    assert!(p.connect(wire(1, 1, 1)).is_err());
    assert_eq!(p, before);
    // The same loop through a delay echoes one frame later each time.
    let mut d = Node::new(Kind::Delay);
    d.params = vec![0., 1., 1., 0., 0., 1.];
    let i = p.add(d).unwrap();
    let id = p.nodes[i].id;
    p.connect(wire(2, id, 0)).unwrap();
    p.connect(Cable {
        amount: 0.5,
        ..wire(id, 1, 1)
    })
    .unwrap();
    let mut x = vec![0.; 1000];
    x[..2].fill(1.);
    let y = effect(&p, &x);
    assert_eq!((y[0], y[98], y[196]), (1., 0.5, 0.25));
    // Any gain around the loop stays bounded.
    p.cables.last_mut().unwrap().amount = 8.;
    assert!(peak(&effect(&p, &noise(48000))) <= RAIL);
}

#[test]
fn extreme_patches_stay_finite() {
    for &kind in Kind::ALL {
        for high in [false, true] {
            let info = kind.info();
            let mut n = Node::new(kind);
            for (v, s) in n.params.iter_mut().zip(info.params) {
                *v = if high { s.max } else { s.min };
            }
            let mut p = patch(
                &[
                    (Kind::Input, &[]),
                    (Kind::Noise, &[(0, 1.)]),
                    (Kind::Output, &[]),
                ],
                &[(0, 0, 2, 0, 0.)],
            );
            let i = p.add(n).unwrap();
            let id = p.nodes[i].id;
            let ends = (0..info.ins.len()).map(|k| (k as u16 % 2, 0, id, k as u8));
            let ends = ends.chain((0..info.outs.len()).map(|k| (id, k as u8, 2, 0)));
            for (from, output, to, input) in ends {
                p.connect(Cable {
                    from,
                    output,
                    to,
                    input,
                    amount: if high { 8. } else { -8. },
                })
                .unwrap();
            }
            let mut x = noise(6000);
            x[1000] = f32::MAX;
            x[1001] = f32::NAN;
            x[1002] = f32::NEG_INFINITY;
            let mut e = Engine::new(&p, if high { 300 } else { 30 }).unwrap();
            run(&mut e, &mut x, &[(0, 0, 127), (99, 127, 255)], 256);
            assert!(x.iter().all(|v| v.is_finite() && v.abs() <= RAIL));
        }
    }
    // Loop wraps, distant frames and odd buffers are accepted.
    let mut e = Engine::new(&Patch::preset(3), 97).unwrap();
    for frame in [1000, 0, u64::MAX / 4, u64::MAX] {
        let mut b = [0.25; 513];
        e.process(&mut b, &[(0, 60, 100)], frame);
        assert!(b.iter().all(|v| v.is_finite()) && b[512] == 0.25);
    }
}

#[test]
fn invalid_patches_are_rejected() {
    let good = Patch::preset(3);
    let bad = |edit: &dyn Fn(&mut Patch)| {
        let mut p = good.clone();
        edit(&mut p);
        assert!(!p.valid());
        assert!(Engine::new(&p, 120).is_err() && p.to_json().is_err());
    };
    bad(&|p| p.voices = 0);
    bad(&|p| p.voices = MAX_VOICES + 1);
    bad(&|p| p.glide_ms = f32::NAN);
    bad(&|p| p.nodes[1].id = 0);
    bad(&|p| p.nodes[1].params[4] = f32::NAN);
    bad(&|p| p.nodes[1].params[4] = 2.);
    bad(&|p| p.nodes[1].params[0] = 0.5);
    bad(&|p| p.nodes[1].params.clear());
    bad(&|p| p.cables[0].from = 99);
    bad(&|p| p.cables[0].to = 99);
    bad(&|p| p.cables[0].output = 1);
    bad(&|p| p.cables[0].input = 9);
    bad(&|p| p.cables[0].amount = f32::INFINITY);
    bad(&|p| p.cables.push(p.cables[0]));
    bad(&|p| {
        p.nodes.extend((100..100 + MAX_NODES as u16).map(|id| Node {
            id,
            ..Node::new(Kind::Amp)
        }))
    });
    // Twelve of these would take more than the memory a patch may have.
    bad(&|p| {
        p.nodes.extend((100..112).map(|id| Node {
            id,
            ..Node::new(Kind::LongDelay)
        }))
    });
    bad(&|p| p.oversample = 3);
    bad(&|p| p.stack = 0);
    bad(&|p| (p.voices, p.stack) = (32, 3));
    bad(&|p| p.detune = -1.);
    bad(&|p| p.spread = f32::NAN);
    bad(&|p| p.nodes[1].at = Some([0, i16::MAX]));
    bad(&|p| p.nodes[1].name = "x".repeat(MAX_NAME + 1));
    bad(&|p| p.nodes[1].name = "a\nb".into());
    bad(&|p| p.nodes[1].sample = Sample::new(&[0.5; 8], 48000).ok());
    assert!(Engine::new(&good, 0).is_err());
    let mut p = Patch::default();
    for _ in 0..MAX_NODES {
        p.add(Node::new(Kind::Amp)).unwrap();
    }
    assert!(p.valid() && p.add(Node::new(Kind::Amp)).is_err());
}

#[test]
fn editing_keeps_cables_consistent() {
    let mut p = Patch::preset(0);
    assert_eq!(
        p.voiced(),
        [true, true, true, true, true, true, true, true, false]
    );
    // An amplifier has no resonance input but keeps audio and gain.
    let into = |p: &Patch, id| p.cables.iter().filter(|c| c.to == id).count();
    assert_eq!(into(&p, 2), 4);
    p.retype(2, Kind::Amp);
    assert_eq!((into(&p, 2), p.valid()), (4, true));
    p.retype(2, Kind::Noise);
    assert_eq!((into(&p, 2), p.valid()), (2, true));
    assert_eq!(p.remove(3).unwrap().id, 3);
    assert!(p.valid() && p.cables.iter().all(|c| c.from != 3 && c.to != 3));
    assert!(p.remove(50).is_none());
    // A freed address stays free, as an automation curve may name it.
    let i = p.add(Node::new(Kind::Lfo)).unwrap();
    assert_eq!(p.nodes[i].id, 9);
    assert_eq!(p.tidy(), 1);
    assert!(p.valid() && p.index_of(3).is_none());
}

#[test]
fn patches_survive_json_exactly() {
    for i in 0..=PRESETS.len() {
        let mut p = Patch::preset(i);
        p.glide_ms = 0.1 + 0.2;
        let back = Patch::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(p, back);
    }
    assert_eq!(Patch::from_json(b"{}").unwrap(), Patch::default());
    assert!(Patch::from_json(br#"{"path":"/etc/passwd"}"#).is_err());
    assert!(Patch::from_json(br#"{"voices":0}"#).is_err());
    assert!(Patch::from_json(&vec![b' '; MAX_FILE + 1]).is_err());
}

#[test]
fn descriptions_fit_the_engine_and_panel() {
    for &kind in Kind::ALL {
        let info = kind.info();
        assert!(info.ins.len() <= MAX_INS && info.outs.len() <= MAX_OUTS);
        assert!(info.params.len() <= MAX_PARAMS && info.name.len() <= 12);
        for port in info.ins.iter().chain(info.outs) {
            assert!(port.name.len() <= 12, "{}", port.name);
        }
        for s in info.params {
            assert!(s.name.len() <= 12 && s.accepts(s.default));
            for i in 0..=20 {
                let v = s.value(i as f32 / 20.);
                assert!(s.accepts(v) && s.show(v).chars().count() <= 12);
                if !s.whole() {
                    near(s.norm(v), i as f32 / 20., 1e-4);
                }
            }
        }
    }
}
