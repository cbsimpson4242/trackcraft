// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements of every way a zone of the sampler can play.
use super::{
    motion::{Pool, View},
    voices::still,
    *,
};
use std::f64::consts::TAU;

type Audio = Vec<[f32; 2]>;
fn event(at: u64, id: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id,
    }
}
fn on(at: u64, id: u64, key: u8, velocity: u8) -> Event {
    let act = Act::On {
        key,
        velocity,
        time: at,
        curves: still(),
        carry: Default::default(),
    };
    event(at, id, act)
}
fn off(at: u64, id: u64) -> Event {
    event(at, id, Act::Off)
}
fn program(p: &Patch, waves: &[Vec<f32>]) -> Program {
    let waves = waves.iter().map(|w| Wave::Memory(w.clone().into()));
    Program::new(p, waves.collect(), 7, 120).unwrap()
}
fn live(p: Program, events: &[Event], frames: usize, block: usize) -> Audio {
    let mut host = Host::new(p);
    let mut out = vec![[0f32; 2]; frames];
    let mut next = events.iter().peekable();
    let mut at = 0;
    while at < frames {
        while let Some(e) = next.next_if(|e| e.at <= at as u64) {
            host.event(e);
        }
        let to = next.peek().map_or(frames, |e| e.at as usize);
        let end = (at + block).min(to).min(frames);
        host.render(&mut out[at..end], None);
        at = end;
    }
    out
}
fn play(p: &Patch, wave: &[f32], events: &[Event], frames: usize) -> Audio {
    live(program(p, &[wave.to_vec()]), events, frames, 256)
}
/// A sampler that does nothing to its samples.
fn plain() -> Patch {
    Patch::new(Kind::Sampler).with(&[("amp_env.velocity", 0.)])
}
fn zone(frames: u64, root: u8, way: Way) -> Zone {
    Zone {
        way,
        ..Zone::new("x".into(), 0, frames, root)
    }
}
fn sine(hertz: f64, frames: usize) -> Vec<f32> {
    let at = |i: usize| (TAU * hertz * i as f64 / RATE as f64).sin() as f32 * 0.5;
    (0..frames).flat_map(|i| [at(i); 2]).collect()
}
fn noise(frames: usize) -> Vec<f32> {
    let mut n = dsp::Noise::new(4);
    (0..frames * 2).map(|_| n.white() * 0.4).collect()
}
fn peak(x: &[[f32; 2]]) -> f32 {
    x.iter().flatten().fold(0., |p, v| p.max(v.abs()))
}
fn rms(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|v| (*v as f64).powi(2)).sum();
    (sum / (x.len().max(1) * 2) as f64).sqrt()
}
fn tone(x: &[[f32; 2]], hertz: f64) -> (f64, f64) {
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0., 0., 0.);
    for (i, y) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
        let y = y[0] as f64 * w;
        (re, im, all) = (re + y * c, im - y * s, all + w);
    }
    (2. * re.hypot(im) / all, im.atan2(re))
}
/// Cents between `hertz` and the partial close to it.
fn detuning(x: &[[f32; 2]], hertz: f64) -> f64 {
    let hop = 1_200;
    let size = x.len() - hop;
    let (a, b) = (tone(&x[..size], hertz).1, tone(&x[hop..], hertz).1);
    let turn = TAU * hertz * hop as f64 / RATE as f64;
    let off = (b - a - turn).rem_euclid(TAU);
    let off = if off > TAU / 2. { off - TAU } else { off };
    1200. * ((hertz + off / TAU * RATE as f64 / hop as f64) / hertz).log2()
}
fn hertz(key: f64) -> f64 {
    440. * ((key - 69.) / 12.).exp2()
}

