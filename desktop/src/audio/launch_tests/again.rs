// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that are worked on while they play: started again on a line of the
//! grid or at once, and edits that wait for the next round. All of it is
//! compared with the samples that must be heard, and with what is printed.
use super::{notes::note, *};
use session::{Sequence, Track};

/// The clip that plays starts again from a frame in it, or its beginning.
fn again(from: Option<u64>, now: bool) -> Command {
    Command::Again {
        track: 0,
        from,
        now,
    }
}
/// The track as it is now, for the next round or at once.
fn edit(s: &Session, old: &Track, later: bool) -> Result<Command> {
    let mut bank = performance::Bank::new(0, Some(old), &s.tracks[0], s)?;
    if later {
        bank.wait();
    }
    Ok(Command::Bank(Box::new(bank)))
}
/// One slot of two seconds of marked audio on a grid of quarters.
fn marked(change: impl FnOnce(&mut Cue)) -> Result<Session> {
    let slots = vec![Some(with(clip(0, 24_000), change)), Some(clip(0, 90_000))];
    let mut s = session(120, 900_000, 96_000, slots)?;
    s.set_launch_quantum(Quantum::Quarter);
    Ok(s)
}

#[test]
fn a_clip_starts_again_on_the_grid_or_at_once_from_wherever_it_is_told() -> Result<()> {
    let mut s = marked(|c| (c.entry, c.legato) = (2_000, true))?;
    s.edit_slot(0, 0, |c| c.len = 60_000)?;
    for (from, now) in [(None, false), (None, true), (Some(7_777), false), (Some(7_777), true)] {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(50_000)?;
        rig.events();
        rig.send(again(from, now));
        rig.run(150_000)?;
        let e = &rig.events()[0];
        let at = if now { 50_176 } else { 72_000 };
        let first = from.unwrap_or(2_000);
        assert_eq!((e.slot, e.frame, e.from), (Some(0), at, first), "{now}");
        for n in at + BLEND..150_000 {
            // Its loop is the whole clip.
            let want = mark((first + n - at) % 60_000);
            assert_eq!(rig.at(n), want, "{from:?} {now} frame {n}");
        }
        assert_eq!(rig.at(at - 1), mark((2_000 + at - 1 - 24_000) % 60_000));
    }
    // Nothing plays, so nothing starts.
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(again(None, true));
    rig.run(30_000)?;
    assert!(rig.events().is_empty());
    Ok(())
}

