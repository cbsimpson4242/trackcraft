// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds of `session/library/supplied` at every rate, held against what
//! they are at 48 kHz as the devices are in `measure.rs`. Whatever plays notes is
//! put into an empty project that runs at the rate, and the whole engine plays
//! it. Effects get the same choir as the plain ones.
//!
//! ```text
//! ONLY=Bass cargo test --release supplied_instruments -- --ignored --nocapture
//! ```
use super::*;
use crate::{
    audio::{automation::Param, tests::excerpt},
    session::{
        library::supplied::{
            self,
            aims::{aim, HARD},
            measure::{keys, stage, Key},
            tests::each,
            worth::{groove, phrase, under},
            Role, Sort, Sound,
        },
        preset::rack::{Rack as Whole, Voice},
        RATE,
    },
};

/// Seconds between two strokes of the same sound, where several are heard. They
/// do not meet the same moment of a beat or of a tick: a step that falls just on
/// a tick at one rate falls just behind it at another, as rounding has it.
const APART: f64 = 4.013;
/// Silence ahead of a sound, in seconds.
const AHEAD: f64 = 0.0108;

/// What a project gives that has the sound on its only track and runs at a rate:
/// so many seconds from the first key on. The same keys `n` times later meet
/// other noise and other chances.
fn plays(rack: &Whole, all: &[Key], seconds: f64, rate: Rate, n: u32) -> Vec<[f32; 2]> {
    let from = f64::from(n) * APART;
    let all: Vec<Key> = all.iter().map(|k| Key { at: k.at + from, ..*k }).collect();
    let mut s = stage(rack, &all, from + seconds).unwrap();
    s.run_at(rate);
    let len = (seconds * rate.f64()).round() as usize;
    let start = rate.long((from * f64::from(RATE)) as u64);
    let pcm = excerpt(&s.at_own(), start, len).unwrap();
    // Notes lie on beats, where a step of the comparison must not begin, or one
    // frame would count as much as a whole step.
    let mut out = vec![[0.; 2]; (AHEAD * rate.f64()).round() as usize];
    out.extend(pcm.as_chunks::<2>().0);
    out.resize(len, [0.; 2]);
    out
}
/// What devices make of a sound, without what they are late by.
fn treats(rack: &Whole, x: &[[f32; 2]], rate: Rate, n: u32) -> Vec<[f32; 2]> {
    let mut devices = Rack::at(&rack.sound, 120, rate).unwrap();
    let mut patch = Engine::wide(&rack.modular, 120, rate, false).unwrap();
    let late = devices.latency();
    let mut y = x.to_vec();
    y.resize(x.len() + late, [0.; 2]);
    for (i, block) in y.chunks_mut(256).enumerate() {
        let at = rate.long((f64::from(n) * APART * f64::from(RATE)) as u64) + (i * 256) as u64;
        let flat = block.as_flattened_mut();
        patch.process(flat, &[], at);
        devices.process(flat, at);
    }
    y.split_off(late)
}
/// Sounds of the library that need more room than their parts do, and why. What a
/// name begins with counts here as well.
#[rustfmt::skip]
const SOUNDS: &[(&str, Room)] = &[
    // A slow oscillator jumps in octaves or decibels. From tick to tick that is
    // a line in hertz or in volts, and at a higher rate it has a bend halfway.
    ("Talking eighths", Room { band: 4.5, ..ROOM }),
    ("Any sixteenths", Room { band: 6., ..ROOM }),
    ("Loom", Room { band: 2.5, ..ROOM }),
    // Over within a few ticks, so that next to nothing is left in most bands.
    ("Radio tick", Room { band: 2.5, ..ROOM }),
    ("Stapler", Room { band: 3.5, ..ROOM }),
    ("Tap kick", Room { band: 2.2, ..ROOM }),
    ("Pocket hats", Room { band: 2.5, ..ROOM }),
    // Many small strokes through narrow filters in the treble, which stand a
    // little higher where half the rate is far away.
    ("Rice", Room { level: 0.8, band: 3., ..ROOM }),
    ("Hand ring", Room { band: 3., ..ROOM }),
    ("Sand paper", Room { level: 1., band: 3.5, ..ROOM }),
    // Its drawbars jump from one tick to the next, and at a higher rate in two
    // steps that are half as high.
    ("Organ sequencer", Room { band: 3., low: 5., ..ROOM }),
    // A drive far into the rails, which are laid on with every frame.
    ("Overpass", Room { level: 1.5, band: 3., ..ROOM }),
    // A filter that lets the treble through is steeper below itself where half
    // the rate is near.
    ("Sizzle", Room { band: 2.5, ..ROOM }),
    // Combs that read between two frames lose some treble with every round, and
    // less of it where the frames are closer.
    ("Koto for robots", Room { band: 4.5, ..ROOM }),
    ("Small change", Room { band: 7.5, low: 3.5, ..ROOM }),
    ("Low string on a board", Room { band: 3.5, low: 3.5, ..ROOM }),
    ("Struck string, two bridges", Room { band: 3., ..ROOM }),
    // It is made of 24,000 numbers in a second, which is no whole part of 44,100.
    ("Typewriter piano", Room { band: 3., ..ROOM }),
    // A table with more overtones has less that folds back.
    ("Small voice", Room { band: 5.5, ..ROOM }),
    // Notches that do not move, and some of them in the treble, where they stand
    // a little higher.
    ("Standing notches", Room { band: 9., ..ROOM }),
    ("Four phasers", Room { band: 3.5, ..ROOM }),
    // A partial that is moved by an octave lies on one that is there already.
    // How much is left of the two goes by the phase at the first window, and half
    // a frame more or less is a good part of a turn there. Without the dry sound
    // the same device is right to a few hundredths of a decibel.
    ("Octave below, cleanly", Room { band: 5.5, ..ROOM }),
    ("Thin octave above", Room { band: 6., ..ROOM }),
    ("Glass stairwell", Room { band: 4.5, ..ROOM }),
    ("Third above", Room { low: 7., ..ROOM }),
    // The last window of a transform, or of what is left at the end: a few
    // frames more or less of next to nothing.
    ("Larger singer", Room { moment: 4., ..ROOM }),
    ("Giant in the cellar", Room { band: 4.5, moment: 7.5, ..ROOM }),
    ("Mid scoop", Room { moment: 5.5, ..ROOM }),
    ("Lo-fi loop", Room { moment: 8., ..ROOM }),
    ("Breath alone", Room { moment: 8.5, ..ROOM }),
    // One step of the transform is as wide as such a window in the bass, and at
    // 44.1 kHz the steps lie elsewhere.
    ("Only three windows", Room { low: 28., ..ROOM }),
    // The end of what the turned wave leaves, far down.
    ("Both ways at once", Room { moment: 9., ..ROOM }),
    ("Sinking echoes", Room { moment: 7.5, ..ROOM }),
    // A delay and a cloud of them that lie between two frames.
    ("Ear trick", Room { band: 2., ..ROOM }),
    ("Falls to pieces", Room { band: 2., ..ROOM }),
    // A knock of a few milliseconds of noise, which has a handful of numbers in
    // a narrow band, and a tune that is thrown anew: even 96 of them differ.
    ("Key click", Room { band: 2.5, ..ROOM }),
    ("Second opinion", Room { band: 2.5, ..ROOM }),
    // Chance says when it repeats, and what.
    ("Stutter on demand", Room { level: 1., band: 6.5, ..ROOM }),
];
/// A strong tone beside the edge of a band, where that is only a few steps of
/// the transform wide.
const LOW: f64 = 3.;
/// As much room as any part of it needs by itself.
fn parts(s: &Sound, rack: &Whole) -> Room {
    let mut all = vec![room(SOUNDS, s.name)];
    for m in rack.sound.modules.iter() {
        all.push(room(EFFECTS, m.kind.name()));
        for (i, spec) in m.kind.specs().iter().enumerate() {
            if let sound::Unit::Choice(names) = spec.unit {
                let name = names.get(m.params[i] as usize).copied().unwrap_or_default();
                all.push(room(EFFECTS, &format!("{} {}: {name}", m.kind.name(), spec.name)));
            }
        }
    }
    for n in &rack.modular.nodes {
        all.push(room(PATCHES, &format!("{:?}", n.kind)));
        for (i, spec) in n.kind.info().params.iter().enumerate() {
            if let modular::Unit::Choice(names) = spec.unit {
                let name = names.get(n.params[i] as usize).copied().unwrap_or_default();
                all.push(room(PATCHES, &format!("{:?} {}: {name}", n.kind, spec.name)));
            }
        }
    }
    all.into_iter().fold(Room { low: LOW, ..ROOM }, |a, b| Room {
        level: a.level.max(b.level),
        band: a.band.max(b.band),
        moment: a.moment.max(b.moment),
        poles: a.poles.max(b.poles),
        low: a.low.max(b.low),
    })
}