#[test]
fn a_zone_plays_backwards_and_back_and_forth_to_the_frame() {
    let source = noise(12_000);
    let from = |x: &Audio, i: usize| x[i];
    let at = |i: usize| [source[i * 2], source[i * 2 + 1]];
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < 1e-5;
    let mut p = plain();
    let mut z = zone(12_000, 60, Way::Repitch);
    (z.start, z.end, z.turned) = (1_000, 11_000, true);
    p.zones = vec![z.clone()];
    let x = play(&p, &source, &[on(0, 1, 60, 90)], 12_000);
    for i in 100..9_900 {
        assert!(near(from(&x, i), at(10_999 - i)), "backwards at {i}");
    }
    assert_eq!(peak(&x[10_100..]), 0.);
    // Back and forth, the frame at each end is heard twice.
    (z.turned, z.bounce, z.repeat) = (false, true, Some((3_000, 7_000)));
    p.zones = vec![z.clone()];
    let x = play(&p, &source, &[on(0, 1, 60, 90)], 40_000);
    for (i, want) in [(100, 1_100), (5_999, 6_999), (6_000, 6_999), (6_500, 6_499)] {
        assert!(near(from(&x, i), at(want)), "{i}");
    }
    for i in 6_000..38_000 {
        let m = (i + 1_000 - 3_000) % 8_000;
        let want = if m < 4_000 { 3_000 + m } else { 10_999 - m };
        assert!(near(from(&x, i), at(want)), "back and forth at {i}");
    }
    // A loop that ends with the key goes on to the end of the zone.
    let q = plain().with(&[("amp_env.release", 20_000.)]);
    (z.bounce, z.leave) = (false, true);
    let mut q = q;
    q.zones = vec![z.clone()];
    let x = play(&q, &source, &[on(0, 1, 60, 90), off(20_000, 1)], 60_000);
    // At 20000 it is at 3000 + 18000 % 4000, and then plays on to 11000.
    let gain = |i: usize| x[i][0] / source[(i - 20_000 + 5_000) * 2];
    let ratio = gain(20_100);
    assert!((0.8..1.).contains(&ratio), "{ratio}");
    for i in 20_100..25_900 {
        if source[(i - 15_000) * 2].abs() > 0.05 {
            assert!((gain(i) / ratio - 1.).abs() < 0.25, "{i}");
        }
    }
    assert_eq!(peak(&x[26_100..]), 0.);
    // The same loop written backwards and turned round is the same sound.
    let mut turned: Vec<f32> = vec![];
    for f in source.chunks_exact(2).rev() {
        turned.extend(f);
    }
    let mut a = zone(12_000, 60, Way::Repitch);
    (a.repeat, a.fade) = (Some((4_000, 9_000)), 1_500);
    let mut b = zone(12_000, 60, Way::Repitch);
    (b.repeat, b.fade, b.turned) = (Some((3_000, 8_000)), 1_500, true);
    for key in [55, 60, 71] {
        p.zones = vec![a.clone()];
        let x = play(&p, &source, &[on(0, 1, key, 90)], 60_000);
        p.zones = vec![b.clone()];
        let y = play(&p, &turned, &[on(0, 1, key, 90)], 60_000);
        for (i, (a, b)) in x.iter().zip(&y).enumerate() {
            let off = (a[0] - b[0]).abs();
            // The plain way reads a few frames ahead of the loop as they are.
            assert!(off < 1e-3, "key {key} at {i}: {off}");
        }
    }
}

#[test]
fn a_view_writes_loops_out() {
    let mut z = zone(100, 60, Way::Texture);
    (z.repeat, z.fade) = (Some((40, 80)), 10);
    let source: Vec<f32> = (0..100).flat_map(|i| [i as f32; 2]).collect();
    let at = |z: &Zone, v: i64| View::of(z).frame(&source, v)[0];
    for (v, want) in [(0, 0.), (69, 69.), (80, 40.), (109, 69.), (120, 40.)] {
        assert_eq!(at(&z, v), want, "{v}");
    }
    // Half way through the fade it is half of both ends.
    assert_eq!(at(&z, 75), 0.5 * 75. + 0.5 * 35.);
    assert_eq!(at(&z, 115), at(&z, 75));
    assert_eq!(at(&z, -1), 0.);
    z.bounce = true;
    for (v, want) in [(79, 79.), (80, 79.), (119, 40.), (120, 40.), (121, 41.)] {
        assert_eq!(at(&z, v), want, "{v}");
    }
    (z.bounce, z.turned) = (false, true);
    for (v, want) in [(0, 99.), (19, 80.), (49, 50.), (60, 79.)] {
        assert_eq!(at(&z, v), want, "{v}");
    }
}

#[test]
fn a_cycle_keeps_its_pitch_wherever_the_playhead_goes() {
    // Two waves, one after the other: a fundamental, then its third harmonic
    // with it.
    let len = 96_000;
    let mut source = sine(hertz(57.), len);
    for i in len / 2..len {
        let more = (TAU * hertz(57.) * 3. * i as f64 / RATE as f64).sin() as f32 * 0.25;
        source[i * 2] += more;
        source[i * 2 + 1] += more;
    }
    let mut p = plain();
    p.zones = vec![zone(len as u64, 57, Way::Cycle)];
    for key in [45, 57, 64, 81] {
        for speed in [0., 30., 100., -100.] {
            let mut p = p.clone().with(&[("motion.speed", speed)]);
            p.set("motion.position", if speed == 0. { 25. } else { 0. });
            let x = play(&p, &source, &[on(0, 1, key, 90)], 40_000);
            let off = detuning(&x[4_000..36_000], hertz(key as f64));
            assert!(off.abs() < 0.6, "key {key} at {speed}%: {off} cents");
            assert!(rms(&x[4_000..36_000]) > 0.2);
        }
    }
    // It goes on for as long as the key is down, though the zone has ended.
    let x = play(&p, &source, &[on(0, 1, 57, 90)], 200_000);
    assert!(rms(&x[180_000..]) > 0.25);
    // Standing still it repeats one cycle. The position chooses which.
    let mut third = vec![];
    for position in [10., 90.] {
        let p = p
            .clone()
            .with(&[("motion.speed", 0.), ("motion.position", position)]);
        // 240 frames, so that cycles can be compared.
        let key = 69. + 12. * (200f64 / 440.).log2();
        let mut e = on(0, 1, 55, 90);
        if let Act::On { curves, .. } = &mut e.act {
            curves[0] = Curve::flat((key - 55.) as f32);
        }
        let x = play(&p, &source, &[e], 48_000);
        for i in 4_000..40_000 {
            assert!((x[i][0] - x[i + 240][0]).abs() < 2e-3, "{position}% at {i}");
        }
        third.push(tone(&x[4_000..40_000], 600.).0 / tone(&x[4_000..40_000], 200.).0);
    }
    assert!(
        third[0] < 0.01 && (third[1] - 0.5).abs() < 0.02,
        "{third:?}"
    );
    // Twice as long a cycle is still in tune, and formants move without it.
    for (id, value) in [("cycle.length", 2.), ("cycle.formant", 7.)] {
        let p = p.clone().with(&[(id, value), ("motion.speed", 0.)]);
        let x = play(&p, &source, &[on(0, 1, 60, 90)], 40_000);
        let off = detuning(&x[4_000..36_000], hertz(60.));
        assert!(off.abs() < 1., "{id}: {off} cents");
    }
}

