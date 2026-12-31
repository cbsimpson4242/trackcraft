// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes of a folder: they are for its tracks and no others, whether they are
//! launched, stopped, copied, cleared or written into the arrangement.
use super::super::shell_tests::{find, middle, SIZES};
use super::*;
use crate::session::folders::Place;
use crate::studio::launch::groups::Row;

const BAR: u64 = 96_000;

/// Four tracks, the middle two in a folder. All have a clip in scenes 1 and 3,
/// and only the last one has another in scene 2.
fn stage() -> Result<(Studio, u16)> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (i, name) in ["First", "Low", "High", "Last"].into_iter().enumerate() {
        s.tracks
            .push(track(name, 2 * BAR, move |_| [0.001, 0.01, 0.1, 0.5][i])?);
    }
    for i in 0..4 {
        s.tracks[i].lane.clips[0].silent = true;
        s.tracks[i].lane.slots = Some(vec![None; 4]);
        let clip = session::Clip {
            len: BAR,
            ..Default::default()
        };
        for j in 0..3 {
            if j != 1 || i == 3 {
                s.tracks[i].lane.slots.as_mut().unwrap()[j] = Some(clip.clone());
            }
        }
    }
    s.set_launch_quantum(Quantum::Bar);
    let root = Place {
        folder: 0,
        index: 1,
    };
    let id = s.add_folder("Pair", root)?;
    s.move_tracks(
        &[1, 2],
        Place {
            folder: id,
            index: 1,
        },
    )?;
    assert_eq!(s.folder_tracks(id), 1..3);
    let mut app = Studio::from_session(s, "Folders".into());
    app.tab = Tab::Tools(9);
    app.looping = false;
    app.grid_tidy();
    Ok((app, id))
}
fn states(a: &Studio, j: usize) -> Vec<Now> {
    (0..4).map(|i| a.live.state(i, j)).collect()
}
fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.tcs");
    a.now.session.save(&path, false).unwrap();
    std::fs::read(path).unwrap()
}
fn rows(a: &Studio) -> Vec<Row> {
    a.grid_rows()
}

#[test]
fn a_scene_of_a_folder_launches_and_stops_its_tracks_only() -> Result<()> {
    let (app, id) = stage()?;
    let before = bytes(&app);
    let mut rig = Rig::new(app)?;
    rig.run(4_096)?;
    rig.app.action(Grid(Part::Group(id, 0)))?;
    rig.out.settle();
    assert_eq!((rig.app.live.head, rig.app.live.folder), (true, Some(id)));
    rig.run(8_192)?;
    use Now::{Idle, Playing, Queued, Stopping};
    assert_eq!(states(&rig.app, 0), [Idle, Queued, Queued, Idle]);
    assert_eq!(rig.app.live.state_of(1..3, 0), Queued);
    rig.run(BAR + 9_000)?;
    assert_eq!(states(&rig.app, 0), [Idle, Playing, Playing, Idle]);
    assert_eq!(rig.app.live.state_of(1..3, 0), Playing);
    // Both begin with the bar, and nothing else is heard.
    let both = |x: f32| (x - 0.11).abs() < 1e-3;
    assert!(rig.at(BAR - 1) == 0. && rig.at(BAR) > 0.);
    assert!(both(rig.at(BAR + 2_000)), "{}", rig.at(BAR + 2_000));
    // Another track goes on while the folder is stopped, by the same moment.
    rig.app.launch(Some(3), Some(0))?;
    rig.key(Key::Stop(false))?;
    rig.run(BAR + 12_000)?;
    assert_eq!(rig.app.live.state_of(1..3, 0), Stopping);
    rig.run(2 * BAR + 9_000)?;
    assert_eq!(states(&rig.app, 0), [Idle, Idle, Idle, Playing]);
    assert!(rig.app.live.owns(1) && rig.app.live.owns(2) && !rig.app.live.owns(0));
    assert!((rig.at(2 * BAR + 2_000) - 0.5).abs() < 1e-3);
    // Then its tracks go back to the arrangement, and only they do.
    rig.app.action(Grid(Part::GroupBack(id)))?;
    rig.out.settle();
    rig.run(3 * BAR + 9_000)?;
    assert!(!rig.app.live.owns(1) && !rig.app.live.owns(2) && rig.app.live.owns(3));
    // Shift+Enter is still the whole scene.
    rig.key(Key::Enter(true))?;
    rig.run(4 * BAR + 9_000)?;
    assert_eq!(states(&rig.app, 0), [Playing; 4]);
    assert_eq!(bytes(&rig.app), before, "launching changes no project");
    assert!(rig.app.undo.is_empty());
    Ok(())
}

