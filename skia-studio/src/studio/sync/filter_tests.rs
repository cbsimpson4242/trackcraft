// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::time::Duration;

/// Small repeatable numbers between minus one and one.
fn noise(n: u64) -> f64 {
    let x = (n as u32 ^ 0x9e37).wrapping_mul(0x85eb_ca6b);
    ((x ^ x >> 15).wrapping_mul(0xc2b2_ae35) >> 8) as f64 / (1 << 23) as f64 - 1.
}
/// Ticks at 120 BPM, each off by up to `wobble` seconds, and after `turn`
/// of them at another tempo. Gives the worst error of the tempo in percent
/// and of the place in milliseconds, from the given tick on.
fn run(wobble: f64, bpm: f64, turn: u64, from: u64) -> (Line, f64, f64) {
    let base = Instant::now() + Duration::from_secs(9);
    let when = |k: f64| {
        let turn = turn as f64;
        k.min(turn) / 48. + (k - turn).max(0.) * 2.5 / bpm
    };
    let mut line = Line::new(TICKS);
    let (mut tempo, mut place) = (0f64, 0f64);
    for k in 0..turn + 1_000 {
        let at = when(k as f64) + noise(k) * wobble;
        line.add(base + Duration::from_secs_f64(at), k as f64);
        if k >= turn + from {
            let period = line.period().unwrap();
            tempo = tempo.max((2.5 / bpm / period - 1.).abs() * 100.);
            let now = base + Duration::from_secs_f64(when(k as f64 + 0.5));
            let off = (line.at(now).unwrap().0 - k as f64 - 0.5) * period;
            place = place.max(off.abs() * 1e3);
        }
    }
    (line, tempo, place)
}

#[test]
fn a_steady_clock_is_followed_tightly_and_a_wobbly_one_calmly() {
    println!("wobble   jitter   catch   tempo off by   beat off by");
    let mut all = vec![];
    for wobble in [0.0001, 0.0005, 0.002, 0.005, 0.008] {
        let (line, tempo, place) = run(wobble, 120., 0, 200);
        let jitter = line.jitter();
        println!(
            "±{:.1} ms  {:.2} ms  {:.1} s  {tempo:.3} %  {place:.2} ms",
            wobble * 1e3,
            jitter * 1e3,
            catch(jitter)
        );
        // Evenly spread noise has a root mean square of its size by √3.
        assert!((jitter / wobble * 3f64.sqrt() - 1.).abs() < 0.15);
        // Of each message's own error, little gets through.
        assert!(place < wobble * 1e3 * 0.5, "{place} ms of {wobble}");
        all.push((line, tempo, place));
    }
    assert!(all[0].2 < 0.05 && all[4].2 < 2.);
    assert!(all[0].1 < 0.02 && all[4].1 < 0.15);
    assert_eq!(catch(0.0001), QUICK);
    assert_eq!(catch(all[4].0.jitter()), CALM);
}

#[test]
fn a_new_tempo_is_seen_within_a_beat() {
    for wobble in [0.0001, 0.001, 0.003] {
        // From two beats after the change it is known again.
        let (_, tempo, _) = run(wobble, 133., 400, 48);
        assert!(tempo < 40. * wobble * 10., "±{wobble}: {tempo} %");
        let (_, tempo, place) = run(wobble, 121., 400, 200);
        assert!(tempo < 0.12 && place < 2., "±{wobble}: {tempo} % {place}");
    }
}

#[test]
fn it_begins_with_a_guess_and_gives_up_what_was_before() {
    let base = Instant::now();
    let at = |ms: u64| base + Duration::from_millis(ms);
    let mut line = Line::new(CODE);
    assert!(line.at(base).is_none());
    line.start(at(10), 100., 0.01);
    assert_eq!(line.period(), None);
    assert!((line.at(at(60)).unwrap().0 - 105.).abs() < 1e-9);
    assert!((line.at(at(0)).unwrap().0 - 99.).abs() < 1e-9);
    for k in 1..40 {
        // One in four is missing. The count knows.
        if k % 4 != 0 {
            line.add(at(10 + 10 * k), 100. + k as f64);
        }
    }
    assert!((line.period().unwrap() - 0.01).abs() < 1e-9);
    assert!((line.at(at(1010)).unwrap().0 - 200.).abs() < 1e-6);
    line.clear();
    assert!(line.period().is_none() && line.last().is_none() && line.len() == 0);
}