#[test]
fn a_texture_sets_speed_and_pitch_apart_and_can_stand_still() {
    // A tone that rises through an octave half way.
    let len = 96_000;
    let mut source = sine(440., len);
    let up = sine(880., len);
    source[len..].copy_from_slice(&up[len..]);
    let still = [
        ("spray.position", 1.5),
        ("grains.scatter", 50.),
        ("grains.size", 100.),
        ("spray.spread", 0.),
        ("grains.density", 40.),
    ];
    let mut p = plain().with(&still);
    p.zones = vec![zone(len as u64, 69, Way::Texture)];
    let loud = |x: &[[f32; 2]], f: f64| tone(x, f).0;
    for (speed, change) in [(50., 96_000), (100., 48_000), (200., 24_000)] {
        for (key, times) in [(69, 1.), (81, 2.), (57, 0.5)] {
            let p = p.clone().with(&[("motion.speed", speed)]);
            let x = play(&p, &source, &[on(0, 1, key, 90)], 230_000);
            let before = &x[change - 20_000..change - 11_000];
            let after = &x[change + 6_000..change + 14_000];
            let (low, high) = (440. * times, 880. * times);
            let what = format!("{speed}% on key {key}");
            let levels = [low, high].map(|f| [loud(before, f), loud(after, f)]);
            let [[a, b], [c, d]] = levels;
            assert!(a > 0.02 && d > 0.02, "{what}: {levels:?}");
            assert!(c < a / 5. && b < d / 5., "{what}: {levels:?}");
            // After the end of the zone there is nothing left to scatter.
            let end = change * 2 + 10_000;
            assert_eq!(peak(&x[end..]), 0., "{what}");
        }
    }
    // At no speed it stays where it is, for as long as the key is down.
    for position in [20., 80.] {
        let p = p
            .clone()
            .with(&[("motion.speed", 0.), ("motion.position", position)]);
        let x = play(&p, &source, &[on(0, 1, 69, 90)], 480_000);
        let (own, other) = if position < 50. {
            (440., 880.)
        } else {
            (880., 440.)
        };
        for part in [&x[4_000..24_000], &x[440_000..470_000]] {
            let levels = (loud(part, own), loud(part, other));
            assert!(rms(part) > 0.05, "{}", rms(part));
            assert!(levels.0 > levels.1 * 30., "{levels:?}");
        }
    }
    // Chance scatters pitch and place, and draws the same every time.
    let loose = p.clone().with(&[
        ("spray.position", 400.),
        ("spray.pitch", 5.),
        ("spray.spread", 100.),
        ("grains.scatter", 100.),
        ("grains.direction", 2.),
    ]);
    let hit = |p: &Patch, id: u64| play(p, &source, &[on(0, id, 69, 90)], 48_000);
    let x = hit(&loose, 1);
    assert!(x == hit(&loose, 1) && x != hit(&loose, 2));
    assert!(x.iter().any(|y| (y[0] - y[1]).abs() > 0.05));
    let strict = hit(&p, 1);
    assert!(strict.iter().all(|y| y[0] == y[1]));
    assert!(tone(&strict[4_000..40_000], 440.).0 > 3. * tone(&x[4_000..40_000], 440.).0);
    // Every window and direction gives about the same level.
    for window in 0..4 {
        for direction in 0..3 {
            let p = p.clone().with(&[
                ("grains.window", window as f32),
                ("grains.direction", direction as f32),
            ]);
            let level = rms(&hit(&p, 1)[4_000..40_000]);
            assert!(
                (0.05..0.6).contains(&level),
                "{window} {direction}: {level}"
            );
        }
    }
}

