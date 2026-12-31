// SPDX-License-Identifier: GPL-3.0-or-later
//! Choosing patterns from the list, linking equal clips and the names of new
//! clips, as keys, clicks and the settings do them.
use super::super::patterns::Aim;
use super::*;
use crate::session::clips::Spot;

fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn why(a: &Studio, id: &str) -> Option<&'static str> {
    let i = commands::index(id);
    a.blocked_in(i, &[commands::registry().list[i].context])
}
fn names(a: &Studio, i: usize) -> Vec<String> {
    let clips = a.now.session.tracks[i].lane.clips.iter();
    clips.filter(|c| !c.is_blank()).map(|c| c.name().to_string()).collect()
}
fn keys_of(a: &Studio, x: Spot) -> Vec<u8> {
    let c = a.clip_there(x).unwrap();
    let all = a.now.session.tracks[x.0].notes_of(c, c.end());
    all.iter().map(|n| n.note.key).collect()
}
/// Do something in one step, and see that undo and redo lead to the same bytes.
fn once(a: &mut Studio, edit: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    let (n, before) = (steps(a), bytes(&a.now.session)?);
    edit(a)?;
    assert_eq!(steps(a), n + 1, "{}", a.status);
    let after = bytes(&a.now.session)?;
    assert!(before != after);
    a.action(Undo)?;
    assert!(bytes(&a.now.session)? == before);
    a.action(Redo)?;
    assert!(bytes(&a.now.session)? == after);
    see(a);
    Ok(())
}

#[test]
fn a_pattern_is_found_by_typing_and_put_in_with_a_key() -> Result<()> {
    let mut a = studio()?;
    let spot = |i, j| (i, Place::Clip(j));
    a.now.session.each_clip(&[(0, 1)], |c| c.set_cue(|x| x.name = "Refrain".into()))?;
    pick(&mut a, &[(0, 0)]);
    let old = a.clip_there(spot(0, 0)).unwrap().clone();
    once(&mut a, |a| {
        run(a, "clips.pattern")?;
        see(a);
        // The one that it plays is chosen first and cannot be put in again.
        let rows = a.pattern_entries(Aim::Clips);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[a.pattern_start(Aim::Clips)].why, Some("This clip plays it already"));
        assert_eq!(rows[1].name, "Refrain");
        assert!(rows[1].about.starts_with("1 bar") && rows[1].about.contains("2 notes"), "{}", rows[1].about);
        assert_eq!(rows[3].why, Some("This track plays notes"));
        a.type_text("refr")?;
        keys(a, "Enter")
    })?;
    let new = a.clip_there(spot(0, 0)).unwrap();
    assert_eq!((new.start, new.len, new.name()), (old.start, old.len, "Refrain"));
    assert_eq!(keys_of(&a, spot(0, 0)), [72, 74]);
    assert!(new.linked_to(a.clip_there(spot(0, 1)).unwrap()));
    assert_eq!(a.link_text(spot(0, 0)), "Linked, 2");
    // Another track gets a copy, and the message says so.
    pick(&mut a, &[(1, 0)]);
    once(&mut a, |a| a.pattern_run(Aim::Clips, 0, "Refrain"))?;
    assert_eq!(keys_of(&a, spot(1, 0)), [72, 74]);
    assert_eq!(a.link_text(spot(1, 0)), "Its own");
    // A list that is out of date does nothing.
    assert!(a.pattern_run(Aim::Clips, 0, "Verse").is_err());
    // Esc leaves everything as it is.
    let n = steps(&a);
    run(&mut a, "clips.pattern")?;
    keys(&mut a, "Esc")?;
    assert_eq!(steps(&a), n);
    Ok(())
}

#[test]
fn a_slot_takes_a_pattern_from_its_settings_and_equal_ones_are_linked() -> Result<()> {
    let mut a = studio()?;
    a.action(Tab(Tab::Tools(9)))?;
    (a.now.track, a.live.slot, a.live.head) = (0, 1, false);
    see(&mut a);
    assert_eq!(why(&a, "launcher.pattern"), None);
    assert_eq!(why(&a, "launcher.same"), Some("This slot is empty"));
    // “Pattern” below the grid opens the list, by pointer as by key.
    let k = a.live.chips.iter().position(|c| c.knob == launch::Knob::Pattern);
    let chip = find(&a, Grid(launch::Part::Chip(k.context("no chip")?)));
    a.press(middle(chip).0, middle(chip).1)?;
    a.release()?;
    see(&mut a);
    once(&mut a, |a| keys(a, "Enter"))?;
    let slot = |j| (0, Place::Slot(j));
    assert_eq!(keys_of(&a, slot(1)), [60, 62, 64, 65]);
    assert!(a.clip_there(slot(1)).unwrap().cue().looped);
    // A copy that nobody linked, and then the command that finds it.
    once(&mut a, |a| a.grid_change("Copy", |s| {
        let c = s.tracks[0].lane.slot(1).unwrap().clone();
        s.put_slot(0, 3, Some(c))?;
        s.unlink_slot(0, 3).map(|_| ())
    }))?;
    assert_eq!(a.link_text(slot(3)), "Its own");
    a.live.slot = 3;
    once(&mut a, |a| run(a, "launcher.same"))?;
    assert_ne!(a.link_text(slot(3)), "Its own");
    let n = steps(&a);
    run(&mut a, "launcher.same")?;
    assert_eq!(steps(&a), n, "nothing is left to link");
    // A slot with automation, and whole scenes, have no patterns.
    a.now.session.put_sweep(session::launcher::Rail::Track(0), 5, Some(session::launcher::Sweep::new(4)))?;
    a.live.slot = 5;
    see(&mut a);
    assert!(why(&a, "launcher.pattern").is_some() && run(&mut a, "launcher.pattern").is_err());
    a.live.head = true;
    assert!(why(&a, "launcher.pattern").is_some() && run(&mut a, "launcher.pattern").is_err());
    Ok(())
}

