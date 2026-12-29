// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const SECOND: f64 = RATE as f64;

fn stamp(hour: u8, minute: u8, second: u8, frame: u8) -> Stamp {
    Stamp {
        hour,
        minute,
        second,
        frame,
    }
}

#[test]
fn every_frame_of_a_day_has_one_time_code() {
    for rate in Rate::ALL {
        let mut last = Stamp::of(rate, -1);
        assert_eq!(last, stamp(23, 59, 59, rate.count() as u8 - 1));
        for n in 0..rate.day() {
            let s = Stamp::of(rate, n);
            assert_eq!(s.frame(rate), Some(n));
            // It counts up by one, or on to the next second.
            let next = if s.frame == 0 || s.second != last.second {
                (s.frame == 0 || s.frame == 2 && rate == Rate::Drop) && s.second != last.second
            } else {
                s.frame == last.frame + 1
            };
            assert!(next, "{rate:?} {last:?} {s:?}");
            last = s;
        }
        assert_eq!(Stamp::of(rate, rate.day()), Stamp::default());
        assert_eq!(stamp(0, 0, 0, rate.count() as u8).frame(rate), None);
        assert_eq!(stamp(24, 0, 0, 0).frame(rate), None);
    }
}

#[test]
fn dropped_numbers_keep_to_the_clock_on_the_wall() {
    let r = Rate::Drop;
    // Two numbers less in nine minutes of ten.
    let count = |s: Stamp| s.frame(r).unwrap();
    assert_eq!(count(stamp(0, 0, 59, 29)) + 1, count(stamp(0, 1, 0, 2)));
    assert_eq!(stamp(0, 1, 0, 0).frame(r), None);
    assert_eq!(stamp(0, 59, 0, 1).frame(r), None);
    assert_eq!(count(stamp(0, 10, 0, 0)), 17_982);
    assert_eq!(count(stamp(1, 0, 0, 0)), 107_892);
    // Over ten minutes and over an hour it is off by less than a frame, where
    // counting every number would be 18 and 108 late.
    for (code, real) in [(stamp(0, 10, 0, 0), 600.), (stamp(1, 0, 0, 0), 3_600.)] {
        let off = count(code) as f64 - real * r.speed();
        assert!(off.abs() < 0.2, "{off}");
        let plain = code.frame(Rate::F2997).unwrap() as f64 - real * r.speed();
        assert!((plain - real * 0.03).abs() < 0.2, "{plain}");
    }
}

#[test]
fn messages_come_back_as_they_were_sent() {
    // The bytes as the standard has them: 01:37:52:16 at 29.97 drop.
    let s = stamp(1, 37, 52, 16);
    let all: Vec<_> = (0..8).map(|k| s.piece(Rate::Drop, k)).collect();
    let want = [0x00, 0x11, 0x24, 0x33, 0x45, 0x52, 0x61, 0x74];
    assert_eq!(all, want.map(|x| [0xf1, x]));
    let whole = [0xf0, 0x7f, 0x7f, 1, 1, 0x41, 37, 52, 16, 0xf7];
    assert_eq!(s.whole(Rate::Drop), whole);
    for (rate, code) in Rate::ALL.into_iter().zip([0u8, 1, 2, 3, 3]) {
        for n in [0, 1, 1_799, 1_800, 17_981, 17_982, 107_892, rate.day() - 1] {
            let s = Stamp::of(rate, n);
            let w = s.whole(rate);
            assert_eq!(Stamp::read(w[5], w[6], w[7], w[8]), (s, code));
            let h: Vec<u8> = (0..8).map(|k| s.piece(rate, k)[1] & 15).collect();
            let v = |k: usize| h[k] | h[k + 1] << 4;
            assert_eq!(Stamp::read(v(6), v(4), v(2), v(0)), (s, code));
        }
    }
    assert_eq!(Rate::of(3, Rate::F2997), Rate::F2997);
    assert_eq!(Rate::of(3, Rate::F25), Rate::F30);
    assert_eq!(Stamp::parse("1:02:3;4"), Some(stamp(1, 2, 3, 4)));
    assert_eq!(Stamp::parse("90 5"), Some(stamp(0, 0, 90, 5)));
    assert_eq!(Stamp::parse("1:2:3:4:5"), None);
    assert_eq!(Stamp::parse("ten"), None);
    assert_eq!(stamp(1, 2, 3, 4).text(Rate::Drop), "01:02:03;04");
}

