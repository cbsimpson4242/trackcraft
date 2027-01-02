// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving as a person does it: keys, questions, tabs, crashes and recovery.
use super::*;
use crate::studio::{projects::Part, recovery::Lost, shell_tests::*};
use std::time::Duration;

/// A studio whose folders and settings are all in `root`.
fn home(root: &Path, fresh: bool) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(root.join("music"));
    a.load_settings(Some(root.join("config/settings.json")));
    a.open_shelf(Some(root.join("config/projects.json")), fresh);
    a.open_journal(Some(root.join("config/running")));
    Ok(a)
}
/// Refresh until nothing is being written.
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        a.tick()?;
        if a.job.is_none() && !a.backing_up() {
            return Ok(());
        }
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn names(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<String> = all.map(|e| short(&e.path())).collect();
    all.sort();
    all
}
fn asked(a: &Studio) -> &str {
    a.desk.ask.as_ref().map_or("", |a| &a.title)
}
/// Let the recovery timer run out and wait for the copy.
fn autosave(a: &mut Studio) -> Result<()> {
    a.panel.hurry();
    a.panel_tick()?;
    settle(a)
}

#[test]
fn the_first_save_asks_for_a_name_and_the_next_ones_go_over_that_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    // The start page comes first. This is about the project behind it.
    keys(&mut a, "Esc")?;
    assert_eq!(a.window_title(), "After Hours • TrackCraft");
    a.action(Mute(0))?;
    assert_eq!(a.window_title(), "* After Hours • TrackCraft");
    keys(&mut a, "Ctrl+S")?;
    assert!(a.typing() && a.job.is_none());
    // Esc leaves everything as it was.
    keys(&mut a, "Esc")?;
    assert!(!a.typing() && a.dirty() && a.file.is_none());
    keys(&mut a, "Ctrl+S")?;
    a.type_text("Night Drive")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    let skia = dir.path().join("music/Skia");
    assert_eq!(names(&skia), ["Night Drive.tcs"]);
    assert_eq!(a.window_title(), "Night Drive • TrackCraft");
    assert!(!a.dirty());
    // Again and again, always the same file with one backup.
    for bpm in [90, 91, 92] {
        a.change(|s, _, _| {
            s.bpm = bpm.into();
            Ok(())
        })?;
        keys(&mut a, "Ctrl+S")?;
        settle(&mut a)?;
        assert!(!a.dirty(), "{}", a.status);
    }
    assert_eq!(names(&skia), ["Night Drive.tcs", "Night Drive.tcs.bak"]);
    let file = skia.join("Night Drive.tcs").canonicalize()?;
    assert_eq!(Session::open(&file)?.bpm, 92);
    assert_eq!(a.recent_files(), std::slice::from_ref(&file));
    // The version before opens beside it, as unsaved work without a file.
    a.perform(commands::index("file.open-backup"))?;
    assert_eq!((a.now.session.bpm, a.tab_count()), (91.into(), 2));
    assert!(a.dirty() && a.file.is_none());
    a.tab_step(-1)?;

    // A copy is a copy: neither the file nor the changes are touched.
    a.action(Mute(1))?;
    a.perform(commands::index("file.save-copy"))?;
    settle(&mut a)?;
    assert!(a.dirty() && a.file.as_ref() == Some(&file));
    assert_eq!(names(&skia).len(), 3);
    assert_eq!(Session::open(&file)?.bpm, 92);

    // Opened from its file elsewhere, it saves there.
    let far = dir.path().join("far");
    fs::create_dir_all(&far)?;
    fs::copy(&file, far.join("Song.tcs"))?;
    a.open_project(&far.join("Song.tcs"))?;
    a.action(Mute(2))?;
    keys(&mut a, "Ctrl+S")?;
    settle(&mut a)?;
    assert_eq!(names(&far), ["Song.tcs", "Song.tcs.bak"]);
    assert!(Session::open(&far.join("Song.tcs"))?.tracks[2].lane.mute);
    Ok(())
}

