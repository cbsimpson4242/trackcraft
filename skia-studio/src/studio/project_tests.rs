// SPDX-License-Identifier: GPL-3.0-or-later
//! Several open projects, what moves between them, templates, snapshots and
//! self-contained copies. No test touches the user's folders.
use super::super::{shell_tests::*, *};
use super::{Part, Studio};
use crate::studio::snapshots::{stale, version_of, Version, LATEST, VERSIONS};
use crate::audio::{
    automation::{self as auto, Owner, Param, Point, Shape},
    simulated::Output as Device_,
};
use session::Clip as Region;
use std::time::Duration;

fn songs(root: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(root.into());
    Ok(a)
}
fn titles(a: &Studio) -> Vec<String> {
    a.tabs().into_iter().map(|t| t.title).collect()
}
/// Refresh until background work is done.
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    while a.job.is_some() || a.leaving || a.backing_up() {
        ensure!(Instant::now() < limit, "Timed out");
        a.tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
fn play(a: &mut Studio) -> Result<Device_> {
    let (p, out) = Playback::simulated(&a.now.session, a.cursor, false, RATE)?;
    a.play = Some(p);
    Ok(out)
}

#[test]
fn tabs_keep_their_own_state_and_only_one_has_the_engine() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    a.action(Mute(1))?;
    a.action(Solo(0))?;
    a.action(ZoomIn)?;
    a.show_track(4)?;
    a.cursor = 96_000;
    a.arrange.zoom = 1.5;
    a.pick_clips(vec![(4, 0), (4, 1)]);
    let (start, span, key) = (a.start, a.span, a.key);
    // Playing, with a device and its renderer.
    let mut out = play(&mut a)?;
    out.settle();
    out.play(2048, Instant::now());
    a.tick()?;
    assert!(a.play.is_some() && a.master_peak > 0.);
    let heard = a.cursor;
    assert!(heard > 96_000);

    key_in(&mut a, "Ctrl+T", "file.new")?;
    // The old engine has ended: nobody reads its queue or renders for it.
    assert!(a.play.is_none() && a.master_peak == 0.);
    assert_eq!(titles(&a), ["After Hours", "Untitled"]);
    assert_eq!(
        (a.shelf.at, steps(&a), a.now.session.tracks.len()),
        (1, 0, 0)
    );
    assert!(a.key != key && !a.dirty());
    let stopped = |out: &mut Device_| {
        let quiet = out.play(512, Instant::now());
        // What was in the queue may still be heard.
        for _ in 0..8 {
            out.play(1024, Instant::now());
        }
        let after = out.play(1024, Instant::now());
        let _ = quiet;
        after.iter().all(|x| *x == 0.)
    };
    assert!(stopped(&mut out), "the first project still plays");

    // The new one gets an engine of its own.
    let t = wide(1)?.now.session.tracks[0].clone();
    a.add_track(t)?;
    let mut next = play(&mut a)?;
    next.settle();
    assert!(next.play(2048, Instant::now()).iter().any(|x| *x != 0.));
    a.tab_step(-1)?;
    assert!(a.play.is_none());
    assert_eq!(
        (a.key, a.cursor, a.start, a.span),
        (key, heard, start, span)
    );
    assert_eq!((a.now.track, a.picked()), (4, vec![(4, 0), (4, 1)]));
    assert_eq!((steps(&a), a.arrange.zoom), (2, 1.5));
    assert!(a.dirty() && a.now.session.tracks[1].lane.mute);
    a.action(Undo)?;
    a.action(Undo)?;
    assert!(!a.dirty());
    a.tab_step(1)?;
    assert_eq!((steps(&a), a.now.session.tracks.len()), (1, 1));
    // Not while something runs that would be lost.
    a.live.running = true;
    assert!(a.tab_step(1).is_err());
    a.live.running = false;
    Ok(())
}
/// The action that a key is meant to run.
fn key_in(a: &mut Studio, _k: &str, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}

