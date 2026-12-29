// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with content of their own in the browser: saved with their notes or
//! events, loop and curves, heard as they will sound, and dropped as clips
//! that share nothing with the ones they were made of.
use super::*;
use crate::audio::automation::{self as auto, Param, Point, Shape};
use session::{clips::Looping, events, preset::content::Content, takes::Place};

const BAR: u64 = 96_000;

/// Save the clip at the cursor under this name, and find it in the browser.
fn kept(a: &mut Studio, dir: &Path, name: &str) -> Result<Content> {
    a.perform(commands::index("preset.save-clip"))?;
    a.type_text(name)?;
    key(a, "Enter")?;
    settle(a)?;
    let path = keep::path_for(&library(dir), Kind::Clip, name);
    let data = std::fs::read(&path)?;
    let has = |s: &str| data.windows(s.len()).any(|w| w == s.as_bytes());
    assert!(!has(&dir.to_string_lossy()) && !has("/tmp") && !has("/home"));
    a.library_look(vec![path.clone()]);
    if a.browser.shown.is_none() {
        a.browser_panel()?;
    }
    until(a, "seen", |a| {
        let all = a.browser.catalogue();
        let found = all.items.iter().any(|i| i.about.name == name);
        found
    })?;
    search(a, name)?;
    assert_eq!(first(a), name);
    Ok(Preset::read(&path)?.content()?.0)
}
/// What the browser plays for the result.
fn preview(a: &mut Studio) -> Result<(Session, u64, u64)> {
    let before = a.now.session.clone();
    key(a, "Ctrl+Space")?;
    settle(a)?;
    same(&a.now.session, &before, "by listening");
    let show = a.browser.hear.made.take().context("nothing to hear")??;
    Ok((show.session, show.from, show.frames))
}
fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, x| m.max(x.abs()))
}
/// The song with nothing but one clip in it.
fn only(s: &Session, track: usize, clip: usize) -> Session {
    let mut s = s.clone();
    let t = &mut s.tracks[track].lane;
    t.clips = vec![t.clips[clip].clone()];
    (t.slots, t.curves) = (None, vec![]);
    s.tracks = vec![s.tracks.swap_remove(track)];
    s
}

