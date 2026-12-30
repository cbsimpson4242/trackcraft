// SPDX-License-Identifier: GPL-3.0-or-later
//! Slices that are chosen, characters, groups of zones and partials that move,
//! each against numbers that are known beforehand.
use super::{voices::still, *};
use crate::session::key::Key;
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
fn program(p: &Patch, wave: &[f32]) -> Program {
    let p = Program::new(p, vec![Wave::Memory(wave.to_vec().into())], 7, 120);
    p.unwrap()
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
    live(program(p, wave), events, frames, 256)
}
/// A sampler that does nothing to its samples.
fn plain() -> Patch {
    Patch::new(Kind::Sampler).with(&[("amp_env.velocity", 0.)])
}
fn hertz(key: f64) -> f64 {
    440. * ((key - 69.) / 12.).exp2()
}
fn tones(all: &[(f64, f64)], frames: usize) -> Vec<f32> {
    let at = |i: usize| -> f64 {
        let t = i as f64 / RATE as f64;
        all.iter().map(|(f, a)| (TAU * f * t).sin() * a).sum()
    };
    (0..frames).flat_map(|i| [at(i) as f32; 2]).collect()
}
/// Level and phase of one frequency.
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
fn mean(x: &[[f32; 2]]) -> f64 {
    let sum: f64 = x.iter().map(|y| y[0].abs() as f64).sum();
    sum / x.len().max(1) as f64
}

/// Four slices of 4,000 frames that each stand still at a level of its own.
fn stairs() -> (Vec<f32>, Zone) {
    let wave = (0..16_000).flat_map(|i| [(i / 4_000 + 1) as f32 * 0.1; 2]);
    let mut z = Zone::new("stairs".into(), 0, 16_000, 60);
    z.marks = vec![4_000, 8_000, 12_000];
    (wave.collect(), z)
}
/// The slice that is heard in the middle of the first 4,000 frames after `at`.
fn heard(x: &Audio, at: usize) -> usize {
    (x[at + 2_000][0] * 10.).round() as usize
}