#[test]
fn projects_out_of_sight_hold_no_decoded_audio() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    let media: Vec<_> = a
        .now
        .session
        .tracks
        .iter()
        .map(|t| t.media.clone())
        .collect();
    for m in &media {
        m.wave()?;
    }
    a.action(Mute(0))?;
    assert!(media.iter().all(|m| m.is_awake()));
    a.action(New)?;
    assert!(media.iter().all(|m| !m.is_awake()));
    a.tab_step(1)?;
    let before = render(&a.now.session)?;
    assert!(before.iter().any(|x| *x != 0.));
    // There is a bound on open projects, and a way to say so.
    for _ in 0..super::MOST_TABS - 2 {
        a.action(Mute(0))?;
        a.action(New)?;
        let t = media[0].clone();
        a.now.session.tracks.push(session::Track {
            media: t,
            ..wide(1)?.now.session.tracks[0].clone()
        });
        a.saved = 1;
    }
    let n = a.tab_count();
    assert!(n <= super::MOST_TABS && a.action(New).is_err());
    assert_eq!(a.tab_count(), n);
    Ok(())
}

#[test]
fn everything_can_be_carried_into_another_project() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    // A bass with a clip curve, a track curve, devices and an instrument.
    let line = vec![
        Point::new(0, 0.2, Shape::Linear),
        Point::new(90_000, 0.9, Shape::Linear),
    ];
    a.now.session.tracks[0].lane.clips.truncate(2);
    a.now.session.tracks[2].lane.clips.truncate(2);
    let offset = a.now.session.tracks[2].lane.clips[0].offset;
    a.now.session.tracks[2].lane.clips[0]
        .curves
        .push(auto::Curve {
            param: Param::Gain,
            label: "Gain".into(),
            points: line
                .iter()
                .map(|p| Point {
                    at: p.at + offset,
                    ..*p
                })
                .collect(),
        });
    auto::store(&mut a.now.session, Owner::Track(0), &Param::Volume, line)?;
    for (i, t) in a.now.session.tracks.iter_mut().enumerate() {
        t.lane.mute = i != 2 && i != 0;
    }
    let song = render(&a.now.session)?;
    a.file = Some("/x/From.tcs".into());

    // Whole tracks, into an empty project with another tempo.
    see(&mut a);
    a.pick_tracks(vec![0, 2]);
    a.arrange.focus = true;
    keys(&mut a, "Ctrl+C")?;
    a.action(New)?;
    a.shelf.root = Some(dir.path().into());
    a.now.session.bpm = 97.into();
    a.now.session.master = 0.57;
    keys(&mut a, "Ctrl+Alt+V")?;
    assert_eq!(steps(&a), 1);
    let s = &a.now.session;
    assert_eq!(
        (s.tracks.len(), s.tracks[1].lane.name.as_str()),
        (2, "Sub Bass")
    );
    assert!(s.tracks[0]
        .lane
        .curves
        .iter()
        .any(|c| c.param == Param::Volume));
    let mut there = s.clone();
    there.bpm = 120.into();
    let heard = render(&there)?;
    near(&heard, &song[..heard.len()], 1e-4);

    // Clips of audio and of notes, each to a track that can play them.
    a.tab_step(-1)?;
    a.pick_clips(vec![(0, 0), (2, 0), (2, 1)]);
    a.arrange.focus = true;
    keys(&mut a, "Ctrl+C")?;
    a.tab_step(1)?;
    a.arrange.focus = true;
    a.show_track(0)?;
    a.cursor = 20 * 96_000;
    keys(&mut a, "Ctrl+V")?;
    let s = &a.now.session;
    let last = s.tracks[1].lane.clips.last().unwrap();
    assert!(last.start >= 20 * 96_000);
    assert_eq!(
        s.tracks.iter().map(|t| t.lane.clips.len()).sum::<usize>(),
        7
    );
    let pasted = &s.tracks[1].lane.clips[2];
    assert_eq!(pasted.curves[0].points.len(), 2);
    let from = &a.shelf.slots;
    assert_eq!(from.len(), 2);

    // Devices, after those that are there.
    a.tab_step(-1)?;
    a.show_track(3)?;
    keys(&mut a, "Alt+E")?;
    let chain = a.now.session.tracks[3].lane.chain.clone();
    a.tab_step(1)?;
    a.show_track(0)?;
    let n = a.now.session.tracks[0].lane.chain.len();
    keys(&mut a, "Alt+Shift+E")?;
    assert_eq!(a.now.session.tracks[0].lane.chain[n..], chain);
    assert_eq!(steps(&a), 3);

    // A scene, with tracks for the clips that have none here.
    a.tab_step(-1)?;
    a.action(Action::Tab(Tab::Tools(9)))?;
    a.live.head = true;
    let filled = a
        .now
        .session
        .tracks
        .iter()
        .filter(|t| t.lane.slot(0).is_some())
        .count();
    a.grid_key(launch::Key::Copy, false)?;
    a.tab_step(1)?;
    a.action(Action::Tab(Tab::Tools(9)))?;
    a.live.head = true;
    a.grid_key(launch::Key::Paste, false)?;
    let at = a.live.slot;
    let s = &a.now.session;
    let now = s
        .tracks
        .iter()
        .filter(|t| t.lane.slot(at).is_some())
        .count();
    assert_eq!(now, filled);

    // The other project may go. Its audio stays with what was taken from it.
    let want = render(&a.now.session)?;
    let path = dir.path().join("b.tcs");
    a.saved = a.now.id;
    a.tab_step(-1)?;
    a.saved = a.now.id;
    a.tab_close(a.shelf.at)?;
    assert_eq!(a.tab_count(), 1);
    a.now.session.save(&path, false)?;
    near(&render(&Session::open(&path)?)?, &want, 0.);
    Ok(())
}