/// Everything a reel says up to a frame.
fn say(reel: &mut Reel, until: f64) -> Vec<(f64, Vec<u8>)> {
    let mut out = vec![];
    loop {
        let (at, bytes) = reel.next();
        if at >= until {
            return out;
        }
        reel.done();
        out.push((at, bytes));
    }
}
/// Hear those messages, each up to 1 ms late.
fn hear(chase: &mut Chase, base: Instant, said: &[(f64, Vec<u8>)]) -> usize {
    let mut jumps = 0;
    for (k, (at, bytes)) in said.iter().enumerate() {
        let late = (k * 7 % 11) as f64 * 1e-4;
        let at = base + Duration::from_secs_f64(at / SECOND + late);
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let word = if rest[0] == 0xf0 {
                let word = Word::Whole([rest[5], rest[6], rest[7], rest[8]]);
                rest = &rest[10..];
                word
            } else {
                let word = Word::Piece(rest[1]);
                rest = &rest[2..];
                word
            };
            jumps += usize::from(chase.feed(at, word));
        }
    }
    jumps
}

#[test]
fn every_rate_is_followed_from_wherever_it_is_heard() {
    let base = Instant::now() + Duration::from_secs(5);
    for rate in Rate::ALL {
        // The song begins at an hour, as it is done with film.
        let start = stamp(1, 0, 0, 0).frame(rate).unwrap();
        let tape = Tape { rate, start };
        // It plays from some place in the middle, over a full ten minutes and
        // a full hour for the kind that drops numbers.
        for from in [0., 12.345, 598.7, 3_598.9] {
            let from = from * SECOND;
            let mut reel = Reel::new(tape, None, from);
            let said = say(&mut reel, from + 5. * SECOND);
            // Four messages a frame, and the whole code once, at first.
            let gaps = said.windows(2).map(|w| (w[1].0 - w[0].0) / SECOND);
            for gap in gaps {
                assert!((gap * rate.speed() * 4. - 1.).abs() < 1e-6, "{gap}");
            }
            assert_eq!(said[0].1.len(), 12);
            assert!(said[1..].iter().all(|m| m.1.len() == 2));
            let mut chase = Chase::new(rate);
            assert!(!chase.locked(base, 1_000));
            // Someone who listens later finds the place within two times
            // eight messages.
            assert_eq!(hear(&mut chase, base, &said[3..19]), 0);
            let at = |x: f64| base + Duration::from_secs_f64(x / SECOND);
            assert!(chase.locked(at(said[18].0), 4), "{rate:?}");
            assert_eq!(hear(&mut chase, base, &said[19..]), 0);
            assert_eq!((chase.rate, chase.missed), (rate, 0));
            let now = from + 5. * SECOND;
            let place = tape.place(chase.frame(at(now)).unwrap());
            let off = (place - now) / SECOND * 1e3;
            // Half a millisecond late on average is all it can know.
            assert!((off + 0.5).abs() < 0.2, "{rate:?}: {off} ms");
            assert!((chase.speed().unwrap() - 1.).abs() < 1e-3);
        }
    }
}