#[test]
fn a_looped_clip_is_kept_heard_and_dropped_with_its_own_notes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.session = Session::default();
    a.now.session.bpm = 120.into();
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = (0..4u32)
        .map(|i| session::Note {
            tick: i * 480,
            key: 50 + 3 * i as u8,
            len: 300,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let all = instruments::factory(instruments::Kind::Polysynth);
    seq.play_with(all.into_iter().next().context("no sound")?);
    let mut t = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
    t.lane.sound.insert(None, Module::new(sound::Kind::Gain))?;
    t.lane.sound.enabled = true;
    let gain = Param::Module {
        module: t.lane.sound.modules[0].id,
        kind: sound::Kind::Gain,
        param: 0,
    };
    a.now.session.tracks = vec![t];
    a.tidy();
    a.arrange_change("Loop", |s| {
        s.loop_clips(&[(0, 0)], Looping::Shown)?;
        s.resize_clips(&[(0, 0)], false, BAR as i64)?;
        let line = vec![Point::new(0, 0.3, Shape::Linear), Point::new(BAR / 2, 0.7, Shape::Hold)];
        auto::store(s, Owner::Clip(0, 0), &gain, line)?;
        s.duplicate_clips(&[(0, 0)], true)
    })?;
    // A lane over it belongs to the song and not to the clip.
    a.arrange_change("Curve", |s| {
        auto::store(s, Owner::Track(0), &Param::Volume, vec![Point::new(0, 0.5, Shape::Hold)])
    })?;
    (a.now.track, a.now.clip, a.cursor) = (0, 0, 0);
    let c = a.now.session.tracks[0].lane.clips[0].clone();
    assert!(c.linked() && c.loops() && c.len == 2 * BAR);
    let Content::Clip(made) = kept(&mut a, dir.path(), "Riff")? else {
        panic!("no clip")
    };
    assert!(!made.clip.linked() && made.clip.loops() && made.clip.curves.len() == 1);
    assert_eq!(made.clip.len, 2 * BAR);

    // It is heard with both rounds and its curve.
    let (show, from, frames) = preview(&mut a)?;
    assert!(from == 0 && frames >= 2 * BAR);
    assert!(show.shelf(Owner::Track(0)).rows.is_empty() && show.tracks[0].lane.curves.is_empty());
    let mut own = only(&a.now.session, 0, 0);
    own.tracks[0].lane.volume = show.tracks[0].lane.volume;
    let heard = &show.tracks[0].lane.clips;
    assert_eq!((heard.len(), heard[0].len, show.end()), (1, 2 * BAR, 2 * BAR));
    let (x, y) = (render(&show)?, render(&own)?);
    let round = 2 * BAR as usize;
    assert!(loud(&x[..round / 2]) > 1e-2 && loud(&x[round / 2..round]) > 1e-2);
    let far = x[..round].iter().zip(&y[..round]).map(|(a, b)| (a - b).abs());
    let far = far.fold(0f32, f32::max) * show.master as f32 / own.master as f32;
    assert!(far < 0.02 || show.master != own.master, "{far}");

    // Where it lands it is a clip like any other, linked to nothing.
    a.cursor = 6 * BAR;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let t = &a.now.session.tracks[0];
    let new = t.lane.clips.iter().position(|c| c.start == 6 * BAR);
    let new = new.with_context(|| a.status.clone())?;
    assert!(!t.lane.clips[new].linked() && t.lane.clips[new].loops());
    let keys = |s: &Session, j: usize| -> Vec<u8> {
        let t = &s.tracks[0];
        let all = t.notes_of(&t.lane.clips[j], u64::MAX);
        all.iter().map(|x| x.note.key).collect()
    };
    assert_eq!(keys(&a.now.session, new), keys(&a.now.session, 0));
    a.arrange_change("Up", |s| s.transpose_clips(&[(0, new)], 12))?;
    assert_eq!(keys(&a.now.session, new)[0], 62);
    assert_eq!((keys(&a.now.session, 0)[0], keys(&a.now.session, 1)[0]), (50, 50));
    let l = &a.now.session.tracks[0].lane;
    assert!(l.clips[0].linked_to(&l.clips[1]));
    Ok(())
}

#[test]
fn a_clip_with_events_is_kept_heard_and_dropped_with_all_of_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.session = events::sample::busy()?;
    a.tidy();
    let clips = a.now.session.tracks[0].lane.clips.iter();
    let j = clips.clone().position(|c| c.reel.is_some() && c.heard());
    let j = j.context("no events")?;
    let c = a.now.session.tracks[0].lane.clips[j].clone();
    (a.now.track, a.now.clip, a.cursor) = (0, j, c.start);
    let Content::Clip(made) = kept(&mut a, dir.path(), "Cuts")? else {
        panic!("no clip")
    };
    let count = c.pieces().len();
    assert!(count > 2 && made.clip.pieces().len() == count);
    let (show, _, frames) = preview(&mut a)?;
    assert!(frames >= c.len && loud(&render(&show)?) > 1e-2);
    assert_eq!(show.tracks[0].lane.clips[0].pieces().len(), count);
    // Onto a track of its own, where an edit leaves the first one alone.
    key(&mut a, "Shift+Enter")?;
    settle(&mut a)?;
    let n = a.now.session.tracks.len() - 1;
    let new = &a.now.session.tracks[n].lane.clips[0];
    assert!(n > 1 && new.pieces().len() == count && !new.linked(), "{}", a.status);
    a.arrange_change("Event", |s| {
        let none = session::stretch::Progress::default();
        s.edit_events(n, Place::Clip(0), &[0], &events::Op::Gain(0.2), &none)
    })?;
    assert!(a.now.session.tracks[0].lane.clips[j] == c);
    a.now.session.check_whole()?;
    Ok(())
}