#[test]
fn a_note_plays_the_slice_that_is_chosen() {
    let (wave, mut z) = stairs();
    let mut p = plain();
    let one =
        |p: &Patch, key, velocity| heard(&play(p, &wave, &[on(0, 1, key, velocity)], 6_000), 0);
    // By key, from the lowest of the zone on, and over again. They all play as
    // they were recorded.
    (z.pick, z.low, z.high) = (Pick::Key, 48, 72);
    p.zones = vec![z.clone()];
    for (key, slice) in [(48, 1), (49, 2), (51, 4), (52, 1), (60, 1), (71, 4)] {
        assert_eq!(one(&p, key, 100), slice, "key {key}");
    }
    let x = play(&p, &wave, &[on(0, 1, 49, 100)], 6_000);
    assert!(
        x[3_900][0] > 0.19 && x[4_100][0].abs() < 1e-3,
        "it ends with its slice"
    );
    // By velocity, over those that the zone answers to.
    (z.pick, z.soft, z.loud) = (Pick::Velocity, 28, 127);
    p.zones = vec![z.clone()];
    for (velocity, slice) in [
        (28, 1),
        (52, 1),
        (53, 2),
        (77, 2),
        (78, 3),
        (103, 4),
        (127, 4),
    ] {
        assert_eq!(one(&p, 60, velocity), slice, "velocity {velocity}");
    }
    // By a knob, which each note reads as it begins.
    (z.pick, z.soft) = (Pick::Knob, 1);
    p.zones = vec![z.clone()];
    for (place, slice) in [(0., 1), (24., 1), (25., 2), (60., 3), (100., 4)] {
        assert!(p.set("slices.place", place));
        assert_eq!(one(&p, 60, 100), slice, "knob at {place}");
    }
    // In turn, whichever key it is.
    z.pick = Pick::Turn;
    p.zones = vec![z.clone()];
    let events: Vec<_> = (0..6).map(|i| on(i * 5_000, i, 60, 90)).collect();
    let slices = |p: &Patch| -> Vec<usize> {
        let x = play(p, &wave, &events, 30_000);
        (0..6).map(|i| heard(&x, i * 5_000)).collect()
    };
    assert_eq!(slices(&p), [1, 2, 3, 4, 1, 2]);
    assert!(program(&p, &wave).recalls());
    // At random: the same each time, and otherwise with another seed.
    z.pick = Pick::Random;
    p.zones = vec![z.clone()];
    let first = slices(&p);
    assert_eq!(slices(&p), first);
    let others: Vec<_> = (1..9)
        .map(|seed| {
            assert!(p.set("slices.seed", seed as f32));
            slices(&p)
        })
        .collect();
    assert!(others.iter().any(|o| *o != first));
    let mut all: Vec<usize> = others.into_iter().flatten().collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all, [1, 2, 3, 4]);
    // Backwards, they come in the order they are heard.
    (z.pick, z.turned) = (Pick::Turn, true);
    p.zones = vec![z.clone()];
    assert_eq!(slices(&p), [4, 3, 2, 1, 4, 3]);
    // A zone without slices plays as it is.
    (z.turned, z.marks) = (false, vec![]);
    p.zones = vec![z];
    let x = play(&p, &wave, &events[..1], 15_000);
    assert_eq!([0, 4_000, 8_000].map(|at| heard(&x, at)), [1, 2, 3]);
}
#[test]
fn slices_in_tune_play_the_note_that_is_struck() {
    // Three notes of a line, none of them quite in tune.
    let keys = [57.3, 62.05, 66.8];
    let part = |k: &f64| tones(&[(hertz(*k), 0.4)], 24_000);
    let wave: Vec<f32> = keys.iter().flat_map(part).collect();
    let mut z = Zone::new("line".into(), 0, 72_000, 60);
    (z.marks, z.pick, z.tuned) = (vec![24_000, 48_000], Pick::Turn, true);
    let cents = |k: &f64| (k * 100.).round() as u16;
    z.tones = (keys.iter().enumerate())
        .map(|(i, k)| (i as u64 * 24_000, cents(k)))
        .collect();
    let mut p = plain();
    p.zones = vec![z.clone()];
    let events: Vec<_> = (0..3).map(|i| on(i * 30_000, i, 60, 90)).collect();
    let x = play(&p, &wave, &events, 90_000);
    for i in 0..3 {
        let part = &x[i * 30_000 + 1_000..i * 30_000 + 13_000];
        let off = detuning(part, hertz(60.));
        assert!(off.abs() < 0.5, "slice {i} is {off} cents off");
    }
    // Under keys of their own they go to the closest note.
    (z.pick, z.low) = (Pick::Key, 36);
    p.zones = vec![z.clone()];
    for (key, want) in [(36, 57.), (37, 62.), (38, 67.)] {
        let x = play(&p, &wave, &[on(0, 1, key, 90)], 16_000);
        let off = detuning(&x[1_000..13_000], hertz(want));
        assert!(off.abs() < 0.5, "{key} is {off} cents off");
    }
    z.tuned = false;
    p.zones = vec![z];
    let x = play(&p, &wave, &[on(0, 1, 38, 90)], 16_000);
    assert!(detuning(&x[1_000..13_000], hertz(66.8)).abs() < 0.5);
}

