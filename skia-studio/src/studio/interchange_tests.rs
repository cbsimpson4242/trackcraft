// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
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
    let mut acid = vec![0u8; 24];
    acid[12..16].copy_from_slice(&beats.to_le_bytes());
    data.extend(b"acid");
    data.extend(24u32.to_le_bytes());
    data.extend(acid);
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
        bpm: 91,
        meter: 3,
        ..Session::default()
    };
    s.tracks
        .push(session::synth(91, vec![(0, 60, 90)], Voice::Saw, 0)?);
    s.timing(Marker {
        frame: 60_000,
        bpm: 150,
        meter: 4,
    })?;
    interchange::write_midi(&s, "Song", &path, true, &mut Report::default())?;
    let mut a = empty()?;
    a.drop_file(&path)?;
    assert_eq!((a.now.session.bpm, a.now.session.meter), (91, 3));
    assert_eq!(a.now.session.markers.len(), 1);
    a.action(Undo)?;
    assert_eq!((a.now.session.bpm, a.now.session.markers.len()), (120, 0));
    let mut a = Studio::new(None)?;
    let count = a.now.session.tracks.len();
    a.drop_file(&path)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.tracks.len()),
        (120, count + 1)
    );
    a.exchange.settings.beat = Beat::File;
    a.drop_file(&path)?;
    assert_eq!(
        (a.now.session.bpm, a.now.session.tracks.len()),
        (91, count + 2)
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
    s.bpm = 77;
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
    assert_eq!((a.title.as_str(), a.now.session.bpm), ("Mine", 77));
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