#[test]
fn a_stopped_transport_starts_with_the_tracks_of_the_folder() -> Result<()> {
    let (mut app, id) = stage()?;
    app.live.desk = Some(vec![]);
    app.cursor = 30_000;
    app.live.slot = 2;
    // Down from the first track is the folder.
    app.grid_key(Key::Move(0, 1), false)?;
    assert_eq!(app.live.folder, Some(id));
    app.grid_key(Key::Enter(false), false)?;
    let mut out = app.live.desk.as_mut().unwrap().pop().unwrap();
    let mut heard = vec![];
    for _ in 0..8 {
        heard.extend(out.play(512, Instant::now()));
        app.tick()?;
    }
    use Now::{Idle, Playing};
    assert_eq!(states(&app, 2), [Idle, Playing, Playing, Idle]);
    assert!((heard[0] - 0.11).abs() < 1e-3, "{}", heard[0]);
    // The next start does not remember it.
    app.action(Play)?;
    app.launch(None, Some(0))?;
    let mut out = app.live.desk.as_mut().unwrap().pop().unwrap();
    out.play(512, Instant::now());
    app.tick()?;
    assert_eq!(states(&app, 0), [Playing; 4]);
    Ok(())
}

#[test]
fn a_scene_of_a_folder_is_written_copied_and_cleared_for_its_tracks() -> Result<()> {
    let (mut app, id) = stage()?;
    let first = bytes(&app);
    app.grid_key(Key::Move(0, 1), false)?;
    app.cursor = 3 * BAR;
    app.grid_key(Key::Arrange, false)?;
    let count = |a: &Studio| -> Vec<usize> {
        let tracks = a.now.session.tracks.iter();
        tracks.map(|t| t.lane.clips.len()).collect()
    };
    assert_eq!(count(&app), [1, 2, 2, 1]);
    for i in 1..3 {
        let c = app.now.session.tracks[i].lane.clips.last().unwrap();
        assert_eq!((c.start, c.len, c.silent), (3 * BAR, BAR, false));
    }
    assert_eq!((app.undo.len(), app.cursor), (1, 4 * BAR));
    app.action(Undo)?;
    assert_eq!(bytes(&app), first);
    // The same by the pointer, onto the ruler.
    app.hits = vec![
        Hit {
            action: Seek,
            x: 0.,
            y: 0.,
            w: 800.,
            h: 60.,
        },
        Hit {
            action: Grid(Part::Group(id, 0)),
            x: 100.,
            y: 500.,
            w: 90.,
            h: 30.,
        },
    ];
    app.press(150., 510.)?;
    app.motion(200., 400.);
    app.motion(400., 30.);
    app.release()?;
    assert_eq!(count(&app), [1, 2, 2, 1]);
    assert!(app.play.is_none(), "a drag launches nothing");
    app.action(Undo)?;
    assert_eq!(bytes(&app), first);
    // A copy holds what these tracks have, and becomes a scene of its own.
    app.grid_key(Key::Copy, false)?;
    app.grid_key(Key::Paste, false)?;
    assert_eq!(app.now.session.scene_count(), 17);
    let held: Vec<_> = (0..4).map(|i| filled(&app, i)).collect();
    assert_eq!(
        held,
        [vec![0, 3], vec![0, 1, 3], vec![0, 1, 3], vec![0, 2, 3]]
    );
    app.action(Undo)?;
    assert_eq!(bytes(&app), first);
    // Delete empties their slots and leaves the scene.
    app.group_focus(id, 0);
    app.grid_key(Key::Delete, false)?;
    let held: Vec<_> = (0..4).map(|i| filled(&app, i)).collect();
    assert_eq!(held, [vec![0, 2], vec![2], vec![2], vec![0, 1, 2]]);
    assert_eq!((app.now.session.scene_count(), app.undo.len()), (16, 1));
    app.action(Undo)?;
    assert_eq!(bytes(&app), first);
    Ok(())
}

#[test]
fn rows_of_the_grid_follow_the_folders() -> Result<()> {
    let (mut app, id) = stage()?;
    use Row::{Folder, Track};
    let open = [Track(0), Folder(0), Track(1), Track(2), Track(3)];
    assert_eq!(rows(&app), open);
    let at = |a: &Studio| (a.live.head, a.live.folder, a.now.track);
    let go = |a: &mut Studio, d: i32| a.grid_key(Key::Move(0, d), false);
    // From the scenes down through everything, and back.
    go(&mut app, -1)?;
    assert_eq!(at(&app), (true, None, 0));
    for want in [
        (false, None, 0),
        (true, Some(id), 0),
        (false, None, 1),
        (false, None, 2),
        (false, None, 3),
        (false, None, 3),
    ] {
        go(&mut app, 1)?;
        assert_eq!(at(&app), want);
    }
    // Folding takes its tracks out of the grid. A focus in it goes to its row.
    go(&mut app, -1)?;
    app.fold_here()?;
    assert_eq!(rows(&app), [Track(0), Folder(0), Track(3)]);
    app.grid_tidy();
    assert_eq!(at(&app), (true, Some(id), 2));
    go(&mut app, 1)?;
    assert_eq!(at(&app), (false, None, 3));
    go(&mut app, -1)?;
    assert_eq!(at(&app), (true, Some(id), 3));
    app.fold_here()?;
    assert_eq!(rows(&app), open);
    assert_eq!(at(&app), (true, Some(id), 3));
    // A clip is carried past the name of a folder to the next track in view.
    app.grid_key(Key::Edge(false), false)?;
    app.action(Grid(Part::Label(3)))?;
    app.live.slot = 1;
    app.fold_all()?;
    app.grid_key(Key::Carry(0, -1), false)?;
    assert_eq!(
        (at(&app), filled(&app, 0)),
        ((false, None, 0), vec![0, 1, 2])
    );
    // Without its folder the focus is on a slot again, never on a whole scene.
    app.action(Undo)?;
    app.action(Grid(Part::GroupLabel(id)))?;
    assert_eq!(at(&app), (true, Some(id), 3));
    app.now
        .session
        .tracks
        .iter_mut()
        .for_each(|t| t.lane.folder = 0);
    app.now.session.folders.clear();
    app.grid_tidy();
    assert_eq!(at(&app), (false, None, 3));
    Ok(())
}

