// SPDX-License-Identifier: GPL-3.0-or-later
use super::rows::{at, own, Cell};
use super::*;
use crate::session::sequence_track;

const BAR_F: u64 = 96_000;
/// A clip of two bars from bar 2 on, with three keys in it.
fn song(d: Vec<Device>) -> Result<Session> {
    let mut s = Session {
        bpm: 120.into(),
        ..Session::default()
    };
    let t = sequence_track("Keys".into(), Sequence::new(120, 2), Voice::Saw, 0, &[])?;
    s.tracks.push(t);
    s.tracks[0].lane.clips.clear();
    let note = |tick, len, key| Note {
        tick,
        key,
        len,
        velocity: 90,
        expression: Expression::default(),
        ops: Operators::default(),
    };
    let notes = vec![note(0, 960, 60), note(960, 700, 64), note(1920, 1920, 67)];
    s.lay_notes(0, BAR_F, 3 * BAR_F, notes)?;
    let seq = s.tracks[0].lane.sequence.as_mut().unwrap();
    (seq.fx, seq.seed) = (Chain(d), 5);
    Ok(s)
}
fn steps() -> Device {
    let mut d = Device::new(Kind::Rows);
    d.shake_row(0, 1);
    d.shake_row(1, 2);
    d.values[at(1, own::STEPS)] = 7;
    d.values[at(1, own::PLAYS)] = 1;
    d.values[at(1, own::RATE)] = 6;
    *d.cell_mut(2, 3) = Cell {
        on: true,
        tie: true,
        ..Cell::default()
    };
    d
}
/// All that is heard of a track, as frames of the timeline with keys and
/// velocities.
fn heard(s: &Session) -> Result<Vec<(u64, u64, u8, u8)>> {
    let t = &s.tracks[0];
    let plan = Plan::always(s, t, s.sections().into())?;
    let mut out: Vec<(u64, u64, u8, u8)> = vec![];
    for p in Plan::parts(&t.laid(), Rate::FILE) {
        let mut pass = plan.pass_over(p.span(0), p.flow(), p.rings());
        let mut open: Vec<(u64, usize)> = vec![];
        pass.advance(10_000_000, |c| {
            if c.on {
                open.push((c.id, out.len()));
                out.push((c.frame, 0, c.key, c.velocity));
            } else if let Some(i) = open.iter().position(|o| o.0 == c.id) {
                out[open.remove(i).1].1 = c.frame;
            }
        });
        assert!(pass.done() && open.is_empty());
    }
    out.sort_unstable();
    Ok(out)
}
fn close(a: &[(u64, u64, u8, u8)], b: &[(u64, u64, u8, u8)], by: u64) {
    assert_eq!(a.len(), b.len(), "{a:?}\n{b:?}");
    for (x, y) in a.iter().zip(b) {
        let near = x.0.abs_diff(y.0) <= by && x.1.abs_diff(y.1) <= by;
        assert!(near && (x.2, x.3) == (y.2, y.3), "{x:?} {y:?}");
    }
}

#[test]
fn what_rows_play_becomes_a_clip_that_sounds_the_same() -> Result<()> {
    let after = Device::new(Kind::Transpose).with(0, 5);
    for swing in [0, 40] {
        let mut s = song(vec![steps(), after.clone()])?;
        s.tracks[0].lane.swing = swing;
        s.play.groove = Groove {
            on: swing > 0,
            accent: 60,
            ..Groove::default()
        };
        let old = heard(&s)?;
        assert!(old.len() > 30, "{}", old.len());
        let mut new = s.clone();
        let (clip, count) = new.write_made(0, 0, (BAR_F, 3 * BAR_F))?;
        assert_eq!((clip, count), (0, old.len()));
        let l = &new.tracks[0].lane;
        assert_eq!((l.clips[0].start, l.clips[0].len), (BAR_F, 2 * BAR_F));
        let fx = &l.sequence.as_ref().unwrap().fx;
        assert!(!fx.0[0].on && fx.0[1].on);
        // Notes lie on whole ticks, which are 50 frames here.
        close(&old, &heard(&new)?, 26);
    }
    Ok(())
}

#[test]
fn a_part_of_a_clip_can_be_written_and_the_rest_stays() -> Result<()> {
    let s = song(vec![steps()])?;
    let mut new = s.clone();
    new.write_made(0, 0, (2 * BAR_F, 3 * BAR_F))?;
    assert_eq!(new.tracks[0].lane.clips.len(), 2);
    // Only what begins there. The bar before it has its own notes again, now
    // that the rows are off.
    let from = |all: Vec<(u64, u64, u8, u8)>| {
        let own = all.into_iter().filter(|n| n.0 >= 2 * BAR_F);
        own.collect::<Vec<_>>()
    };
    close(&from(heard(&s)?), &from(heard(&new)?), 26);
    let first = heard(&new)?;
    assert_eq!(first[0], (BAR_F, BAR_F + 48_000, 60, 90));
    Ok(())
}

#[test]
fn rows_can_be_written_where_nothing_is_and_refuse_what_they_cannot_do() -> Result<()> {
    let mut s = song(vec![steps()])?;
    // One key is held for all of it.
    let (_, count) = s.write_made(0, 0, (8 * BAR_F, 10 * BAR_F))?;
    assert!(count > 20);
    assert_eq!(s.tracks[0].lane.clips.len(), 2);
    let why = |s: &mut Session, at| s.write_made(0, at, (0, BAR_F)).unwrap_err().to_string();
    // It is off by now.
    assert_eq!(why(&mut s, 0), "Turn the device on first");
    assert_eq!(why(&mut s, 7), "This effect is gone");
    let mut still = steps();
    still.rows.clear();
    let mut s = song(vec![still])?;
    assert_eq!(why(&mut s, 0), "No step plays there");
    // One in a group is written with everything around it.
    let mut group = Device::new(Kind::Group);
    group.inside_mut().unwrap().push(steps());
    let mut s = song(vec![group])?;
    let old = heard(&s)?;
    s.write_made(0, 1, (BAR_F, 3 * BAR_F))?;
    close(&old, &heard(&s)?, 26);
    Ok(())
}

#[test]
fn a_probe_says_which_steps_the_rows_are_at() -> Result<()> {
    let mut d = Device::new(Kind::Rows);
    d.values[at(1, own::STEPS)] = 5;
    d.values[at(1, own::RATE)] = 8;
    d.values[at(2, own::WAY)] = 1;
    let s = song(vec![Device::new(Kind::Velocity), d])?;
    // Nothing plays ahead of the clip.
    assert!(s.probe(0, 1, 10).is_none());
    let mut p = s.probe(0, 1, BAR_F).context("no probe")?;
    let sixteenth = 6_000;
    for k in [0u64, 1, 5, 17, 31] {
        for frame in [k * sixteenth, k * sixteenth + 5_990] {
            // The clip starts with the second bar of the song.
            let heads = p.heads(BAR_F + frame).context("no steps")?;
            let song = 16 + k;
            assert_eq!(heads[0], Some((song % 16) as u8), "{k}");
            assert_eq!(heads[1], Some((song / 2 % 5) as u8), "{k}");
            assert_eq!(heads[2], Some(15 - (song % 16) as u8), "{k}");
        }
    }
    // Back in time or out of the clip there has to be another one.
    assert!(p.heads(BAR_F).is_none());
    assert!(p.heads(3 * BAR_F).is_none());
    Ok(())
}