#[test]
fn save_as_takes_a_new_file_and_replaces_one_only_when_told() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let far = dir.path().join("far");
    fs::create_dir_all(&far)?;
    let (one, two) = (far.join("One.tcs"), far.join("Two.tcs"));
    a.now.session.save(&one, false)?;
    fs::write(&two, "someone's work")?;
    a.open_project(&one)?;
    a.action(Mute(0))?;
    keys(&mut a, "Ctrl+Shift+S")?;
    a.type_text("Two")?;
    keys(&mut a, "Enter")?;
    assert_eq!(asked(&a), "Replace Two.tcs?");
    // The safe answer comes first, and the name can still be changed.
    keys(&mut a, "Enter")?;
    assert!(a.typing() && a.job.is_none());
    assert_eq!(fs::read_to_string(&two)?, "someone's work");
    keys(&mut a, "Enter Left Enter")?;
    settle(&mut a)?;
    assert_eq!((a.title.as_str(), a.dirty()), ("Two", false));
    assert!(Session::open(&two)?.tracks[0].lane.mute);
    assert_eq!(fs::read_to_string(backup_of(&two))?, "someone's work");
    // The first file stayed as it was, and further saves go to the second.
    assert!(!Session::open(&one)?.tracks[0].lane.mute);
    a.action(Mute(1))?;
    keys(&mut a, "Ctrl+S")?;
    settle(&mut a)?;
    assert!(Session::open(&two)?.tracks[1].lane.mute);

    // The file of another tab is not written from here.
    a.open_project(&one)?;
    keys(&mut a, "Ctrl+Shift+S")?;
    a.type_text("Two")?;
    let e = key(&mut a, "Enter").unwrap_err();
    assert!(e.to_string().contains("another tab"), "{e}");
    assert!(a.typing());
    // The field is there whatever the window shows.
    keys(&mut a, "Esc Ctrl+2 Ctrl+Shift+S")?;
    assert!(a.layout.mixing() && a.entering());
    look(&mut a, SIZES[1]);
    find(&a, Action::Overlay(crate::bridge::Spot::Choice(0)));
    // By pointer as well: the button and the answers.
    keys(&mut a, "Esc Ctrl+Shift+S")?;
    a.type_text("Three")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    a.action(Mute(1))?;
    click(&mut a, Save)?;
    settle(&mut a)?;
    assert!(!a.dirty() && far.join("Three.tcs").is_file());
    Ok(())
}

#[test]
fn a_file_changed_by_something_else_is_asked_about() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let file = dir.path().join("Song.tcs");
    a.now.session.save(&file, false)?;
    a.open_project(&file)?;
    a.action(Mute(0))?;
    let theirs = {
        let mut s = a.now.session.clone();
        s.bpm = 77.into();
        s.save(&file, true)?;
        fs::read(&file)?
    };
    for answer in ["Esc", "End Enter"] {
        keys(&mut a, "Ctrl+S")?;
        assert_eq!(asked(&a), "Song.tcs was changed by something else");
        keys(&mut a, answer)?;
        settle(&mut a)?;
        assert!(a.dirty() && fs::read(&file)? == theirs);
    }
    // Under another name, both are kept.
    keys(&mut a, "Ctrl+S Enter")?;
    assert!(a.typing());
    keys(&mut a, "Esc")?;
    keys(&mut a, "Ctrl+S Home Enter")?;
    settle(&mut a)?;
    assert!(!a.dirty() && Session::open(&file)?.bpm == 120);
    assert!(fs::read(backup_of(&file))? == theirs);
    // One that has gone is simply written again.
    fs::remove_file(&file)?;
    a.action(Mute(1))?;
    keys(&mut a, "Ctrl+S")?;
    settle(&mut a)?;
    assert!(!a.dirty() && file.is_file());
    Ok(())
}

#[test]
fn a_failed_save_says_so_keeps_everything_and_offers_a_way() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let file = dir.path().join("Song.tcs");
    a.now.session.save(&file, false)?;
    let before = fs::read(&file)?;
    a.open_project(&file)?;
    a.action(Mute(0))?;
    for step in [Step::Flush, Step::Check, Step::Backup, Step::Swap] {
        a.keep.trouble = Some(step);
        keys(&mut a, "Ctrl+S")?;
        settle(&mut a)?;
        assert_eq!(asked(&a), "Song was not saved", "{step:?}");
        assert!(a.status.contains("space"), "{}", a.status);
        assert!(a.dirty() && fs::read(&file)? == before);
        keys(&mut a, "Esc")?;
    }
    // Closing waits for a save that failed instead of losing the work.
    keys(&mut a, "Ctrl+W Enter")?;
    settle(&mut a)?;
    assert_eq!(asked(&a), "Song was not saved");
    a.keep.trouble = None;
    // "Try again" goes on where it was, and closes.
    keys(&mut a, "Right Enter")?;
    settle(&mut a)?;
    a.tick()?;
    assert!(a.file.is_none() && a.title == "Untitled");
    assert!(Session::open(&file)?.tracks[0].lane.mute);
    Ok(())
}

