// SPDX-License-Identifier: GPL-3.0-or-later
//! What older kinds have gained, and routes that go on around the ends.
use super::{
    follow::{Ear, Listener},
    kernel::{Moment, State, Struck, Tag},
    round::{meets, turn, wrap},
    *,
};
use crate::{
    audio::{modular, BLOCK},
    session::{Rate, RATE},
};
use std::{f32::consts::TAU, sync::Arc};

fn unit(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Track).with(set)
}
#[track_caller]
fn near(a: f32, b: f32, by: f32) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}
fn sine(hz: f32, i: usize) -> f32 {
    (TAU * (hz as f64 * i as f64 / RATE as f64).fract() as f32).sin()
}

// ------------------------------------------------------------- the follower

/// What a follower gives after each block of a sound that it hears in stereo.
fn follows(set: &[(&str, f32)], frames: usize, f: impl Fn(usize) -> [f32; 2]) -> Vec<f32> {
    let m = unit(Kind::Follower, set);
    let p = &m.params;
    let ear = Arc::new(Ear::made(false, true));
    let mut l = Listener::new(ear.clone(), None, false);
    let (mut s, mut out) = (State::default(), vec![]);
    for block in 0..frames / BLOCK {
        let from = block * BLOCK;
        let pcm: Vec<f32> = (from..from + BLOCK).flat_map(&f).collect();
        l.listen(BLOCK);
        ear.write(&pcm);
        for at in (0..BLOCK).step_by(16) {
            l.between([p[4], p[5]], Rate::FILE, at, at + 16);
            s.advance(m.kind, p, &Moment::default(), 0., &l.now[at..at + 16]);
        }
        out.push(s.read(m.kind, p, &Moment::default(), 7)[0]);
    }
    out
}
/// A second of nothing, half a second of a level, and nothing again: what
/// comes out so many milliseconds after each step.
fn stepped(set: &[(&str, f32)], level: f32, after: &[f32]) -> [Vec<f32>; 2] {
    let rate = RATE as usize;
    let on = rate..rate * 3 / 2;
    let y = follows(set, rate * 5 / 2, |i| [f32::from(on.contains(&i)) * level; 2]);
    [rate, rate * 3 / 2].map(|from| {
        // It hears a block late, and is looked at behind each block.
        let read = |ms: &f32| {
            let at = from as f32 + ms * rate as f32 / 1000.;
            let block = (at / BLOCK as f32).round() as usize;
            y[block]
        };
        after.iter().map(read).collect()
    })
}
#[test]
fn a_follower_goes_up_and_down_in_three_shapes() {
    let near = |got: &[f32], want: &[f32], what: &str| {
        // A block is 2 ms or so, in which a straight line of 200 ms goes
        // a hundredth of the way.
        let same = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.03);
        assert!(same, "{what}: {got:?}, not {want:?}");
    };
    let ms = [50., 100., 150., 220.];
    let set = |up: f32, down: f32| {
        [
            ("Attack", 200.),
            ("Release", 200.),
            ("Rise shape", up),
            ("Fall shape", down),
        ]
    };
    let e = |ms: f32| (-ms / 200.).exp();
    let [up, _] = stepped(&set(0., 1.), 1., &ms);
    near(&up, &ms.map(|x| 1. - e(x)), "rounded up");
    let [up, down] = stepped(&set(1., 1.), 1., &ms);
    near(&up, &[0.25, 0.5, 0.75, 1.], "straight up");
    near(&down, &[0.75, 0.5, 0.25, 0.], "straight down");
    // 0.05 * 21 ^ (t / 200 ms) - 0.05
    let [up, down] = stepped(&set(2., 2.), 1., &ms);
    near(&up, &[0.057, 0.179, 0.441, 1.], "late up");
    near(&down, &[0.943, 0.821, 0.559, 0.], "late down");
    let [_, down] = stepped(&set(1., 0.), 1., &ms);
    near(&down, &ms.map(e), "rounded down");
    // Half the level takes half the time, unless gain makes up for it.
    let [up, _] = stepped(&set(1., 1.), 0.5, &ms);
    near(&up, &[0.25, 0.5, 0.5, 0.5], "half way");
    let mut louder = set(1., 1.).to_vec();
    louder.push(("Gain", 6.0206));
    let [up, down] = stepped(&louder, 0.5, &ms);
    near(&up, &[0.25, 0.5, 0.75, 1.], "half way with gain");
    near(&down, &[0.75, 0.5, 0.25, 0.], "and back");
    // With an average that is much quicker than this it is the same.
    let mut mean = set(1., 2.).to_vec();
    mean.extend([("Averaging", 1.), ("Averaged over", 1.)]);
    let [up, down] = stepped(&mean, 1., &ms);
    near(&up, &[0.25, 0.5, 0.75, 1.], "of the mean");
    near(&down, &[0.943, 0.821, 0.559, 0.], "of the mean, late");
    // Files without them stay as they were.
    let m = unit(Kind::Follower, &[("Averaged over", 20.)]);
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v["params"].as_array().map(Vec::len), Some(8));
    assert!(Kind::Follower.specs()[8..].iter().all(|s| s.later));
}
#[test]
fn the_meter_of_a_follower_shows_what_it_hears() {
    let read = |set: &[(&str, f32)], hz: f32| {
        let m = unit(Kind::Follower, set);
        let ear = Arc::new(Ear::made(false, true));
        let mut l = Listener::new(ear.clone(), None, false);
        let mut s = State::default();
        for block in 0..RATE as usize / BLOCK {
            let from = block * BLOCK;
            let pcm = (from..from + BLOCK).flat_map(|i| [0.5 * sine(hz, i); 2]);
            l.listen(BLOCK);
            ear.write(&pcm.collect::<Vec<_>>());
            l.between([m.params[4], m.params[5]], Rate::FILE, 0, BLOCK);
            s.advance(m.kind, &m.params, &Moment::default(), 0., &l.now[..BLOCK]);
        }
        s.hears(&m.params)
    };
    near(read(&[], 1_000.), 0.5, 0.01);
    near(read(&[("Averaging", 2.)], 1_000.), 0.5, 0.01);
    near(read(&[("Gain", 12.)], 1_000.), 1.99, 0.03);
    // What a filter takes away is not shown.
    assert!(read(&[("Low cut", 2_000.)], 100.) < 0.05);
}
#[test]
fn a_follower_takes_peaks_means_and_powers() {
    // So quick that nothing but the average is left.
    let base = [("Attack", 0.1), ("Release", 0.1), ("Averaged over", 200.)];
    let read = |way: f32, f: &dyn Fn(usize) -> [f32; 2]| {
        let mut set = base.to_vec();
        set.push(("Averaging", way));
        *follows(&set, 3 * RATE as usize, f).last().unwrap()
    };
    let half = std::f32::consts::FRAC_1_SQRT_2;
    // A sine of 0.8, a square of 0.5, and a saw of 0.6, by their formulas.
    let tone = |i: usize| [0.8 * sine(480., i); 2];
    near(read(1., &tone), 0.8 * 2. / std::f32::consts::PI, 2e-3);
    near(read(2., &tone), 0.8 * half, 2e-3);
    let square = |i: usize| [if i % 100 < 50 { 0.5 } else { -0.5 }; 2];
    // Steps too small for a float are lost, which is less than a hundredth
    // of a decibel.
    near(read(1., &square), 0.5, 5e-4);
    near(read(2., &square), 0.5, 5e-4);
    let saw = |i: usize| [0.6 * ((i % 100) as f32 / 50. - 0.99); 2];
    near(read(1., &saw), 0.3, 2e-3);
    near(read(2., &saw), 0.6 / 3f32.sqrt(), 2e-3);
    // The louder side counts, whichever it is.
    let left = |i: usize| [0.5 * sine(480., i), 0.1 * sine(480., i)];
    let right = |i: usize| [0.1 * sine(480., i), 0.5 * sine(480., i)];
    near(read(2., &left), 0.5 * half, 2e-3);
    assert_eq!(read(2., &left), read(2., &right));
    // After as long as it averages over, a step has come so far.
    let set = [("Attack", 0.1), ("Averaging", 1.), ("Averaged over", 100.)];
    let y = follows(&set, 16 * BLOCK, |_| [1.; 2]);
    for (k, v) in y.iter().enumerate().skip(2) {
        // It hears a block late.
        let heard = (k * BLOCK) as f32;
        near(*v, 1. - (-heard / (0.1 * RATE as f32)).exp(), 2e-3);
    }
    // The gain counts as before.
    let set = [("Averaging", 1.), ("Gain", 6.0206), ("Attack", 0.1)];
    near(
        *follows(&set, 48000, |_| [0.3; 2]).last().unwrap(),
        0.6,
        1e-3,
    );
}
#[test]
fn a_follower_hears_only_what_lies_between_its_cuts() {
    let quick = [("Attack", 0.1), ("Release", 100.)];
    let level = |more: &[(&str, f32)], hz: f32| {
        let set = [&quick[..], more].concat();
        // A second is enough for the start to be forgotten.
        let y = follows(&set, 60_000, |i| [0.5 * sine(hz, i); 2]);
        let top = y[y.len() - 40..].iter().fold(0f32, |a, b| a.max(*b));
        20. * (top / 0.5).log10()
    };
    // Two poles without a peak: 3 dB at the cutoff, 12 dB for each octave.
    let fall = |octaves: f32| -10. * (1. + 2f32.powf(4. * octaves)).log10();
    for hz in [100., 200., 400., 800., 1600.] {
        let low = level(&[("Low cut", 400.)], hz);
        near(low, fall((400f32 / hz).log2()), 0.3);
        let high = level(&[("High cut", 400.)], hz);
        near(high, fall((hz / 400f32).log2()), 0.3);
    }
    // Both sides are filtered apart, so that nothing cancels.
    let y = follows(&[("Low cut", 100.), ("Attack", 0.1)], 24_000, |i| {
        let x = 0.5 * sine(2_000., i);
        [x, -x]
    });
    near(*y.last().unwrap(), 0.5, 0.01);
    // At the ends of their ranges they leave everything as it was.
    let f = |i: usize| [0.7 * sine(90., i), 0.4 * sine(11_000., i)];
    let open = [("Low cut", 20.), ("High cut", 20_000.)];
    assert!(follows(&open, 24_000, f) == follows(&[], 24_000, f));
}

