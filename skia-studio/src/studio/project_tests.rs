// SPDX-License-Identifier: GPL-3.0-or-later
//! Several open projects, what moves between them, templates, snapshots and
//! self-contained copies. No test touches the user's folders.
use super::super::{shell_tests::*, *};
use super::{version_of, Part, Studio, Version, LATEST, VERSIONS};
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
    while a.job.is_some() || a.panel.recovery.is_some() || a.leaving || a.backing_up() {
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
    a.now.session.bpm = 97;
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
    there.bpm = 120;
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
    keys(&mut c, "Enter")?;
    settle(&mut c)?;
    c.tick()?;
    assert_eq!((c.tab_count(), titles(&c)[0].as_str()), (1, "Untitled"));
    let file = c.recent_files()[0].clone();
    let name = file.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Night  Drive-1") && file.starts_with(dir.path()),
        "{name}"
    );
    keys(&mut c, "Ctrl+Shift+T")?;
    assert_eq!(c.title, "Night  Drive");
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
    a.now.session.bpm = 133;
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
    assert_eq!((a.now.session.bpm, a.now.session.tracks.len()), (133, 6));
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
            s.bpm = bpm;
            Ok(())
        })?;
        a.panel.hurry();
        a.panel_tick()?;
        settle(&mut a)?;
        // The same state is not written twice.
        a.panel.hurry();
        a.panel_tick()?;
        assert!(a.panel.recovery.is_none());
    }
    let all = a.versions();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|v| v.title == "My Song"));
    keys(&mut a, "Alt+V Down Down Enter")?;
    assert_eq!((a.now.session.bpm, a.title.as_str()), (90, "My Song"));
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
    };
    let mut all: Vec<Version> = (0..200).map(|n| old(1000 - n, n * 30, "Mine")).collect();
    all.push(old(1, 9000, "Other"));
    all.push(Version {
        path: "/x/Skia-5.tcs".into(),
        ..old(5, 9000, "Mine")
    });
    let gone = Studio::stale(&all, "Mine");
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
        keys(&mut a, "Enter")?;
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