#[test]
fn characters_have_the_steps_and_edges_they_are_named_for() {
    let key = 45.;
    let wave = tones(&[(hertz(key), 0.5), (hertz(key) * 40., 0.1)], 60_000);
    let mut p = plain();
    p.zones = vec![Zone::new("x".into(), 0, 60_000, 57)];
    let say = |p: &Patch, tone: f32| {
        let p = p.clone().with(&[("character.repitch", tone)]);
        play(&p, &wave, &[on(0, 1, 45, 100)], 40_000)
    };
    let [clean, soft, old, gritty] = [0., 1., 2., 3.].map(|t| say(&p, t));
    let (low, high) = (hertz(key - 12.), hertz(key - 12.) * 40.);
    let level = |x: &Audio, f: f64| tone(&x[2_000..38_000], f).0;
    for x in [&clean, &soft, &old, &gritty] {
        assert!((level(x, low) - 0.5).abs() < 0.03, "{}", level(x, low));
        assert!(detuning(&x[2_000..38_000], low).abs() < 0.5);
    }
    assert!((level(&clean, high) - 0.1).abs() < 0.005);
    // An octave down, each frame is held for two, with twelve bits.
    for i in 500..2_000 {
        let [a, b] = [old[i * 2][0], old[i * 2 + 1][0]];
        assert_eq!(a, b);
        assert!((a * 2_048. - (a * 2_048.).round()).abs() < 1e-3, "{a}");
        assert_eq!(gritty[i * 4 / 4 * 4][0], gritty[i * 4 / 4 * 4 + 3][0]);
    }
    // What the steps add is a mirror of the tone about half of the rate that
    // the recording is read with.
    let image = RATE as f64 / 2. - high;
    assert!(level(&old, image) > level(&clean, image) * 100.);
    // A soft one takes highs off, and is the only one to.
    let bright = tones(&[(9_000., 0.5)], 60_000);
    let at = |tone: f32| {
        let p = p.clone().with(&[("character.repitch", tone)]);
        let x = play(&p, &bright, &[on(0, 1, 57, 100)], 40_000);
        level(&x, 9_000.)
    };
    assert!((at(0.) - 0.5).abs() < 0.01);
    assert!(at(1.) > 0.4);
    let bright = tones(&[(14_000., 0.5)], 60_000);
    let at = |tone: f32| {
        let p = p.clone().with(&[("character.repitch", tone)]);
        level(&play(&p, &bright, &[on(0, 1, 57, 100)], 40_000), 14_000.)
    };
    assert!((at(0.) - 0.5).abs() < 0.01 && at(1.) < 0.03);
}
#[test]
fn a_cycle_keeps_its_pitch_under_every_window_and_character() {
    let root = 45.;
    let partials = [(1., 0.3), (2., 0.2), (3., 0.1)].map(|(k, a)| (hertz(root) * k, a));
    let wave = tones(&partials, 96_000);
    let mut p = plain();
    p.zones = vec![Zone {
        way: Way::Cycle,
        ..Zone::new("x".into(), 0, 96_000, root as u8)
    }];
    let mut seen: Vec<Audio> = vec![];
    for tone_of in 0..4 {
        for window in 0..4 {
            let set = [
                ("character.cycle", tone_of as f32),
                ("character.window", window as f32),
            ];
            let p = p.clone().with(&set);
            let x = play(&p, &wave, &[on(0, 1, 57, 100)], 48_000);
            let part = &x[4_000..44_000];
            let off = detuning(part, hertz(57.));
            assert!(off.abs() < 1., "{tone_of} {window}: {off} cents");
            let all = mean(part);
            assert!((0.08..0.6).contains(&all), "{tone_of} {window}: {all}");
            assert!(
                seen.iter().all(|y| *y != x),
                "{tone_of} {window} is another"
            );
            seen.push(x);
        }
    }
}

/// Two zones over the whole keyboard, one still at 0.2 and one at 0.4.
fn pair() -> (Vec<f32>, Patch) {
    let wave = (0..96_000).flat_map(|i| [if i < 48_000 { 0.2 } else { 0.4 }; 2]);
    let zone = |group: u8, start: u64| Zone {
        start,
        end: start + 48_000,
        group,
        ..Zone::new("x".into(), 0, 48_000, 60)
    };
    let mut p = plain();
    p.zones = vec![zone(1, 0), zone(2, 48_000)];
    (wave.collect(), p)
}
#[test]
fn groups_share_level_place_tune_and_envelope() {
    let (wave, p) = pair();
    let at = |p: &Patch, i: usize| play(p, &wave, &[on(0, 1, 60, 100), off(20_000, 1)], 30_000)[i];
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(near(at(&p, 9_000)[0], 0.6), "both play");
    let q = p
        .clone()
        .with(&[("group2.level", -60.), ("group1.pan", 50.)]);
    let [l, r] = at(&q, 9_000);
    assert!(near(l, 0.1) && near(r, 0.2), "{l} {r}");
    // The first zone has run out at twice the speed.
    let q = p.clone().with(&[("group1.tune", 12.)]);
    let x = play(&q, &wave, &[on(0, 1, 60, 100)], 40_000);
    assert!(near(x[20_000][0], 0.6) && near(x[25_000][0], 0.4));
    // Its own envelope comes in slowly and rings on when the other is over.
    let q = p.clone().with(&[
        ("group1_env.own", 1.),
        ("group1_env.attack", 100.),
        ("group1_env.release", 400.),
        ("amp_env.release", 1.),
    ]);
    let x = play(&q, &wave, &[on(0, 1, 60, 100), off(20_000, 1)], 48_000);
    assert!(near(x[100][0], 0.4 + 0.2 * 100. / 4_800.) || x[100][0] < 0.42);
    assert!(near(x[9_000][0], 0.6));
    assert!((0.01..0.2).contains(&x[21_000][0]), "{}", x[21_000][0]);
    assert!(program(&q, &wave).tail() >= 19_200);
    // Without a group, none of this counts.
    let mut q = q;
    q.zones.iter_mut().for_each(|z| z.group = 0);
    let x = play(&q, &wave, &[on(0, 1, 60, 100), off(20_000, 1)], 48_000);
    assert!(near(x[100][0], 0.6) && x[21_000][0].abs() < 1e-3);
}
#[test]
fn a_knob_selects_groups_at_the_start_or_all_the_time() {
    let (wave, p) = pair();
    let split = [("group1.high", 60.), ("group2.low", 40.)];
    let p = p.with(&split);
    let near = |a: f32, b: f32| (a - b).abs() < 2e-3;
    let at = |p: &Patch| play(p, &wave, &[on(0, 1, 60, 100)], 9_000)[8_000][0];
    let sel = |x: f32| [("groups.select", x)];
    for (x, want) in [(0., 0.2), (30., 0.2), (50., 0.6), (60., 0.4), (100., 0.4)] {
        assert!(near(at(&p.clone().with(&sel(x))), want), "at {x}");
    }
    // Over the fade they are as loud together as one.
    let p = p.with(&[("groups.fade", 20.)]);
    let half = 0.5f32.sqrt();
    assert!(near(
        at(&p.clone().with(&sel(50.))),
        half * 0.2 + half * 0.4
    ));
    let (a, b) = (0.75f32.sqrt(), 0.25f32.sqrt());
    assert!(near(at(&p.clone().with(&sel(45.))), a * 0.2 + b * 0.4));
    // A note keeps what it began with, or follows.
    for (when, want) in [(0., 0.2), (1., 0.4)] {
        let p = p.clone().with(&[("groups.when", when)]);
        let mut host = Host::new(program(&p, &wave));
        host.event(&on(0, 1, 60, 100));
        let mut out = vec![[0f32; 2]; 4_096];
        host.render(&mut out, None);
        assert!(near(out[4_000][0], 0.2));
        let select = Kind::Sampler.layout().find("groups.select").unwrap();
        host.program.set(select, 100.);
        let mut out = vec![[0f32; 2]; 4_096];
        host.render(&mut out, None);
        assert!(near(out[4_000][0], want), "{when}: {}", out[4_000][0]);
    }
}

