// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::shell_tests::*, *};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::time::Duration;

fn wav(path: &Path, rate: u32, channels: u16, seconds: f64) -> Result<()> {
    let spec = WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut w = WavWriter::create(path, spec)?;
    for i in 0..(f64::from(rate) * seconds) as usize * usize::from(channels) {
        w.write_sample((i % 1_000) as i16)?;
    }
    Ok(w.finalize()?)
}
/// Append a chunk that says how many beats a loop has.
fn looped(path: &Path, beats: u32) -> Result<()> {
    let mut data = std::fs::read(path)?;
    let mut loops = vec![0u8; 24];
    loops[12..16].copy_from_slice(&beats.to_le_bytes());
    data.extend(b"acid");
    data.extend(24u32.to_le_bytes());
    data.extend(loops);
    Ok(std::fs::write(path, data)?)
}
fn empty() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.new_session()?;
    Ok(a)
}
fn until(a: &mut Studio, done: impl Fn(&Studio) -> bool) -> Result<()> {
    let began = Instant::now();
    while !done(a) {
        ensure!(began.elapsed() < Duration::from_secs(60), "Too slow");
        a.tick()?;
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

#[test]
fn several_files_arrive_together_and_one_failure_stops_none() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = |n: &str| dir.path().join(n);
    wav(&file("One.wav"), 44_100, 1, 1.)?;
    wav(&file("Two.wav"), 48_000, 2, 0.5)?;
    std::fs::write(file("Broken.wav"), b"RIFF\0\0\0\0WAVEfmt ")?;
    let mut a = empty()?;
    a.exchange.patient = true;
    for n in ["One.wav", "Broken.wav", "Two.wav"] {
        a.offer(&file(n))?;
    }
    // Nothing is read before the files of the drop are all there, and the
    // window goes on while they are.
    assert!(a.exchange_pending() && a.animating() && !a.busy());
    a.tick()?;
    assert!(a.status.contains("Importing") || a.now.session.tracks.len() == 2);
    until(&mut a, |a| !a.exchange_pending())?;
    let names: Vec<_> = a
        .now
        .session
        .tracks
        .iter()
        .map(|t| t.lane.name.clone())
        .collect();
    assert_eq!(names, ["One", "Two"]);
    assert_eq!(a.now.session.tracks[0].media.frames, 48_000);
    assert!(a.status.contains("1 failed: Broken.wav"), "{}", a.status);
    let report = &a.exchange.last.as_ref().context("no results")?.1;
    assert_eq!(report.count(Fate::Dropped), 1);
    // One step takes all of it back.
    a.action(Undo)?;
    assert!(a.now.session.tracks.is_empty());
    // With Shift, the same files go to one track in a row.
    a.modifiers(true, false, false);
    a.offer(&file("One.wav"))?;
    a.offer(&file("Two.wav"))?;
    a.modifiers(false, false, false);
    until(&mut a, |a| !a.exchange_pending())?;
    let tracks = &a.now.session.tracks;
    assert_eq!(tracks.len(), 1);
    let clips: Vec<_> = tracks[0]
        .lane
        .clips
        .iter()
        .map(|c| (c.start, c.len))
        .collect();
    assert_eq!(clips, [(0, 48_000), (48_000, 24_000)]);
    assert_eq!(tracks[0].lane.clips[1].cue().name, "Two");
    // A folder stands for the files in it.
    a.action(Undo)?;
    std::fs::remove_file(file("Broken.wav"))?;
    a.offer(dir.path())?;
    until(&mut a, |a| !a.exchange_pending())?;
    assert_eq!(a.now.session.tracks.len(), 2);
    Ok(())
}
#[test]
fn imports_can_be_cancelled_and_wait_for_their_moment() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let long = dir.path().join("Long.wav");
    wav(&long, 44_100, 2, 120.)?;
    let mut a = empty()?;
    a.exchange.patient = true;
    a.take_files(vec![long.clone(), long.clone()], false)?;
    assert!(a.take_files(vec![long.clone()], false).is_err());
    a.exchange_cancel()?;
    let began = Instant::now();
    until(&mut a, |a| !a.exchange_pending())?;
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(a.status.starts_with("Cancelled") && a.now.session.tracks.is_empty());
    assert!(a.exchange_cancel().is_err());
    // A finished import does not touch a performance.
    let brief = dir.path().join("Brief.wav");
    wav(&brief, 48_000, 2, 0.1)?;
    a.take_files(vec![brief.clone()], false)?;
    a.live.running = true;
    while !a.exchange.job.as_ref().unwrap().handle.is_finished() {
        std::thread::sleep(Duration::from_millis(1));
    }
    a.exchange_tick()?;
    assert!(a.now.session.tracks.is_empty());
    a.live.running = false;
    a.exchange_tick()?;
    assert_eq!(a.now.session.tracks.len(), 1);
    // What fails alone is an error, not an empty success.
    let bad = dir.path().join("Bad.flac");
    std::fs::write(&bad, b"fLaC")?;
    a.take_files(vec![bad], false)?;
    let mut failed = None;
    while a.exchange.job.is_some() {
        failed = a.exchange_tick().err().or(failed);
    }
    assert!(format!("{:#}", failed.context("no error")?).contains("Bad.flac"));
    Ok(())
}
#[test]
fn loops_follow_the_tempo_or_wait_to_be_asked() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Loop.wav");
    wav(&path, 48_000, 2, 1.)?;
    looped(&path, 4)?;
    let mut a = Studio::new(None)?;
    let count = a.now.session.tracks.len();
    // Four beats at 240 BPM become four at 120.
    a.drop_file(&path)?;
    let c = &a.now.session.tracks[count].lane.clips[0];
    assert_eq!(c.len, 96_000);
    assert_eq!(c.elastic.as_ref().and_then(Warp::beats), Some(4.));
    a.action(Undo)?;
    a.open_exchange()?;
    a.exchange_tool(3, 1)?;
    a.drop_file(&path)?;
    assert_eq!(a.now.session.tracks[count].lane.clips[0].len, 48_000);
    assert!(a.status.contains("4 beats"), "{}", a.status);
    a.fit_loop()?;
    until(&mut a, |a| {
        a.now.session.tracks[count].lane.clips[0].len == 96_000
    })?;
    assert!(a.fit_loop().is_err());
    Ok(())
}
#[test]
fn midi_brings_its_tempo_into_an_empty_project_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.mid");
    let mut s = Session {
        bpm: 91.into(),
        meter: 3,
        ..Session::default()
    };
    s.tracks
        .push(session::synth(91, vec![(0, 60, 90)], Voice::Saw, 0)?);
    s.timing(session::Marker {
        frame: 60_000,
        bpm: 150.into(),
        meter: 4,
    })?;
    interchange::write_midi(&s, "Song", &path, true, &mut Report::default())?;
    let mut a = empty()?;
    a.drop_file(&path)?;
    assert_eq!((a.now.session.bpm, a.now.session.meter), (91.into(), 3));
    assert_eq!(a.now.session.markers.len(), 1);
    a.action(Undo)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.markers.len()),
        (120.into(), 0)
    );
    let mut a = Studio::new(None)?;
    let count = a.now.session.tracks.len();
    a.drop_file(&path)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.tracks.len()),
        (120.into(), count + 1)
    );
    a.exchange.settings.beat = Beat::File;
    a.drop_file(&path)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.tracks.len()),
        (91.into(), count + 2)
    );
    Ok(())
}
#[test]
fn projects_open_and_say_what_became_of_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Other.dawproject");
    let quiet = Progress::default();
    let mut a = Studio::new(None)?;
    let mut s = a.now.session.clone();
    s.bpm = 77.into();
    interchange::write_dawproject(&s, "Mine", &path, &quiet, &mut Report::default())?;
    // Unsaved work stays in its tab, and the project gets one of its own.
    a.action(Mute(0))?;
    a.drop_file(&path)?;
    assert_eq!((a.tab_count(), a.title.as_str()), (2, "Mine"));
    a.tab_step(1)?;
    assert!(a.dirty() && a.title != "Mine");
    assert!(a.now.session.tracks[0].lane.mute);
    a.action(Undo)?;
    a.offer(&path)?;
    a.offer(&path)?;
    assert!(a.tick().unwrap_err().to_string().contains("one at a time"));
    a.offer(&path)?;
    a.tick()?;
    assert_eq!((a.title.as_str(), a.now.session.bpm), ("Mine", 77.into()));
    // It has no file of its own yet.
    assert!(a.dirty());
    assert!(a.exchange.last.is_some());
    a.open_results()?;
    a.refresh_tools(740.);
    assert!(a
        .results()
        .is_some_and(|r| r.0 == "Mine" && !r.1.is_empty()));
    a.exchange_tool(2, 1)?;
    a.exchange_tool(0, 1)?;
    assert!(a.results().is_none());
    // The page also leaves with F1.
    a.open_results()?;
    a.action(Action::Tab(Tab::Tools(0)))?;
    assert!(a.results().is_none());
    Ok(())
}
#[test]
fn the_page_changes_its_options_from_the_keyboard() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.open_exchange()?;
    a.refresh_tools(740.);
    assert_eq!(a.panel.tools.len(), 16);
    let values =
        |a: &Studio| -> Vec<String> { a.panel.tools.iter().map(|t| t.value.clone()).collect() };
    let before = values(&a);
    for k in [1, 2, 3, 5, 6, 7] {
        a.panel.focus = Some(k);
        for d in [1, -1] {
            a.action(Activate(d))?;
            a.refresh_tools(740.);
            assert_eq!(values(&a)[k] == before[k], d < 0, "{k}");
        }
    }
    let clips = a.now.session.tracks[0].lane.clips.len();
    assert!(clips > 2 && a.clips_to_export() == [(0, 0)]);
    a.wave_extend(2);
    assert_eq!(a.clips_to_export(), [(0, 0), (0, 1), (0, 2)]);
    Ok(())
}
/// Wait until what is read in the background is read, without taking it.
fn read_out(a: &Studio) {
    while !a.exchange.job.as_ref().unwrap().handle.is_finished() {
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn imports_land_in_the_project_they_were_dropped_on() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Late.wav");
    wav(&file, 44_100, 2, 1.)?;
    let mut a = Studio::new(None)?;
    a.exchange.patient = true;
    a.action(Mute(0))?;
    let (first, count) = (a.key, a.now.session.tracks.len());
    a.take_files(vec![file.clone()], false)?;
    a.new_session()?;
    read_out(&a);
    a.exchange_tick()?;
    // Another project is on show. It stays empty, and says what happened.
    assert!(a.key != first && a.now.session.tracks.is_empty() && !a.dirty());
    assert!(
        a.status.starts_with("After Hours • Track added"),
        "{}",
        a.status
    );
    a.tab_step(1)?;
    assert_eq!((a.key, a.now.session.tracks.len()), (first, count + 1));
    assert_eq!(a.now.session.tracks[count].lane.name, "Late");
    // One step takes it back there, and the mute before it is still one.
    a.action(Undo)?;
    assert_eq!(a.now.session.tracks.len(), count);
    assert!(a.now.session.tracks[0].lane.mute);
    a.action(Redo)?;

    // Files that still wait know their project as well.
    a.offer(&file)?;
    a.tab_step(1)?;
    a.offer(&file)?;
    a.offer(&file)?;
    until(&mut a, |a| !a.exchange_pending())?;
    assert_eq!(a.now.session.tracks.len(), 2);
    a.tab_step(1)?;
    assert_eq!((a.key, a.now.session.tracks.len()), (first, count + 2));

    // An empty project that waits for files is not given to another one.
    a.new_session()?;
    let empty = a.key;
    a.take_files(vec![file.clone()], false)?;
    a.new_session()?;
    assert!(a.key != empty && a.tab_count() == 4);
    read_out(&a);
    a.exchange_tick()?;
    let there = a.project_of(empty).context("it is gone")?;
    assert_eq!(there.now.session.tracks.len(), 1);
    // Whatever was decoded to look at it rests again.
    assert!(!there.now.session.tracks[0].media.is_awake());
    Ok(())
}
#[test]
fn a_closed_project_takes_its_imports_along() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Long.wav");
    wav(&file, 44_100, 2, 60.)?;
    let mut a = Studio::new(None)?;
    a.exchange.patient = true;
    let first = a.key;
    let count = a.now.session.tracks.len();
    // An untouched demo would make room for the next project.
    a.action(Mute(0))?;
    a.new_session()?;
    assert_ne!(a.key, first);
    a.take_files(vec![file.clone()], false)?;
    a.offer(&file)?;
    a.tab_close(a.shelf.at)?;
    assert_eq!((a.key, a.tab_count()), (first, 1));
    until(&mut a, |a| !a.exchange_pending())?;
    assert!(a.status.contains("is closed"), "{}", a.status);
    assert_eq!(a.now.session.tracks.len(), count);
    // The same if it was read already, but not taken.
    a.new_session()?;
    a.take_files(vec![file.clone()], false)?;
    read_out(&a);
    a.tab_close(a.shelf.at)?;
    until(&mut a, |a| !a.exchange_pending())?;
    assert!(a.status.contains("is closed"), "{}", a.status);
    assert_eq!(a.now.session.tracks.len(), count);
    // The window closes over an import without a trace of it.
    a.action(Undo)?;
    a.take_files(vec![file], false)?;
    assert!(a.quit()? && !a.exchange_pending());
    Ok(())
}
#[test]
fn a_tempo_map_never_lands_out_of_sight_where_audio_follows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Song.mid");
    let mut s = Session {
        bpm: 91.into(),
        ..Session::default()
    };
    s.tracks
        .push(session::synth(91, vec![(0, 60, 90)], Voice::Saw, 0)?);
    interchange::write_midi(&s, "Song", &path, true, &mut Report::default())?;
    let mut a = Studio::new(None)?;
    a.now.session.elastic(0, 0, Edit::Fit(4.))?;
    let (first, count) = (a.key, a.now.session.tracks.len());
    a.exchange.settings.beat = Beat::File;
    a.exchange.patient = true;
    a.action(Mute(1))?;
    a.take_files(vec![path], false)?;
    a.new_session()?;
    read_out(&a);
    let e = a.exchange_tick().unwrap_err().to_string();
    assert!(e.contains("After Hours"), "{e}");
    let there = a.project_of(first).context("it is gone")?;
    assert_eq!(
        (there.now.session.bpm, there.now.session.tracks.len()),
        (120.into(), count)
    );
    Ok(())
}
#[test]
fn whole_projects_open_beside_unsaved_work() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let quiet = Progress::default();
    let mut a = Studio::new(None)?;
    let mut s = a.now.session.clone();
    s.fold_tracks(&[1, 2], "Low end")?;
    s.add_flag(96_000, "Verse")?;
    let (daw, folder, own) = (
        dir.path().join("One.dawproject"),
        dir.path().join("Two"),
        dir.path().join("Three-1700000000.tcs"),
    );
    interchange::write_dawproject(&s, "One", &daw, &quiet, &mut Report::default())?;
    interchange::write_folder(&s, "Two", &folder, &quiet)?;
    s.save(&own, false)?;
    a.action(Mute(0))?;
    let first = a.key;
    a.exchange.patient = true;
    for (path, title) in [(&daw, "One"), (&folder, "Two"), (&own, "Three")] {
        a.offer(path)?;
        until(&mut a, |a| !a.exchange_pending())?;
        assert_eq!(a.title, title);
        assert_eq!(
            (&a.now.session.folders, &a.now.session.cues),
            (&s.folders, &s.cues)
        );
        // Only a file of ours is a file to go on with.
        assert_eq!(
            (a.dirty(), a.file.is_some()),
            (title != "Three", title == "Three")
        );
    }
    assert_eq!(a.tab_count(), 4);
    // A file that is open is shown, not read again.
    a.tab_step(1)?;
    assert!(a.key == first && a.dirty());
    a.offer(&own)?;
    until(&mut a, |a| !a.exchange_pending())?;
    assert_eq!((a.title.as_str(), a.tab_count()), ("Three", 4));
    // From the file list, whose place is the project it was opened in.
    a.tab_step(1)?;
    a.exchange.patient = false;
    a.browse(dir.path().to_owned())?;
    a.refresh_tools(900.);
    let row = a
        .panel
        .tools
        .iter()
        .position(|t| t.label.contains("One.daw"));
    a.adjust(row.context("not listed")?, 1)?;
    assert_eq!((a.title.as_str(), a.tab_count()), ("One", 5));
    a.tab_show(0)?;
    assert!(a.key == first && a.panel.browser.is_none());
    // A file that is none leaves everything as it was.
    let bad = dir.path().join("Bad.dawproject");
    std::fs::write(&bad, b"PK\x03\x04")?;
    assert!(a.drop_file(&bad).is_err());
    assert_eq!((a.key, a.tab_count()), (first, 5));
    Ok(())
}
#[test]
fn the_page_and_its_results_work_in_every_layout() -> Result<()> {
    use layout::Kind as Layout;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Other.dawproject");
    let mut a = Studio::new(None)?;
    let s = a.now.session.clone();
    interchange::write_dawproject(&s, "x", &path, &Progress::default(), &mut Report::default())?;
    a.drop_file(&path)?;
    for (width, height) in SIZES {
        for kind in [Layout::Arrange, Layout::Mix, Layout::Edit] {
            a.layout_show(kind)?;
            key(&mut a, "Ctrl+Shift+F1")?;
            look(&mut a, (width, height));
            assert_eq!(a.sheet(), Some(controls::Sheet::Exchange));
            // All of it fits on one page, which the mixer makes room for.
            assert_eq!(a.panel.tools.len(), 16, "{kind:?} {width}");
            assert!(!a.layout.mixing());
            let seen = |k: usize| a.hits.iter().any(|h| h.action == Action::Tool(k));
            assert!((0..16).all(seen), "{kind:?} {width}");
            a.open_results()?;
            look(&mut a, (width, height));
            assert!(a.results().is_some() && a.panel.tools.len() == 4);
            key(&mut a, "F1")?;
            assert!(a.results().is_none() && a.sheet() == Some(controls::Sheet::Session));
        }
    }
    // Another project comes on show with its own page.
    a.open_results()?;
    a.new_session()?;
    assert!(a.results().is_none());
    Ok(())
}
#[test]
fn imported_tracks_show_in_the_inspector_and_the_mixer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let quiet = Progress::default();
    let (sound, midi, daw) = (
        dir.path().join("Voice.wav"),
        dir.path().join("Riff.mid"),
        dir.path().join("Set.dawproject"),
    );
    wav(&sound, 48_000, 1, 1.)?;
    let mut s = Session::default();
    s.tracks
        .push(session::synth(120, vec![(0, 60, 90)], Voice::Saw, 0)?);
    s.tracks[0].lane.name = "Riff".into();
    s.add_flag(48_000, "Here")?;
    interchange::write_midi(&s, "x", &midi, true, &mut Report::default())?;
    let mut a = Studio::new(None)?;
    let mut t = a.now.session.clone();
    t.fold_tracks(&[1, 2], "Low end")?;
    interchange::write_dawproject(&t, "Set", &daw, &quiet, &mut Report::default())?;
    let shown = |a: &mut Studio, name: &str| {
        see(a);
        let rows = &a.inspector.rows;
        assert!(
            rows.iter().any(|r| r.value == name),
            "{name} in the inspector"
        );
        let strips = &a.mixer.strips;
        assert!(strips.iter().any(|s| s.name == name), "{name} in the mixer");
    };
    a.drop_file(&sound)?;
    a.mixer_refresh();
    shown(&mut a, "Voice");
    a.drop_file(&midi)?;
    a.mixer_refresh();
    shown(&mut a, "Riff");
    // Its marker came along, and one step takes all of it back.
    assert_eq!(a.now.session.cues.len(), 1);
    a.action(Undo)?;
    assert!(a.now.session.cues.is_empty());
    a.drop_file(&daw)?;
    a.mixer_refresh();
    a.pick_tracks(vec![1]);
    shown(&mut a, "Low end");
    assert_eq!(a.mixer.strips.iter().filter(|s| s.depth == 1).count(), 2);
    Ok(())
}
/// As a file manager starts the program.
#[test]
fn files_named_at_the_start_come_whole_and_say_what_is_missing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (midi, daw) = (
        dir.path().join("Tune.mid"),
        dir.path().join("Set.dawproject"),
    );
    let mut s = Session {
        bpm: 91.into(),
        meter: 3,
        ..Session::default()
    };
    s.tracks
        .push(session::synth(91, vec![(0, 60, 90)], Voice::Saw, 0)?);
    s.tracks[0].lane.chain = rack(0);
    s.add_flag(48_000, "Here")?;
    interchange::write_midi(&s, "x", &midi, true, &mut Report::default())?;
    interchange::write_dawproject(
        &s,
        "Set",
        &daw,
        &Progress::default(),
        &mut Report::default(),
    )?;
    let a = Studio::new(Some(&midi))?;
    let now = &a.now.session;
    assert_eq!(
        (a.title.as_str(), now.bpm, now.meter),
        ("Tune", 91.into(), 3)
    );
    assert_eq!((now.tracks.len(), now.cues.len()), (1, 1));
    let a = Studio::new(Some(&daw))?;
    assert_eq!((a.title.as_str(), a.now.session.cues.len()), ("Set", 1));
    // It is not in a file of ours yet, and its report can be read.
    assert!(a.dirty() && a.file.is_none() && a.exchange.last.is_some());
    assert!(a.status.starts_with("Opened Set"), "{}", a.status);
    let bad = dir.path().join("Bad.mid");
    std::fs::write(&bad, b"MThd")?;
    assert!(Studio::new(Some(&bad)).is_err());
    Ok(())
}
#[test]
fn the_reading_of_channels_counts_for_every_import() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Bends.mid");
    let mut s = Session::default();
    let mut t = session::synth(120, vec![(0, 60, 90), (0, 64, 90)], Voice::Saw, 0)?;
    let mut q = t.sequence()?;
    let far = vec![(0, 0), (session::expression::LIFE, 700)];
    q.notes[0]
        .expression
        .draw(session::expression::Lane::Pitch, far);
    t = session::sequence_track("Bends".into(), q, Voice::Saw, 0, &[])?;
    s.tracks.push(t);
    interchange::write_midi(&s, "x", &path, true, &mut Report::default())?;
    let mut a = empty()?;
    a.drop_file(&path)?;
    assert_eq!(a.now.session.tracks.len(), 1);
    let q = a.now.session.tracks[0].sequence()?;
    assert!(!q.notes[0].expression.curves.is_empty());
    assert!(q.notes[1].expression.curves.is_empty());
    a.action(Undo)?;
    // "Never" on the MIDI page.
    a.midi.reading = 2;
    a.drop_file(&path)?;
    assert_eq!(a.now.session.tracks.len(), 2);
    Ok(())
}