#[test]
fn equal_clips_become_one_from_the_arrangement_and_the_roll() -> Result<()> {
    for id in ["clips.same", "notes.same"] {
        let mut a = studio()?;
        a.now.session.lay_notes(0, 4 * BAR, 5 * BAR, beats(&[60, 62, 64, 65]))?;
        pick(&mut a, &[(0, 0)]);
        if id == "notes.same" {
            // What nobody sees is not changed.
            for id in ["notes.same", "notes.pattern"] {
                assert!(why(&a, id).is_some() && run(&mut a, id).is_err());
            }
            run(&mut a, "go.notes")?;
            a.arrange.focus = false;
            see(&mut a);
        }
        once(&mut a, |a| {
            run(a, id)?;
            assert!(a.status.starts_with("2 equal clips linked"), "{}", a.status);
            Ok(())
        })?;
        let lane = &a.now.session.tracks[0].lane;
        assert!(lane.clips[0].linked_to(&lane.clips[2]) && !lane.clips[1].linked());
        let n = steps(&a);
        run(&mut a, id)?;
        assert!(a.status.starts_with("Every clip that is equal") && steps(&a) == n, "{}", a.status);
        // An edit in one is one in both.
        a.now.session.edit_notes_of(&[(0, 0)], |q, _| {
            q.notes.iter_mut().for_each(|n| n.key += 1);
            Ok(())
        })?;
        assert_eq!(keys_of(&a, (0, Place::Clip(2))), [61, 63, 65, 66]);
    }
    Ok(())
}

#[test]
fn clips_of_an_older_project_say_that_they_are_linked() -> Result<()> {
    let mut a = studio()?;
    let mut seq = crate::session::Sequence::new(a.now.session.bpm, 1);
    seq.notes = beats(&[60, 62]);
    let mut t = crate::session::sequence_track("Old".into(), seq, Voice::Saw, 0, &[])?;
    let mut twin = t.lane.clips[0].clone();
    twin.start = twin.end();
    t.lane.clips.push(twin);
    assert!(!t.lane.phrased());
    a.now.session.tracks.push(t);
    let i = a.now.session.tracks.len() - 1;
    pick(&mut a, &[(i, 1)]);
    see(&mut a);
    assert_eq!(a.link_text((i, Place::Clip(1))), "Linked");
    // Nothing is left to do, and looking does not change the project.
    let (n, before) = (steps(&a), bytes(&a.now.session)?);
    run(&mut a, "clips.same")?;
    assert_eq!(a.status, "Every clip that is equal is linked already");
    assert!(steps(&a) == n && bytes(&a.now.session)? == before);
    Ok(())
}

#[test]
fn new_clips_are_named_unless_the_setting_is_off() -> Result<()> {
    for on in [true, false] {
        let mut a = studio()?;
        a.prefs.set.names = on;
        see(&mut a);
        let want = |s: &str| if on { s.to_string() } else { String::new() };
        // Drawn into the arrangement.
        let (from, to) = (at(&a, 2 * BAR, 1), at(&a, 3 * BAR, 1));
        hold(&mut a, "Ctrl");
        a.press(from.0 + 3., from.1)?;
        a.motion(to.0, to.1);
        see(&mut a);
        a.release()?;
        hold(&mut a, "");
        assert_eq!(names(&a, 1), [String::new(), want("Bass notes 1")]);
        // Those that were there before keep what they have, and a copy too.
        pick(&mut a, &[(1, 1)]);
        key(&mut a, "Ctrl+D")?;
        assert_eq!(names(&a, 1)[2], want("Bass notes 1"));
        // One step takes both away.
        a.action(Undo)?;
        a.action(Undo)?;
        assert_eq!(names(&a, 1), [""]);
    }
    // The setting is on its page and is kept.
    let mut a = studio()?;
    assert!(a.names_clips());
    run(&mut a, "go.settings")?;
    see(&mut a);
    let k = a.panel.tools.iter().position(|t| t.label == "Name new clips");
    a.settings_tool(k.context("no setting")?, 1)?;
    assert!(!a.names_clips());
    Ok(())
}