#[test]
fn changes_made_while_saving_are_saved_when_asked_and_kept_unsaved_if_not() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let file = dir.path().join("Song.tcs");
    a.now.session.save(&file, false)?;
    a.open_project(&file)?;
    a.action(Mute(0))?;
    keys(&mut a, "Ctrl+S")?;
    a.action(Mute(1))?;
    settle(&mut a)?;
    assert!(a.dirty(), "the second change is in no file");
    keys(&mut a, "Ctrl+S")?;
    a.action(Mute(2))?;
    // Pressed again before the first one is done.
    keys(&mut a, "Ctrl+S")?;
    settle(&mut a)?;
    assert!(!a.dirty());
    let s = Session::open(&file)?;
    assert!((0..3).all(|i| s.tracks[i].lane.mute));
    // The button stays there for it, also while only a copy is written.
    a.action(Mute(3))?;
    a.save_copy()?;
    assert!(a.writes());
    assert!(a.refusal(Save).is_none());
    keys(&mut a, "Ctrl+S")?;
    assert!(a.status.starts_with("Saves"), "{}", a.status);
    settle(&mut a)?;
    assert!(!a.dirty() && Session::open(&file)?.tracks[3].lane.mute);
    Ok(())
}

#[test]
fn closing_offers_save_discard_and_cancel() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    a.action(Mute(0))?;
    keys(&mut a, "Ctrl+N")?;
    a.tab_step(-1)?;
    // A name is asked for on the way, and Esc there keeps the tab open.
    keys(&mut a, "Ctrl+W")?;
    assert_eq!(asked(&a), "Close After Hours?");
    assert_eq!(
        a.desk.ask.as_ref().unwrap().choices,
        ["Save", "Discard changes", "Cancel"]
    );
    keys(&mut a, "Enter")?;
    a.tick()?;
    assert!(a.typing() && a.tab_count() == 2);
    keys(&mut a, "Esc")?;
    a.tick()?;
    assert!(a.tab_count() == 2 && !a.leaving);
    a.tick()?;
    assert_eq!(a.title, "After Hours");
    // The window, by pointer, with the same way through.
    assert!(!a.quit()?);
    see(&mut a);
    let save = Action::Overlay(crate::bridge::Spot::Choice(0));
    click(&mut a, save)?;
    a.type_text("Kept")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    a.tick()?;
    assert!(a.finished());
    assert!(dir.path().join("music/Skia/Kept.tcs").is_file());

    // Discarded work leaves nothing behind that would be offered again.
    let mut b = home(dir.path(), true)?;
    b.action(Mute(0))?;
    autosave(&mut b)?;
    assert!(b.journal_copy().is_some_and(|p| p.is_file()));
    assert!(!b.quit()?);
    keys(&mut b, "Right Enter")?;
    assert!(b.finished() && names(&dir.path().join("config/running")).is_empty());
    Ok(())
}

/// What a crash leaves: the settings folder as it is, and a record of a
/// process that is not there any more.
fn crash(root: &Path) -> Result<()> {
    let dir = root.join("config/running");
    let all = names(&dir);
    ensure!(all.len() == 1, "records: {all:?}");
    let text = fs::read_to_string(dir.join(&all[0]))?;
    let mut v: serde_json::Value = serde_json::from_str(&text)?;
    v["started"] = 1.into();
    fs::remove_file(dir.join(&all[0]))?;
    fs::write(dir.join("999999.json"), serde_json::to_vec(&v)?)?;
    Ok(())
}

