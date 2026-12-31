// SPDX-License-Identifier: GPL-3.0-or-later
//! Measurements of every drum voice, on a pad and as an instrument.
use super::{
    percussion::{self, Hit, Strike, MODELS, NAMES},
    voices::still,
    *,
};
use crate::audio::instruments::dsp::TICK;
use std::f64::consts::TAU;

type Audio = Vec<[f32; 2]>;
fn on(at: u64, id: u64, key: u8, velocity: u8) -> Event {
    Event {
        at,
        act: Act::On {
            key,
            velocity,
            time: at,
            curves: still(),
            carry: Default::default(),
        },
        channel: 0,
        tag: 0,
        id,
    }
}
fn play(p: &Patch, events: &[Event], frames: usize, block: usize) -> Audio {
    let mut host = Host::new(Program::new(p, vec![], 7, 120).unwrap());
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
        host.program.finish(&mut out[at..end]);
        at = end;
    }
    out
}
/// Every model with its name.
fn voices() -> impl Iterator<Item = (usize, &'static str)> {
    NAMES.iter().copied().enumerate().skip(1)
}
fn pad(model: usize) -> Patch {
    let mut p = Patch::new(Kind::Drums);
    p.dress(0, model);
    p.set("pad01.velocity", 0.);
    p
}
fn alone(model: usize) -> Patch {
    let mut p = Patch::new(Kind::Drum).with(&[("out.velocity", 0.), ("hit.accent", 0.)]);
    p.dress_alone(model);
    p
}
fn peak(x: &[[f32; 2]]) -> f32 {
    x.iter().flatten().fold(0., |p, v| p.max(v.abs()))
}
fn rms(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().flatten().map(|v| (*v as f64).powi(2)).sum();
    (sum / (x.len().max(1) * 2) as f64).sqrt()
}
/// Cents between `hertz` and the partial close to it.
fn detuning(x: &[[f32; 2]], hertz: f64) -> f64 {
    let hop = (RATE as f64 / hertz / 3.).max(40.) as usize;
    let size = x.len() - hop;
    let phase = |from: usize| {
        let (mut re, mut im) = (0., 0.);
        for i in 0..size {
            let w = 0.5 - 0.5 * (TAU * i as f64 / size as f64).cos();
            let (s, c) = (TAU * hertz * i as f64 / RATE as f64).sin_cos();
            let y = x[from + i][0] as f64 * w;
            (re, im) = (re + y * c, im - y * s);
        }
        im.atan2(re)
    };
    let turn = TAU * hertz * hop as f64 / RATE as f64;
    let off = (phase(hop) - phase(0) - turn).rem_euclid(TAU);
    let off = if off > TAU / 2. { off - TAU } else { off };
    let found = hertz + off / TAU * RATE as f64 / hop as f64;
    1200. * (found / hertz).log2()
}