/// Sounds that begin some frames later than they are struck, so that they are
/// sooner there at a higher rate.
const LATE: &[&str] = &["Hard shoulder"];
fn hold(wanted: impl Fn(&Sound) -> bool, play: impl Fn(&Sound, &Whole, Rate, u32) -> Vec<[f32; 2]> + Sync) {
    let only = std::env::var("ONLY").unwrap_or_default();
    let fits = |s: &&Sound| wanted(s) && only.split('|').any(|o| format!("{} {}", s.category, s.name).contains(o));
    let all: Vec<&Sound> = supplied::all().iter().filter(fits).collect();
    assert!(!all.is_empty());
    // To see what chance does and what the rate does.
    let most = std::env::var("STROKES").map_or(96, |n| n.parse().unwrap());
    let found = each(all.len(), |i| {
        let s = all[i];
        let begun = worked();
        let content = s.content().unwrap();
        let rack = content.rack().unwrap();
        let name = format!("{:?} {}", s.sort, s.name);
        let room = parts(s, rack);
        let many = |rate, n| together((0..n).map(|i| look(&play(s, rack, rate, i), rate)).collect());
        let base = play(s, rack, Rate::FILE, 0);
        let own = look(&base, Rate::FILE);
        let tone = pitch(&base, Rate::FILE, None, 0.25).filter(|a| {
            let b = pitch(&base, Rate::FILE, Some(*a), 0.45);
            b.is_some_and(|b| (1200. * (b / a).xlog2()).abs() < 3.)
        });
        let mut noisy: [Option<Seen>; 3] = [None, None, None];
        let mut lines = vec![];
        let mut wrong = vec![];
        for rate in RATES.map(|i| Rate::ALL[i]) {
            let y = play(s, rack, rate, 0);
            let one = compare(&own, &look(&y, rate), room);
            let (mut far, mut strokes) = (one, 1);
            for (n, own) in [6, 24, most].into_iter().zip(&mut noisy) {
                if far.far(room) {
                    strokes = n;
                    far = compare(own.get_or_insert_with(|| many(Rate::FILE, n)), &many(rate, n), room);
                }
            }
            let cents = tone.zip(pitch(&y, rate, tone, 0.25)).map(|(a, b)| 1200. * (b / a).xlog2());
            let begins = [(&base, Rate::FILE), (&y, rate)];
            let begins = begins.map(|(y, r)| first(y).map_or(-1., |n| n as f64 * 1e3 / r.f64()));
            // An effect may leave out what is as quiet as the first frames.
            let treats = matches!(s.sort, Sort::Effect(_) | Sort::Patch(Role::Effect) | Sort::Row);
            let steady = treats || LATE.contains(&s.name);
            let bad = far.far(room) || cents.is_some_and(|c| c.abs() > 0.5) || !steady && (begins[0] - begins[1]).abs() > 0.05;
            lines.push(format!(
                "{} {name:44} {:>9} cents {:>7} begins {:.3} {:.3} {far} of {strokes}, one {one}",
                if bad { "FAR" } else { "MEASURE" },
                rate.name(),
                cents.map_or("none".into(), |c| format!("{c:+.3}")),
                begins[0],
                begins[1]
            ));
            if bad {
                wrong.push(format!("{name} at {}", rate.name()));
            }
        }
        for l in lines {
            println!("{l}");
        }
        println!("TOOK {name:44} {:.2} s", (worked() - begun).as_secs_f64());
        wrong
    });
    let wrong: Vec<String> = found.into_iter().flatten().collect();
    println!("{} of {} sounds and rates are off", wrong.len(), all.len() * 3);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
fn note(s: &Sound, rack: &Whole, rate: Rate, n: u32) -> Vec<[f32; 2]> {
    let key = aim(s.category).unwrap().keys[1];
    plays(rack, &keys(&[key], HARD, 1.5), 1.9, rate, n)
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_instruments_are_the_same_at_every_rate() {
    hold(|s| matches!(s.sort, Sort::Instrument(_)), note);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_patches_are_the_same_at_every_rate() {
    hold(|s| s.sort == Sort::Patch(Role::Instrument), note);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_kits_are_the_same_at_every_rate() {
    hold(
        |s| s.sort == Sort::Kit,
        |_, rack, rate, n| {
            let Some(Voice::Collected(kit, _)) = &rack.voice else {
                panic!("no kit")
            };
            let filled = |i: &usize| kit.pad_model(*i) != 0 || kit.pad_name(*i).is_some();
            let count = (0..128).filter(filled).count();
            let stroke = |g: &(f64, usize, u8)| Key {
                at: g.0,
                ..keys(&[kit.key_of(g.1 % count)], g.2, 0.1)[0]
            };
            let all: Vec<Key> = groove().iter().map(stroke).collect();
            plays(rack, &all, 4., rate, n)
        },
    );
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_effects_are_the_same_at_every_rate() {
    let choirs = [1, 0, 3, 5].map(|i| (Rate::ALL[i], choir(Rate::ALL[i], ENDS, 1.01)));
    hold(
        |s| matches!(s.sort, Sort::Effect(_) | Sort::Patch(Role::Effect) | Sort::Row),
        |_, rack, rate, n| {
            let x = &choirs.iter().find(|c| c.0 == rate).unwrap().1;
            treats(rack, x, rate, n)
        },
    );
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_notes_are_the_same_at_every_rate() {
    hold(
        |s| matches!(s.sort, Sort::Notes | Sort::Patch(Role::Notes)),
        |_, rack, rate, n| {
            let mut rack = rack.clone();
            if rack.voice.is_none() {
                // Its click is noise that is another one with every key.
                let mut organ = instruments::Patch::new(instruments::Kind::Organ);
                assert!(organ.set("percussion.click", 0.) && organ.set("percussion.click_off", 0.));
                rack.voice = Some(Voice::Collected(Box::new(organ), vec![]));
            }
            plays(&rack, &phrase(), 6., rate, n * 2)
        },
    );
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn supplied_modulators_are_the_same_at_every_rate() {
    hold(
        |s| matches!(s.sort, Sort::Modulator(_)),
        |_, rack, rate, n| {
            // It turns the right side up and down, which goes straight from one
            // tick to the next. A gain in decibels would bend the way, and so
            // would the ends of a setting.
            let [_, mut with] = under(rack).unwrap();
            let gain = &mut with.sound.modules[0];
            (gain.params[0], gain.params[1]) = (0., -0.5);
            let route = &mut with.modulation.list[0].routes[0];
            route.amount = 0.2;
            route.to = Param::Module {
                module: gain.id,
                kind: gain.kind,
                param: 1,
            };
            let y = plays(&with, &keys(&[60], HARD, 3.), 4., rate, n);
            y.into_iter().map(|f| [f[1]; 2]).collect()
        },
    );
}