#[test]
fn unsaved_work_is_offered_after_a_crash_and_saves_to_its_own_file() -> Result<()> {
    crate::studio::commands::tests::with_room(crash_and_recover)
}
fn crash_and_recover() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("Song.tcs");
    let mut a = home(root, true)?;
    a.now.session.save(&file, false)?;
    let before = fs::read(&file)?;
    a.open_project(&file)?;
    a.toggle_reopen()?;
    a.change(|s, _, _| {
        s.bpm = 99.into();
        Ok(())
    })?;
    autosave(&mut a)?;
    // A recovery copy is no save.
    assert!(a.dirty() && fs::read(&file)? == before);
    // A second project, never saved, that is out of sight.
    keys(&mut a, "Ctrl+N")?;
    a.add_track(wide(1)?.now.session.tracks[0].clone())?;
    a.tab_step(-1)?;
    settle(&mut a)?;
    // While it runs, nothing is offered to a second window.
    let b = home(root, true)?;
    assert!(b.desk.ask.is_none());
    drop(b);
    crash(root)?;
    drop(a);

    let mut b = home(root, true)?;
    assert_eq!(asked(&b), "TrackCraft ended with unsaved work last time");
    let lines = b.desk.ask.as_ref().unwrap().lines.join(" ");
    assert!(
        lines.contains("Song") && lines.contains("Untitled"),
        "{lines}"
    );
    look(&mut b, SIZES[1]);
    // Put off, it asks again.
    keys(&mut b, "Esc")?;
    drop(b);
    let mut b = home(root, true)?;
    keys(&mut b, "Enter")?;
    assert!(b.status.starts_with("Recovered 2 projects"), "{}", b.status);
    let songs: Vec<_> = b.tabs().into_iter().map(|t| (t.title, t.dirty)).collect();
    // The tab of the last session gave way to the recovered one.
    let count = |t: &str| songs.iter().filter(|s| s.0 == t).count();
    assert_eq!((count("Song"), count("Untitled")), (1, 1), "{songs:?}");
    let k = songs.iter().position(|s| s.0 == "Song").unwrap();
    b.tab_show(k)?;
    assert_eq!((b.now.session.bpm, b.dirty()), (99.into(), true));
    keys(&mut b, "Ctrl+S")?;
    settle(&mut b)?;
    assert!(!b.dirty(), "{} {}", asked(&b), b.status);
    assert_eq!(Session::open(&file)?.bpm, 99);
    // The other one is still unsaved, and still on record.
    assert_eq!(names(&root.join("config/running")).len(), 1);
    drop(b);

    // Left among the snapshots, it is not offered again.
    crash(root)?;
    let mut c = home(root, true)?;
    keys(&mut c, "Right Enter")?;
    assert!(names(&root.join("config/running")).is_empty());
    assert!(c.versions().iter().any(|v| v.title == "Untitled"));
    let d = home(root, true)?;
    assert!(d.desk.ask.is_none());
    Ok(())
}

/// Everything a project can have, with its samples, zone maps, key and hosted
/// plug-ins, comes through a save, a crash and the recovery copy.
#[test]
fn a_project_with_everything_survives_saving_and_a_crash() -> Result<()> {
    use crate::audio::graph_tests::union::{whole, SONGS};
    let _config = crate::audio::plugins::tests::setup();
    let same = |a: &Session, b: &Session, name: &str| -> Result<()> {
        assert_eq!(a.tracks.len(), b.tracks.len(), "{name}");
        for (x, y) in a.tracks.iter().zip(&b.tracks) {
            let fields = |t: &session::Track| -> Result<Vec<String>> {
                let v = serde_json::to_value(&t.lane)?;
                let all = v.as_object().context("no fields")?;
                Ok(all.iter().map(|(k, v)| format!("{k}: {v}")).collect())
            };
            let (a, b) = (fields(x)?, fields(y)?);
            let other = a.iter().zip(&b).find(|(a, b)| a != b);
            assert!(x.lane == y.lane, "{name}: {}: {other:#?}", x.lane.name);
            let frames =
                |t: &session::Track| -> Vec<u64> { t.bank.iter().map(|m| m.frames).collect() };
            assert_eq!(frames(x), frames(y), "{name}: {}", x.lane.name);
        }
        assert_eq!((&a.tonal, &a.globals), (&b.tonal, &b.globals), "{name}");
        assert_eq!(a.routing, b.routing, "{name}");
        Ok(())
    };
    for n in 0..if cfg!(debug_assertions) { 1 } else { SONGS } {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let song = whole(n)?;
        let zones = song.tracks.iter().flat_map(|t| &t.lane.sequence);
        let zones = zones
            .filter_map(|q| q.patch.as_ref())
            .map(|p| p.zones.len());
        assert!(zones.sum::<usize>() >= 5 && !song.tonal.is_default());
        let file = root.join("Whole.tcs");
        song.save(&file, false)?;
        let before = fs::read(&file)?;
        let mut a = home(root, true)?;
        a.open_project(&file)?;
        settle(&mut a)?;
        same(&song, &a.now.session, "opened")?;
        // Saved over itself after a change and back, it is the same file.
        a.change(|s, _, _| {
            s.tracks[0].lane.name.push('!');
            Ok(())
        })?;
        keys(&mut a, "Ctrl+S")?;
        settle(&mut a)?;
        assert!(!a.dirty(), "{} {}", asked(&a), a.status);
        assert!(fs::read(&file)? != before);
        // The key and a zone are changed as well, and never saved.
        a.change(|s, _, _| {
            let name = &mut s.tracks[0].lane.name;
            name.pop();
            s.tonal.set(0, Some(session::key::Key::new(3, 1)));
            let mut all = s.tracks.iter_mut().filter_map(|t| t.lane.sequence.as_mut());
            let zone = all.find_map(|q| q.patch.as_mut()?.zones.first_mut());
            zone.context("no zone")?.cents = 7;
            Ok(())
        })?;
        autosave(&mut a)?;
        let last = a.now.session.clone();
        crash(root)?;
        drop(a);
        let mut b = home(root, true)?;
        keys(&mut b, "Enter")?;
        assert!(b.status.starts_with("Recovered"), "{}", b.status);
        same(&last, &b.now.session, "recovered")?;
        keys(&mut b, "Ctrl+S")?;
        settle(&mut b)?;
        assert!(!b.dirty(), "{} {}", asked(&b), b.status);
        let c = Session::open(&file)?;
        same(&last, &c, "opened again")?;
        let part = |s: &Session| crate::audio::tests::excerpt(s, 0, 12_000);
        assert!(part(&last)? == part(&c)?, "song {n} sounds different");
    }
    Ok(())
}