/// Clicks with a tail, `apart` frames from each other.
fn beats(count: usize, apart: usize) -> Vec<f32> {
    let mut out = vec![0f32; count * apart * 2];
    let mut n = dsp::Noise::new(9);
    for b in 0..count {
        for i in 0..apart.min(6_000) {
            let y = n.white() * (-(i as f32) / 900.).exp() * 0.6;
            let at = (b * apart + i) * 2;
            (out[at], out[at + 1]) = (y, y);
        }
    }
    out
}

#[test]
fn fragments_move_attacks_and_leave_them_as_they_are() {
    let apart = 12_000;
    let source = beats(8, apart);
    let len = (8 * apart) as u64;
    let mut z = zone(len, 60, Way::Fragments);
    z.marks = (1..8).map(|i| i * apart as u64).collect();
    let mut p = plain();
    p.zones = vec![z.clone()];
    // At its own speed nothing is changed.
    let x = play(&p, &source, &[on(0, 1, 60, 90)], len as usize);
    for i in 100..len as usize - 200 {
        assert!((x[i][0] - source[i * 2]).abs() < 1e-3, "{i}");
    }
    for speed in [50f64, 80., 125., 200.] {
        let p = p.clone().with(&[("motion.speed", speed as f32)]);
        for key in [60, 67] {
            let total = (len as f64 * 100. / speed) as usize;
            let x = play(&p, &source, &[on(0, 1, key, 90)], total + 9_600);
            let ratio = ((key as f64 - 60.) / 12.).exp2();
            for b in 1..8 {
                let at = (b * apart) as f64 * 100. / speed;
                // Quiet before the attack, and the attack as it was recorded,
                // but for the frames over which it takes over.
                let i = at.ceil() as usize;
                if speed <= 100. {
                    assert!(rms(&x[i - 400..i - 60]) < 0.02, "{speed}% {b}");
                }
                assert!(rms(&x[i..i + 400]) > 0.1, "{speed}% {b}");
                if key == 60 {
                    let shift = i as f64 - at;
                    if shift < 1e-6 {
                        for k in 60..800 {
                            let want = source[(b * apart + k) * 2];
                            assert!((x[i + k][0] - want).abs() < 5e-3, "{speed}% {b} {k}");
                        }
                    }
                }
                let _ = ratio;
            }
            assert_eq!(peak(&x[total + 200..]), 0., "{speed}%");
        }
    }
    // With a length in beats it keeps up with the song: 8 beats at 120.
    z.beats = 8.;
    p.zones = vec![z];
    let p = p.with(&[("motion.tempo", 1.)]);
    let x = play(&p, &source, &[on(0, 1, 60, 90)], 200_000);
    for b in 1..8 {
        let i = b * 24_000;
        assert!(
            rms(&x[i - 400..i - 60]) < 0.02 && rms(&x[i..i + 400]) > 0.1,
            "{b}"
        );
    }
    // What fills the gaps: nothing, or the second half of each fragment.
    let long = noise(48_000);
    let mut z = zone(48_000, 60, Way::Fragments);
    z.marks = vec![12_000, 24_000, 36_000];
    let mut p = plain().with(&[("motion.speed", 25.)]);
    p.zones = vec![z];
    let gap = |tail: f32| {
        let p = p.clone().with(&[("fragments.tail", tail)]);
        rms(&play(&p, &long, &[on(0, 1, 60, 90)], 48_000)[20_000..46_000])
    };
    assert_eq!(gap(0.), 0.);
    assert!(gap(1.) > 0.15 && gap(2.) > 0.15);
    // A gate ends them early.
    let p = p.with(&[("fragments.tail", 1.), ("fragments.hold", 25.)]);
    let x = play(&p, &long, &[on(0, 1, 60, 90)], 48_000);
    assert!(rms(&x[2_000..11_000]) > 0.15 && peak(&x[12_100..47_900]) == 0.);
}