#[test]
fn starting_again_counts_the_plays_from_one() -> Result<()> {
    let s = marked(|c| (c.plays, c.next) = (3, Some(After::Next)))?;
    let mut rig = Rig::new(&s, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(24_000 + 24_000 + 5_000)?;
    rig.send(again(None, false));
    rig.run(200_000)?;
    let want = [
        (Some(0), false, 24_000),
        (Some(0), false, 72_000),
        (Some(1), false, 72_000 + 3 * 24_000),
    ];
    assert_eq!(rig.steps(), want);
    Ok(())
}

#[test]
fn an_edit_waits_for_the_next_round_and_is_then_heard_whole() -> Result<()> {
    let old = marked(|_| ())?;
    let mut new = old.clone();
    new.edit_slot(0, 0, |c| c.offset += 30_000)?;
    // Asked for in the second round, which begins at 48,000.
    let mut rig = Rig::new(&old, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(60_000)?;
    rig.send(edit(&new, &old.tracks[0], true)?);
    rig.run(150_000)?;
    for n in 24_000 + BLEND..150_000 {
        let p = (n - 24_000) % 24_000;
        let want = if n < 72_000 { p } else { 30_000 + p };
        assert_eq!(rig.at(n), mark(want), "frame {n}");
    }
    // A shorter clip starts at its beginning there, and goes round from it.
    let mut short = old.clone();
    short.edit_slot(0, 0, |c| c.len = 10_000)?;
    let mut rig = Rig::new(&old, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(60_000)?;
    rig.send(edit(&short, &old.tracks[0], true)?);
    rig.run(150_000)?;
    for n in 24_000 + BLEND..150_000 {
        let want = match n < 72_000 {
            true => (n - 24_000) % 24_000,
            false => (n - 72_000) % 10_000,
        };
        assert_eq!(rig.at(n), mark(want), "frame {n}");
    }
    assert_eq!(rig.steps().last(), Some(&(Some(0), false, 72_000)));
    // At once is what it was before there was a choice.
    let mut rig = Rig::new(&old, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(60_000)?;
    rig.send(edit(&short, &old.tracks[0], false)?);
    rig.run(61_000)?;
    assert!(rig.events().last().unwrap().frame < 60_600);
    Ok(())
}

#[test]
fn the_last_of_many_edits_counts_and_a_launch_brings_it_forward() -> Result<()> {
    let old = marked(|_| ())?;
    let mut rig = Rig::new(&old, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(50_000)?;
    let mut s = old.clone();
    for by in [10_000, 20_000, 30_000] {
        let before = s.tracks[0].clone();
        s.edit_slot(0, 0, |c| c.offset = 900_000 + by)?;
        rig.send(edit(&s, &before, true)?);
        rig.run(50_000 + by / 10)?;
    }
    // The other slot is new at once, and whoever comes back finds the edit.
    let before = s.tracks[0].clone();
    s.edit_slot(0, 1, |c| c.offset += 500)?;
    rig.send(edit(&s, &before, true)?);
    rig.run(54_000)?;
    rig.send(Command::Launch(Some(0), Some(1)));
    rig.run(100_000)?;
    rig.send(Command::Launch(Some(0), Some(0)));
    rig.run(150_000)?;
    for n in 24_000 + BLEND..150_000 {
        let want = match n {
            ..72_000 => (n - 24_000) % 24_000,
            72_000..120_000 => 500 + n - 72_000,
            _ => 30_000 + (n - 120_000) % 24_000,
        };
        if (n - 72_000.min(n)) % 48_000 >= BLEND {
            assert_eq!(rig.at(n), mark(want), "frame {n}");
        }
    }
    // Emptied, it plays its round to the end and then stops.
    let before = s.tracks[0].clone();
    s.put_slot(0, 0, None)?;
    rig.send(edit(&s, &before, true)?);
    rig.run(200_000)?;
    assert_eq!(*rig.heard.last().unwrap(), 0.);
    Ok(())
}

#[test]
fn plays_are_counted_on_over_an_edit_that_waited() -> Result<()> {
    let old = marked(|c| (c.plays, c.next) = (4, Some(After::Next)))?;
    let mut new = old.clone();
    new.edit_slot(0, 0, |c| c.level.gain = 0.5)?;
    for asked in [30_000, 60_000, 100_000, 119_000] {
        let mut rig = Rig::new(&old, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(asked)?;
        rig.send(edit(&new, &old.tracks[0], true)?);
        rig.run(160_000)?;
        let last = rig.steps().pop().unwrap();
        assert_eq!(last, (Some(1), false, 120_000), "asked for at {asked}");
        let at = asked.next_multiple_of(24_000);
        if at < 120_000 {
            assert_eq!(rig.at(at - 1), mark(23_999));
            assert_eq!(rig.at(at + 700), mark(700) * 0.5);
        }
    }
    Ok(())
}

/// Audio and notes, edited and started again, against what is printed of it.
#[test]
fn what_was_edited_and_started_again_prints_as_it_was_heard() -> Result<()> {
    let audio = {
        let mut s = tones()?;
        s.set_launch_quantum(Quantum::Quarter);
        s
    };
    let keys = {
        let mut seq = Sequence::new(120, 2);
        seq.notes = (0..8).map(|k| note(k * 480, 60 + k as u8, 300)).collect();
        let slots = vec![Some(clip(0, 72_000)), Some(clip(96_000, 96_000))];
        let mut s = notes::stage(vec![(seq, slots)], 2)?;
        s.use_phrases_everywhere()?;
        s.set_launch_quantum(Quantum::Quarter);
        s
    };
    for (s, notes) in [(audio, false), (keys, true)] {
        for later in [false, true] {
            let mut rig = Rig::new(&s, 0, false)?;
            rig.send(Command::Press(0, 0));
            rig.run(70_000)?;
            rig.send(again(Some(20_000), false));
            rig.run(130_000)?;
            let mut next = s.clone();
            next.edit_slot(0, 0, |c| c.level.gain = 0.6)?;
            next.edit_slot(0, 0, |c| c.len -= 12_000)?;
            rig.send(edit(&next, &s.tracks[0], later)?);
            rig.run(260_000)?;
            rig.send(again(None, true));
            rig.run(330_000)?;
            rig.send(Command::Halt(Some(0)));
            rig.run(400_000)?;
            let what = format!("notes {notes}, later {later}");
            // A hand-over of notes played live is an echo of its own.
            notes::assert_prints(&s, &rig, 380_000, false, &what)?;
        }
    }
    Ok(())
}

#[test]
fn waiting_edits_take_nothing_from_the_heap_and_do_not_depend_on_the_block() -> Result<()> {
    let old = marked(|_| ())?;
    let mut new = old.clone();
    new.edit_slot(0, 0, |c| c.len = 17_003)?;
    let mut rig = Rig::new(&old, 0, false)?;
    rig.send(Command::Press(0, 0));
    rig.run(60_000)?;
    rig.send(edit(&new, &old.tracks[0], true)?);
    rig.send(again(None, false));
    rig.run(60_300)?;
    let mut out = [[0.; 2]; BLOCK];
    let mut taken = 0;
    for _ in 0..40 {
        taken += device_tests::allocations(|| {
            rig.graph.block(&mut out).unwrap();
        });
    }
    assert_eq!(taken, 0);
    Ok(())
}

/// Two edits can come within one block, as with two quick keys. The clip goes
/// on where it was, in the second version.
#[test]
fn two_edits_at_once_leave_the_clip_where_it_is() -> Result<()> {
    let s = marked(|_| ())?;
    let old = s.tracks[0].clone();
    let moved = |to: u64| -> Result<Session> {
        let mut s = s.clone();
        s.edit_slot(0, 0, |c| c.offset += to)?;
        Ok(s)
    };
    let (a, b) = (moved(30_000)?, moved(60_000)?);
    for (last, twice, offset) in [(&b, true, 60_000), (&a, false, 30_000), (&s, true, 0)] {
        let mut rig = Rig::new(&s, 0, false)?;
        rig.send(Command::Press(0, 0));
        rig.run(29_000)?;
        rig.events();
        if twice {
            rig.send(edit(&a, &old, false)?);
        }
        rig.send(edit(last, &old, false)?);
        let from = rig.heard.len() as u64;
        rig.run(100_000)?;
        for n in from + 2 * BLEND..100_000 {
            assert_eq!(rig.at(n), mark(offset + n % 24_000), "{offset} frame {n}");
        }
    }
    Ok(())
}