/// A signal to end comes when nobody may be there to answer a question.
#[test]
fn ending_by_a_signal_asks_nothing_and_loses_nothing() -> Result<()> {
    let faster = |a: &mut Studio, bpm: u32| {
        a.change(|s, _, _| {
            s.bpm = bpm.into();
            Ok(())
        })
    };
    // With and without copies by the clock.
    for minutes in [1, 0] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let file = root.join("Song.tcs");
        let mut a = home(root, true)?;
        a.prefer(|s| s.autosave = minutes);
        a.now.session.save(&file, false)?;
        faster(&mut a, 91)?;
        a.open_project(&file)?;
        faster(&mut a, 92)?;
        assert_eq!(a.tabs().iter().filter(|t| t.dirty).count(), 2);
        // A question that is open does not hold it up either.
        assert!(!a.quit()?);
        assert!(!asked(&a).is_empty());
        assert!(a.stop()?);
        crash(root)?;
        drop(a);
        let mut b = home(root, true)?;
        let ask = b.desk.ask.as_ref().context("nothing was offered")?;
        assert_eq!(ask.choices[0], "Recover");
        b.recover_answer(0)?;
        settle(&mut b)?;
        let mut found = vec![];
        for k in 0..b.tabs().len() {
            b.tab_show(k)?;
            settle(&mut b)?;
            if b.dirty() {
                found.push((b.title.clone(), b.now.session.bpm_at(0)));
            }
        }
        found.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap());

        assert!(found.len() == 2 && found[0].1 == 91 && found[1].1 == 92, "{found:?}");
        assert_eq!(b.file.as_ref().map(|p| short(p)).is_some(), b.title == "Song");
    }
    // With nothing unsaved it is an end like any other.
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    a.save_to(dir.path().join("Song.tcs"), super::Expect::Anything, true)?;
    settle(&mut a)?;
    assert!(!a.dirty() && a.stop()?);
    assert!(names(&dir.path().join("config/running")).is_empty());
    drop(a);
    assert!(home(dir.path(), true)?.desk.ask.is_none());
    Ok(())
}