#[test]
fn a_spectrum_changes_time_pitch_and_resonance_by_themselves() {
    // At its own speed and pitch it is the recording.
    let source = noise(60_000);
    let mut p = plain();
    p.zones = vec![zone(60_000, 60, Way::Spectral)];
    for window in 0..3 {
        let p = p.clone().with(&[("spectral.window", window as f32)]);
        let x = play(&p, &source, &[on(0, 1, 60, 90)], 58_000);
        for i in 40..50_000 {
            assert!(
                (x[i][0] - source[i * 2]).abs() < 2e-3,
                "window {window} at {i}: {} {}",
                x[i][0],
                source[i * 2]
            );
        }
    }
    // A tone that rises through an octave half way, at any speed and pitch.
    let len = 96_000;
    let mut source = sine(440., len);
    let up = sine(880., len);
    source[len..].copy_from_slice(&up[len..]);
    p.zones = vec![zone(len as u64, 69, Way::Spectral)];
    for (speed, change) in [(50., 96_000), (100., 48_000), (200., 24_000)] {
        for (key, times) in [(69, 1.), (74, (5f64 / 12.).exp2()), (81, 2.), (57, 0.5)] {
            let p = p
                .clone()
                .with(&[("motion.speed", speed), ("spectral.follow", 100.)]);
            let x = play(&p, &source, &[on(0, 1, key, 90)], 200_000);
            let before = &x[change - 16_000..change - 4_000];
            let after = &x[change + 4_000..change + 16_000];
            let what = format!("{speed}% on key {key}");
            let off = detuning(before, 440. * times);
            assert!(off.abs() < 1., "{what}: {off} cents");
            let level = tone(before, 440. * times).0;
            assert!((level / 0.5 - 1.).abs() < 0.06, "{what}: {level}");
            let off = detuning(after, 880. * times);
            assert!(off.abs() < 1., "{what}: {off} cents");
            assert!(peak(&x[change * 2 + 8_000..]) < 1e-3, "{what}");
        }
    }
    // Standing still, the partial goes on in tune.
    let q = p
        .clone()
        .with(&[("motion.speed", 0.), ("motion.position", 25.)]);
    let x = play(&q, &source, &[on(0, 1, 69, 90)], 300_000);
    let late = &x[250_000..290_000];
    assert!(detuning(late, 440.).abs() < 0.5 && tone(late, 440.).0 > 0.4);
    // A pulse train through a resonance at 1 kHz.
    let mut voice = vec![0f32; 96_000 * 2];
    let (mut a, mut b) = (0f64, 0f64);
    for i in 0..96_000 {
        let push = f64::from(u8::from(i % 320 == 0));
        let r = 0.985f64;
        let y = push + 2. * r * (TAU * 1_000. / 48_000.).cos() * a - r * r * b;
        (b, a) = (a, y);
        (voice[i * 2], voice[i * 2 + 1]) = (y as f32 * 0.1, y as f32 * 0.1);
    }
    let root = 69. + 12. * (150f64 / 440.).log2();
    let mut z = zone(96_000, root.round() as u8, Way::Spectral);
    z.cents = ((root.round() - root) * 100.).round() as i16;
    p.zones = vec![z.clone()];
    // The loudest partial, and how loud those around it are.
    let centre = |p: &Patch, key: u8| {
        let x = play(p, &voice, &[on(0, 1, key, 90)], 90_000);
        let x = &x[20_000..80_000];
        let f = hertz(key as f64);
        let all: Vec<(f64, f64)> = (1..24)
            .map(|k| (f * k as f64, tone(x, f * k as f64).0))
            .collect();
        let sum: f64 = all.iter().map(|a| a.1.powi(2)).sum();
        (all.iter().map(|a| a.0.ln() * a.1.powi(2)).sum::<f64>() / sum).exp()
    };
    let own = z.root;
    let rest = centre(&p, own);
    assert!((800. ..1_100.).contains(&rest), "{rest}");
    // Resonances stay while the key moves, unless they are told to follow.
    let kept = centre(&p, own + 7) / rest;
    assert!((kept - 1.).abs() < 0.12, "{kept}");
    let moved = centre(&p.clone().with(&[("spectral.follow", 100.)]), own + 7) / rest;
    assert!((moved / (7f64 / 12.).exp2() - 1.).abs() < 0.12, "{moved}");
    // Or they move while the key stays.
    for shift in [-7., 7.] {
        let p = p.clone().with(&[("spectral.formant", shift)]);
        let moved = centre(&p, own) / rest;
        let want = (shift as f64 / 12.).exp2();
        assert!((moved / want - 1.).abs() < 0.15, "{shift}: {moved}");
    }
}

#[test]
fn a_spectrum_keeps_attacks_when_it_stretches() {
    let apart = 24_000;
    let source = beats(4, apart);
    let mut z = zone(4 * apart as u64, 60, Way::Spectral);
    z.marks = (1..4).map(|i| i * apart as u64).collect();
    let mut p = plain().with(&[("motion.speed", 50.)]);
    p.zones = vec![z];
    let sharp = |p: &Patch| {
        let x = play(p, &source, &[on(0, 1, 60, 90)], 190_000);
        let share = |b: usize| {
            let at = b * apart * 2;
            let (before, after) = (rms(&x[at - 960..at - 48]), rms(&x[at..at + 480]));
            after / before.max(1e-9)
        };
        share(1).min(share(2)).min(share(3))
    };
    let (kept, not) = (
        sharp(&p),
        sharp(&p.clone().with(&[("spectral.attacks", 0.)])),
    );
    assert!(kept > 20. && kept > 5. * not, "{kept} {not}");
}