#[test]
fn notes_travel_from_one_piano_roll_to_another() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.roll_key(roll::Key::All, false)?;
    a.roll_key(roll::Key::Copy, false)?;
    let n = a.midi.roll.clipboard();
    let demo = a.now.session.tracks[5].clone();
    a.action(New)?;
    a.add_track(demo)?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    let before = a.midi.roll.notes().len();
    a.roll_key(roll::Key::Paste, false)?;
    assert!(n == 10 && a.midi.roll.notes().len() > before);
    Ok(())
}

#[test]
fn closing_asks_saves_and_reopens() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    let one = dir.path().join("One.tcs");
    let two = dir.path().join("Two.tcs");
    a.now.session.save(&one, false)?;
    a.now.session.save(&two, false)?;
    a.open_project(&one)?;
    // The untouched demo made room for it.
    assert_eq!(titles(&a), ["One"]);
    a.drop_file(&two)?;
    a.open_project(&one)?;
    assert_eq!(
        (titles(&a), a.shelf.at),
        (vec!["One".into(), "Two".into()], 0)
    );
    a.action(Mute(0))?;
    see(&mut a);
    let h = find(&a, Action::Project(Part::Close(0)));
    a.press(h.x + 5., h.y + 9.)?;
    see(&mut a);
    assert!(a.overlay() && a.desk.ask.is_some());
    // Escape keeps it open, and so does the last answer.
    keys(&mut a, "Esc Ctrl+W Shift+Tab Enter")?;
    assert_eq!(a.tab_count(), 2);
    keys(&mut a, "Ctrl+W Tab Enter")?;
    assert_eq!((titles(&a), a.shelf.at), (vec!["Two".to_string()], 0));
    keys(&mut a, "Ctrl+Shift+T")?;
    assert_eq!(
        (titles(&a), a.shelf.at),
        (vec!["Two".into(), "One".into()], 1)
    );
    assert!(!a.now.session.tracks[0].lane.mute);
    // The window asks about every project that has changes.
    a.action(Mute(0))?;
    a.tab_step(1)?;
    a.action(Mute(1))?;
    assert!(!a.quit()?);
    assert!(!a.finished() && a.desk.ask.as_ref().unwrap().title == "Close Two?");
    keys(&mut a, "Right Enter")?;
    assert_eq!(a.desk.ask.as_ref().unwrap().title, "Close One?");
    keys(&mut a, "Esc")?;
    assert!(!a.finished() && a.tab_count() == 2);
    keys(&mut a, "Ctrl+1")?;
    assert!(!a.quit()?);
    keys(&mut a, "Right Enter")?;
    assert!(a.finished());
    // Saved on the way out, a project is in a file named after it.
    let mut c = songs(dir.path())?;
    c.title = "Night / Drive".into();
    c.action(Mute(3))?;
    c.action(New)?;
    c.tab_close(0)?;
    // It has no file yet, so it asks for a name and offers its own.
    keys(&mut c, "Enter Enter")?;
    settle(&mut c)?;
    c.tick()?;
    assert_eq!((c.tab_count(), titles(&c)[0].as_str()), (1, "Untitled"));
    let file = c.recent_files()[0].clone();
    assert_eq!(
        file,
        dir.path().canonicalize()?.join("Skia/Night - Drive.tcs")
    );
    keys(&mut c, "Ctrl+Shift+T")?;
    assert_eq!(c.title, "Night - Drive");
    assert!(c.now.session.tracks[3].lane.mute && !c.dirty());
    // The last tab leaves a new project behind.
    let mut b = songs(dir.path())?;
    b.tab_close(0)?;
    assert!(b.tab_count() == 1 && b.now.session.tracks.is_empty());
    Ok(())
}

