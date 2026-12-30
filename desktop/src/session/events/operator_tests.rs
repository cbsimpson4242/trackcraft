// SPDX-License-Identifier: GPL-3.0-or-later
//! Operators on events: when they play, how often, and what is left of the
//! fades around them.
use super::*;
use crate::session::notefx::Occurrence;
use crate::{
    audio::tests::render,
    session::{
        clips::Looping,
        edits::Cut,
        level::Fade,
        stretch::Progress,
        takes::Place,
        tempo::{self, Point as Beat},
    },
};

const P: Place = Place::Clip(0);
/// Length of an event in most of these tests, and of the loop of eight.
const LEN: u64 = 3_000;

/// Eight events in a row, each as loud as a power of two says which it is, in a
/// clip that goes round so many times.
fn row(rounds: u64) -> Session {
    let t = create("Row".into(), |w| {
        for i in 0..8 * LEN {
            let x = (1 << (i / LEN)) as f32 / 256.;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })
    .unwrap();
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    s.play.seed = 5;
    let cuts = (1..8).map(|k| LEAD + k * LEN).collect();
    go(&mut s, &[0], Op::Split(cuts, None)).unwrap();
    s.loop_clips(&[(0, 0)], Looping::Shown).unwrap();
    s.resize_clips(&[(0, 0)], false, ((rounds - 1) * 8 * LEN) as i64).unwrap();
    assert_eq!(s.tracks[0].lane.clips[0].len, rounds * 8 * LEN);
    s
}
fn go(s: &mut Session, picks: &[usize], op: Op) -> Result<Vec<usize>> {
    s.edit_events(0, P, picks, &op, &Progress::default())
}
fn ops(change: impl FnOnce(&mut Operators)) -> Op {
    let mut o = Operators::default();
    change(&mut o);
    Op::Act(o)
}
/// Which events a rendering of `row` has in every round, a bit for each. Looks
/// at their middles.
fn rounds(s: &Session) -> Vec<u8> {
    let out = render(s).unwrap();
    let all = out.chunks(8 * LEN as usize * 2).map(|round| {
        (0..8).fold(0, |bits, k| {
            let at = (k * LEN + LEN / 2) as usize * 2;
            let x = round.get(at).copied().unwrap_or(0.) * 256.;
            let on = (x - (1 << k) as f32).abs() < 1e-3;
            assert!(on || x == 0., "event {k} at {x}");
            bits | u8::from(on) << k
        })
    });
    all.collect()
}
fn clip(s: &Session, k: usize) -> &Clip {
    &s.tracks[0].lane.clips[k]
}
fn list(s: &Session) -> &[Clip] {
    clip(s, 0).events().unwrap()
}
fn file(s: &Session) -> Vec<u8> {
    let mut out = vec![];
    s.write_to(&mut out).unwrap();
    out
}
fn reopen(s: &Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("acts.tcs");
    s.save(&path, false).unwrap();
    Session::open(&path).unwrap()
}

#[test]
fn every_condition_has_its_passes() -> Result<()> {
    use Occurrence::*;
    let mut s = row(8);
    s.play.fill = 1;
    go(&mut s, &[1], ops(|o| o.occurrence = First))?;
    go(&mut s, &[2], ops(|o| o.occurrence = NotFirst))?;
    go(&mut s, &[3], ops(|o| (o.cycles, o.mask) = (3, 0b010)))?;
    // Three was in the second pass of every three.
    go(&mut s, &[4], ops(|o| o.occurrence = Previous))?;
    go(&mut s, &[5], ops(|o| o.occurrence = NotPrevious))?;
    go(&mut s, &[6], ops(|o| o.occurrence = Fill))?;
    go(&mut s, &[7], ops(|o| o.occurrence = NotFill))?;
    let want = |pass: u32| {
        let third = pass % 3 == 1;
        let on = [true, pass == 0, pass > 0, third, third, !third, true, false];
        (0..8).fold(0, |b, k| b | u8::from(on[k]) << k)
    };
    let all: Vec<u8> = (0..8).map(want).collect();
    assert_eq!(rounds(&s), all);
    // Fills in the last of every two bars. A round takes a quarter of a second
    // here, and a bar two seconds.
    s.play.fill = 2;
    s.resize_clips(&[(0, 0)], false, 192_000)?;
    let bar = 96_000;
    for (r, bits) in rounds(&s).iter().enumerate() {
        let start = |k: u64| (r as u64 * 8 + k) * LEN;
        let last = |k: u64| (start(k) / bar) % 2 == 1;
        if (start(7) + LEN) <= clip(&s, 0).len {
            assert_eq!((bits >> 6 & 1 == 1, bits >> 7 & 1 == 1), (last(6), !last(7)), "{r}");
        }
    }
    Ok(())
}

#[test]
fn chance_keeps_its_share_and_its_choices() -> Result<()> {
    let mut s = row(500);
    let list = |s: &Session| {
        // Counted without rendering minutes of audio.
        let map = s.sections();
        let clips = &s.tracks[0].lane.clips;
        let c = &clips[0];
        let Some(pass) = s.passes(clips, &map)[0] else {
            assert!(!c.acting());
            return vec![255; 500];
        };
        let mut out = vec![0u32; 500];
        let r = c.reel.as_ref().unwrap();
        r.each_heard(&pass, (c.offset, c.offset + c.len), |h| {
            out[h.round as usize] |= 1 << h.event;
            Ok::<(), ()>(())
        })
        .unwrap();
        out
    };
    for (chance, low, high) in [(0, 0, 0), (50, 1_850, 2_150), (100, 4_000, 4_000)] {
        go(&mut s, &[0, 1, 2, 3, 4, 5, 6, 7], ops(|o| o.chance = chance))?;
        let all = list(&s);
        let n: u32 = all.iter().map(|x| x.count_ones()).sum();
        assert!((low..=high).contains(&n), "{chance}%: {n} of 4000");
        assert_eq!(list(&s), all);
        assert_eq!(list(&reopen(&s)), all);
    }
    go(&mut s, &[0, 1, 2, 3, 4, 5, 6, 7], ops(|o| o.chance = 50))?;
    let all = list(&s);
    // Events choose apart from each other, and rounds do.
    assert!(all.iter().collect::<std::collections::HashSet<_>>().len() > 150);
    // Moving, trimming or changing the tempo leaves the choices alone.
    let mut moved = s.clone();
    go(&mut moved, &[3], Op::Move(40))?;
    go(&mut moved, &[5], Op::Trim { left: true, by: 100 })?;
    assert_eq!(list(&moved), all);
    // Another seed does not, for the project or for the clip.
    let mut other = s.clone();
    other.play.seed = 6;
    assert_ne!(list(&other), all);
    go(&mut s, &[], Op::Reseed)?;
    assert_ne!(list(&s), all);
    Ok(())
}

#[test]
fn passes_count_on_from_clip_to_clip() -> Result<()> {
    let mut s = row(2);
    go(&mut s, &[0], ops(|o| (o.cycles, o.mask) = (4, 0b0001)))?;
    go(&mut s, &[1], ops(|o| (o.cycles, o.mask) = (4, 0b0100)))?;
    let on = |s: &Session| rounds(s).iter().map(|x| x & 3).collect::<Vec<_>>();
    assert_eq!(on(&s), [1, 0]);
    // A copy right behind it goes on where it stopped.
    s.duplicate_clips(&[(0, 0)], false)?;
    assert_eq!(clip(&s, 1).start, 16 * LEN);
    assert_eq!(on(&s), [1, 0, 2, 0]);
    let whole = render(&s)?;
    // Copies made by a file are still copies.
    assert!(render(&reopen(&s))? == whole);
    // Cut in the middle of a round, nothing changes.
    let mut cut = s.clone();
    cut.slice(0, 0, &[11 * LEN + 77])?;
    assert_eq!(cut.tracks[0].lane.clips.len(), 3);
    assert!(render(&cut)? == whole);
    // Behind a gap it starts over.
    s.tracks[0].lane.clips[1].start += 8 * LEN;
    assert_eq!(on(&s), [1, 0, 0, 1, 0]);
    // Printed over one of them, the rest stays in its pass.
    let mut s = cut;
    let range = (4 * LEN, 9 * LEN);
    let done = s.consolidate(0, range, &Progress::default())?;
    s.place(done)?;
    let new = render(&s)?;
    assert!(new.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-6));
    Ok(())
}