/// One question brings back unsaved projects and recordings alike, each to the
/// project that it was made for. Recordings stay on record until a file of the
/// project has them.
#[test]
fn one_question_brings_projects_and_recordings_back() -> Result<()> {
    use audio::takes::journal::{Entry, Journal};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("Song.tcs");
    let mut a = home(root, true)?;
    a.now.session.save(&file, false)?;
    a.open_project(&file)?;
    a.change(|s, _, _| {
        s.bpm = 99.into();
        Ok(())
    })?;
    autosave(&mut a)?;
    // As a program leaves them that dies while it records, for this project
    // and for one that was never saved.
    let takes = root.join("music/Takes");
    fs::create_dir_all(&takes)?;
    let left = |name: &str, title: &str, file: Option<PathBuf>| -> Result<()> {
        let (mut line, mut mouth) = audio::takes::Line::simulated(RATE, 2);
        let keep = audio::takes::Keep {
            dir: takes.clone(),
            depth: Default::default(),
            scratch: None,
        };
        let lane = audio::takes::Lane {
            name: name.into(),
            picks: vec![0, 1],
        };
        let mut reel = line.record(&keep, &[lane], session::Rate::FILE)?;
        mouth.hear(&[0.25; 48_000], 2, 0, Instant::now());
        reel.stop()?;
        let wav = reel.files[0].original.clone();
        let j = Journal {
            pid: 4_294_967_290,
            title: title.into(),
            file,
            lanes: vec![Entry {
                name: name.into(),
                file: wav,
                place: 24_000,
            }],
            start: 24_000,
            ..Default::default()
        };
        let text = serde_json::to_vec(&j)?;
        Ok(fs::write(takes.join(format!("Take-{name}.journal")), text)?)
    };
    let own = file.canonicalize()?;
    left("Voice", "Song", Some(own.clone()))?;
    left("Guitar", "Jam", None)?;
    let waiting = |root: &Path| -> usize {
        let all = names(&root.join("music/Takes"));
        all.iter().filter(|n| n.ends_with(".journal")).count()
    };
    crash(root)?;
    drop(a);

    // Put off, they are no reason to ask again, but still there.
    let mut b = home(root, true)?;
    let ask = b.desk.ask.as_ref().context("nothing was asked")?;
    let lines = ask.lines.join(" ");
    for part in ["Song", "1 recording in Song", "1 recording in Jam"] {
        assert!(lines.contains(part), "{lines}");
    }
    assert_eq!(ask.choices, ["Recover", "Not now"]);
    look(&mut b, SIZES[1]);
    // A copy of what goes out of sight would do as well as a save.
    b.prefer(|s| s.autosave = 0);
    keys(&mut b, "Enter")?;
    assert_eq!(
        b.status,
        "Recovered 1 project and 2 recordings   •   Save keeps it"
    );
    let titles: Vec<_> = b.tabs().into_iter().map(|t| t.title).collect();
    let count = |t: &str| titles.iter().filter(|s| *s == t).count();
    assert_eq!((count("Song"), count("Jam")), (1, 1), "{titles:?}");
    let k = b.tab_of(Some(&own), "").context("no tab")?;
    b.tab_show(k)?;
    let named = |a: &Studio, name: &str| {
        let mut all = a.now.session.tracks.iter();
        all.any(|t| t.lane.name == name && t.lane.clips[0].start == 24_000)
    };
    assert!(named(&b, "Voice") && !named(&b, "Guitar") && b.now.session.bpm == 99);
    // A copy or a save of the one project says nothing about the other.
    assert_eq!(waiting(root), 2);
    keys(&mut b, "Ctrl+S")?;
    settle(&mut b)?;
    b.tick()?;
    assert!(!b.dirty(), "{}", b.status);
    assert_eq!(waiting(root), 1);
    let read = Session::open(&file)?;
    let clip = &read.tracks.last().context("no track")?.lane.clips[0];
    assert!(clip.takes.is_some());
    // The program dies again before the other one was saved anywhere.
    for name in names(&takes).iter().filter(|n| n.ends_with(".journal")) {
        let path = takes.join(name);
        let mut j: Journal = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(j.pid, std::process::id());
        j.pid = 4_294_967_290;
        fs::write(&path, serde_json::to_vec(&j)?)?;
    }
    fs::remove_dir_all(root.join("config/running"))?;
    drop(b);
    let mut c = home(root, true)?;
    let lines = c.desk.ask.as_ref().context("not asked")?.lines.join(" ");
    assert!(lines.contains("Jam") && !lines.contains("Song"), "{lines}");
    keys(&mut c, "Right Enter")?;
    assert!(c.status.contains("Takes page"), "{}", c.status);
    let mut d = home(root, true)?;
    assert!(d.desk.ask.is_none() && d.tape.left.len() == 1);
    d.takes_recover()?;
    assert!(named(&d, "Guitar"));
    // Closed on purpose without it, nothing is left to ask about.
    assert!(!d.quit()?);
    keys(&mut d, "Right Enter")?;
    assert!(d.finished() && waiting(root) == 0);
    Ok(())
}