#[test]
fn tabs_are_dragged_and_the_last_session_comes_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let files: Vec<PathBuf> = ["A", "B", "C"]
        .iter()
        .map(|n| dir.path().join(format!("{n}.tcs")))
        .collect();
    let mut a = songs(dir.path())?;
    let config = dir.path().join("config/projects.json");
    a.open_shelf(Some(config.clone()), true);
    for f in &files {
        a.now.session.save(f, false)?;
    }
    for f in &files {
        a.open_project(f)?;
    }
    assert_eq!(
        (titles(&a), a.shelf.at),
        (vec!["A".into(), "B".into(), "C".into()], 2)
    );
    see(&mut a);
    let (from, to) = (
        find(&a, Action::Project(Part::Tab(2))),
        find(&a, Action::Project(Part::Tab(0))),
    );
    a.press(from.x + 20., 10.)?;
    a.motion(from.x - 30., 10.);
    see(&mut a);
    a.motion(to.x + 10., 10.);
    a.release()?;
    assert_eq!(
        (titles(&a), a.shelf.at),
        (vec!["C".into(), "A".into(), "B".into()], 0)
    );
    keys(&mut a, "Alt+] Ctrl+Tab")?;
    assert_eq!((titles(&a).concat(), a.title.as_str()), ("ACB".into(), "B"));
    let latest: Vec<_> = a.recent_files().iter().map(|p| super::stem(p)).collect();
    assert_eq!(latest, ["C", "B", "A"]);
    a.toggle_reopen()?;
    assert!(a.quit()?);

    // The next start. Projects are read once they are shown.
    let mut b = songs(dir.path())?;
    b.open_shelf(Some(config.clone()), true);
    assert_eq!((titles(&b).concat(), b.title.as_str()), ("ACB".into(), "B"));
    assert!(matches!(b.shelf.slots[0], super::Slot::File(_)));
    b.tab_show(0)?;
    assert_eq!((b.title.as_str(), b.now.session.tracks.len()), ("A", 6));
    // One that was damaged meanwhile says so and goes.
    std::fs::write(&files[2], "nothing")?;
    assert!(b.tab_show(1).is_err());
    assert_eq!((titles(&b).concat(), b.shelf.at), ("AB".into(), 0));
    // Opened with a file, the others wait beside it.
    let mut c = Studio::new(Some(&files[0]))?;
    c.open_shelf(Some(config.clone()), false);
    assert_eq!((c.title.as_str(), c.shelf.at), ("A", 0));
    // Settings that cannot be read are left alone.
    std::fs::write(&config, "{broken")?;
    let mut d = songs(dir.path())?;
    d.open_shelf(Some(config.clone()), true);
    d.toggle_reopen()?;
    assert_eq!(std::fs::read_to_string(&config)?, "{broken");
    Ok(())
}

#[test]
fn templates_start_new_projects_and_stay_as_they_are() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    assert!(a.template_step(1).is_err());
    keys(&mut a, "Alt+Shift+T")?;
    a.type_text("Band / live")?;
    keys(&mut a, "Enter")?;
    assert_eq!(a.templates()[0].0, "Band  live");
    let file = std::fs::read(&a.templates()[0].1)?;
    a.now.session.bpm = 133.into();
    a.saved = 9;
    a.template_save("Quick")?;
    keys(&mut a, "Alt+T")?;
    a.type_text("band")?;
    keys(&mut a, "Enter")?;
    assert_eq!((a.title.as_str(), a.tab_count()), ("Untitled", 2));
    assert!(!a.dirty() && a.file.is_none() && a.now.session.bpm == 120);
    a.action(Mute(0))?;
    // New projects may begin like one of them.
    a.template_step(1)?;
    a.template_step(1)?;
    assert_eq!(a.shelf.settings.template.as_deref(), Some("Quick"));
    a.action(New)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.tracks.len()),
        (133.into(), 6)
    );
    a.template_step(1)?;
    assert_eq!(a.shelf.settings.template, None);
    assert!(std::fs::read(&a.templates()[0].1)? == file);
    Ok(())
}

