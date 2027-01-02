// SPDX-License-Identifier: GPL-3.0-or-later
//! The test tone on a device that is not there, frame by frame.
use super::{
    double::{channel, Double},
    *,
};
use crate::audio::tests::wait;

fn peak(all: &[f32]) -> f32 {
    all.iter().fold(0f32, |a, x| a.max(x.abs()))
}
fn db(x: f32) -> f64 {
    20. * f64::from(x).xlog10()
}
/// Callbacks until it is over, and what they played.
fn rest(d: &Double, tone: &mut Tone) -> Vec<f32> {
    let mut all = vec![];
    wait("the tone does not end", || {
        d.wait(128);
        all.extend(d.turn());
        tone.poll().is_some_and(|r| r.is_ok())
    });
    all
}

#[test]
fn it_comes_and_goes_left_then_right_at_the_level_that_is_stated() -> Result<()> {
    for rate in [44_100, 48_000, 96_000] {
        let d = Double::new(6, 0);
        d.bench().rate = rate;
        let rig = d.rig();
        let mut tone = Tone::start(&rig, Jack::Pair(2), FIRST)?;
        let (swell, half) = (rate as usize, rate as usize * 5 / 4);
        let all = d.run(4 * half);
        for c in [0, 1, 4, 5] {
            assert!(channel(&all, 6, c).iter().all(|x| *x == 0.), "output {c}");
        }
        let sides = [channel(&all, 6, 2), channel(&all, 6, 3)];
        for turn in 0..4 {
            let (on, off) = (turn % 2, 1 - turn % 2);
            let part = turn * half..(turn + 1) * half;
            let heard = &sides[on][part.clone()];
            assert!(sides[off][part].iter().all(|x| *x == 0.), "one side at a time");
            assert!(heard[swell..].iter().all(|x| *x == 0.), "silence in between");
            let top = db(peak(heard));
            assert!((top - f64::from(FIRST)).abs() < 0.1, "{top} dB at {rate}");
            // It begins at nothing and is loudest in the middle.
            let tenth = swell / 10;
            assert!(peak(&heard[..tenth]) < peak(heard) * 0.11);
            assert!(peak(&heard[9 * tenth..]) < peak(heard) * 0.11);
            assert!(peak(&heard[4 * tenth..6 * tenth]) == peak(heard));
            let up = heard[..swell].windows(2).filter(|w| w[0] <= 0. && w[1] > 0.);
            assert!(up.count().abs_diff(PITCH as usize) <= 1);
        }
        tone.stop();
        rest(&d, &mut tone);
        assert_eq!(d.bench().allocated, 0);
    }
    Ok(())
}

#[test]
fn it_is_never_louder_than_the_last_level_and_never_leaps() -> Result<()> {
    let d = Double::new(2, 0);
    let rig = d.rig();
    let mut tone = Tone::start(&rig, Jack::Pair(0), LEVELS[0])?;
    let mut all = d.run(24_000);
    for level in [LEVELS[4], LEVELS[0], 0, 40, i32::MAX] {
        tone.set(level);
        all.extend(d.run(60_000));
    }
    let top = db(peak(&all));
    assert!((top - f64::from(LEVELS[4])).abs() < 0.1, "{top} dB");
    // The end is a fade as well, and then there is nothing at all.
    d.run(20_000);
    tone.stop();
    assert!(tone.stopping());
    tone.set(LEVELS[4]);
    let end = rest(&d, &mut tone);
    assert!(end.len() < 2 * 9_600, "{} samples more", end.len());
    all.extend(end);
    let side = channel(&all, 2, 0);
    // As steep as the wave itself at its loudest, with what a fade adds.
    let steep = gain(LEVELS[4]) * std::f64::consts::TAU * f64::from(PITCH) / 48_000.;
    let leap = side.windows(2).fold(0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(f64::from(leap) < steep * 1.02, "{leap} over {steep}");
    assert_eq!(*side.last().unwrap(), 0.);
    assert_eq!(peak(&d.turn()), 0.);
    Ok(())
}

#[test]
fn a_connector_with_one_channel_has_it_all_the_time_at_the_same_level() -> Result<()> {
    let d = Double::new(3, 0);
    let rig = d.rig();
    let tone = Tone::start(&rig, Jack::Mono(2), FIRST)?;
    let all = d.run(120_000);
    let side = channel(&all, 3, 2);
    for turn in side.chunks(60_000).take(2) {
        assert!((db(peak(turn)) - f64::from(FIRST)).abs() < 0.1);
    }
    assert_eq!(peak(&channel(&all, 3, 0)) + peak(&channel(&all, 3, 1)), 0.);
    drop(tone);
    let none = Tone::start(&rig, Jack::Pair(2), FIRST).err();
    assert!(none.unwrap().to_string().contains("not there"));
    Ok(())
}

#[test]
fn the_meter_goes_by_what_the_device_has_taken() -> Result<()> {
    let d = Double::new(2, 0);
    let rig = d.rig();
    let tone = Tone::start(&rig, Jack::Pair(0), FIRST)?;
    assert_eq!(tone.levels(), [0.; 2]);
    let mut seen = [0f32; 2];
    for block in 0..120_000 / 128 {
        d.run(128);
        let [l, r] = tone.levels();
        assert!(l == 0. || r == 0.);
        let right = block * 128 >= 60_000;
        assert!(if right { l < 1e-3 } else { r == 0. });
        seen = [seen[0].max(l), seen[1].max(r)];
    }
    for x in seen {
        assert!((db(x) - f64::from(FIRST)).abs() < 0.1, "{x}");
    }
    Ok(())
}

/// The monitors change nothing about it, and a song that plays beside it is
/// heard as it is.
#[test]
fn it_goes_past_the_monitors_and_no_mix_has_it() -> Result<()> {
    let d = Double::new(2, 0);
    let rig = d.rig();
    let mut section = Section::default();
    (section.main.level, section.main.dim) = (-20., true);
    rig.wire(section);
    let tone = Tone::start(&rig, Jack::Pair(0), FIRST)?;
    let all = d.run(60_000);
    assert!((db(peak(&all)) - f64::from(FIRST)).abs() < 0.1);
    d.bench().gone = true;
    d.fail();
    assert!(rig.tick().is_some());
    let mut tone = tone;
    assert!(tone.poll().unwrap().is_err(), "the device is gone");
    Ok(())
}
