// SPDX-License-Identifier: GPL-3.0-or-later
//! Inputs of the audio device as the key of single devices.
use super::*;
use crate::audio::{io::claims, plugins::Tap};
use sound::Kind;

fn press(jack: Jack) -> Module {
    let mut m = Module::new(Kind::CompPlus);
    m.id = 3;
    for (name, v) in [
        ("Key", 1.),
        ("Threshold", -40.),
        ("Ratio", 50.),
        ("Attack", 0.02),
        ("Release", 5.),
    ] {
        set(&mut m, name, v);
    }
    m.tap = Some(Tap::input(jack));
    m
}
fn tone(modules: Vec<Module>) -> Track {
    let mut t = track("Tone", 60_000, |_| 0.5);
    t.lane.sound = sound::Patch {
        enabled: true,
        modules,
        ..Default::default()
    };
    t
}

#[test]
fn an_input_of_the_device_is_the_key_of_one_device() -> Result<()> {
    // Input 4 has a burst of its own, at a time of the device.
    let d = taped(2, 4, 256);
    let burst = 20_000..24_000u64;
    let on = burst.clone();
    d.bench().air = Some(Box::new(move |at, c| {
        f32::from(c == 3 && on.contains(&at)) * 0.9
    }));
    let s = song(vec![tone(vec![press(Mono(3))]), {
        let mut t = tone(vec![]);
        t.lane.routing.output = Output::Off;
        t
    }]);
    assert!(s.tracks[0].lane.sound.valid());
    let all = claims::inputs(&s);
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].jack, all[0].volts), (Mono(3), false));
    assert!(all[0].name.ends_with("key input"), "{}", all[0].name);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    d.run(50_000);
    let from = zero(&p);
    let out = pair(&d, 0);
    let low: Vec<usize> = (from + 200..45_000)
        .filter(|&i| out[i][0] < 0.25)
        .collect();
    let (first, last) = (low[0], *low.last().unwrap());
    // As late as what waits for the speakers, for as long as it lasts.
    assert_eq!(first as u64 - burst.start, bay::HEAD as u64);
    assert!((last - first).abs_diff(4_000) < 600, "{first} {last}");
    assert_eq!(low.len(), last - first + 1);
    assert_eq!(d.bench().allocated, 0);
    assert!(p.stats.underruns.load(Relaxed) == 0);
    Ok(())
}
/// The input comes to the same frame, however many threads work out the tracks.
#[test]
fn keys_from_an_input_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut first: Option<Vec<[f32; 2]>> = None;
    for threads in [1, 2, 3, 4, 8] {
        crate::audio::pool::FORCED.set(threads);
        let d = taped(2, 4, 256);
        d.bench().air = Some(Box::new(|at, c| {
            f32::from((20_000 + 3_000 * c as u64..24_000 + 3_000 * c as u64).contains(&at)) * 0.9
        }));
        let second = Module {
            id: 4,
            ..press(Mono(1))
        };
        let s = song(vec![
            tone(vec![press(Mono(3)), second]),
            tone(vec![press(Mono(2))]),
        ]);
        let rig = d.rig();
        let p = play(&rig, &s)?;
        d.run(50_000);
        crate::audio::pool::FORCED.set(0);
        assert!(zero(&p) < 15_000);
        let out = pair(&d, 0)[19_000..48_000].to_vec();
        let one = first.get_or_insert_with(|| out.clone());
        assert!(out.iter().any(|f| f[0] != out[0][0]));
        assert!(*one == out, "{threads} threads");
    }
    Ok(())
}
#[test]
fn a_mix_without_the_device_says_what_it_needs() -> Result<()> {
    let s = song(vec![tone(vec![press(Mono(1))])]);
    assert!(!crate::audio::io::bay::needs(&s).is_empty());
    // One that is off, or that does not listen, needs nothing.
    let mut off = s.clone();
    off.tracks[0].lane.sound.modules[0].on = false;
    assert!(crate::audio::io::bay::needs(&off).is_empty());
    let mut own = s.clone();
    set(&mut own.tracks[0].lane.sound.modules[0], "Key", 0.);
    assert!(crate::audio::io::bay::needs(&own).is_empty());
    assert!(claims::inputs(&own).is_empty());
    Ok(())
}