#[test]
fn every_drum_voice_is_one_of_its_own_and_starts_and_ends_in_silence() {
    let mut last: Vec<Audio> = vec![];
    let mut bad = vec![];
    for (model, name) in voices() {
        let x = play(&pad(model), &[on(0, 1, 36, 120)], 240_000, 256);
        println!("{name}: peak {:.2}, rms {:.3}", peak(&x), rms(&x[..4_800]));
        // The random ones differ from hit to hit.
        if !(0.6..1.3).contains(&peak(&x)) {
            bad.push((name, peak(&x)));
        }
        assert!(rms(&x[..4_800]) > 0.03, "{name}: {}", rms(&x[..4_800]));
        // It starts from nothing and rises by no more than a quarter in a step.
        assert!(peak(&x[..1]) < 1e-3, "{name}: {}", peak(&x[..1]));
        assert!(peak(&x[..4]) < 0.25, "{name}: {}", peak(&x[..4]));
        // It is over when it says so, and nothing is left behind.
        let end = Strike {
            model,
            decay: MODELS[model].decay,
            knobs: [0.; 6],
        }
        .length(Rate::FILE) as usize;
        assert_eq!(peak(&x[end..]), 0., "{name}");
        assert!(x.iter().flatten().all(|v| !v.is_subnormal()), "{name}");
        // The same hit is the same, whatever the blocks.
        let again = play(&pad(model), &[on(0, 1, 36, 120)], 240_000, 37);
        assert!(x == again, "{name}");
        assert!(last.iter().all(|l| l != &x), "{name}");
        last.push(x);
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn a_drum_voice_is_the_same_on_a_pad_and_by_itself() {
    for (model, name) in voices() {
        let on = [on(100, 1, 36, 90), on(9_000, 2, 36, 40)];
        let a = play(&pad(model), &on, 60_000, 128);
        let b = play(&alone(model), &on, 60_000, 128);
        let most = a.iter().flatten().zip(b.iter().flatten());
        let most = most.map(|(a, b)| (a - b).abs()).fold(0., f32::max);
        assert!(most < 1e-5, "{}: {most}", name);
    }
}

#[test]
fn pitched_drum_voices_are_in_tune() {
    // Name, knobs that bend it, and the partial that carries its pitch.
    let steady: &[(&str, &[(usize, f32)])] = &[
        ("Sweep kick", &[(2, 0.)]),
        ("Bridge kick", &[(0, 0.), (4, 0.)]),
        ("FM kick", &[(1, 0.), (5, 0.)]),
        ("Tone snare", &[(0, 0.)]),
        ("Bridge snare", &[(0, 0.), (4, 0.)]),
        ("Rimshot", &[(0, 0.)]),
        ("Twin cowbell", &[(3, 0.)]),
        ("Claves", &[(0, 0.)]),
        ("Low tom", &[(2, 0.)]),
        ("Mid tom", &[(2, 0.)]),
        ("High tom", &[(2, 0.)]),
        ("Low conga", &[(0, 0.), (2, 0.)]),
        ("High conga", &[(0, 0.), (2, 0.)]),
        ("Zap", &[(2, 0.), (5, 0.)]),
        ("Alloy bell", &[(2, 0.)]),
        ("Struck tube", &[(4, 0.)]),
        ("Wood block", &[(1, 0.)]),
        ("Ring rimshot", &[(0, 0.), (1, 0.), (4, 0.)]),
        ("FM rimshot", &[(0, 0.), (4, 0.)]),
        ("Struck cowbell", &[(1, 0.), (3, 0.)]),
        ("FM cowbell", &[(0, 0.)]),
        ("Bridge tom", &[(0, 0.), (1, 0.)]),
        ("FM tom", &[(0, 0.), (1, 0.)]),
        ("Fold kick", &[(1, 0.), (4, 0.), (5, 0.)]),
    ];
    for (name, knobs) in steady {
        let model = NAMES.iter().position(|n| n == name).unwrap();
        let mut p = pad(model);
        p.set("pad01.decay", 3_000.);
        for (k, x) in *knobs {
            let letter = ["a", "b", "c", "d", "e", "f"][*k];
            p.set(&format!("pad01.{letter}"), *x);
        }
        for tune in [-7., 0., 12.] {
            p.set("pad01.tune", tune);
            // Once whatever bends it at the start is over.
            let x = play(&p, &[on(0, 1, 36, 120)], 90_000, 256);
            let hertz = MODELS[model].root as f64 * (tune as f64 / 12.).exp2();
            let off = detuning(&x[55_000..80_000], hertz);
            assert!(off.abs() < 3., "{name} at {tune}: {off} cents");
        }
        // By itself it follows the keys, if asked to.
        let mut q = alone(model);
        q.set("hit.track", 100.);
        q.set("hit.decay", 3_000.);
        for (k, x) in *knobs {
            let letter = ["a", "b", "c", "d", "e", "f"][*k];
            q.set(&format!("knob.{letter}"), *x);
        }
        let x = play(&q, &[on(0, 1, 67, 120)], 90_000, 256);
        let hertz = MODELS[model].root as f64 * (7f64 / 12.).exp2();
        let off = detuning(&x[55_000..80_000], hertz);
        assert!(off.abs() < 3., "{name} on a key: {off} cents");
    }
}

#[test]
fn drum_voices_fall_as_fast_as_they_are_told() {
    for (model, name) in voices() {
        for decay in [150f32, 600., 1_500.] {
            let mut p = pad(model);
            p.set("pad01.decay", decay);
            // What delays the fall, or falls on its own, is out of the way.
            match name {
                "Sweep kick" => p.set("pad01.e", 0.),
                "Tone snare" | "Bridge snare" => p.set("pad01.c", 100.),
                "Shaker" => p.set("pad01.f", 0.),
                "Air sweep" => p.set("pad01.a", 0.),
                _ => true,
            };
            let frames = (decay * 48. * 1.1) as usize + 9_600;
            // Many hits even out what is random.
            let hits: Vec<Audio> = (0..12)
                .map(|i| play(&p, &[on(0, i, 36, 120)], frames, 256))
                .collect();
            let power = |ms: f32| {
                let at = (ms * 48.) as usize;
                let half = ((decay * 48. * 0.05) as usize).clamp(240, 1_200);
                let part = at.saturating_sub(half)..(at + half).min(frames);
                let all = hits.iter().map(|x| rms(&x[part.clone()]).powi(2));
                10. * (all.sum::<f64>() / 12.).max(1e-20).log10()
            };
            // Between a third and nine tenths of the time.
            let (from, to) = (decay * 0.35, decay * 0.9);
            let fall = (power(from) - power(to)) / (to - from) as f64;
            let whole = 60. / fall;
            let share = whole / decay as f64;
            assert!(
                (0.72..1.25).contains(&share),
                "{name} at {decay} ms takes {whole:.0} ms"
            );
        }
    }
}

#[test]
fn every_knob_of_every_drum_voice_is_heard() {
    for (model, name) in voices() {
        let p = pad(model);
        let hit = |p: &Patch| play(p, &[on(0, 1, 36, 120)], 48_000, 256);
        let rest = hit(&p);
        for (k, (knob, usual)) in MODELS[model].knobs.iter().enumerate() {
            let id = format!("pad01.{}", ["a", "b", "c", "d", "e", "f"][k]);
            let mut q = p.clone();
            q.set(&id, if *usual > 50. { 0. } else { 100. });
            let same = hit(&q) == rest;
            assert_eq!(same, *knob == "-", "{} {knob}", name);
            assert!(peak(&hit(&q)) < 2.5, "{} {knob}", name);
        }
        // Harder is louder, and an accent adds to it, but not to soft hits.
        let mut q = p.clone();
        q.set("pad01.velocity", 100.);
        let level = |p: &Patch, v: u8| rms(&play(p, &[on(0, 1, 36, v)], 9_600, 256));
        assert!(level(&q, 40) < level(&q, 120) * 0.5, "{}", name);
        let mut accented = q.clone();
        accented.set("pad01.accent", 100.);
        assert!(level(&accented, 127) > level(&q, 127) * 1.3, "{name}");
        assert_eq!(level(&accented, 80), level(&q, 80), "{name}");
    }
}

#[test]
fn hats_choke_and_pads_mute_and_solo() {
    let kit = factory(Kind::Drums).swap_remove(2);
    assert_eq!(kit.pad_name(5).unwrap(), "Closed hat");
    let tail = |events: &[Event]| rms(&play(&kit, events, 24_000, 256)[13_000..20_000]);
    let open = [on(0, 1, 36 + 7, 110)];
    let both = [open[0], on(9_600, 2, 36 + 5, 1)];
    let (free, choked) = (tail(&open), tail(&both));
    assert!(free > 5e-4 && choked < free / 5., "{free} {choked}");
    // A closed pad does not start. One that rings goes quiet without a click.
    let mut p = pad(1);
    p.dress(1, 25);
    let events = [on(0, 1, 36, 100), on(0, 2, 37, 100)];
    let all = play(&p, &events, 9_600, 256);
    let mut muted = p.clone();
    muted.set("pad01.mute", 1.);
    let mut solo = p.clone();
    solo.set("pad02.solo", 1.);
    let only = play(&p, &events[1..], 9_600, 256);
    assert!(play(&muted, &events, 9_600, 256) == only && all != only);
    assert!(play(&solo, &events, 9_600, 256) == only);
    let mut host = Host::new(Program::new(&p, vec![], 7, 120).unwrap());
    host.event(&on(0, 2, 37, 100));
    let mut out = vec![[0f32; 2]; 4_800];
    host.render(&mut out[..2_400], None);
    host.program.set(pad_place(1, MUTE), 1.);
    host.render(&mut out[2_400..], None);
    assert!(peak(&out[2_300..2_400]) > 0.05);
    assert_eq!(peak(&out[2_400 + 2 * TICK..]), 0.);
    let step = |x: &[[f32; 2]]| {
        let all = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
        all.fold(0., f32::max)
    };
    assert!(step(&out[2_390..2_450]) < step(&out[..2_400]).max(0.08));
}

#[test]
fn kits_of_drum_voices_fill_their_pads() {
    let kits = factory(Kind::Drums);
    let voiced: Vec<_> = kits.iter().filter(|k| k.pad_model(0) > 0).collect();
    assert!(voiced.len() >= 8);
    for kit in &voiced {
        for i in 0..16 {
            assert!(kit.pad_model(i) > 0, "{} {i}", kit.name);
            let x = play(kit, &[on(0, 1, 36 + i as u8, 110)], 48_000, 256);
            let name = kit.pad_name(i).unwrap();
            assert!(rms(&x[..9_600]) > 0.004, "{} {name}", kit.name);
            assert!(peak(&x) < 1.8, "{} {name}: {}", kit.name, peak(&x));
        }
    }
    let names: std::collections::HashSet<_> = kits.iter().map(|k| &k.name).collect();
    assert_eq!(names.len(), kits.len());
}

#[test]
fn a_tail_takes_no_longer_than_a_start() {
    // Numbers close to zero take many times longer to work with.
    for (model, name) in voices() {
        let mut knobs = MODELS[model].knobs.map(|k| k.1 / 100.);
        knobs[2] = 0.3;
        let s = Strike {
            model,
            decay: 60.,
            knobs,
        };
        let mut hit = Hit::new(&s, 5, Rate::FILE);
        let mut out = [[0f32; 2]; TICK];
        for tick in 0..30_000 {
            hit.look(&s, 0., 0.);
            hit.render(&s, &mut out);
            let small = out.iter().flatten().any(|v| v.is_subnormal());
            assert!(!small && !hit.tiny(), "{} at tick {tick}", name);
        }
    }
    let later = percussion::LATER.len() + percussion::LATEST.len() - 1;
    assert!(percussion::ALONE.len() + later == NAMES.len());
}

mod flavours;
mod heavy;