#[test]
fn lost_messages_are_bridged_for_as_long_as_it_was_said() {
    let base = Instant::now() + Duration::from_secs(5);
    let at = |x: f64| base + Duration::from_secs_f64(x / SECOND);
    let tape = Tape {
        rate: Rate::F25,
        start: 0,
    };
    let said = say(&mut Reel::new(tape, None, 0.), 20. * SECOND);
    let mut chase = Chase::new(Rate::F25);
    // One in five is lost, and then all of them for four frames.
    let some = said[..500].iter().enumerate();
    let some: Vec<_> = some.filter(|(k, _)| *k < 40 || k % 5 != 2).collect();
    let some: Vec<_> = some.into_iter().map(|p| p.1.clone()).collect();
    // The code before the first message is the only jump.
    assert_eq!(hear(&mut chase, base, &some), 1);
    assert!((90..=93).contains(&chase.missed), "{}", chase.missed);
    let last = some.last().unwrap().0;
    let frame = SECOND / 25.;
    assert!(chase.locked(at(last + 3.9 * frame), 4));
    assert!(!chase.locked(at(last + 5. * frame), 4));
    let off = tape.place(chase.frame(at(last + 4. * frame)).unwrap()) - last - 4. * frame;
    assert!(off.abs() < SECOND * 0.001, "{off}");
    // It goes on without having to look for the place again, and is held once
    // the eight messages of a whole time code have said the same.
    assert_eq!(hear(&mut chase, base, &said[517..520]), 0);
    assert!(!chase.locked(at(said[519].0), 4));
    let off = tape.place(chase.frame(at(said[519].0)).unwrap()) - said[519].0;
    assert!(off.abs() < SECOND * 0.001, "{off}");
    assert_eq!(hear(&mut chase, base, &said[520..530]), 0);
    assert!(chase.locked(at(said[529].0), 4));
    // A jump without a word is found out, and the new place within two rounds.
    let there = Tape {
        rate: Rate::F25,
        start: 50_000,
    };
    let more = say(&mut Reel::new(there, None, said[530].0), 30. * SECOND);
    let more: Vec<_> = more
        .into_iter()
        .map(|(t, b)| (t, b[b.len() - 2..].to_vec()))
        .collect();
    assert!(hear(&mut chase, base, &more[1..20]) >= 1);
    assert!(chase.locked(at(more[19].0), 4));
    let off = there.place(chase.frame(at(more[19].0)).unwrap()) - more[19].0;
    assert!(off.abs() < SECOND * 0.002, "{off}");
    // The whole of it, at a standstill.
    let parked = stamp(2, 0, 0, 7);
    let word = Word::Whole([0x22, 0, 0, 7]);
    assert!(chase.feed(at(40. * SECOND), word));
    assert_eq!(chase.parked, Some(parked));
    assert!(!chase.locked(at(40. * SECOND), 4));
    // Numbers that do not exist are nobody's.
    assert!(!chase.feed(at(41. * SECOND), Word::Whole([0x22, 60, 0, 7])));
    assert_eq!(chase.parked, Some(parked));
}

#[test]
fn a_loop_is_a_jump_and_a_song_may_begin_before_midnight() {
    let tape = Tape {
        rate: Rate::F30,
        start: 0,
    };
    let lap = Some(Lap {
        from: 48_000,
        to: 144_000,
    });
    let said = say(&mut Reel::new(tape, lap, 0.), 6.9 * SECOND);
    let jumps: Vec<_> = said.iter().filter(|m| m.1.len() > 2).collect();
    let at: Vec<f64> = jumps.iter().map(|m| m.0).collect();
    assert_eq!(at, [0., 144_000., 240_000.]);
    for m in &jumps[1..] {
        assert_eq!(m.1[5..9], [0x60, 0, 1, 0]);
    }
    // Ten seconds before the day is over.
    let tape = Tape {
        rate: Rate::F25,
        start: Rate::F25.day() - 250,
    };
    assert_eq!(tape.at(10. * SECOND), Rate::F25.day() as f64);
    let place = tape.place(5.);
    assert!((place - 10.2 * SECOND).abs() < 1e-6, "{place}");
    assert!(tape.place(tape.start as f64 - 25.) + SECOND < 1e-6);
}