#[test]
fn zones_fade_into_each_other_and_take_their_chance() {
    let frames = 9_600;
    let flat = |x: f32| vec![x; frames * 2];
    let waves = [flat(0.3), flat(0.3)];
    let mut a = zone(frames as u64, 60, Way::Repitch);
    let mut b = zone(frames as u64, 60, Way::Repitch);
    b.sample = 1;
    (a.high, a.fades[1]) = (66, 6);
    (b.low, b.fades[0]) = (61, 6);
    // The parts of two zones add up to the power of one, on every key.
    for key in 0..128u8 {
        let power = |z: &Zone| {
            if z.holds(key, 90) {
                z.blend(key, 90)
            } else {
                0.
            }
        };
        let sum = power(&a).powi(2) + power(&b).powi(2);
        assert!((sum - 1.).abs() < 1e-5, "key {key}: {sum}");
    }
    let (mut soft, mut loud) = (a.clone(), a.clone());
    (soft.high, soft.fades, soft.loud) = (127, [0, 0, 0, 20], 80);
    (loud.high, loud.fades, loud.soft) = (127, [0, 0, 20, 0], 61);
    for v in 1..128u8 {
        let power = |z: &Zone| if z.holds(60, v) { z.blend(60, v) } else { 0. };
        let sum = power(&soft).powi(2) + power(&loud).powi(2);
        assert!((sum - 1.).abs() < 1e-5, "velocity {v}: {sum}");
    }
    // It is heard as it is worked out.
    let mut p = plain();
    p.zones = vec![a.clone()];
    let level = |p: &Patch, key: u8| {
        let events = [on(0, 1, key, 90)];
        live(program(p, &waves), &events, 3_000, 64)[2_000][0]
    };
    assert!((level(&p, 63) / 0.3 - a.blend(63, 90)).abs() < 1e-3);
    // Three zones with a third of the chance each: one of them plays, and in
    // the long run all of them do.
    p.zones = (0..3)
        .map(|i| {
            let mut z = zone(frames as u64, 60, Way::Repitch);
            z.chance = Some((i as f32 / 3., (i + 1) as f32 / 3.));
            z.gain = -6. * i as f32;
            z
        })
        .collect();
    let mut seen = [0; 3];
    for id in 0..300 {
        let x = live(program(&p, &waves), &[on(0, id, 60, 90)], 1_000, 64)[900][0];
        let which = (0..3).find(|i| (x / 0.3 - 10f32.powf(-0.3 * *i as f32)).abs() < 1e-3);
        seen[which.expect("one of them")] += 1;
    }
    assert!(seen.iter().all(|n| (70..130).contains(n)), "{seen:?}");
}

#[test]
fn zones_choke_and_start_when_keys_come_up() {
    let frames = 48_000;
    let waves: Vec<Vec<f32>> = [0.1, 0.2, 0.4].map(|x| vec![x; frames * 2]).into();
    let of = |sample: u16, key: u8| {
        let mut z = zone(frames as u64, key, Way::Repitch);
        (z.sample, z.low, z.high, z.once) = (sample, key, key, true);
        z
    };
    let level = |p: &Patch, events: &[Event], at: usize| {
        let x = live(program(p, &waves), events, at + 1, 128)[at][0];
        (x * 10.).round() as i32
    };
    // One group: each ends the other.
    let mut p = plain();
    p.zones = vec![of(0, 60), of(1, 62)];
    let events = [on(0, 1, 60, 90), on(4_800, 2, 62, 90)];
    assert_eq!(level(&p, &events, 9_600), 3);
    p.zones.iter_mut().for_each(|z| z.choke = 2);
    assert_eq!(level(&p, &events, 9_600), 2);
    // Two groups, of which only one ends the other.
    (p.zones[0].choke, p.zones[0].choked_by) = (1, 2);
    p.zones[1].choked_by = 9;
    assert_eq!(level(&p, &events, 9_600), 2);
    let back = [on(0, 1, 62, 90), on(4_800, 2, 60, 90)];
    assert_eq!(level(&p, &back, 9_600), 3);
    // A zone that waits for the key: silent until then, and then to its end.
    let mut late = of(2, 60);
    (late.late, late.once) = (true, false);
    let mut first = of(0, 60);
    first.once = false;
    p.zones = vec![first, late];
    let events = [on(0, 1, 60, 90), off(9_600, 1)];
    assert_eq!(level(&p, &events, 9_000), 1);
    assert_eq!(level(&p, &events, 9_600 + 9_600), 4);
    assert_eq!(level(&p, &events, 9_600 + 48_100), 0);
    // It does not start for keys that were cut off.
    let cut = [on(0, 1, 60, 90), event(5_000, 0, Act::Cut), off(9_600, 1)];
    assert_eq!(level(&p, &cut, 19_200), 0);
    // A sequence leaves time for it.
    assert!(program(&p, &waves).tail() >= 48_000);
}