// ------------------------------------------------------------ spread voices

#[test]
fn a_chord_and_its_stacks_are_spread_apart() {
    let voice = |over: f32, more: &[(&str, f32)], place: u8, stack: [u8; 2]| {
        let mut set = vec![("Spreads over", over), ("Voices", 3.)];
        set.extend_from_slice(more);
        let m = unit(Kind::Voice, &set);
        let mut s = State::default();
        let note = Struck {
            touch: [0.; 2],
            lift: None,
            stack,
            slice: [0.; 3],
            key: 60.,
            velocity: 0.5,
            seed: 9,
            carry: Default::default(),
        };
        s.strike(m.kind, &m.params, &note, 7);
        s.tell(Tag {
            place,
            ..Tag::default()
        });
        s.read(m.kind, &m.params, &Moment::default(), 7)[0]
    };
    for place in 0..4u8 {
        let alone = place as f32 / 3. * 2. - 1.;
        for n in 1..=5u8 {
            for i in 0..n {
                // As before, the stack makes no difference.
                near(voice(0., &[], place, [i, n]), alone, 1e-6);
                // Then only the stack does.
                let part = i as f32 / (n - 1).max(1) as f32 * 2. - 1.;
                let want = if n == 1 { 0. } else { part };
                near(voice(1., &[], place, [i, n]), want, 1e-6);
                // Then each voice of each note has a place of its own.
                let at = (place * n + i) as f32 / (4 * n - 1) as f32;
                near(voice(2., &[], place, [i, n]), at * 2. - 1., 1e-6);
            }
        }
        // Where there is no stack, both is the chord.
        near(voice(2., &[], place, [0, 0]), alone, 1e-6);
    }
    let drawn = [("Spread", 4.), ("Voice 2", 0.3), ("Voice 6", -0.7)];
    near(voice(1., &drawn, 0, [1, 4]), 0.3, 1e-6);
    near(voice(2., &drawn, 2, [1, 2]), -0.7, 1e-6);
    // More of them than can be drawn begin again.
    near(
        voice(2., &drawn, 3, [6, 7]),
        voice(1., &drawn, 0, [11, 16]),
        0.,
    );
}