#[test]
fn snapshots_pile_up_are_thinned_and_come_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    a.title = "My Song".into();
    a.now.session.tracks.truncate(1);
    for bpm in [90, 91, 92] {
        a.change(|s, _, _| {
            s.bpm = bpm.into();
            Ok(())
        })?;
        a.panel.hurry();
        a.panel_tick()?;
        settle(&mut a)?;
        // The same state is not written twice.
        a.panel.hurry();
        a.panel_tick()?;
        assert!(!a.snapshots());
    }
    let all = a.versions();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|v| v.title == "My Song"));
    keys(&mut a, "Alt+V Down Down Enter")?;
    assert_eq!(
        (a.now.session.bpm, a.title.as_str()),
        (90.into(), "My Song")
    );
    assert!(a.dirty() && a.tab_count() == 2);
    a.tab_step(1)?;
    assert_eq!(a.now.session.bpm, 92);
    a.snapshot()?;
    settle(&mut a)?;
    assert_eq!(a.versions().len(), 4);
    // Unsaved work is kept as well when another project comes on show.
    a.action(Mute(0))?;
    a.tab_step(1)?;
    a.tab_step(1)?;
    settle(&mut a)?;
    let newest = a.versions()[0].path.clone();
    let kept = Session::open(&newest)?;
    assert!(kept.tracks[0].lane.mute && kept.bpm == 92);
    // Coming and going again writes nothing new.
    a.tab_step(1)?;
    a.tab_step(1)?;
    settle(&mut a)?;
    assert_eq!(a.versions()[0].path, newest);

    // The latest stay as they are, older ones a few minutes apart, and other
    // projects are never touched.
    let now = SystemTime::now();
    let old = |n: u64, secs: u64, title: &str| Version {
        path: PathBuf::from(format!("/x/Skia-{n}-{title}.tcs")),
        title: title.into(),
        time: now - Duration::from_secs(secs),
        bytes: 1000,
        list: None,
    };
    let mut all: Vec<Version> = (0..200).map(|n| old(1000 - n, n * 30, "Mine")).collect();
    all.push(old(1, 9000, "Other"));
    all.push(Version {
        path: "/x/Skia-5.tcs".into(),
        ..old(5, 9000, "Mine")
    });
    let gone = stale(&all, "Mine");
    let left: Vec<&Version> = all.iter().filter(|v| !gone.contains(&v.path)).collect();
    assert!(left.len() < 30 && left.iter().any(|v| v.title == "Other"));
    assert!(!gone.contains(&PathBuf::from("/x/Skia-5.tcs")));
    for v in &all[..LATEST] {
        assert!(!gone.contains(&v.path));
    }
    let mine: Vec<_> = left.iter().filter(|v| v.title == "Mine").collect();
    assert!(mine.len() <= VERSIONS + 1);
    assert_eq!(
        version_of(Path::new("Skia-12-A-B.tcs")),
        Some((12, "A-B".into()))
    );
    Ok(())
}

#[test]
fn notes_and_collected_copies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    a.open_project_page()?;
    a.refresh_tools(740.);
    commands::tests::documented(&a);
    for (k, text) in [(0, "Night Drive"), (1, "Somebody"), (2, "Louder drums")] {
        a.adjust(k, 1)?;
        a.type_text(text)?;
        // Comments may have several lines.
        keys(&mut a, if k == 2 { "Ctrl+Enter" } else { "Enter" })?;
        a.refresh_tools(740.);
        assert_eq!(a.panel.tools[k].value, text);
    }
    assert_eq!(steps(&a), 3);
    a.collect("Whole")?;
    settle(&mut a)?;
    assert!(
        a.status.starts_with("Collected and checked"),
        "{}",
        a.status
    );
    assert!(a.status.contains("MB, 6 sounds"), "{}", a.status);
    assert!(!a.dirty());
    let path = dir.path().join("Skia/Whole.tcs");
    let s = Session::open(&path)?;
    assert_eq!(
        (s.info.author.as_str(), s.info.comments.as_str()),
        ("Somebody", "Louder drums")
    );
    a.refresh_tools(740.);
    assert!(a.panel.tools[5].value.ends_with("MB"));
    assert!(a.collect("Whole").is_err());
    // A copy that is not the same is found out.
    let mut other = a.now.session.clone();
    other.tracks[0] = other.tracks[1].clone();
    assert!(super::verify(&other, &path).is_err());
    let _ = Region::default();
    Ok(())
}

