// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::session::{launcher, *};

const L: u64 = 48_000;
const STEP: u32 = PPQ / 4;
const HERE: Place = Place::Slot(3);

fn audio() -> Result<Session> {
    let mut t = create("Level".into(), |w| {
        (0..2).try_for_each(|_| Ok(w.write_sample(0.)?))
    })?;
    t.lane.clips = vec![Clip::blank()];
    Ok(Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    })
}
fn keys() -> Result<Session> {
    let mut t = sequence_track("Keys".into(), Sequence::new(120, 1), Voice::Saw, 0, &[])?;
    t.lane.clips = vec![Clip::blank()];
    let mut s = audio()?;
    s.tracks = vec![t];
    Ok(s)
}
/// Rounds of one recording, each at a level of its own.
fn sung(s: &mut Session, levels: &[f32], last: u64) -> Result<Vec<super::super::Pass>> {
    let mut all = vec![];
    for (k, x) in levels.iter().enumerate() {
        let len = if k + 1 == levels.len() { last } else { L };
        let from = s.tracks[0].append_audio(len, |_, out| {
            out.fill(*x);
            Ok(())
        })?;
        all.push(pass(len, Some(from), vec![]));
    }
    Ok(all)
}
fn pass(len: u64, from: Option<u64>, notes: Vec<Note>) -> super::super::Pass {
    super::super::Pass {
        start: 0,
        len,
        take: super::super::Take {
            from,
            notes,
            ..Default::default()
        },
        over: false,
    }
}
fn struck(step: u32, key: u8) -> Note {
    Note {
        tick: step * STEP,
        key,
        len: STEP,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn level(s: &Session, at: u64) -> Result<f32> {
    let c = s.tracks[0].lane.slot(3).context("empty")?;
    let mut media = s.tracks[0].media_of(c).reader()?;
    let mut x = vec![0.; c.len as usize * 2];
    let mut scratch = x.clone();
    c.mix(&mut media, c.offset, &mut x, &mut scratch)?;
    Ok(x[at as usize * 2])
}
/// Steps of the slot and keys that it strikes there.
fn heard(s: &Session) -> Result<Vec<(u32, u8)>> {
    let seq = s.tracks[0].content(HERE)?;
    let c = s.tracks[0].lane.slot(3).context("empty")?;
    let first = super::super::ticks(c.offset, seq.bpm);
    let step = |n: &Note| (n.tick - first) / STEP;
    Ok(seq.notes.iter().map(|n| (step(n), n.key)).collect())
}

#[test]
fn a_recording_is_cut_into_rounds() {
    assert_eq!(cut(L, L, 1), [(0, L)]);
    assert_eq!(cut(2 * L, L, 1), [(0, L), (L, L)]);
    assert_eq!(cut(2 * L + 500, L, 500), [(0, L), (L, L), (2 * L, 500)]);
    assert_eq!(cut(2 * L + 499, L, 500), [(0, L), (L, L)]);
    // One that ended before the first round did is one take.
    assert_eq!(cut(300, L, 500), [(0, 300)]);
    assert_eq!(cut(300, 0, 500), [(0, 300)]);
}
#[test]
fn the_best_mark_wins_and_the_later_one_among_equals() {
    assert_eq!(Plays::Last.choose(&[3, 0, 0]), 2);
    assert_eq!(Plays::Best.choose(&[1, 3, 2, 3, 0]), 3);
    assert_eq!(Plays::Best.choose(&[0, 0]), 1);
    assert_eq!(Plays::Best.choose(&[]), 0);
}
#[test]
fn the_choices_come_round_and_are_checked_in_files() -> Result<()> {
    let mut r = Rounds::One;
    for _ in 0..Rounds::ALL.len() {
        assert!(r.valid());
        assert_eq!(r.step(1).step(-1), r);
        r = r.step(1);
    }
    assert_eq!(r, Rounds::One);
    for bad in [Rounds::Count(0), Rounds::Count(1), Rounds::Count(65)] {
        assert!(!bad.valid());
        let l = launcher::Launcher {
            rounds: bad,
            ..Default::default()
        };
        assert!(!l.valid());
    }
    // A project that never went round says nothing of it.
    let text = serde_json::to_string(&launcher::Launcher::default())?;
    assert!(!text.contains("rounds") && !text.contains("plays"), "{text}");
    let l = launcher::Launcher {
        rounds: Rounds::Count(5),
        plays: Plays::Best,
        ..Default::default()
    };
    let text = serde_json::to_string(&l)?;
    let back: launcher::Launcher = serde_json::from_str(&text)?;
    assert_eq!((back.rounds, back.plays), (l.rounds, l.plays));
    let text = serde_json::to_string(&super::super::Take::default())?;
    assert!(!text.contains("mark"), "{text}");
    Ok(())
}
#[test]
fn every_round_of_audio_is_a_take_and_the_chosen_one_plays() -> Result<()> {
    let mut s = audio()?;
    let all = sung(&mut s, &[0.1, 0.2, 0.3, 0.4], L / 2)?;
    s.lay_rounds(0, 3, &all, Some(1), false)?;
    let t = s.takes(0, HERE)?;
    let lens: Vec<_> = t.takes.iter().map(|t| t.len).collect();
    assert_eq!(lens, [L, L, L, L / 2]);
    assert_eq!((t.whole(), t.len), (Some(1), L));
    assert_eq!((level(&s, 1_000)?, level(&s, L - 1)?), (0.2, 0.2));
    // More rounds join those that are there.
    let more = sung(&mut s, &[0.5, 0.6], L)?;
    s.lay_rounds(0, 3, &more, Some(0), false)?;
    let t = s.takes(0, HERE)?;
    assert_eq!((t.takes.len(), t.whole()), (6, Some(4)));
    assert_eq!(level(&s, 1_000)?, 0.5);
    assert_eq!(room(Some(t), true), MAX_TAKES - 6);
    assert_eq!((room(None, true), room(None, false)), (MAX_TAKES - 1, MAX_TAKES));
    Ok(())
}
#[test]
fn rounds_of_notes_never_join_each_other() -> Result<()> {
    let mut s = keys()?;
    let over = |step, key| super::super::Pass {
        over: true,
        ..pass(L, None, vec![struck(step, key)])
    };
    s.lay_rounds(0, 3, &[over(0, 60), over(2, 62), over(4, 64)], Some(1), true)?;
    assert_eq!(heard(&s)?, [(2, 62)]);
    // The clip that was there joins each of them.
    s.lay_rounds(0, 3, &[over(1, 50), over(3, 51)], Some(1), true)?;
    assert_eq!(heard(&s)?, [(2, 62), (3, 51)]);
    let t = s.takes(0, HERE)?;
    let sizes: Vec<_> = t.takes.iter().map(|t| t.notes.len()).collect();
    assert_eq!(sizes, [1, 1, 1, 2, 2]);
    // All of the new ones go to the grid, and the old ones stay.
    s.edit_takes(0, HERE, |t| {
        for take in &mut t.takes {
            take.notes[0].tick += 20;
        }
        Ok(vec![(0, t.len)])
    })?;
    s.quantize_last(0, HERE, STEP, 2)?;
    let t = s.takes(0, HERE)?;
    let off = |k: usize| t.takes[k].notes[0].tick % STEP;
    assert_eq!([0, 1, 2, 3, 4].map(off), [20, 20, 20, 0, 0]);
    Ok(())
}
#[test]
fn marks_are_kept_and_change_nothing_that_is_heard() -> Result<()> {
    let mut s = audio()?;
    let all = sung(&mut s, &[0.1, 0.2, 0.3], L)?;
    s.lay_rounds(0, 3, &all, None, false)?;
    assert_eq!(s.takes(0, HERE)?.best(), None);
    let was = s.tracks[0].lane.slot(3).cloned().unwrap();
    s.mark_take(0, HERE, 0, 2)?;
    s.mark_take(0, HERE, 1, 2)?;
    assert_eq!(s.takes(0, HERE)?.best(), Some(1));
    let now = s.tracks[0].lane.slot(3).unwrap();
    assert_eq!((was.offset, was.len), (now.offset, now.len));
    assert_eq!(level(&s, 1_000)?, 0.3);
    assert!(s.mark_take(0, HERE, 0, MARKS + 1).is_err());
    assert!(s.mark_take(0, HERE, 3, 1).is_err());
    assert!(s.mark_take(0, Place::Slot(4), 0, 1).is_err());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("marks.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    let marks: Vec<_> = open.takes(0, HERE)?.takes.iter().map(|t| t.mark).collect();
    assert_eq!(marks, [2, 2, 0]);
    Ok(())
}

/// A comp of three rounds: the first beat of one, the next of another.
fn comped(s: &mut Session) -> Result<()> {
    s.edit_takes(0, HERE, |t| {
        t.fade = 0;
        t.choose(0, L / 4, Some(0))?;
        t.choose(L / 4, L / 2, Some(1))?;
        Ok(vec![(0, t.len)])
    })
}
#[test]
fn a_comp_goes_to_the_arranger_and_back_with_its_takes() -> Result<()> {
    let mut s = audio()?;
    s.tracks[0].lane.clips[0].len = 1;
    let all = sung(&mut s, &[0.1, 0.2, 0.3], L)?;
    s.lay_rounds(0, 3, &all, Some(2), false)?;
    s.mark_take(0, HERE, 1, 3)?;
    comped(&mut s)?;
    let want = [0.1, 0.2, 0.3];
    let at = [100, L / 4 + 100, L / 2 + 100];
    for (at, want) in at.iter().zip(want) {
        assert_eq!(level(&s, *at)?, want);
    }
    // Into the arrangement, at the second bar.
    let old = s.takes(0, HERE)?.clone();
    s.arrange_slot(0, 3, 2 * L)?;
    let find = |s: &Session| s.tracks[0].lane.clips.iter().position(|c| c.start == 2 * L);
    let j = find(&s).context("It is not there")?;
    let t = s.takes(0, Place::Clip(j))?;
    assert_eq!((t.takes.len(), t.comp.len()), (3, 3));
    assert_eq!(t.takes, old.takes);
    assert_eq!(t.comp, old.comp);
    // The comp can be changed there, and the slot stays as it was.
    s.edit_takes(0, Place::Clip(j), |t| {
        t.choose(0, L / 4, Some(2))?;
        Ok(vec![(0, L / 4)])
    })?;
    assert_eq!(level(&s, 100)?, 0.1);
    // Back into another slot, with what was changed.
    let track = s.tracks[0].clone();
    let c = track.lane.clips[j].clone();
    s.paste_slot(&track, &c, 0, 3)?;
    let t = s.takes(0, HERE)?;
    assert_eq!((t.takes.len(), t.takes[1].mark), (3, 3));
    for (at, want) in at.iter().zip([0.3, 0.2, 0.3]) {
        assert_eq!(level(&s, *at)?, want);
    }
    Ok(())
}
#[test]
fn a_comp_of_notes_goes_there_and_back_too() -> Result<()> {
    let mut s = keys()?;
    let notes = |key| (0..4).map(|k| struck(k, key)).collect::<Vec<_>>();
    let all: Vec<_> = [60, 61, 62].into_iter().map(|k| pass(L, None, notes(k))).collect();
    s.lay_rounds(0, 3, &all, Some(2), true)?;
    comped(&mut s)?;
    // Its regions are two steps long.
    let want = [(0, 60), (1, 60), (2, 61), (3, 61)];
    assert_eq!(heard(&s)?, want);
    s.arrange_slot(0, 3, 2 * L)?;
    let j = s.tracks[0].lane.clips.iter().position(|c| c.start == 2 * L);
    let j = j.context("It is not there")?;
    let t = s.takes(0, Place::Clip(j))?;
    assert_eq!((t.takes.len(), t.comp.len()), (3, 3));
    let track = s.tracks[0].clone();
    s.paste_slot(&track, &track.lane.clips[j], 0, 3)?;
    assert_eq!(heard(&s)?, want);
    assert_eq!(s.takes(0, HERE)?.takes.len(), 3);
    Ok(())
}
/// A track may hold both kinds. Rounds of one leave the other alone.
#[test]
fn rounds_of_either_kind_are_recorded_beside_the_other() -> Result<()> {
    let mut s = keys()?;
    let tune = |key| (0..4).map(|k| struck(k, key)).collect::<Vec<_>>();
    let other = Place::Slot(4);
    s.lay_rounds(0, 4, &[pass(L, None, tune(60)), pass(L, None, tune(61))], Some(0), true)?;
    let all = sung(&mut s, &[0.1, 0.2, 0.3], L)?;
    let kept = s.takes(0, other)?.clone();
    s.lay_rounds(0, 3, &all, Some(1), false)?;
    let kind = |s: &Session, p| s.tracks[0].lane.kind_at(p);
    assert_eq!(kind(&s, HERE), Some(mixed::Kind::Audio));
    assert_eq!(kind(&s, other), Some(mixed::Kind::Notes));
    assert_eq!(s.takes(0, HERE)?.whole(), Some(1));
    assert_eq!(level(&s, 1_000)?, 0.2);
    // Marks, comps and more rounds go to the slot that they are meant for.
    s.mark_take(0, HERE, 2, 3)?;
    comped(&mut s)?;
    let at = [100, L / 4 + 100, L / 2 + 100];
    for (at, want) in at.iter().zip([0.1, 0.2, 0.2]) {
        assert_eq!(level(&s, *at)?, want);
    }
    assert_eq!(*s.takes(0, other)?, kept);
    s.quantize_last(0, other, STEP, 2)?;
    assert!(s.quantize_last(0, HERE, STEP, 2).is_err());
    let was = s.takes(0, HERE)?.clone();
    s.lay_rounds(0, 4, &[pass(L, None, tune(62))], Some(0), true)?;
    assert_eq!((s.takes(0, other)?.takes.len(), s.takes(0, other)?.whole()), (3, Some(2)));
    assert_eq!(*s.takes(0, HERE)?, was);
    // Both go to the arranger with their comps, and the audio back again.
    for (slot, bar) in [(3, 2), (4, 3)] {
        s.arrange_slot(0, slot, bar * 2 * L)?;
        let j = s.tracks[0].lane.clips.iter().position(|c| c.start == bar * 2 * L);
        let there = s.takes(0, Place::Clip(j.context("It is not there")?))?;
        let here = s.takes(0, Place::Slot(slot))?;
        assert_eq!((&there.takes.len(), &there.comp), (&here.takes.len(), &here.comp));
    }
    let track = s.tracks[0].clone();
    let c = track.lane.clips.iter().find(|c| c.audio).context("no audio")?;
    s.put_slot(0, 3, None)?;
    s.paste_slot(&track, c, 0, 3)?;
    assert_eq!(s.takes(0, HERE)?.best(), Some(2));
    for (at, want) in at.iter().zip([0.1, 0.2, 0.2]) {
        assert_eq!(level(&s, *at)?, want);
    }
    // The file has all of it.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("both.tcs");
    s.save(&path, false)?;
    assert!(Session::open(&path)?.tracks[0].lane == s.tracks[0].lane);
    // Automation in a slot is in the way of either kind.
    s.put_sweep(launcher::Rail::Track(0), 6, Some(launcher::Sweep::new(4)))?;
    for one in [&all[..1], &[pass(L, None, tune(60))]] {
        assert!(s.lay_rounds(0, 6, one, None, false).is_err());
    }
    Ok(())
}
