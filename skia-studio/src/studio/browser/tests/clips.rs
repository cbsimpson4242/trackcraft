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
    let far = far.fold(0f32, f32::max) * show.master / own.master;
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

/// A kit from the library changes what the clips of a drum track strike, and
/// nothing about the clips: neither those that repeat nor those that are linked.
/// The rows of the drum grid have the names of the new drums at once.
#[test]
fn a_kit_lands_on_a_track_of_clips_and_leaves_them_as_they_are() -> Result<()> {
    use instruments::{percussion, Kind as Sort};
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = (0..8u32)
        .map(|i| session::Note {
            tick: i * 240,
            key: 36 + i as u8,
            len: 200,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let kits = instruments::factory(Sort::Drums);
    seq.play_with(kits.first().context("no kit")?.clone());
    let t = session::sequence::instrument_track("Hits".into(), seq, 0, vec![])?;
    a.now.session = Session::default();
    a.now.session.bpm = 120.into();
    a.now.session.tracks = vec![t];
    a.tidy();
    a.arrange_change("Clips", |s| {
        s.loop_clips(&[(0, 0)], Looping::Shown)?;
        s.resize_clips(&[(0, 0)], false, BAR as i64)?;
        s.duplicate_clips(&[(0, 0)], true)?;
        let own = s.copy_clips(&[(0, 0)], 6 * BAR as i64, Some, false)?;
        s.transpose_clips(&own, 1)
    })?;
    (a.now.track, a.now.clip, a.arrange.focus) = (0, 0, false);
    a.pick_clips(vec![(0, 0)]);
    a.arrange.focus = false;
    a.action(Tab(Tab::Notes))?;
    see(&mut a);
    let clips = |a: &Studio| {
        let t = &a.now.session.tracks[0];
        let q = t.lane.sequence.as_ref().unwrap();
        (t.lane.clips.clone(), q.notes.clone())
    };
    let was = clips(&a);
    assert_eq!((was.0.len(), was.0.iter().filter(|c| c.linked()).count()), (3, 2));
    let sound = render(&a.now.session)?;
    for name in ["Ringing circuits", "Bent sines"] {
        if a.browser.shown.is_none() {
            a.browser_panel()?;
        }
        search(&mut a, name)?;
        assert_eq!(first(&a), name);
        key(&mut a, "Enter")?;
        settle(&mut a)?;
        see(&mut a);
        assert!(clips(&a) == was, "{name}: {}", a.status);
        let t = &a.now.session.tracks[0];
        let p = t.lane.sequence.as_ref().and_then(|q| q.patch.as_ref());
        let p = p.context("no kit")?;
        assert_eq!(p.name, name);
        // Its drums came later, and each row says which one it is.
        let later = (0..16).filter(|i| p.pad_model(*i) >= percussion::EARLY);
        assert!(later.count() > 10);
        assert!(a.midi.roll.drumming());
        for i in 0..16 {
            let called = p.pad_name(i).context("an empty pad")?;
            let row = (36 + i as u8, called);
            assert!(a.midi.roll.tools.pads.contains(&row), "{row:?}");
        }
        let now = render(&a.now.session)?;
        assert!(loud(&now) > 1e-2 && now != sound);
    }
    // A pad without a name of its own is called after its drum.
    let row = |a: &Studio| {
        let pads = &a.midi.roll.tools.pads;
        pads.iter().find(|p| p.0 == 36).map(|p| p.1.clone())
    };
    for model in percussion::EARLY..percussion::NAMES.len() {
        a.arrange_change("Drum", |s| {
            let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
            let p = q.patch.as_deref_mut().context("no kit")?;
            p.dress(0, model);
            p.pad_mut(0).name.clear();
            Ok(())
        })?;
        see(&mut a);
        assert_eq!(row(&a).as_deref(), Some(percussion::NAMES[model]));
        assert!(clips(&a) == was);
    }
    Ok(())
}