/// The collected file is there to be given away: what is changed and saved
/// afterwards goes to the project's own file. A project that has none yet goes
/// on in the collected one, under its name.
#[test]
fn a_collected_copy_leaves_the_project_in_its_own_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    a.file = None;
    a.collect("First")?;
    settle(&mut a)?;
    assert_eq!((a.title.as_str(), a.dirty()), ("First", false));
    let own = dir.path().join("Skia/First.tcs");
    assert_eq!(a.file.as_ref(), Some(&own));
    let name = |a: &mut Studio, name: &str| {
        a.arrange_change("Name", |s| {
            s.tracks[0].lane.name = name.into();
            Ok(())
        })
    };
    name(&mut a, "Given")?;
    a.collect("Whole")?;
    settle(&mut a)?;
    assert!(a.status.starts_with("Collected and checked"), "{}", a.status);
    let given = dir.path().join("Skia/Whole.tcs");
    assert_eq!(a.file.as_ref(), Some(&own));
    assert_eq!(a.title, "First");
    assert!(a.dirty(), "its own file does not have the last change");
    assert!(a.recent_files().contains(&given));
    name(&mut a, "Later")?;
    a.save()?;
    settle(&mut a)?;
    let first = |p: &Path| Ok::<_, anyhow::Error>(Session::open(p)?.tracks[0].lane.name.clone());
    assert_eq!((first(&own)?, first(&given)?), ("Later".into(), "Given".into()));
    Ok(())
}