#[test]
fn partials_spread_around_a_centre() {
    // Harmonics of A2, under the key that plays them as they are.
    let base = hertz(45.);
    let known: Vec<(f64, f64)> = (1..=6).map(|k| (base * k as f64, 0.12)).collect();
    let wave = tones(&known, 96_000);
    // The tone color goes along, or it would dampen what leaves its range.
    let mut p = plain().with(&[("spectral.window", 2.), ("spectral.follow", 100.)]);
    p.zones = vec![Zone {
        way: Way::Spectral,
        ..Zone::new("x".into(), 0, 96_000, 45)
    }];
    let part =
        |p: &Patch, key: u8| play(p, &wave, &[on(0, 1, key, 100)], 72_000)[20_000..68_000].to_vec();
    let mut worst = 0f64;
    for (spread, power) in [(0f32, 1f64), (20., 0.2f64.exp2()), (-30., (-0.3f64).exp2())] {
        let q = p.clone().with(&[("partials.spread", spread)]);
        for key in [45u8, 52] {
            let up = ((key as f64 - 45.) / 12.).exp2();
            let x = part(&q, key);
            for k in 1..=6 {
                // The note stays, and harmonic k goes to k to the power.
                let want = base * up * (k as f64).powf(power);
                let off = detuning(&x, want);
                worst = worst.max(off.abs());
                let level = tone(&x, want).0;
                assert!(off.abs() < 3., "{spread} {key} {k}: {off} cents");
                assert!((0.08..0.15).contains(&level), "{spread} {key} {k}: {level}");
            }
        }
    }
    println!("bent partials: within {worst:.2} cents");
    // Around a frequency of its own, that one stays instead.
    let fixed = [
        ("partials.spread", 25.),
        ("partials.around", 1.),
        ("partials.center", (base * 4.) as f32),
    ];
    let x = part(&p.clone().with(&fixed), 45);
    for k in [2., 4., 5.] {
        let want = base * 4. * (k / 4f64).powf(0.25f64.exp2());
        assert!(detuning(&x, want).abs() < 3., "{k}");
    }
}
#[test]
fn partials_snap_to_the_key() {
    // None of these is a note of C major.
    let known = [(61.4, 0.15), (66.45, 0.15), (73.3, 0.15), (80.2, 0.15)];
    let wave = tones(&known.map(|(k, a)| (hertz(k), a)), 96_000);
    let mut p = plain().with(&[("spectral.window", 2.), ("partials.snap", 100.)]);
    p.zones = vec![Zone {
        way: Way::Spectral,
        ..Zone::new("x".into(), 0, 96_000, 60)
    }];
    let part = |p: &Patch, key: Option<Key>| {
        let mut p = program(p, &wave);
        p.tune(key);
        live(p, &[on(0, 1, 60, 100)], 72_000, 256)[20_000..68_000].to_vec()
    };
    let major = Key::new(0, 0);
    let check = |x: &Audio, wants: [f64; 4]| {
        for want in wants {
            let off = detuning(x, hertz(want));
            assert!(off.abs() < 3., "{want}: {off} cents");
            assert!(tone(x, hertz(want)).0 > 0.1, "{want}");
        }
    };
    check(&part(&p, Some(major)), [62., 67., 74., 81.]);
    // Without a key every semitone counts.
    check(&part(&p, None), [61., 66., 73., 80.]);
    // Half of the way.
    let q = p.clone().with(&[("partials.snap", 50.)]);
    check(&part(&q, None), [61.2, 66.225, 73.15, 80.1]);
    let q = p.with(&[("partials.snap", 0.)]);
    check(&part(&q, Some(major)), known.map(|k| k.0));
}