#[test]
fn autosave_keeps_to_its_interval_and_never_stands_in_the_way() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let copies = dir.path().join("music/Recovery");
    // The audio that they share lies in a folder beside them.
    let count = || names(&copies).iter().filter(|n| n.starts_with("Skia-")).count();
    a.action(Mute(0))?;
    // Nothing before its time.
    a.panel_tick()?;
    assert!(!a.backing_up() && names(&copies).is_empty());
    // Off is off, also for projects that go out of sight.
    a.prefer(|s| s.autosave = 0);
    a.panel.hurry();
    a.panel_tick()?;
    keys(&mut a, "Ctrl+N")?;
    a.tab_step(-1)?;
    settle(&mut a)?;
    assert!(names(&copies).is_empty());
    a.prefer(|s| s.autosave = 5);
    a.panel.hurry();
    a.panel_tick()?;
    assert!(a.snapshots());
    // Saving does not wait for it.
    let file = dir.path().join("Now.tcs");
    keys(&mut a, "Ctrl+S")?;
    a.type_text(file.to_str().unwrap())?;
    keys(&mut a, "Enter")?;
    assert!(a.job.is_some(), "{}", a.status);
    settle(&mut a)?;
    assert!(!a.dirty() && file.is_file() && count() == 1);
    // The newest copy of unsaved work outlives any number of others.
    a.action(Mute(1))?;
    autosave(&mut a)?;
    let own = a.journal_copy().unwrap();
    let lost = Lost {
        copy: own.clone(),
        title: "Now".into(),
        file: None,
        version: None,
    };
    assert_eq!(a.lost(own.clone()).copy, lost.copy);
    for n in 0..8 {
        let name = format!("Skia-{n}-Now.{}", session::snapshots::ENDING);
        fs::copy(&own, copies.join(name))?;
    }
    assert!(count() > 8);
    a.prune_versions();
    settle(&mut a)?;
    assert!(own.is_file() && count() < 9);
    Ok(())
}

#[test]
fn recent_projects_show_what_is_missing_on_the_page_and_in_the_palette() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = home(dir.path(), true)?;
    let files = ["Alpha", "Beta", "Gamma"].map(|n| dir.path().join(format!("{n}.tcs")));
    for f in &files {
        a.now.session.save(f, false)?;
        a.open_project(f)?;
    }
    fs::remove_file(&files[1])?;
    keys(&mut a, "Alt+P")?;
    see(&mut a);
    let rows = |a: &Studio| -> Vec<(String, String)> {
        let all = a.panel.tools.iter().filter(|t| t.group == "Recent");
        all.map(|t| (t.label.clone(), t.value.clone())).collect()
    };
    let want = [("Gamma", "Open"), ("Beta", "Missing"), ("Alpha", "Open")];
    assert_eq!(rows(&a), want.map(|w| (w.0.to_string(), w.1.to_string())));
    let e = a.action(Tool(18)).unwrap_err();
    assert!(e.to_string().contains("is missing"), "{e}");
    click(&mut a, Tool(19))?;
    assert_eq!(a.title, "Alpha");
    // The palette finds them by name.
    keys(&mut a, "Ctrl+K")?;
    a.type_text("gamma")?;
    keys(&mut a, "Enter")?;
    assert_eq!(a.title, "Gamma");
    keys(&mut a, "Ctrl+R")?;
    let list = &a.desk.palette.as_ref().unwrap().rows;
    let why = |n: &str| list.iter().find(|r| r.name == n).unwrap().why;
    assert_eq!(
        (why("Beta"), why("Alpha")),
        (Some("The file is missing"), None)
    );
    keys(&mut a, "Esc Alt+P")?;
    // The right button takes one off the list.
    see(&mut a);
    let k = rows(&a).iter().position(|r| r.0 == "Beta").unwrap();
    let (x, y) = middle(find(&a, Tool(17 + k)));
    a.adjust_at(x, y, -1)?;
    see(&mut a);
    assert!(!rows(&a).iter().any(|r| r.0 == "Beta"));
    // Tabs say by a dot, and in words, what is unsaved.
    a.action(Mute(0))?;
    see(&mut a);
    find(&a, Action::Project(Part::Close(a.shelf.at)));
    assert!(a.window_title().starts_with("* "));
    Ok(())
}

