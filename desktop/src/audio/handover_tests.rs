// SPDX-License-Identifier: GPL-3.0-or-later
//! Playbacks that begin at a moment and follow each other on one device. The
//! device is a test that calls back whenever it says it does.
use super::super::{device_tests::allocations, simulated::Output, *};
use std::time::{Duration, Instant};

const HZ: f64 = 330.;
fn song(frames: u64) -> Result<Session> {
    let track = session::create("Tone".into(), |w| {
        for n in 0..frames {
            let x = (std::f64::consts::TAU * HZ * n as f64 / RATE as f64).sin();
            w.write_sample(x as f32 / 2.)?;
            w.write_sample(x as f32 / 4.)?;
        }
        Ok(())
    })?;
    Ok(Session {
        tracks: vec![track],
        master: 1.,
        ..Session::default()
    })
}
fn after(base: Instant, frames: f64) -> Instant {
    base + Duration::from_secs_f64(frames / RATE as f64)
}
/// So many callbacks of `block` frames from the one numbered `from` on. Each
/// comes a little late, by up to a third of its length.
fn run(out: &mut Output, base: Instant, from: usize, count: usize, block: usize) -> Vec<f32> {
    let mut heard = vec![];
    for k in from..from + count {
        let late = (k * 7919 % 97) as f64 / 97. * block as f64 / 3.;
        let at = after(
            base,
            (k * block) as f64 + if k % 5 == 0 { 0. } else { late },
        );
        heard.extend(out.play(block, at));
    }
    heard
}
fn begin(at: Instant) -> takes::Roll {
    takes::Roll {
        begin: Some(Begin::At(at)),
        ..Default::default()
    }
}
/// The largest change from one frame to the next.
fn step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
}