#[test]
fn repeats_start_where_those_of_notes_do() -> Result<()> {
    let mut s = row(1);
    s.resize_clips(&[(0, 0)], false, -7 * LEN as i64)?;
    // One event of 1.5 seconds over the ramp of the tempo.
    let t = create("Tone".into(), |w| {
        for i in 0..96_000u64 {
            let x = 0.5 - i as f32 / 200_000.;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    s.tracks[0].media = t.media.clone();
    s.tracks[0].lane.clips = vec![Clip {
        start: 12_000,
        len: 72_000,
        ..Clip::default()
    }];
    let starts = |s: &Session| {
        let map = s.sections();
        let clips = &s.tracks[0].lane.clips;
        let pass = s.passes(clips, &map)[0].unwrap();
        let c = &clips[0];
        let mut out = vec![];
        let range = (c.offset, c.offset + c.len);
        c.reel.as_ref().unwrap().each_heard(&pass, range, |h| {
            assert_eq!((h.offset, h.begins), (0, h.at));
            out.push((c.start + h.at - c.offset, h.look.gain));
            Ok::<(), ()>(())
        })
        .unwrap();
        out
    };
    let o = Operators {
        repeats: 5,
        curve: 40,
        ramp: -60,
        ..Operators::default()
    };
    go(&mut s, &[0], Op::Act(o))?;
    let got = starts(&s);
    let share = |i: u8| (i as f64 / 5.).powf(2f64.powf(-0.8));
    for (i, (at, gain)) in got.iter().enumerate() {
        assert_eq!(*at, 12_000 + (share(i as u8) * 72_000.).round() as u64);
        assert!((gain - (1. - 0.6 * i as f32 / 4.)).abs() < 1e-6);
    }
    assert_eq!(got.len(), 5);
    // What is heard starts over there, and nowhere else.
    let out = render(&s)?;
    let level = |f: u64| out[f as usize * 2];
    for (at, gain) in &got {
        assert!((level(at + 2) - gain * (0.5 - 2. / 200_000.)).abs() < 1e-6, "{at}");
    }
    let jumps = (12_001..84_000).filter(|f| level(*f) > level(f - 1) + 0.05);
    assert_eq!(jumps.collect::<Vec<_>>(), got[1..].iter().map(|x| x.0).collect::<Vec<_>>());
    // Along a ramp they keep their share of the beats, not of the time.
    let beat = |at: f64, bpm: f64, ramp| Beat {
        at: tempo::parts(at),
        bpm: bpm.into(),
        ramp,
    };
    let four = tempo::Meter { at: 0, over: 4, under: 4 };
    s.set_tempo_map(&[beat(0., 90., true), beat(4., 180., false)], &[four])?;
    let c = clip(&s, 0).clone();
    let map = s.sections();
    let place = |x: f64| {
        let (a, b) = (tempo::beat(&map, c.start as f64), tempo::beat(&map, c.end() as f64));
        tempo::place(&map, a + x * (b - a)).round() as u64
    };
    let got = starts(&s);
    let want: Vec<u64> = (0..5).map(|i| place(share(i))).collect();
    assert_eq!(got.iter().map(|x| x.0).collect::<Vec<_>>(), want);
    assert_ne!(want[1], c.start + (share(1) * c.len as f64).round() as u64);
    // At a rate, they come on every sixteenth of the ramp, and the last one
    // takes what is left.
    go(&mut s, &[0], ops(|o| o.rate = 120))?;
    let first = tempo::beat(&map, c.start as f64);
    let beats = tempo::beat(&map, c.end() as f64) - first;
    let got = starts(&s);
    assert_eq!(got.len(), (beats * 4.).ceil() as usize);
    for (i, (at, _)) in got.iter().enumerate() {
        assert!(at.abs_diff(tempo::place(&map, first + i as f64 / 4.).round() as u64) <= 1);
    }
    Ok(())
}

/// Two events that cross over, with sound of 1 throughout, and one that fades
/// in by itself.
fn crossed(cross: Cross) -> Session {
    let t = create("One".into(), |w| (0..192_000).try_for_each(|_| Ok(w.write_sample(0.5)?))).unwrap();
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    s.tracks[0].lane.volume = 1.;
    s.tracks[0].lane.clips[0].len = 60_000;
    go(&mut s, &[0], Op::Split(vec![LEAD + 20_000, LEAD + 40_000], Some(cross))).unwrap();
    go(&mut s, &[0], Op::Fade { out: false, len: 4_000, shape: Fade::Linear }).unwrap();
    s
}
#[test]
fn nobody_fades_into_a_silence_that_was_not_there() -> Result<()> {
    let s = crossed(Cross { len: 2_000, shape: Fade::Linear });
    let level = |s: &Session, f: u64| render(s).map(|x| x[f as usize * 2] / 0.5);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} for {b}");
    near(level(&s, 19_500)?, 1.);
    let gone = |k: usize| {
        let mut s = s.clone();
        go(&mut s, &[k], ops(|o| o.chance = 0)).unwrap();
        s
    };
    let (a, b) = (list(&s)[1].start - LEAD, list(&s)[0].end() - LEAD);
    assert_eq!((a, b), (19_000, 21_000));
    // Without the first, the second is there at once, behind a short edge.
    let x = gone(0);
    near(level(&x, a - 1)?, 0.);
    near(level(&x, a + EDGE)?, 1.);
    near(level(&x, a + EDGE / 2)?, 32. / 63.);
    // Without the second, the first stays up to its end, and its own fade in,
    // which belongs to nobody else, stays.
    let x = gone(1);
    near(level(&x, b - EDGE - 1)?, 1.);
    near(level(&x, b)?, 0.);
    near(level(&x, 2_000)?, 0.5);
    let c = list(&s)[2].start - LEAD;
    near(level(&x, c + EDGE)?, 1.);
    // One that is muted by hand leaves the fade as it was.
    let mut x = s.clone();
    go(&mut x, &[0], Op::Mute(Some(true)))?;
    near(level(&x, 20_000)?, 0.5);
    let bare = render(&x)?;
    go(&mut x, &[2], ops(|o| o.repeats = 2))?;
    assert!(render(&x)?[..60_000] == bare[..60_000]);
    // Repeats have the fades at their ends, and edges between them.
    let mut x = s.clone();
    go(&mut x, &[1], ops(|o| o.repeats = 2))?;
    let half = a + 11_000;
    near(level(&x, 20_000)?, 1.);
    near(level(&x, half - 1)?, 0.);
    near(level(&x, half)?, 0.);
    near(level(&x, half + EDGE)?, 1.);
    near(level(&x, 40_000)?, 1.);
    Ok(())
}

#[test]
fn what_is_written_out_is_what_was_heard() -> Result<()> {
    let mut s = sample::busy()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.slots = None;
    s.play.seed = 11;
    let count = s.tracks[0].lane.clips.len();
    let all = [
        Operators { chance: 60, ..Operators::default() },
        Operators { repeats: 3, curve: -30, ramp: 50, ..Operators::default() },
        Operators { cycles: 2, mask: 1, ..Operators::default() },
        Operators { rate: 120, chance: 80, ramp: -80, ..Operators::default() },
        Operators { occurrence: Occurrence::Previous, ..Operators::default() },
    ];
    let mut done = 0;
    for j in 0..count {
        let n = s.tracks[0].lane.clips[j].events().map_or(1, <[Clip]>::len);
        for k in 0..n {
            let op = Op::Act(all[(k + j) % all.len()]);
            done += usize::from(s.edit_events(0, Place::Clip(j), &[k], &op, &Progress::default()).is_ok());
        }
    }
    assert!(done > 8, "{done}");
    let heard = render(&s)?;
    let same = |s: &Session| {
        let new = render(s).unwrap();
        assert_eq!(new.len(), heard.len());
        new.iter().zip(&heard).map(|(a, b)| (a - b).abs()).fold(0., f32::max)
    };
    // All of it.
    let mut whole = s.clone();
    for j in 0..count {
        if whole.tracks[0].lane.clips[j].acting() {
            whole.write_out(0, Place::Clip(j), None)?;
        }
    }
    assert!(!whole.has_acts() && whole.has_events());
    assert_eq!(same(&whole), 0.);
    assert_eq!(same(&reopen(&whole)), 0.);
    // And parts of it, wherever they are. The rest stays as it was.
    for part in [(35_000, 70_000), (100_000, 260_000), (90_001, 95_555)] {
        let mut s = s.clone();
        let mut j = 0;
        while j < s.tracks[0].lane.clips.len() {
            let c = clip(&s, j);
            if c.acting() && c.start < part.1 && part.0 < c.end() {
                let Place::Clip(k) = s.write_out(0, Place::Clip(j), Some(part))? else {
                    unreachable!()
                };
                assert!(!clip(&s, k).acting());
                j = k;
            }
            j += 1;
        }
        assert!(same(&s) < 1e-6, "{part:?}: {}", same(&s));
        assert!(s.has_acts());
        same(&reopen(&s));
    }
    Ok(())
}

#[test]
fn a_slot_is_written_out_for_as_long_as_it_takes() -> Result<()> {
    let mut s = row(1);
    go(&mut s, &[0], ops(|o| (o.cycles, o.mask) = (2, 0b10)))?;
    go(&mut s, &[1], ops(|o| (o.cycles, o.mask) = (3, 0b001)))?;
    s.loop_clips(&[(0, 0)], Looping::Shown)?;
    let c = clip(&s, 0).clone();
    let slot = s.tracks[0].lane.for_slot(&c);
    s.put_slot(0, 0, Some(slot))?;
    s.write_out(0, Place::Slot(0), None)?;
    let new = s.tracks[0].lane.slot(0).unwrap();
    assert!(!new.acting());
    let events = new.events().unwrap();
    // Six rounds of six events, three times the first and twice the second.
    assert_eq!((new.len, events.len()), (6 * 8 * LEN, 6 * 6 + 3 + 2));
    assert_eq!(new.loop_range(), (0, 6 * 8 * LEN));
    Ok(())
}

#[test]
fn files_say_it_only_where_it_is_used() -> Result<()> {
    let s = row(2);
    let before = file(&s);
    assert_eq!(&before[..8], b"TCSTUD03");
    let text = String::from_utf8_lossy(&before).into_owned();
    assert!(!text.contains("\"ops\"") && !text.contains("\"number\""));
    assert!(!serde_json::to_string(&clip(&s, 0).reel)?.contains("seed"));
    let mut new = s.clone();
    go(&mut new, &[2, 3], ops(|o| o.chance = 40))?;
    let bytes = file(&new);
    assert_eq!(&bytes[..8], b"TCSTUD05");
    assert!(file(&reopen(&new)) == bytes);
    let numbers: Vec<u32> = list(&new).iter().map(|e| e.tag.as_ref().unwrap().number).collect();
    assert_eq!(numbers, [0, 0, 1, 2, 0, 0, 0, 0]);
    // Taken away again, nothing is left of them.
    go(&mut new, &[2, 3], ops(|_| {}))?;
    assert!(file(&new) == before);
    // Copies inside the clip choose for themselves.
    go(&mut new, &[6], ops(|o| o.chance = 40))?;
    go(&mut new, &[6], Op::Duplicate)?;
    let mut numbers: Vec<u32> = list(&new).iter().map(|e| e.tag.as_ref().unwrap().number).collect();
    numbers.retain(|n| *n > 0);
    assert_eq!(numbers, [1, 2]);
    // One that cannot be is turned down.
    let bad = Operators { chance: 101, ..Operators::default() };
    assert!(go(&mut new, &[0], Op::Act(bad)).is_err());
    assert!(go(&mut new, &[5, 6], Op::Join).is_err());
    Ok(())
}

#[test]
fn slices_can_get_operators_at_once() -> Result<()> {
    let mut s = row(1);
    let o = Operators { repeats: 2, ..Operators::default() };
    go(&mut s, &[0], Op::Slices(Cut::Grid(1. / 16.), None, o))?;
    let all = list(&s).iter().filter(|e| e.acts() == o).count();
    assert_eq!((all, list(&s).len()), (2, 9));
    Ok(())
}

#[test]
fn linked_clips_keep_their_seed_and_their_operators_together() -> Result<()> {
    let mut s = row(1);
    s.duplicate_clips(&[(0, 0)], true)?;
    assert!(clip(&s, 0).linked_to(clip(&s, 1)));
    go(&mut s, &[1], ops(|o| o.chance = 50))?;
    let seed = |s: &Session, k: usize| clip(s, k).reel.as_ref().unwrap().seed;
    assert_eq!((seed(&s, 0), seed(&s, 1)), (1, 1));
    assert_eq!(clip(&s, 0).events(), clip(&s, 1).events());
    go(&mut s, &[], Op::Reseed)?;
    assert_eq!((seed(&s, 0), seed(&s, 1)), (2, 2));
    assert!(file(&reopen(&s)) == file(&s));
    Ok(())
}

#[test]
fn edits_of_marked_time_leave_every_pass_as_it_was() -> Result<()> {
    let mut s = row(6);
    go(&mut s, &[1], ops(|o| (o.cycles, o.mask) = (3, 0b010)))?;
    go(&mut s, &[2], ops(|o| o.occurrence = Occurrence::NotFirst))?;
    go(&mut s, &[5], ops(|o| (o.cycles, o.mask) = (4, 0b0101)))?;
    go(&mut s, &[6], ops(|o| o.occurrence = Occurrence::Previous))?;
    let was = rounds(&s);
    let (low, high) = (0x0f, 0xf0);
    let some = Some(&[0usize][..]);
    // Time put into the middle of a round: what is behind it goes on.
    let mut new = s.clone();
    new.insert_range(20 * LEN, 8 * LEN, some)?;
    let want = [was[0], was[1], was[2] & low, was[2] & high, was[3], was[4], was[5]];
    assert_eq!(rounds(&new), want);
    // Time taken out, from the middle of one round to that of another.
    let mut new = s.clone();
    new.delete_range((20 * LEN, 36 * LEN), some)?;
    assert_eq!(rounds(&new), [was[0], was[1], was[2] & low | was[4] & high, was[5]]);
    // The loop of a part that begins in a later round is switched off: what is
    // left is that round, in its pass.
    let mut new = s.clone();
    new.split_clips(&[(0, 0)], 24 * LEN)?;
    new.keep_passes(0, |_| true);
    new.loop_clips(&[(0, 1)], Looping::Off)?;
    assert_eq!(rounds(&new)[..4], [was[0], was[1], was[2], was[3]]);
    // A round that is turned around has the events that it had, from its end.
    let mut new = s.clone();
    let done = new.turned_range((16 * LEN, 24 * LEN), some, &Progress::default())?;
    new.place_turned(done)?;
    let (old, new) = (render(&s)?, render(&new)?);
    assert_eq!(old.len(), new.len());
    for k in 0..6 * 8 {
        let from = if k / 8 == 2 { 16 + 7 - k % 8 } else { k };
        let at = |k: u64| ((k * LEN + LEN / 2) * 2) as usize;
        assert!((new[at(k)] - old[at(from)]).abs() < 1e-5, "event {k}");
    }
    Ok(())
}