#[test]
fn a_zone_can_bring_its_own_envelope() {
    let frames = 96_000;
    let wave = vec![0.5f32; frames * 2];
    let mut z = zone(frames as u64, 60, Way::Repitch);
    z.own = Some(Own {
        delay: 50.,
        attack: 100.,
        hold: 100.,
        decay: 200.,
        sustain: 50.,
        release: 300.,
        cutoff: None,
    });
    let mut p = plain();
    p.zones = vec![z];
    let x = play(&p, &wave, &[on(0, 1, 60, 90), off(48_000, 1)], 80_000);
    let at = |ms: usize| x[ms * 48][0] / 0.5;
    assert_eq!(peak(&x[..2_390]), 0.);
    assert!((at(100) - 0.5).abs() < 0.03 && (at(200) - 1.).abs() < 1e-3);
    assert!((at(245) - 1.).abs() < 1e-3 && (at(600) - 0.5).abs() < 0.01);
    assert!(at(1_200) > 0.01 && x[48_000 + 14_500][0] == 0.);
    // The sampler's own envelope can hold, too.
    let mut p = plain().with(&[
        ("more.hold", 200.),
        ("amp_env.decay", 100.),
        ("amp_env.sustain", 0.),
    ]);
    p.zones = vec![zone(frames as u64, 60, Way::Repitch)];
    let x = play(&p, &wave, &[on(0, 1, 60, 90)], 48_000);
    assert!((x[9_500][0] - 0.5).abs() < 1e-3 && x[15_000][0] == 0.);
    // And its pitch envelope starts away from the key.
    let p = p.with(&[("pitch_env.depth", 12.), ("pitch_env.decay", 5.)]);
    assert!(program(&p, &[wave]).tail() > 0);
}

fn busy() -> Vec<Event> {
    let mut out = vec![];
    for i in 0..40u64 {
        let mut e = on(
            i * 1_511,
            i,
            40 + (i * 7 % 36) as u8,
            30 + (i * 37 % 97) as u8,
        );
        if let Act::On { curves, .. } = &mut e.act {
            curves[0].to = (i % 3) as f32;
            curves[0].frames = 3_000;
        }
        out.push(e);
        out.push(off(i * 1_511 + 900 + i * 153, i));
    }
    out.sort_by_key(Event::order);
    out
}
#[test]
fn every_way_sounds_the_same_in_any_blocks_and_on_any_thread() -> Result<()> {
    let mut source = beats(6, 8_000);
    for (i, x) in sine(220., 48_000).into_iter().enumerate() {
        source[i] += x * 0.5;
    }
    for way in Way::ALL {
        for (turned, bounce, repeat, speed) in [
            (false, false, None, 60.),
            (false, true, Some((9_000, 40_000)), 140.),
            (true, false, Some((9_000, 40_000)), -70.),
        ] {
            let mut z = zone(48_000, 57, way);
            (z.turned, z.bounce, z.repeat) = (turned, bounce, repeat);
            (z.fade, z.leave) = (2_000, turned);
            z.marks = (1..6).map(|i| i * 8_000).collect();
            let mut p = Patch::new(Kind::Sampler).with(&[
                ("motion.speed", speed),
                ("spray.pitch", 0.3),
                ("lfo1_to.pitch", 0.5),
                ("amp_env.release", 400.),
                ("fragments.tail", 2.),
                ("pitch_env.depth", 3.),
            ]);
            p.zones = vec![z];
            let (events, len) = (busy(), 70_000);
            let make = || program(&p, std::slice::from_ref(&source));
            let small = live(make(), &events, len, 37);
            let large = live(make(), &events, len, 1_024);
            assert!(small == large, "{way:?} {speed}: blocks");
            assert!(rms(&small) > 0.01 && peak(&small) < 6., "{way:?} {speed}");
            assert!(small.iter().flatten().all(|x| x.is_finite()));
            let p = make();
            let score = Score::new(&p, &events, len as u64);
            let mut whole = vec![];
            score.render(&p, (0, len as u64), |x| {
                whole.extend_from_slice(x);
                Ok(())
            })?;
            assert!(whole[..len - 480] == small[..len - 480], "{way:?} {speed}");
            let mut late = vec![];
            score.render(&p, (32_768, 65_536), |x| {
                late.extend_from_slice(x);
                Ok(())
            })?;
            assert!(late == whole[32_768..65_536], "{way:?} {speed}: middle");
        }
    }
    Ok(())
}