/// A patch with every new setting somewhere else than it usually is.
fn deep(way: Way) -> Patch {
    let mut p = Patch::new(Kind::Sampler).with(&[
        ("slices.place", 40.),
        ("slices.seed", 5.),
        ("character.repitch", 2.),
        ("character.cycle", 3.),
        ("character.window", 1.),
        ("partials.spread", 15.),
        ("partials.snap", 60.),
        ("groups.select", 45.),
        ("groups.fade", 30.),
        ("groups.when", 1.),
        ("group1.high", 60.),
        ("group2.low", 30.),
        ("group2_env.own", 1.),
        ("group2_env.release", 300.),
        ("group2.tune", -5.),
    ]);
    let picks = [Pick::Turn, Pick::Random, Pick::Knob, Pick::Velocity];
    p.zones = (picks.into_iter().enumerate())
        .map(|(i, pick)| Zone {
            way,
            pick,
            group: i as u8 % 3,
            tuned: i % 2 == 0,
            marks: vec![5_000, 11_000, 20_000],
            tones: vec![(0, 5_730), (11_000, 6_620)],
            repeat: Some((11_500, 19_000)),
            late: i == 3,
            ..Zone::new("x".into(), 0, 30_000, 60)
        })
        .collect();
    p
}
#[test]
fn new_ways_sound_the_same_in_any_blocks_and_rendered() -> Result<()> {
    let wave = tones(&[(220., 0.3), (555., 0.1), (1_310., 0.08)], 30_000);
    let mut events = vec![];
    for i in 0..9u64 {
        events.push(on(
            i * 2_711,
            i,
            50 + (i * 5 % 21) as u8,
            30 + (i * 23 % 97) as u8,
        ));
        events.push(off(i * 2_711 + 4_003, i));
    }
    events.sort_by_key(Event::order);
    for way in Way::ALL {
        let p = deep(way);
        let mut first = None;
        for block in [16, 37, 256, 24_000] {
            let mut p = program(&p, &wave);
            p.tune(Some(Key::new(2, 1)));
            let x = live(p, &events, 30_000, block);
            assert!(mean(&x) > 1e-3, "{way:?}");
            match &first {
                None => first = Some(x),
                Some(y) => assert!(x == *y, "{way:?} in blocks of {block}"),
            }
        }
        // Another run through all of it at once.
        let mut p = program(&p, &wave);
        p.tune(Some(Key::new(2, 1)));
        let score = Score::new(&p, &events, 60_000);
        let mut y = vec![];
        score.render(&p, (0, 60_000), |x| {
            y.extend_from_slice(x);
            Ok(())
        })?;
        let first = first.unwrap();
        let same = first
            .iter()
            .zip(&y)
            .all(|(a, b)| (a[0] - b[0]).abs() < 1e-6);
        assert!(same, "{way:?} rendered");
    }
    Ok(())
}
#[test]
fn new_ways_allocate_nothing_while_notes_play() {
    let wave = tones(&[(220., 0.3), (555., 0.1)], 30_000);
    for way in Way::ALL {
        let mut p = program(&deep(way), &wave);
        p.tune(Some(Key::new(2, 1)));
        let mut host = Host::new(p);
        let mut out = [[0f32; 2]; 256];
        let select = Kind::Sampler.layout().find("groups.select").unwrap();
        let count = crate::audio::device_tests::allocations(|| {
            for i in 0..120u64 {
                let key = 48 + (i * 7 % 24) as u8;
                host.event(&on(i * 256, i, key, 90));
                if i > 3 {
                    host.event(&off(i * 256, i - 3));
                }
                host.program.tune(Some(Key::new((i % 12) as u8, 0)));
                host.program.set(select, (i % 100) as f32);
                out.fill([0.; 2]);
                host.render(&mut out, None);
            }
        });
        assert_eq!(count, 0, "{way:?}");
    }
}