#[test]
fn keys_that_do_nothing_on_a_folder_say_why() -> Result<()> {
    let (mut app, id) = stage()?;
    for slot in 0..4 {
        for k in [
            Key::Enter(false),
            Key::Copy,
            Key::Cut,
            Key::Delete,
            Key::Arrange,
            Key::Duplicate,
            Key::Carry(1, 0),
            Key::Carry(0, 1),
            Key::Arm,
            Key::Pin,
            Key::Stop(false),
        ] {
            app.group_focus(id, slot);
            app.live.desk = Some(vec![]);
            let undo = app.undo.len();
            let refused = app.grid_refusal(k);
            let done = app.grid_key(k, false);
            assert_eq!(refused.is_some(), done.is_err(), "{k:?} in {slot}");
            if app.play.is_some() {
                app.action(Play)?;
            }
            while app.undo.len() > undo {
                app.action(Undo)?;
            }
        }
    }
    Ok(())
}

#[test]
fn rows_of_folders_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::studio::tools::tests::{all_looks, look_at};
    let (mut app, id) = stage()?;
    app.now.session.scenes_mut()[2].name = "Verse".into();
    let mut poor = all_looks(&mut app, "still");
    let mut rig = Rig::new(app)?;
    rig.run(4_096)?;
    rig.app.action(Grid(Part::Group(id, 0)))?;
    rig.out.settle();
    rig.run(8_192)?;
    poor.extend(all_looks(&mut rig.app, "queued"));
    rig.run(BAR + 9_000)?;
    // Another scene waits for it while this one plays.
    rig.app.launch(Some(1), Some(2))?;
    rig.out.settle();
    rig.run(BAR + 12_000)?;
    assert_eq!(rig.app.live.state_of(1..3, 0), Now::Playing);
    assert_eq!(rig.app.live.state_of(1..3, 2), Now::Queued);
    for folded in [false, true] {
        rig.app.now.session.folders[0].folded = folded;
        rig.app.arrange_refresh();
        poor.extend(all_looks(&mut rig.app, "playing"));
        // All of a row can be reached, and no two parts lie in each other's way.
        look_at(&mut rig.app, SIZES[1], 1.);
        for part in [
            Part::Group(id, 0),
            Part::Group(id, 5),
            Part::GroupFold(id),
            Part::GroupStop(id),
            Part::GroupBack(id),
        ] {
            let h = find(&rig.app, Grid(part));
            let (x, y) = middle(h);
            assert_eq!(rig.app.hit(x, y).map(|h| h.action), Some(Grid(part)));
        }
    }
    assert!(poor.is_empty(), "{poor:#?}");
    Ok(())
}

#[test]
fn a_scene_of_a_folder_sounds_as_it_is_exported_from_the_arrangement() -> Result<()> {
    use super::super::shell_tests::render;
    let (mut app, id) = stage()?;
    // Something that moves, so that a frame too early or late shows.
    for (i, t) in app.now.session.tracks.iter_mut().enumerate() {
        let wave = move |k: u64| (k as f32 * 0.003 * (i + 1) as f32).sin() * 0.1;
        let new = track(&t.lane.name.clone(), 2 * BAR, wave)?;
        t.media = new.media;
    }
    app.live.desk = Some(vec![]);
    app.action(Grid(Part::Group(id, 0)))?;
    let mut out = app.live.desk.as_mut().unwrap().pop().unwrap();
    let mut heard = vec![];
    while heard.len() < BAR as usize {
        heard.extend(out.play(480, Instant::now()));
        app.tick()?;
    }
    drop(out);
    app.pause()?;
    app.cursor = 0;
    (app.live.folder, app.live.slot) = (Some(id), 0);
    app.grid_key(Key::Arrange, false)?;
    let clips = |a: &Studio, i: usize| {
        let all = a.now.session.tracks[i].lane.clips.iter();
        all.filter(|c| c.heard()).count()
    };
    assert_eq!([0, 1, 2, 3].map(|i| clips(&app, i)), [0, 1, 1, 0]);
    let made = render(&app.now.session)?;
    // The last frames of a clip that is not launched again are faded.
    let n = BAR as usize - 1_000;
    let far = heard[..n].iter().zip(&made[..n]).map(|(a, b)| (a - b).abs());
    let worst = far.enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert!(worst.1 == 0., "{} apart in frame {}", worst.1, worst.0);
    assert!(heard.iter().any(|x| x.abs() > 0.1));
    Ok(())
}