/// Projects of every earlier stage, opened and saved in the way a person does
/// it, stay the files they were, to the byte.
#[test]
fn projects_of_every_stage_are_saved_back_to_the_same_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let far = dir.path().join("elsewhere");
    fs::create_dir_all(&far)?;
    let mut a = home(dir.path(), true)?;
    let files = audio::stage_tests::files()?;
    assert!(files.len() >= 7);
    for (name, bytes) in files {
        let path = dir.path().join(format!("{name}.tcs"));
        fs::write(&path, &bytes)?;
        a.open_project(&path)?;
        // Having been looked at changes nothing either.
        for tab in [Tab::Mixer, Tab::Devices, Tab::Notes] {
            a.action(Action::Tab(tab))?;
            see(&mut a);
        }
        assert!(!a.dirty(), "{name}");
        keys(&mut a, "Ctrl+S")?;
        settle(&mut a)?;
        assert!(!a.dirty(), "{name}: {}", a.status);
        assert!(fs::read(&path)? == bytes, "{name} was saved differently");
        assert!(fs::read(backup_of(&path))? == bytes, "{name}: the backup");
        // Under another name in another folder.
        let other = far.join(format!("{name} again.tcs"));
        keys(&mut a, "Ctrl+Shift+S")?;
        a.type_text(&other.display().to_string())?;
        keys(&mut a, "Enter")?;
        settle(&mut a)?;
        assert_eq!(a.file.as_deref(), Some(&*other.canonicalize()?));
        assert!(fs::read(&other)? == bytes, "{name} under another name");
        // A change that is taken back leaves the same bytes, too.
        a.action(Mute(0))?;
        keys(&mut a, "Ctrl+Z Ctrl+S")?;
        settle(&mut a)?;
        assert!(fs::read(&other)? == bytes, "{name} after an undo");
        a.perform(commands::index("project.close"))?;
    }
    Ok(())
}

/// Whoever only looks around has nothing to lose, so nothing is kept for them.
#[test]
fn an_untouched_start_leaves_nothing_to_recover() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut a = home(root, true)?;
    let copies = root.join("music/Recovery");
    for page in [
        "go.cue",
        "bounce.page",
        "go.launcher",
        "help.manual",
        "go.audio",
    ] {
        a.perform(commands::index(page))?;
        a.refresh_tools(740.);
        autosave(&mut a)?;
        assert!(!a.dirty() && names(&copies).is_empty(), "{page}");
    }
    // The same for a project that was only opened.
    let file = root.join("Song.tcs");
    wide(3)?.now.session.save(&file, false)?;
    let before = fs::read(&file)?;
    a.open_project(&file)?;
    settle(&mut a)?;
    autosave(&mut a)?;
    assert!(!a.dirty() && names(&copies).is_empty());
    drop(a);
    assert!(fs::read(&file)? == before);
    let b = home(root, true)?;
    assert!(b.desk.ask.is_none());
    Ok(())
}

/// Copies of work that had no file yet are not taken for lost work once it has
/// one, whatever it is called.
#[test]
fn copies_of_saved_work_are_no_lost_work() -> Result<()> {
    for name in ["Night Drive", "Take 2: loud?"] {
        let dir = tempfile::tempdir()?;
        let mut a = home(dir.path(), true)?;
        keys(&mut a, "Esc")?;
        a.action(Mute(0))?;
        autosave(&mut a)?;
        let front = |a: &mut Studio| -> Result<usize> {
            a.open_start()?;
            settle(a)?;
            let limit = Instant::now() + Duration::from_secs(60);
            see(a);
            while a.start_active() {
                ensure!(Instant::now() < limit, "the folders are still read");
                std::thread::sleep(Duration::from_millis(2));
                see(a);
            }
            Ok(a.front.copies.len())
        };
        assert_eq!(front(&mut a)?, 1);
        keys(&mut a, "Esc")?;
        keys(&mut a, "Ctrl+S")?;
        a.type_text(name)?;
        keys(&mut a, "Enter")?;
        settle(&mut a)?;
        assert!(!a.dirty());
        assert_eq!(front(&mut a)?, 0, "{name}");
    }
    Ok(())
}