// ------------------------------------------------------------ around the end

#[test]
fn places_beyond_an_end_come_in_at_the_other() {
    for (v, want) in [
        (0., 0.),
        (0.4, 0.4),
        (1., 1.),
        (1.25, 0.25),
        (2., 0.),
        (-0.25, 0.75),
        (-1.5, 0.5),
        (3.75, 0.75),
    ] {
        assert_eq!(wrap(v, 1.), want, "{v}");
    }
    // Twelve notes: the thirteenth is the first again, to the note.
    let spec = notefx::Kind::Scale.specs();
    let root = spec.iter().find(|s| s.name == "Root").unwrap();
    let scale = Scale::Notes(root);
    for from in 0..12i32 {
        for by in -30..30 {
            let v = wrap((from + by) as f32 / 11., turn(&scale));
            let note = scale.plain(v) as i32;
            assert_eq!(note, (from + by).rem_euclid(12), "{from} {by}");
        }
    }
}
/// Every setting whose ends are said to meet.
fn round() -> Vec<String> {
    let mut out = vec![];
    for kind in Kind::ALL {
        for (i, s) in kind.specs().iter().enumerate() {
            let to = Param::Modulator {
                modulator: 1,
                kind,
                param: i as u8,
            };
            if meets(&to) {
                out.push(format!("modulator {}: {}", kind.name(), s.name));
            }
        }
    }
    for &kind in modular::Kind::ALL {
        for (i, s) in kind.info().params.iter().enumerate() {
            let to = Param::Node {
                node: 1,
                kind,
                param: i as u8,
            };
            if meets(&to) {
                out.push(format!("module {}: {}", kind.info().name, s.name));
            }
        }
    }
    for kind in notefx::Kind::ALL {
        for (i, s) in kind.specs().iter().enumerate() {
            let to = Param::Notes {
                effect: 1,
                kind,
                param: i as u16,
            };
            if meets(&to) {
                out.push(format!("note effect {}: {}", kind.name(), s.name));
            }
        }
    }
    out
}
#[test]
fn only_settings_whose_ends_meet_go_around() {
    let all = round();
    println!("{}", all.join("\n"));
    assert_eq!(all, include_str!("round.txt").lines().collect::<Vec<_>>());
}
#[test]
fn a_phase_is_the_same_at_both_its_ends() {
    let now = Moment {
        frame: 31_234.,
        beat: 31_234. / 24_000.,
        tempo: 1. / 24_000.,
        bend: 0.,
    };
    for kind in Kind::ALL {
        for (i, s) in kind.specs().iter().enumerate() {
            let to = Param::Modulator {
                modulator: 1,
                kind,
                param: i as u8,
            };
            if !meets(&to) {
                continue;
            }
            let read = |v: f32| {
                let mut m = unit(kind, &[(s.name, v)]);
                let mut state = State::default();
                if kind == Kind::Stack {
                    // Only two of its spreads are waves, for stacked voices.
                    spreads::choose(&mut m.params, 7);
                    let note = Struck {
                        carry: Default::default(),
                        touch: [0.; 2],
                        lift: None,
                        stack: [1, 5],
                        slice: [0.; 3],
                        key: 60.,
                        velocity: 0.5,
                        seed: 1,
                    };
                    state.strike(kind, &m.params, &note, 7);
                }
                state.advance(kind, &m.params, &now, 16., &[]);
                state.read(kind, &m.params, &now, 7)[0]
            };
            near(read(0.), read(1.), 1e-4);
            assert!((read(0.) - read(0.3)).abs() > 1e-3, "{kind:?}");
        }
    }
}
#[test]
fn a_route_says_that_it_goes_around_only_when_it_does() -> Result<()> {
    let mut all = Modulators::default();
    let a = all.add(unit(Kind::Macro, &[]))?;
    let b = all.add(unit(Kind::Lfo, &[]))?;
    let phase = Kind::Lfo.specs().iter().position(|s| s.name == "Phase");
    let to = Param::Modulator {
        modulator: b,
        kind: Kind::Lfo,
        param: phase.unwrap() as u8,
    };
    all.connect(a, 0, to, 0.5, "Phase".into())?;
    let text = serde_json::to_string(&all)?;
    assert!(!text.contains("around"));
    assert!(serde_json::from_str::<Modulators>(&text)? == all);
    all.get_mut(a).unwrap().routes[0].around = true;
    let text = serde_json::to_string(&all)?;
    assert!(text.contains("\"around\":true"));
    assert!(serde_json::from_str::<Modulators>(&text)? == all);
    Ok(())
}
