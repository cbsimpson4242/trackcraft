// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of clips that are scattered over the arrangement.
use super::super::{
    super::shell_tests::*,
    tests::{bytes, heard, once, settle, spans, studio, BAR, BASS, BEAT, HITS, KEYS, SOUND},
};
use super::*;
use crate::session::key::Key;

fn ready() -> Result<Studio> {
    let mut a = studio()?;
    a.tool_pick(Editor::Arrange, Tool::Spray)?;
    a.midi.roll.tools.spray.spread = 0;
    a.pick_clips(vec![(BASS, 0)]);
    see(&mut a);
    Ok(a)
}
fn stroke(a: &mut Studio, from: (u64, usize), to: (u64, usize)) -> Result<()> {
    let (p, q) = (at(a, from.0, from.1), at(a, to.0, to.1));
    a.press(p.0, p.1)?;
    for k in 1..=4 {
        // The program goes on between two moves of the pointer.
        a.tick()?;
        let t = k as f32 / 4.;
        a.motion(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
    }
    a.release()
}

#[test]
fn a_stroke_is_one_step_and_the_same_every_time() -> Result<()> {
    let mut a = ready()?;
    a.midi.roll.tools.spray.density = 1;
    a.midi.roll.tools.spray.scatter = 60;
    a.midi.roll.tools.spray.spread = 5;
    // `once` compares the bytes after undo and redo.
    once(&mut a, "a stroke", |a| stroke(a, (4 * BAR, BASS), (7 * BAR - BEAT, BASS)))?;
    let first = (spans(&a, BASS), heard(&a, BASS));
    assert!(first.0.len() > 2, "{:?}", first.0);
    a.action(Undo)?;
    settle(&mut a);
    a.pick_clips(vec![(BASS, 0)]);
    stroke(&mut a, (4 * BAR, BASS), (7 * BAR - BEAT, BASS))?;
    assert_eq!((spans(&a, BASS), heard(&a, BASS)), first, "the same again");
    a.action(Undo)?;
    a.midi.roll.tools.spray.seed += 1;
    a.pick_clips(vec![(BASS, 0)]);
    stroke(&mut a, (4 * BAR, BASS), (7 * BAR - BEAT, BASS))?;
    assert_ne!((spans(&a, BASS), heard(&a, BASS)), first, "another seed");
    Ok(())
}

/// A copy that takes a clip away, or lands on the chosen one, does not change
/// what the next one is a copy of.
#[test]
fn every_copy_is_of_what_was_chosen() -> Result<()> {
    let mut a = ready()?;
    a.midi.roll.tools.spray.density = 1;
    a.midi.roll.tools.spray.scatter = 0;
    // The second clip, over the first, over itself and on behind it.
    a.pick_clips(vec![(KEYS, 1)]);
    once(&mut a, "over all", |a| stroke(a, (0, KEYS), (7 * BAR, KEYS)))?;
    let new = spans(&a, KEYS);
    assert!(new.len() >= 7, "{new:?}");
    let all = heard(&a, KEYS);
    assert!(all.len() >= 14 && all.iter().all(|n| [72, 74].contains(&n.1)), "{all:?}");
    Ok(())
}

/// One of each kind is chosen on one track, and the dice take both.
#[test]
fn both_kinds_on_one_track_are_scattered_each_as_it_is() -> Result<()> {
    let mut a = ready()?;
    let s = &mut a.now.session;
    s.move_clips(&[(SOUND, 0)], BAR as i64, |_| Some(BASS), false)?;
    let t = &s.tracks[BASS];
    let old = t.lane.clips.len();
    let find = |keys| t.lane.clips.iter().position(|c| t.keys(c) == keys && !c.is_blank());
    let both = vec![(BASS, find(true).unwrap()), (BASS, find(false).unwrap())];
    a.now.id += 1;
    a.midi.roll.tools.spray.density = 4;
    a.pick_clips(both.clone());
    once(&mut a, "both kinds", |a| stroke(a, (4 * BAR, BASS), (7 * BAR, BASS)))?;
    // What was made is selected after a stroke, and not after a step is redone.
    a.action(Undo)?;
    settle(&mut a);
    a.pick_clips(both);
    see(&mut a);
    stroke(&mut a, (4 * BAR, BASS), (7 * BAR, BASS))?;
    let t = &a.now.session.tracks[BASS];
    assert!(t.lane.clips.len() > old + 1);
    let new: Vec<_> = a.picked().into_iter().map(|(_, j)| &t.lane.clips[j]).collect();
    for keys in [true, false] {
        assert!(new.iter().any(|c| t.keys(c) == keys), "{keys}");
    }
    // Every one has something of its kind in it.
    let sheet = |c: &session::Clip| if t.keys(c) { !c.is_blank() } else { !c.silent };
    assert!(new.iter().all(|c| sheet(c)));
    // The same tool again takes no copy as a place that is filled by the other.
    let before = a.now.session.tracks[BASS].lane.clips.iter().filter(|c| c.audio).count();
    a.pick_clips(vec![(BASS, 0)]);
    once(&mut a, "over both", |a| stroke(a, (4 * BAR, BASS), (7 * BAR, BASS)))?;
    let after = a.now.session.tracks[BASS].lane.clips.iter().filter(|c| c.audio).count();
    assert_eq!(before, after, "notes cut no audio");
    Ok(())
}

#[test]
fn a_stroke_of_any_tool_goes_on_while_pictures_are_drawn() -> Result<()> {
    for tool in [Tool::Knife, Tool::Eraser, Tool::Spray] {
        let mut a = ready()?;
        a.tool_pick(Editor::Arrange, tool)?;
        see(&mut a);
        once(&mut a, tool.name(), |a| stroke(a, (BEAT, KEYS), (BEAT, SOUND)))?;
    }
    Ok(())
}

#[test]
fn copies_stay_in_the_key_and_loud_as_asked() -> Result<()> {
    let mut a = ready()?;
    let key = Key::new(2, 1);
    a.now.session.tonal.set(0, Some(key));
    let s = &mut a.midi.roll.tools.spray;
    (s.density, s.spread, s.low, s.high) = (1, 9, 40, 70);
    once(&mut a, "in the key", |a| stroke(a, (4 * BAR, BASS), (7 * BAR - BEAT, BASS)))?;
    let new = heard(&a, BASS);
    let new: Vec<_> = new.iter().filter(|n| n.0 >= 16.).collect();
    assert!(new.len() > 6 && new.iter().all(|n| key.has(n.1.into())), "{new:?}");
    let all = a.now.session.tracks[BASS].notes_between((4 * BAR, 9 * BAR));
    assert!(all.iter().all(|n| (40..=70).contains(&n.1.note.velocity)));
    // The clip that they come from is as it was.
    assert_eq!(heard(&a, BASS)[..3], [(0., 36), (1., 38), (2., 40)]);
    Ok(())
}

#[test]
fn copies_of_both_kinds_go_to_any_track() -> Result<()> {
    let mut a = ready()?;
    a.midi.roll.tools.spray.density = 1;
    once(&mut a, "another track", |a| stroke(a, (4 * BAR, KEYS), (5 * BAR, KEYS)))?;
    assert!(spans(&a, KEYS).iter().any(|s| s.0 >= 4 * BAR));
    a.pick_clips(vec![(BASS, 0)]);
    see(&mut a);
    let sound = spans(&a, SOUND);
    once(&mut a, "over sound", |a| stroke(a, (5 * BAR, SOUND), (6 * BAR - BEAT, SOUND)))?;
    // Notes lie beside the sound there, which is as it was.
    let t = &a.now.session.tracks[SOUND];
    assert!(t.lane.mixed() && spans(&a, SOUND).len() > sound.len());
    assert!(!heard(&a, SOUND).is_empty() && heard(&a, SOUND).iter().all(|n| n.0 >= 20.));
    let whole = |c: &&session::Clip| !t.keys(c) && c.level.gain == 1.;
    assert_eq!(t.lane.clips.iter().filter(whole).count(), sound.len());
    // Sound keeps its pitch and gets quieter.
    a.pick_clips(vec![(HITS, 0)]);
    let s = &mut a.midi.roll.tools.spray;
    (s.low, s.high) = (64, 64);
    once(&mut a, "sound", |a| stroke(a, (4 * BAR, HITS), (5 * BAR, HITS)))?;
    let clips = &a.now.session.tracks[HITS].lane.clips;
    let new = clips.iter().filter(|c| c.start >= 4 * BAR);
    let gains: Vec<f32> = new.map(|c| c.level.gain).collect();
    let quieter = |gains: &[f32]| gains.iter().all(|g| (g - 64. / 127.).abs() < 1e-6);
    assert!(!gains.is_empty() && quieter(&gains));
    // The same on a track of notes, whose own notes stay as they are.
    a.pick_clips(vec![(HITS, 0)]);
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    let notes = heard(&a, BASS);
    once(&mut a, "sound among notes", |a| stroke(a, (6 * BAR, BASS), (7 * BAR, BASS)))?;
    let t = &a.now.session.tracks[BASS];
    let new = t.lane.clips.iter().filter(|c| !t.keys(c) && !c.is_blank());
    let gains: Vec<f32> = new.map(|c| c.level.gain).collect();
    assert!(!gains.is_empty() && quieter(&gains));
    assert_eq!(heard(&a, BASS), notes);
    // What was made is selected, and nothing that lies under it.
    a.action(Undo)?;
    settle(&mut a);
    a.pick_clips(vec![(HITS, 0)]);
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    stroke(&mut a, (6 * BAR, BASS), (7 * BAR, BASS))?;
    let (chosen, t) = (a.picked(), &a.now.session.tracks[BASS]);
    assert!(chosen.len() == gains.len() && chosen.iter().all(|c| c.0 == BASS && t.sound_at(c.1)));
    Ok(())
}

#[test]
fn a_stroke_can_be_dropped_and_ends_at_its_limit() -> Result<()> {
    let mut a = ready()?;
    let before = bytes(&a.now.session)?;
    let (p, q) = (at(&a, 4 * BAR, BASS), at(&a, 6 * BAR, BASS));
    a.press(p.0, p.1)?;
    a.motion(q.0, q.1);
    assert!(a.spray_drops().len() > 4 && a.status.contains("copies"));
    see(&mut a);
    key(&mut a, "Esc")?;
    a.release()?;
    assert!(a.spray_drops().is_empty());
    assert!(steps(&a) == 0 && bytes(&a.now.session)? == before);
    // However long the way is.
    a.midi.roll.tools.spray.density = 16;
    a.press(p.0, p.1)?;
    for k in 0..40u64 {
        let (x, y) = at(&a, (k % 2) * 8 * BAR + k * 700, BASS);
        a.motion(x, y);
    }
    assert!(a.spray_drops().len() <= MOST);
    a.tool_cancel();
    // Nothing chosen: it says so.
    a.pick_clips(vec![]);
    a.now.clip = 99;
    assert!(a.press(p.0, p.1).is_err());
    Ok(())
}

#[test]
fn keys_spray_a_bar_or_the_marked_time() -> Result<()> {
    let mut a = ready()?;
    a.now.track = BASS;
    a.midi.roll.tools.spray.density = 2;
    a.cursor = 5 * BAR;
    once(&mut a, "a bar", |a| key(a, "9"))?;
    let new = |a: &Studio| {
        let all = spans(a, BASS).into_iter().map(|s| s.0);
        all.filter(|s| *s >= 3 * BAR).collect::<Vec<_>>()
    };
    assert_eq!(new(&a), [5 * BAR, 5 * BAR + 2 * BEAT]);
    Ok(())
}