#[test]
fn a_playback_begins_with_the_very_frame_of_its_moment() -> Result<()> {
    let s = song(96_000)?;
    let base = Instant::now() + Duration::from_secs(60);
    let (_p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let plain = run(&mut out, base, 0, 100, 256);
    for wait in [0usize, 1, 255, 256, 10_000, 13_333] {
        let roll = begin(after(base, wait as f64));
        let (p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
        let mut got = run(&mut out, base, 0, 20, 256);
        let clock = p.clock();
        if wait > 6_000 {
            // It has a clock already, which says how long it still takes.
            assert_eq!(p.position(), 0);
            let count = clock.count_at(after(base, wait as f64 - 4_800.)).unwrap();
            assert!((count + 4_800.).abs() < 1.5, "{count}");
        }
        got.extend(run(&mut out, base, 20, 60, 256));
        assert!(got[..wait].iter().all(|x| *x == 0.));
        let rest = got.len() - wait;
        assert_eq!(got[wait..], plain[..rest], "after {wait}");
        let count = clock.count_at(after(base, 80. * 256.)).unwrap();
        assert!((count - (80 * 256 - wait) as f64).abs() < 90., "{count}");
        assert_eq!(p.performed(), rest as u64);
    }
    // A device that says how long its sound takes is asked so much sooner.
    let roll = begin(after(base, 10_000.));
    let (p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    out.delay(1_200);
    let got = run(&mut out, base, 0, 60, 256);
    assert_eq!(got[8_800..], plain[..got.len() - 8_800]);
    assert_eq!(p.latency(), 1_200.);
    // Where a device was slow to open, what is missed is left out.
    let roll = begin(base - Duration::from_millis(187));
    let (p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    let got = run(&mut out, base, 0, 60, 256);
    let from = got.iter().position(|x| *x != 0.).unwrap();
    assert!(from < 4_096, "{from}");
    let from = from + 256;
    assert_eq!(got[from..], plain[8_976 + from..][..got.len() - from]);
    assert_eq!(p.performed(), 8_976 + 60 * 256);
    Ok(())
}

#[test]
fn one_follows_another_on_the_frame_and_without_a_step() -> Result<()> {
    let s = song(480_000)?;
    let base = Instant::now() + Duration::from_secs(60);
    let (_p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let plain = run(&mut out, base, 0, 300, 512);
    let most = step(&plain) * 1.0001;
    // The same song at the same place: nobody can tell.
    let (mut a, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut got = run(&mut out, base, 0, 30, 512);
    let mut next = s.clone();
    next.bpm = Bpm::whole(97);
    let turn = 20_001;
    let mut b = a
        .hand_over(&next, turn, false, None, Default::default(), turn as f64)?
        .unwrap();
    got.extend(run(&mut out, base, 30, 5, 512));
    assert_eq!((b.performed(), b.faded()), (turn, 0));
    let clock = b.clock();
    let count = clock.count_at(after(base, 35. * 512.)).unwrap();
    assert!((count - 35. * 512.).abs() < 180., "{count}");
    got.extend(run(&mut out, base, 35, 65, 512));
    let apart = got.iter().zip(&plain).map(|(a, b)| (a - b).abs());
    assert!(apart.fold(0., f32::max) < 1e-6);
    assert_eq!((b.performed(), b.faded()), (100 * 512, 1));
    a.stop()?;
    drop(a);
    // Another place: from the turn on it is the new one, and the way there
    // is as smooth as the tone itself, but for the two of them together.
    let (count, to) = (52_000u64, 200_000u64);
    let mut c = b
        .hand_over(
            &s,
            to - BLEND,
            false,
            None,
            Default::default(),
            (count - BLEND) as f64,
        )?
        .unwrap();
    let mut got = run(&mut out, base, 100, 60, 512);
    let at = (count - 100 * 512) as usize;
    let (_p, mut fresh) = Playback::simulated(&s, to, false, RATE)?;
    let want = run(&mut fresh, base, 0, 50, 512);
    assert_eq!(got[at..][..20_000], want[..20_000]);
    assert!(step(&got) < most + 0.004, "{} {most}", step(&got));
    assert_eq!(c.faded(), 1);
    b.stop()?;
    // Late, while the device already waits: what is missed is left out.
    let now = c.performed();
    let mut d = c
        .hand_over(
            &s,
            now - 6_000,
            false,
            None,
            Default::default(),
            now as f64 - 6_000.,
        )?
        .unwrap();
    got = run(&mut out, base, 160, 40, 512);
    assert!(step(&got) < most * 1.01);
    assert_eq!((d.faded(), d.performed()), (1, now + 40 * 512));
    // One that has reached its end is followed at once.
    let (mut e, mut out) = Playback::simulated(&s, 479_000, false, RATE)?;
    run(&mut out, base, 0, 1, 512);
    let _f = e
        .hand_over(&s, 0, false, None, Default::default(), 1e6)?
        .unwrap();
    let got = run(&mut out, base, 1, 10, 512);
    assert!(got[4 * 512..].iter().any(|x| *x != 0.));
    // And one that is over has nothing to hand on.
    let (mut e, mut out) = Playback::simulated(&s, 479_990, false, RATE)?;
    run(&mut out, base, 0, 4, 512);
    assert!(e.done());
    assert!(e
        .hand_over(&s, 0, false, None, Default::default(), 0.)?
        .is_none());
    Ok(())
}

#[test]
fn a_device_that_is_slow_to_get_going_does_not_move_the_start() -> Result<()> {
    let s = song(96_000)?;
    let base = Instant::now() + Duration::from_secs(60);
    let (_p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let plain = run(&mut out, base, 0, 60, 256);
    // It takes its first two blocks at once, and half a second later goes on.
    let roll = begin(after(base, 48_000.));
    let (_p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    let mut got = run(&mut out, base, 0, 2, 256);
    got.extend(run(&mut out, after(base, 24_000.), 2, 150, 256));
    assert!(got[..24_000].iter().all(|x| *x == 0.));
    assert_eq!(got[24_000..][..10_000], plain[..10_000]);
    Ok(())
}

#[test]
fn the_count_of_a_device_goes_on_whoever_plays_and_shows_what_waits() -> Result<()> {
    let s = song(480_000)?;
    let base = Instant::now() + Duration::from_secs(60);
    let (mut a, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    // A queue of 1,024 frames, of which every callback fills what is free: a
    // late one more, and the next one less. The sound is heard on time.
    let clock = a.clock();
    let mut asked = 0;
    for (k, free) in [1_024, 256, 700, 256, 512, 256].into_iter().enumerate() {
        if k == 5 {
            a.steer(0.002);
        }
        out.play(free, after(base, (asked + free - 1_024) as f64));
        let h = clock.heard().unwrap();
        let due = after(base, asked as f64);
        let off = h.at.max(due) - h.at.min(due);
        assert!(off < Duration::from_micros(2), "{k}: {off:?}");
        assert!((h.device - asked as f64).abs() < 0.01, "{h:?}");
        assert_eq!(h.pace, if k == 5 { 1.002 } else { 1. });
        asked += free;
    }
    // The playback that follows knows the device as soon as it is heard.
    let count = asked as f64;
    let b = a.hand_over(&s, 100_000, false, None, Default::default(), count)?;
    let clock = b.unwrap().clock();
    out.play(256, after(base, (asked + 256 - 1_024) as f64));
    let h = clock.heard().unwrap();
    assert!((h.device - count).abs() < 3., "{h:?} {count}");
    assert!((h.frame - 100_000.).abs() < 3., "{h:?}");
    Ok(())
}

#[test]
fn nothing_is_allocated_or_freed_while_one_follows_another() -> Result<()> {
    let s = song(480_000)?;
    let base = Instant::now() + Duration::from_secs(60);
    let roll = begin(after(base, 3_000.));
    let (mut a, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    a.steer(0.002);
    let mut data = vec![0f32; 512];
    let mut call = |out: &mut Output, k: usize| {
        out.waits(256);
        out.fill_at(&mut data, after(base, k as f64 * 256.))
    };
    let mut count = 0;
    for k in 0..40 {
        count += allocations(|| call(&mut out, k));
    }
    let mut b = a
        .hand_over(&s, 9_000, false, None, Default::default(), 9_000.)?
        .unwrap();
    for k in 40..80 {
        count += allocations(|| call(&mut out, k));
    }
    assert_eq!((count, b.faded()), (0, 1));
    Ok(())
}