#[test]
fn every_moving_setting_of_a_playhead_is_heard() {
    let mut source = beats(6, 8_000);
    for (i, x) in sine(220., 48_000).into_iter().enumerate() {
        source[i] += x * 0.5;
    }
    for (way, groups) in [
        (Way::Cycle, &["motion", "cycle"][..]),
        (Way::Texture, &["motion", "grains", "spray"]),
        (Way::Fragments, &["motion", "fragments"]),
        (Way::Spectral, &["motion", "spectral"]),
    ] {
        let mut z = zone(48_000, 57, way);
        z.marks = (1..6).map(|i| i * 8_000).collect();
        z.beats = 3.;
        let mut p = plain().with(&[
            ("motion.speed", 40.),
            ("fragments.tail", 1.),
            ("fragments.hold", 60.),
        ]);
        p.zones = vec![z];
        let hit = |p: &Patch| play(p, &source, &[on(0, 1, 62, 90)], 48_000);
        let rest = hit(&p);
        for (id, param, value) in list(&p) {
            if !groups.contains(&id.split('.').next().unwrap()) {
                continue;
            }
            // A turn while the voice sounds is heard, and does no harm.
            let far = if value > (param.min + param.max) / 2. {
                param.min
            } else {
                param.max
            };
            let mut q = p.clone();
            q.set(&id, far);
            let x = hit(&q);
            assert!(x != rest, "{way:?} {id}: {}", rms(&rest));
            assert!(peak(&x) < 4. && x.iter().flatten().all(|v| v.is_finite()));
            let i = p.kind.layout().find(&id).unwrap();
            let mut host = Host::new(program(&p, std::slice::from_ref(&source)));
            host.event(&on(0, 1, 62, 90));
            let mut out = [[0f32; 2]; 480];
            for turn in 0..40 {
                host.program.set(i, if turn % 2 == 0 { far } else { value });
                out.fill([0.; 2]);
                host.render(&mut out, None);
                assert!(peak(&out) < 4., "{way:?} {id} {turn}: {}", peak(&out));
            }
        }
    }
}

#[test]
fn desks_are_lent_and_come_back() {
    let pool = Pool::new(3, None);
    let (a, b) = (pool.lease(), pool.lease());
    let c = b.clone();
    assert_eq!(pool.free(), 0);
    // A render that needs more makes them.
    let d = pool.lease();
    drop((a, b, c));
    assert_eq!(pool.free(), 3);
    drop(d);
    assert_eq!(pool.free(), 3);
    // Threads never get the same one.
    let all: Vec<usize> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    for _ in 0..500 {
                        let mut x = pool.lease();
                        let y = pool.lease();
                        assert!(!std::ptr::eq(&*x, &*y));
                        x.go_on();
                    }
                    1
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    assert_eq!((all.len(), pool.free()), (8, 3));
}

#[test]
fn sixteen_voices_of_every_way_are_faster_than_they_play() {
    let mut source = beats(20, 12_000);
    for (i, x) in sine(220., 240_000).into_iter().enumerate() {
        source[i] += x * 0.5;
    }
    for way in Way::ALL {
        let mut z = zone(240_000, 57, way);
        z.marks = (1..20).map(|i| i * 12_000).collect();
        let mut p = plain().with(&[("motion.speed", 70.)]);
        p.zones = vec![z];
        let events: Vec<_> = (0..16).map(|i| on(0, i, 50 + i as u8, 100)).collect();
        let mut best = 0f64;
        for _ in 0..3 {
            let p = program(&p, std::slice::from_ref(&source));
            let start = tests::busy_seconds();
            let x = live(p, &events, RATE as usize, 256);
            assert!(peak(&x).is_finite());
            best = best.max(1. / (tests::busy_seconds() - start));
        }
        println!("{way:?}: 16 voices at {best:.1} times realtime");
        if !cfg!(debug_assertions) {
            assert!(best > 1.5, "{way:?}: only {best:.1} times realtime");
        }
    }
}

#[test]
fn nothing_is_allocated_while_notes_play() {
    let source = beats(6, 8_000);
    let mut all = vec![];
    for way in Way::ALL {
        let mut z = zone(48_000, 57, way);
        z.marks = (1..6).map(|i| i * 8_000).collect();
        z.beats = 3.;
        let mut late = zone(9_000, 57, way);
        late.late = true;
        let mut p = Patch::new(Kind::Sampler).with(&[("amp_env.release", 300.)]);
        p.zones = vec![z, late];
        all.push(p);
    }
    all.push(factory(Kind::Drums).swap_remove(2));
    all.push(factory(Kind::Drum).swap_remove(0));
    for p in all {
        let mut host = Host::new(program(&p, std::slice::from_ref(&source)));
        let (events, mut out) = (busy(), [[0f32; 2]; 256]);
        let i = p.kind.layout().find("motion.speed").unwrap_or(1);
        let count = crate::audio::device_tests::allocations(|| {
            let mut next = events.iter().peekable();
            for block in 0..400u64 {
                while let Some(e) = next.next_if(|e| e.at < block * 256) {
                    host.event(e);
                }
                if block % 7 == 0 {
                    host.program.set(i, (block % 3) as f32);
                }
                host.render(&mut out, None);
            }
        });
        assert_eq!(count, 0, "{} {:?}", p.name, p.zones.first().map(|z| z.way));
        assert!(out.iter().flatten().all(|x| x.is_finite()));
    }
}
