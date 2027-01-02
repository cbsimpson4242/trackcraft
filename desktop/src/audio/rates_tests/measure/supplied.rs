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

/// Seconds between two strokes of the same sound, where several are heard.
const APART: f64 = 4.;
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
        let at = u64::from(n) * 4 * rate.u64() + (i * 256) as u64;
        let flat = block.as_flattened_mut();
        patch.process(flat, &[], at);
        devices.process(flat, at);
    }
    y.split_off(late)
}
/// The same as `room` for those of the library.
const SOUNDS: &[(&str, Room)] = &[];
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
    all.into_iter().fold(ROOM, |a, b| Room {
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
    let most = std::env::var("STROKES").map_or(24, |n| n.parse().unwrap());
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
        let mut noisy: [Option<Seen>; 2] = [None, None];
        let mut lines = vec![];
        let mut wrong = vec![];
        for rate in RATES.map(|i| Rate::ALL[i]) {
            let y = play(s, rack, rate, 0);
            let one = compare(&own, &look(&y, rate), room);
            let (mut far, mut strokes) = (one, 1);
            for (n, own) in [6, most].into_iter().zip(&mut noisy) {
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
    plays(rack, &keys(&[key], HARD, 1.5), 2.5, rate, n)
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
                assert!(organ.set("click", 0.) && organ.set("click_off", 0.));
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
