// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of sound on clips of notes, by pointer and by keyboard: each bounces
//! what it needs, is one step, and leaves the old project when it is undone.
use super::*;
use crate::studio::shell_tests::{click, hold, key, look};
use first::After;

const SAID: &str = "The notes were bounced for it   •   Ctrl+Z to undo";
const ROOM: (u32, u32) = (1440, 900);
/// Where the second clip of notes begins, in samples of both sides.
const SEAM: usize = 2 * 48_000;

/// Notes that only play live, with sound beside them, on the second track.
fn both() -> Result<Rig> {
    with_notes(2)
}
/// The same with the notes in so many clips.
fn with_notes(clips: u64) -> Result<Rig> {
    let mut a = Rig::new()?;
    let mut t = keys()?;
    let c = t.lane.clips[0].clone();
    let at = |k| c.start + k * c.len / clips;
    let parts = (0..clips).map(|k| c.slice(at(k), at(k + 1)));
    t.lane.clips = parts.flatten().collect();
    let mut beside = tone()?;
    beside.lane.clips.remove(1);
    // The middle of every clip is free, for the pointer.
    for (c, start) in beside.lane.clips.iter_mut().zip([16_000, 30_000]) {
        (c.start, c.len) = (start, 7_000);
    }
    let bpm = a.now.session.bpm;
    t.join_kinds(beside, bpm)?;
    (t.lane.volume, t.lane.pan) = (0.7, -0.2);
    a.a.now.session.tracks[1] = t;
    a.a.now.session.use_phrases_everywhere()?;
    a.a.now.session.tidy_phrases()?;
    a.now.track = 1;
    a.arrange_refresh();
    look(&mut a, ROOM);
    Ok(a)
}
fn notes(a: &Studio, track: usize) -> Vec<usize> {
    let t = &a.now.session.tracks[track];
    let all = t.lane.clips.iter().enumerate();
    all.filter(|(_, c)| t.keys(c)).map(|c| c.0).collect()
}
/// Use a control of the page on show.
fn tool(a: &mut Studio, label: &str) -> Result<()> {
    look(a, ROOM);
    let all = a.panel.tools.iter().position(|t| t.label == label);
    let k = all.with_context(|| format!("no control {label}"))?;
    click(a, Tool(k))
}
/// Run a command from the palette, as somebody without a pointer does.
fn type_command(a: &mut Studio, name: &str) -> Result<()> {
    key(a, "Ctrl+Enter")?;
    a.type_text(name)?;
    let first = &a.desk.palette.as_ref().context("no palette")?.rows[0];
    assert_eq!(first.name, name);
    key(a, "Enter")
}
fn split_wait(a: &mut Rig) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(120);
    while a.splitting() {
        assert!(Instant::now() < until, "{}", a.status);
        std::thread::sleep(Duration::from_millis(2));
        a.a.tick()?;
    }
    Ok(())
}
/// One step, which gives the old bytes back.
#[track_caller]
fn undone(a: &mut Rig, before: &[u8], what: &str) {
    assert_eq!(a.undo.len(), 1, "{what}: {}", a.status);
    let after = a.bytes().unwrap();
    assert!(after != before, "{what}");
    a.action(Undo).unwrap();
    assert!(a.bytes().unwrap() == before, "{what}");
    a.action(Redo).unwrap();
    assert!(a.bytes().unwrap() == after, "{what}");
    a.action(Undo).unwrap();
    assert!(a.undo.is_empty());
}

