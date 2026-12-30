// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks with both kinds of clips as presets, as templates and as parts of
//! another project.
use super::{tests::*, Kind, *};
use crate::audio::tests::render;
use crate::session::{
    catalog::inside::{Goal, Part},
    folders::Place as Row,
    piece::Keep,
    preset::{whole::Whole, About, Content, Preset},
};

const HERE: Row = Row {
    folder: 0,
    index: 0,
};
fn named() -> Result<Session> {
    let mut s = mixed()?;
    s.tracks[0].lane.name = "Both".into();
    Ok(s)
}
fn near(a: &Session, b: &Session, what: &str) -> Result<()> {
    let (a, b) = (render(a)?, render(b)?);
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (a, b)) in a.iter().zip(&b).enumerate() {
        assert!((a - b).abs() < 1e-6, "{what}, frame {}: {a} and {b}", i / 2);
    }
    Ok(())
}

#[test]
fn presets_and_templates_hold_both_kinds() -> Result<()> {
    let s = named()?;
    let w = Whole::of(&s, &[0], &[], Keep::ALL)?;
    // Only what the clips play comes along of the audio.
    let t = &w.piece.tracks[0];
    assert_eq!(told(&w.piece), told(&s));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Both.tcpreset");
    let all = Content::Whole(Box::new(w));
    Preset::new(About::named("Both"), &all)?.write(&path, false)?;
    let (Content::Whole(w), _) = Preset::read(&path)?.content()? else {
        bail!("no tracks");
    };
    let tape = |s: &Session| s.tracks[0].media_for(Kind::Audio).frames;
    assert!(tape(&w.piece) < tape(&s), "{}", tape(&w.piece));
    let mut there = Session {
        master: s.master,
        ..s.frame()
    };
    w.put(&mut there, HERE)?;
    near(&s, &there, "a preset")?;
    opened(&bytes(&there)?)?;
    // Without its clips it is a plain track with the same instrument.
    let w = Whole::of(&s, &[0], &[], Keep::NOTHING)?;
    let t = &w.piece.tracks[0];
    assert!(t.takes_notes() && t.tape.is_none() && !t.lane.mixed());
    assert_eq!(t.lane.voice, s.tracks[0].lane.voice);
    Ok(())
}
#[test]
fn parts_of_another_project_keep_their_kind() -> Result<()> {
    let from = named()?;
    let audio = told(&from).iter().position(|k| *k == Kind::Audio).unwrap();
    let notes = told(&from).iter().position(|k| *k == Kind::Notes).unwrap();
    let goal = Goal {
        place: HERE,
        at: 0,
        track: None,
        slot: None,
        scene: 0,
    };
    // All of it.
    let mut to = Session {
        master: from.master,
        ..from.frame()
    };
    to.bring(&from, &[Part::Track(0)], &[], goal)?;
    near(&from, &to, "a track")?;
    // One clip onto a track that has the other kind.
    let mut to = song(vec![keys()?, sounds()?]);
    let onto = |track| Goal {
        at: 24_000 * 24,
        track: Some(track),
        ..goal
    };
    let new = to.bring(&from, &[Part::Clip(0, audio)], &[], onto(0))?;
    assert_eq!((new.tracks.len(), new.clips[0].0), (0, 0));
    assert!(to.tracks[0].lane.mixed() && to.tracks.len() == 2);
    // Into slots of tracks of the other kind.
    for (part, track) in [(audio, 0), (notes, 1)] {
        let goal = Goal {
            slot: Some(3),
            ..onto(track)
        };
        to.bring(&from, &[Part::Clip(0, part)], &[], goal)?;
        let t = &to.tracks[track];
        let c = t.lane.slot(3).context("no clip")?;
        assert_eq!(t.kind(c), from.tracks[0].kind(&from.tracks[0].lane.clips[part]));
    }
    opened(&bytes(&to)?)?;
    Ok(())
}