/// The newer devices, a patch that hears another track, curves on both and on
/// the notes, and pages of knobs: whole tracks take all of it along, and so do
/// copied devices and clips.
#[test]
fn newer_devices_patches_and_note_curves_are_carried_along() -> Result<()> {
    use crate::audio::{
        modular,
        sound::{self, Kind},
    };
    use session::expression::{Lane, LIFE};
    let dir = tempfile::tempdir()?;
    let mut a = songs(dir.path())?;
    a.file = Some("/x/From.tcs".into());
    let keys_at = 4;
    let s = &mut a.now.session;
    s.tracks.truncate(6);
    let mut seq = session::Sequence::new(120, 2);
    seq.notes = (0..4)
        .map(|k| session::Note {
            tick: k * session::BAR / 2,
            key: 50 + k as u8 * 5,
            len: session::BAR / 4,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    s.tracks[keys_at] = session::sequence_track("Lead".into(), seq, Voice::Saw, 0, &[])?;
    // A rack with a device inside a split, a route, and a page of knobs.
    let mut rack = sound::Patch {
        enabled: true,
        ..Default::default()
    };
    rack.insert(None, sound::Module::new(Kind::EqPlus))?;
    let split = rack.insert(None, sound::Module::new(Kind::Split))?;
    rack.nest(split, 0, sound::Module::new(Kind::Saturator))?;
    let inner = rack.module(2).context("nested")?.clone();
    rack.routes.push(sound::Route {
        source: sound::Source::Lfo1,
        module: inner.id,
        param: 0,
        depth: 0.1,
    });
    rack.remotes.0.push(session::control::Page {
        module: inner.id,
        name: "Mine".into(),
        ..Default::default()
    });
    let knob = |m: &sound::Module, param: usize| Param::Module {
        module: m.id,
        kind: m.kind,
        param: param as u8,
    };
    let bite = knob(&inner, 0);
    // Its patch hears the first track.
    audio::routing::track_key(s, 0)?;
    let heard = s.tracks[0].lane.routing.id;
    let mut patch = modular::Patch::preset(0);
    patch.add(modular::Node::new(modular::Kind::Sidechain))?;
    let ear = patch.nodes.last().context("node")?.id;
    patch.nodes.last_mut().context("node")?.params[0] = heard as f32;
    let node = &patch.nodes[2];
    let turn = Param::Node {
        node: node.id,
        kind: node.kind,
        param: 1,
    };
    let l = &mut s.tracks[keys_at].lane;
    (l.sound, l.modular) = (rack, patch);
    let line = vec![
        Point::new(0, 0.2, Shape::Linear),
        Point::new(90_000, 0.7, Shape::Linear),
    ];
    for p in [&bite, &turn] {
        auto::store(s, Owner::Track(keys_at), p, line.clone())?;
    }
    let seq = s.tracks[keys_at].lane.sequence.as_mut().context("notes")?;
    for n in &mut seq.notes {
        n.expression.draw(Lane::Pitch, vec![(0, 0), (LIFE, 200)]);
        n.expression.draw(Lane::Pan, vec![(0, -500), (LIFE, 500)]);
    }
    a.tidy();
    // Copying is an edit where it lands, so the clips have their own notes there.
    // The rack has the sheet of an older release, which arrives as modulators.
    let mut want = a.now.session.phrased()?;
    want.bring_up_to_date();
    let want = want.tracks[keys_at].lane.clone();
    assert!(want.sound.routes.is_empty() && want.modulation.list.len() == 1);
    let ear_of = |l: &session::Lane| l.modular.node(ear).map(|n| n.params[0] as u16);

    // Two whole tracks. The patch goes on hearing the copy of the first.
    a.pick_tracks(vec![0, keys_at]);
    a.copy_tracks()?;
    a.action(New)?;
    a.shelf.root = Some(dir.path().into());
    a.paste_copied_tracks()?;
    let there = &a.now.session.tracks;
    let id = there[0].lane.routing.id;
    assert!(id != 0 && ear_of(&there[1].lane) == Some(id));
    let l = &there[1].lane;
    assert_eq!((&l.sound, &l.curves), (&want.sound, &want.curves));
    assert_eq!(l.modulation, want.modulation);
    assert_eq!(l.sequence, want.sequence);
    let song = render(&a.now.session)?;
    assert!(song.iter().any(|x| x.abs() > 0.01));

    // The one with the patch alone finds the track by its name, which came
    // here before, and not whoever has the same number.
    a.tab_step(-1)?;
    a.pick_tracks(vec![keys_at]);
    a.copy_tracks()?;
    a.tab_step(1)?;
    a.paste_copied_tracks()?;
    let at = a.now.track;
    assert_eq!(ear_of(&a.now.session.tracks[at].lane), Some(id));

    // Devices go behind those that are there, under addresses of their own.
    a.tab_step(-1)?;
    a.show_track(keys_at)?;
    a.copy_devices()?;
    a.tab_step(1)?;
    a.show_track(0)?;
    let own = sound::Module::new(Kind::Gain);
    a.now.session.tracks[0].lane.sound.insert(None, own)?;
    a.paste_copied_devices()?;
    let l = &a.now.session.tracks[0].lane;
    let kinds: Vec<Kind> = (0..l.sound.len())
        .filter_map(|i| Some(l.sound.module(i)?.kind))
        .collect();
    let all = [Kind::Gain, Kind::EqPlus, Kind::Split, Kind::Saturator];
    assert_eq!(kinds, all);
    let mut ids: Vec<u16> = (0..4).map(|i| l.sound.module(i).unwrap().id).collect();
    let deepest = ids[3];
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    assert_eq!(l.sound.remotes.0[0].module, deepest);
    assert_eq!(l.modular.nodes.len(), want.modular.nodes.len());
    assert!(l.sound.valid() && l.modular.valid());
    let twice = a.paste_copied_devices().unwrap_err();
    assert!(twice.to_string().contains("patch already"), "{twice}");

    // Clips of notes bring what the notes do.
    a.tab_step(-1)?;
    a.pick_clips(vec![(keys_at, 0)]);
    a.arrange.focus = true;
    keys(&mut a, "Ctrl+C")?;
    a.action(New)?;
    a.shelf.root = Some(dir.path().into());
    a.arrange.focus = true;
    keys(&mut a, "Ctrl+V")?;
    let l = &a.now.session.tracks[0].lane;
    assert_eq!((&l.sound, ear_of(l)), (&want.sound, Some(0)));
    let notes = &l.sequence.as_ref().context("notes")?.notes;
    assert!(notes
        .iter()
        .all(|n| n.expression.curves.line(Lane::Pan).is_some()));

    // And all of it is in the file.
    a.tab_show(1)?;
    let path = dir.path().join("b.tcs");
    a.now.session.save(&path, false)?;
    let back = Session::open(&path)?;
    for (x, y) in back.tracks.iter().zip(&a.now.session.tracks) {
        assert_eq!(x.lane, y.lane);
    }
    near(&render(&back)?, &render(&a.now.session)?, 0.);
    Ok(())
}