#[test]
fn notes_and_sound_are_joined_by_pointer_and_by_keys() -> Result<()> {
    let mut a = both()?;
    let (before, was) = (a.bytes()?, sound(&a.now.session)?);
    let count = a.now.session.tracks[1].lane.clips.len();
    assert_eq!((notes(&a, 1).len(), count), (2, 4));
    for way in ["pointer", "keys", "clip page"] {
        a.pick_none();
        match way {
            "pointer" => {
                for j in 0..count {
                    hold(&mut a, if j == 0 { "" } else { "Ctrl" });
                    look(&mut a, ROOM);
                    click(&mut a, Clip(1, j))?;
                }
                hold(&mut a, "");
                a.open_bounce()?;
                tool(&mut a, "Join selected")?;
            }
            "keys" => {
                (a.now.track, a.now.clip) = (1, 0);
                a.pick_clips((0..count).map(|j| (1, j)).collect());
                key(&mut a, "Ctrl+Alt+Shift+J")?;
            }
            _ => {
                let t = &a.now.session.tracks[1];
                let sounds = (0..count).find(|j| t.sound_at(*j));
                (a.now.track, a.now.clip) = (1, sounds.context("no sound")?);
                (0..count).for_each(|j| a.wave_extend(j));
                a.perform(commands::index("audio.consolidate"))?;
            }
        }
        assert!(a.desk.ask.is_none(), "{way}");
        a.wait()?;
        let t = &a.now.session.tracks[1];
        assert_eq!(t.lane.clips.len(), 1, "{way}: {}", a.status);
        assert!(t.sound_at(0) && t.takes_notes(), "{way}");
        assert_eq!(a.status, format!("Consolidated into one clip   •   {SAID}"));
        // To the bit what the notes played.
        let now = sound(&a.now.session)?;
        assert!(now[..was.len()] == was, "{way}");
        undone(&mut a, &before, way);
    }
    // Time that is marked joins each kind for itself, as it always did.
    a.arrange.range = Some((0, a.now.session.end()));
    (a.arrange.on, a.arrange.lanes) = (On::Time, Some(vec![1]));
    a.consolidate()?;
    a.wait()?;
    assert_eq!(notes(&a, 1).len(), 1, "{}", a.status);
    assert_eq!(a.now.session.tracks[1].lane.clips.len(), 2);
    Ok(())
}
#[test]
fn notes_are_split_into_stems_by_pointer_and_by_keys() -> Result<()> {
    for (clips, way) in [(1, "pointer"), (1, "keys"), (2, "keys")] {
        let mut a = with_notes(clips)?;
        a.splitter_set_fast();
        let (before, was) = (a.bytes()?, sound(&a.now.session)?);
        let own = notes(&a, 1);
        a.pick_none();
        look(&mut a, ROOM);
        click(&mut a, Clip(1, own[0]))?;
        match way {
            "pointer" => {
                a.open_bounce()?;
                tool(&mut a, "Split into stems")?;
            }
            _ => type_command(&mut a, "Split into stems")?,
        }
        // The clip shows how far it is.
        let t = &a.now.session.tracks[1];
        assert!(a.split_of(t, &t.lane.clips[own[0]]).is_some(), "{}", a.status);
        split_wait(&mut a)?;
        assert!(a.status.starts_with("Split into stems   •   The notes were bounced"));
        assert!(a.status.ends_with("Ctrl+Z to undo"), "{}", a.status);
        let s = &a.now.session;
        assert_eq!(s.tracks.len(), 4, "{way}");
        // The notes are still there, and not heard.
        let t = &s.tracks[1];
        assert!(t.keys(&t.lane.clips[own[0]]) && t.lane.clips[own[0]].silent);
        assert!(own[1..].iter().all(|j| !t.lane.clips[*j].silent));
        // As with events, the echoes of one clip meet the notes of the other.
        let n = if clips == 1 { was.len() } else { SEAM };
        near(&sound(s)?[..n], &was[..n], 2e-5);
        undone(&mut a, &before, way);
    }
    Ok(())
}
#[test]
fn events_of_notes_are_edited_by_pointer_and_by_keys() -> Result<()> {
    for (clips, way) in [(1, "keys of the arrangement"), (1, "palette"), (1, "pointer"), (2, "pointer")] {
        let mut a = with_notes(clips)?;
        let (before, was) = (a.bytes()?, sound(&a.now.session)?);
        let own = notes(&a, 1);
        a.pick_none();
        look(&mut a, ROOM);
        click(&mut a, Clip(1, own[0]))?;
        match way {
            "palette" => type_command(&mut a, "Give keys to events")?,
            "pointer" => {
                a.action(Tab(Tab::Tools(2)))?;
                tool(&mut a, "Edit events")?;
            }
            _ => key(&mut a, "Alt+I")?,
        }
        a.wait()?;
        let t = &a.now.session.tracks[1];
        let c = &t.lane.clips[a.now.clip];
        assert!(!t.keys(c) && c.reel.is_some(), "{way}: {}", a.status);
        assert!(a.events.focus && a.events.picks == [0], "{way}");
        let now = sound(&a.now.session)?;
        match clips {
            // To the bit what the notes played.
            1 => assert!(now[..was.len()] == was, "{way}"),
            // The instrument holds back what sounds at once, so where the echoes
            // of one clip meet the notes of the other, it is not the same.
            _ => near(&now[..SEAM], &was[..SEAM], 1e-6),
        }
        // The rest of the notes are what they were.
        assert_eq!(notes(&a, 1).len(), own.len() - 1);
        a.events.focus = false;
        undone(&mut a, &before, way);
    }
    Ok(())
}
#[test]
fn a_gain_for_notes_is_set_with_the_pointer_in_one_step() -> Result<()> {
    let mut a = both()?;
    let before = a.bytes()?;
    let own = notes(&a, 1);
    for way in ["pointer", "palette"] {
        look(&mut a, ROOM);
        click(&mut a, Clip(1, own[0]))?;
        match way {
            "pointer" => {
                a.action(Tab(Tab::Tools(2)))?;
                tool(&mut a, "Normalize")?;
            }
            _ => {
                let all = commands::registry().list.iter();
                let is = |c: &&commands::Command| {
                    matches!(c.run, commands::Run::Control(_, "Print", "Normalize", 1))
                };
                let at = all.clone().position(|c| is(&c));
                a.perform(at.context("no such command")?)?;
            }
        }
        a.wait()?;
        let t = &a.now.session.tracks[1];
        assert!(t.sound_at(a.now.clip) && t.lane.clips[a.now.clip].level.gain != 1.);
        let said = format!("Clip gain set for a 0 dB peak   •   {SAID}");
        assert_eq!(a.status, said, "{way}");
        undone(&mut a, &before, way);
    }
    Ok(())
}
/// A kit of the sound of notes leaves the notes alone.
#[test]
fn what_is_made_of_the_sound_of_notes_leaves_them_there() -> Result<()> {
    let mut a = both()?;
    let before = a.bytes()?;
    let own = notes(&a, 1);
    let old = a.now.session.tracks[1].clone();
    look(&mut a, ROOM);
    click(&mut a, Clip(1, own[0]))?;
    a.wave_kit_of(crate::session::edits::Cut::Grid(0.5), false)?;
    a.wait()?;
    let s = &a.now.session;
    assert_eq!(s.tracks.len(), 3, "{}", a.status);
    let t = &s.tracks[1];
    assert!(t.lane.clips == old.lane.clips && t.same_audio(&old));
    assert!(t.lane.mute);
    assert!(a.status.contains("The notes were bounced for it"), "{}", a.status);
    undone(&mut a, &before, "kit");
    Ok(())
}
/// Whatever comes to nothing leaves nothing of the bounce, and what could be
/// done again can still be.
#[test]
fn an_edit_that_comes_to_nothing_takes_its_bounce_along() -> Result<()> {
    let mut a = both()?;
    a.action(Mute(0))?;
    a.action(Undo)?;
    let before = a.bytes()?;
    let own = notes(&a, 1);
    a.now.clip = own[0];
    // It fails.
    a.print_for(After::Stays, Tail::None, |_| anyhow::bail!("No such luck"))?;
    let failed = loop {
        std::thread::sleep(Duration::from_millis(2));
        match a.tick() {
            Err(e) => break e,
            Ok(()) => assert!(a.bounce.is_some(), "{}", a.status),
        }
    };
    assert_eq!(failed.to_string(), "No such luck");
    assert!(a.bytes()? == before && a.undo.is_empty() && a.redo.len() == 1);
    // It has nothing to do.
    a.now.clip = own[0];
    a.print_for(After::Stays, Tail::None, |_| Ok(()))?;
    a.wait()?;
    assert!(a.bytes()? == before && a.undo.is_empty() && a.redo.len() == 1);
    // It is cancelled, before and after the bounce is done.
    a.now.clip = own[0];
    a.wave_normalize(false)?;
    a.bounce_cancel()?;
    a.wait()?;
    assert!(a.bytes()? == before && a.undo.is_empty() && a.redo.len() == 1);
    a.wave.patience = Duration::ZERO;
    a.now.clip = own[0];
    a.wave_normalize(false)?;
    while a.bounce.is_some() {
        std::thread::sleep(Duration::from_millis(2));
        a.a.tick()?;
    }
    a.wave_cancel();
    a.wait()?;
    a.a.tick()?;
    assert!(a.bytes()? == before && a.undo.is_empty() && a.redo.len() == 1);
    a.action(Redo)?;
    Ok(())
}
#[test]
fn notes_that_nothing_plays_say_why_their_sound_is_not_edited() -> Result<()> {
    let mut a = both()?;
    let own = notes(&a, 1);
    a.a.now.session.tracks[1].lane.rest.instrument = true;
    a.now.clip = own[0];
    a.pick_clips(vec![(1, own[0])]);
    let why = "Nothing plays these notes that could be bounced";
    assert_eq!(a.events_enter_refusal(), Some(why));
    assert!(a.events_enter().is_err() && a.split_go().is_err());
    a.pick_clips((0..4).map(|j| (1, j)).collect());
    let e = a.consolidate().unwrap_err();
    assert!(e.to_string().contains("Reactivate it"), "{e}");
    assert!(a.undo.is_empty() && a.bounce.is_none());
    Ok(())
}
