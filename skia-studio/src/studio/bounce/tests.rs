// SPDX-License-Identifier: GPL-3.0-or-later
//! Bouncing and recording the master as they are used, without devices.
use super::*;
use crate::session::{
    create,
    notefx::{Chain, Device, Kind as Effect},
    sequence_track, Sequence,
};
use std::{fs, time::Duration};

#[path = "length_tests.rs"]
mod length_tests;

fn tone() -> Result<Track> {
    let mut t = create("Lead".into(), |w| {
        for i in 0..96_000 {
            let x = (i as f32 * 0.03).sin() * 0.4;
            w.write_sample(x)?;
            w.write_sample(-x)?;
        }
        Ok(())
    })?;
    t.lane.clips = [(0, 0), (30_000, 9_000), (60_000, 500)]
        .map(|(start, offset)| Clip {
            start,
            offset,
            len: 20_000,
            ..Clip::default()
        })
        .to_vec();
    t.lane.clips[1].level.gain = 0.5;
    Ok(t)
}
/// Notes with an echo, so that they only play live.
fn keys() -> Result<Track> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = [(0, 48), (480, 55), (960, 60)]
        .map(|(tick, key)| session::Note {
            tick,
            key,
            len: 400,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    seq.fx = Chain(vec![Device::new(Effect::Echo)]);
    sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])
}
struct Rig {
    a: Studio,
    dir: tempfile::TempDir,
}
impl std::ops::Deref for Rig {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.a
    }
}
impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Studio {
        &mut self.a
    }
}
impl Rig {
    fn new() -> Result<Self> {
        let s = Session {
            tracks: vec![tone()?, keys()?],
            master: 1.,
            ..Session::default()
        };
        let mut a = Studio::from_session(s, "Song".into());
        let dir = tempfile::tempdir()?;
        a.shelf.root = Some(dir.path().into());
        a.live.desk = Some(vec![]);
        a.looping = false;
        a.arrange_refresh();
        Ok(Self { a, dir })
    }
    /// Go on until every bounce and recording has ended.
    fn wait(&mut self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(60);
        while self.a.bounce.is_some() || self.a.master_ending() || self.a.wave_active() {
            assert!(Instant::now() < until, "{}", self.a.status);
            std::thread::sleep(Duration::from_millis(2));
            self.a.tick()?;
        }
        Ok(())
    }
    fn files(&self, folder: &str) -> Vec<PathBuf> {
        let all = fs::read_dir(self.dir.path().join(folder));
        // Scratch files go away by themselves.
        let scratch = |p: &PathBuf| p.to_string_lossy().contains("/.tape-");
        let all = all.into_iter().flatten().flatten().map(|f| f.path());
        let mut all: Vec<_> = all.filter(|p| !scratch(p)).collect();
        all.sort();
        all
    }
    fn bytes(&self) -> Result<Vec<u8>> {
        let path = self.dir.path().join("state.tcs");
        self.now.session.save(&path, true)?;
        Ok(fs::read(path)?)
    }
    /// Play so many frames, and what came out.
    fn play(&mut self, frames: usize) -> Result<Vec<f32>> {
        let mut heard = vec![];
        while heard.len() < frames {
            let out = self.a.live.desk.as_mut().and_then(|d| d.last_mut());
            heard.extend(out.context("no output")?.play(512, Instant::now()));
            self.a.tick()?;
        }
        Ok(heard)
    }
}
fn sound(s: &Session) -> Result<Vec<f32>> {
    crate::audio::tests::render(s)
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32) {
    for i in 0..a.len().max(b.len()) {
        let at = |x: &[f32]| x.get(i).copied().unwrap_or(0.);
        assert!(
            (at(a) - at(b)).abs() <= most,
            "{i}: {} and {}",
            at(a),
            at(b)
        );
    }
}

#[test]
fn undo_after_any_bounce_is_the_same_project_to_the_byte() -> Result<()> {
    let mut a = Rig::new()?;
    let (before, was) = (a.bytes()?, sound(&a.now.session)?);
    for (track, way) in [
        (0, Way::Tracks),
        (0, Way::Inside),
        (1, Way::Tracks),
        (1, Way::Inside),
    ] {
        (a.now.track, a.now.clip) = (track, 0);
        a.arrange.on = On::Tracks;
        a.bounce_go(way)?;
        assert!(a.busy());
        a.wait()?;
        assert_eq!(a.undo.len(), 1, "{}", a.status);
        assert_eq!(
            a.now.session.tracks.len(),
            2 + usize::from(way == Way::Tracks)
        );
        assert!(a.bytes()? != before);
        // Only a tail may go on behind the old end.
        near(&sound(&a.now.session)?[..was.len()], &was, 1e-5);
        a.action(Undo)?;
        assert!(a.bytes()? == before, "{track} {way:?}");
        a.action(Redo)?;
        near(&sound(&a.now.session)?[..was.len()], &was, 1e-5);
        a.action(Undo)?;
    }
    // The key for whole tracks does not ask the page.
    a.now.track = 1;
    a.bouncer_set(|s| s.source = Source::Keep);
    a.bounce_track()?;
    a.wait()?;
    let tracks = &a.now.session.tracks;
    assert!(tracks[1].lane.mute && tracks[2].sequence().is_err());
    assert_eq!((a.now.track, &*tracks[2].lane.name), (2, "Keys (audio)"));
    Ok(())
}
#[test]
fn the_source_is_what_was_selected_last() -> Result<()> {
    let mut a = Rig::new()?;
    let what = |a: &Rig| a.bounce_what().map(|w| w.0);
    assert_eq!(what(&a)?, What::Clips(vec![(0, 0)]));
    a.pick_clips(vec![(0, 0), (0, 2)]);
    assert_eq!(what(&a)?, What::Clips(vec![(0, 0), (0, 2)]));
    a.arrange.range = Some((5_000, 50_000));
    (a.arrange.on, a.arrange.lanes) = (On::Time, Some(vec![1]));
    let range = Some((5_000, 50_000));
    assert_eq!(what(&a)?, What::Spots(vec![Spot::Track(1)], range));
    a.pick_none();
    a.arrange.on = On::Tracks;
    assert_eq!(what(&a)?, What::Spots(vec![Spot::Track(0)], None));
    // A slot stays the source on the page.
    let c = a.now.session.tracks[1].lane.clips[0].clone();
    a.a.now.session.put_slot(1, 2, Some(c))?;
    a.action(Tab(Tab::Tools(9)))?;
    (a.now.track, a.live.slot) = (1, 2);
    assert_eq!(what(&a)?, What::Slots(vec![(1, 2)]));
    a.open_bounce()?;
    assert_eq!(what(&a)?, What::Slots(vec![(1, 2)]));
    a.refresh_tools(740.);
    assert_eq!(what(&a)?, What::Slots(vec![(1, 2)]));
    a.bounce_go(Way::Inside)?;
    a.wait()?;
    // Until a clip is chosen, also when a setting is clicked after that.
    use crate::studio::shell_tests::{click, look};
    look(&mut a, (1440, 900));
    click(&mut a, Clip(0, 0))?;
    look(&mut a, (1440, 900));
    assert!(a.arrange.focus);
    let keep = a.panel.tools.iter().position(|t| t.label == "Old clip");
    click(&mut a, Tool(keep.context("no such control")?))?;
    look(&mut a, (1440, 900));
    assert!(!a.arrange.focus);
    assert_eq!(what(&a)?, What::Clips(vec![(0, 0)]));
    let t = &a.now.session.tracks[1];
    assert!(t.takes_notes() && t.lane.slot(2).is_some_and(|c| c.audio));
    Ok(())
}
#[test]
fn a_cancelled_bounce_leaves_nothing() -> Result<()> {
    let mut a = Rig::new()?;
    let before = a.bytes()?;
    assert!(a.bounce_cancel().is_err());
    for way in [Way::Tracks, Way::Inside, Way::Files] {
        a.arrange.on = On::Tracks;
        a.bounce_go(way)?;
        a.bounce_cancel()?;
        a.wait()?;
        assert!(a.status.contains("Nothing changed"), "{}", a.status);
        assert!(a.undo.is_empty() && a.bytes()? == before);
        assert!(a.files("Bounces").is_empty() && a.files("Takes").is_empty());
    }
    // An edit meanwhile is worth more than the bounce.
    a.bounce_go(Way::Tracks)?;
    a.action(Mute(1))?;
    let why = a.wait().unwrap_err().to_string();
    assert!(why.contains("changed meanwhile"), "{why}");
    assert_eq!(a.now.session.tracks.len(), 2);
    Ok(())
}
#[test]
fn files_are_written_in_every_format_and_the_project_is_left_alone() -> Result<()> {
    let mut a = Rig::new()?;
    let id = a.now.id;
    a.open_bounce()?;
    a.refresh_tools(740.);
    let row = |a: &Rig, label: &str| {
        let i = a.panel.tools.iter().position(|t| t.label == label);
        i.unwrap_or_else(|| panic!("no {label}"))
    };
    a.pick_clips(vec![(0, 0), (0, 1)]);
    let mut last: Option<Vec<f32>> = None;
    for n in 1..=3 {
        a.bounce_go(Way::Files)?;
        a.wait()?;
        assert_eq!(a.files("Bounces").len(), n * 2, "{}", a.status);
        let ext = a.mastering_spec().format.extension();
        let path = a.dir.path().join(format!("Bounces/Song Lead 2.{ext}"));
        let mut file = session::decode::open(&path)?.context("not audio")?;
        let mut pcm = vec![];
        while file.read(&mut pcm)? > 0 {}
        if let Some(last) = &last {
            near(last, &pcm, 1. / 4_000_000.);
        }
        last = Some(pcm);
        // WAV, AIFF, AIFF-C, all of which hold the same.
        a.refresh_tools(740.);
        let k = row(&a, "Format");
        a.bounce_tool(k, if n == 1 { -4 } else { 1 })?;
    }
    assert_eq!((a.now.id, a.undo.len()), (id, 0));
    // A folder of one's own.
    let own = a.dir.path().join("own");
    assert!(a.bounce_folder_set(&own.display().to_string()).is_err());
    fs::create_dir(&own)?;
    a.bounce_folder_set(&own.display().to_string())?;
    a.bounce_go(Way::Files)?;
    a.wait()?;
    assert_eq!(a.files("own").len(), 2);
    a.bounce_folder_set("")?;
    assert!(a.bounce_folder()?.ends_with("Bounces"));
    Ok(())
}
#[test]
fn an_edit_that_needs_audio_offers_to_bounce_first_and_goes_on() -> Result<()> {
    let mut a = Rig::new()?;
    let before = a.bytes()?;
    a.now.track = 1;
    assert!(a.now.session.written(1).is_err());
    a.wave_normalize(false)?;
    assert!(a.desk.ask.is_some() && a.bounce.is_none());
    // No is an answer.
    a.ask_step(commands::Step::Last)?;
    a.ask_step(commands::Step::Accept)?;
    a.wait()?;
    assert!(a.desk.ask.is_none() && a.bytes()? == before);
    a.wave_normalize(false)?;
    a.ask_step(commands::Step::Accept)?;
    a.wait()?;
    let t = &a.now.session.tracks[1];
    assert!(t.takes_notes() && t.sound_at(a.now.clip), "{}", a.status);
    assert!(t.lane.clips[a.now.clip].level.gain != 1., "{}", a.status);
    assert!(a.status.contains("Clip gain set"), "{}", a.status);
    a.action(Undo)?;
    a.action(Undo)?;
    assert!(a.bytes()? == before);
    // Into a slot of a track with audio, a clip goes with its notes.
    let c = a.now.session.tracks[1].lane.clips[0].clone();
    a.a.now.session.put_slot(1, 0, Some(c))?;
    let source = a.now.session.phrased()?.tracks[1].clone();
    a.action(Tab(Tab::Tools(9)))?;
    (a.now.track, a.live.slot) = (1, 0);
    a.grid_command(launch::Key::Copy)?;
    (a.now.track, a.live.slot) = (0, 1);
    a.grid_command(launch::Key::Paste)?;
    a.wait()?;
    let s = &a.now.session;
    let t = &s.tracks[0];
    assert!(t.lane.slot(1).is_some_and(|c| t.keys(c)), "{}", a.status);
    assert!(s.tracks[1].lane == source.lane);
    Ok(())
}
#[test]
fn selected_clips_of_any_kind_are_joined() -> Result<()> {
    let mut a = Rig::new()?;
    let was = sound(&a.now.session)?;
    let c = a.now.session.tracks[1].lane.clips[0].clone();
    let (one, two) = (c.slice(0, 20_000), c.slice(20_000, c.end()));
    a.a.now.session.tracks[1].lane.clips = one.into_iter().chain(two).collect();
    a.pick_clips(vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
    a.consolidate()?;
    a.wait()?;
    let clips = |a: &Rig, i: usize| a.now.session.tracks[i].lane.clips.len();
    assert_eq!((clips(&a, 0), clips(&a, 1)), (2, 1), "{}", a.status);
    assert!(a.now.session.tracks[1].sequence().is_ok());
    assert_eq!(a.undo.len(), 1);
    near(&sound(&a.now.session)?[..100_000], &was[..100_000], 1e-5);
    Ok(())
}
#[test]
fn a_recording_of_the_master_becomes_a_track() -> Result<()> {
    let mut a = Rig::new()?;
    // A file for each run of the transport.
    a.master_holds(-1)?;
    assert!(a.master_add().is_err());
    a.master_toggle()?;
    assert!(!a.master_rolling());
    a.cursor = 4_800;
    a.start_playing()?;
    assert!(a.master_rolling());
    assert_eq!((a.files("Bounces").len(), a.files("Takes").len()), (1, 1));
    let heard = a.play(40_000)?;
    a.pause()?;
    a.wait()?;
    assert!(a.status.starts_with("Recorded 0:00.8"), "{}", a.status);
    // One file, and no note is left behind.
    let files = a.files("Bounces");
    assert_eq!((files.len(), a.files("Takes").len()), (1, 0));
    assert!(files[0].ends_with("Song master 1.wav"));
    let before = a.bytes()?;
    a.master_add()?;
    let l = &a.now.session.tracks[2].lane;
    assert_eq!(
        (&*l.name, l.mute, l.clips[0].start),
        ("Song master 1", true, 4_800)
    );
    assert!(a.master_add().is_err());
    let mut one = a.now.session.clone();
    one.tracks.drain(..2);
    let l = &mut one.tracks[0].lane;
    (l.mute, l.volume, l.pan) = (false, 1., 0.);
    let left: Vec<f32> = sound(&one)?.into_iter().step_by(2).skip(4_800).collect();
    near(&left[..39_000], &heard[..39_000], 1e-4);
    a.action(Undo)?;
    assert!(a.bytes()? == before);
    // Turned on and off on the way.
    a.master_toggle()?;
    a.cursor = 0;
    a.start_playing()?;
    a.play(5_000)?;
    assert!(!a.master_rolling());
    a.master_toggle()?;
    a.play(20_000)?;
    a.master_toggle()?;
    assert!(a.play.is_some() && !a.master_rolling());
    a.wait()?;
    assert_eq!(a.files("Bounces").len(), 2, "{}", a.status);
    a.pause()?;
    // Closing the window waits for the file.
    a.master_toggle()?;
    a.start_playing()?;
    a.play(5_000)?;
    a.saved = a.now.id;
    assert!(!a.quit()?);
    a.wait()?;
    a.tick()?;
    assert!(a.finished() && a.files("Bounces").len() == 3);
    Ok(())
}
#[test]
fn what_a_crash_leaves_of_a_recording_comes_back_as_a_track() -> Result<()> {
    let mut a = Rig::new()?;
    a.master_toggle()?;
    a.cursor = 2_000;
    a.start_playing()?;
    let heard = a.play(60_000)?;
    // The writer comes after the sound.
    let file = a.files("Bounces").remove(0);
    crate::audio::tests::wait("the file does not grow", || {
        crate::audio::tests::frames_in(&file) > 30_000
    });
    a.tick()?;
    // The files as they are now, and a program that is gone.
    let mut b = Rig::new()?;
    for f in ["Bounces", "Takes"] {
        fs::create_dir_all(b.dir.path().join(f))?;
    }
    let raw = a.files("Bounces").remove(0);
    let copy = b
        .dir
        .path()
        .join("Bounces")
        .join(raw.file_name().context("name")?);
    fs::copy(&raw, &copy)?;
    let note = a.files("Takes").remove(0);
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&note)?)?;
    j["pid"] = 0.into();
    j["lanes"][0]["file"] = copy.display().to_string().into();
    fs::write(b.dir.path().join("Takes/Take-old.journal"), j.to_string())?;
    b.takes_left();
    assert_eq!(b.tape.left.len(), 1);
    b.takes_recover()?;
    let l = &b.now.session.tracks[2].lane;
    assert_eq!((&*l.name, l.clips[0].start), ("Song master", 2_000));
    let mut one = b.now.session.clone();
    one.tracks.drain(..2);
    let l = &mut one.tracks[0].lane;
    (l.volume, l.pan) = (1., 0.);
    let left: Vec<f32> = sound(&one)?.into_iter().step_by(2).skip(2_000).collect();
    assert!(left.len() > 30_000, "{}", left.len());
    near(&left[..30_000], &heard[..30_000], 1e-4);
    a.pause()?;
    a.wait()
}
#[test]
fn the_page_keeps_its_settings_and_explains_itself() -> Result<()> {
    let mut a = Rig::new()?;
    a.open_bounce()?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Bounce));
    let value = |a: &mut Rig, k: usize| {
        a.refresh_tools(740.);
        a.panel.tools[k].value.clone()
    };
    assert_eq!(a.panel.tools.len(), 25);
    assert_eq!(value(&mut a, 5), "Before fader");
    a.bounce_tool(5, 1)?;
    assert_eq!(value(&mut a, 5), "After fader");
    a.bounce_tool(5, 1)?;
    assert_eq!(value(&mut a, 5), "Before devices");
    assert_eq!(value(&mut a, 6), "Until silent");
    for want in ["None", "1 bar", "2 bars"] {
        a.bounce_tool(6, 1)?;
        assert_eq!(value(&mut a, 6), want);
    }
    a.bounce_tool(6, -9)?;
    assert_eq!(value(&mut a, 6), "Until silent");
    a.bounce_tool(9, 1)?;
    assert_eq!(value(&mut a, 9), "Plays on");
    // They are kept with those of the program.
    let text = serde_json::to_string(&a.shelf.settings.bounce)?;
    let back: Settings = serde_json::from_str(&text)?;
    assert!(back == a.shelf.settings.bounce && back != Settings::default());
    assert_eq!(serde_json::from_str::<Settings>("{}")?, Settings::default());
    a.bounce_tool(8, 1)?;
    assert_eq!(a.sheet(), Some(controls::Sheet::Clip));
    Ok(())
}
#[path = "master_tests.rs"]
mod master;
/// One of two clips of notes becomes audio, and the notes stay for the other.
#[test]
fn a_selected_clip_is_bounced_beside_the_others() -> Result<()> {
    let mut a = Rig::new()?;
    a.now.track = 1;
    a.now.session.duplicate_clips_along(&[(1, 0)], false)?;
    a.arrange_refresh();
    let (before, was) = (a.bytes()?, sound(&a.now.session)?);
    let find = |a: &Rig, label: &str| {
        let tools = a.a.bounce_tools();
        tools.iter().position(|t| t.label == label).unwrap()
    };
    let count = a.undo.len();
    for (point, keep) in [(Point::Raw, false), (Point::Devices, true)] {
        while a.bouncer().point != point {
            let k = find(&a, "Tap point");
            a.bounce_tool(k, 1)?;
        }
        while a.bouncer().keep != keep {
            let k = find(&a, "Old clip");
            a.bounce_tool(k, 1)?;
        }
        a.now.clip = 1;
        a.pick_clips(vec![(1, 1)]);
        a.bounce_go(Way::Inside)?;
        a.wait()?;
        assert!(a.status.starts_with("Bounced in place"), "{}", a.status);
        assert_eq!(a.undo.len(), count + 1);
        let t = &a.now.session.tracks[1];
        let kinds: Vec<_> = t.lane.clips.iter().map(|c| (c.audio, c.past, c.off)).collect();
        let past = point == Point::Devices;
        let mut want = vec![(false, false, false), (true, past, false)];
        if keep {
            want.push((false, false, true));
        }
        assert_eq!(kinds, want);
        assert!(t.takes_notes() && !t.lane.rest.instrument);
        // The new one is chosen, so that an edit can go on with it.
        assert_eq!(a.now.clip, 1);
        // What rings on behind the last clip is in the new one.
        let now = sound(&a.now.session)?;
        near(&now[..was.len()], &was, 2e-5);
        a.action(Action::Undo)?;
        assert!(a.bytes()? == before);
    }
    Ok(())
}
/// An edit of audio on a clip of notes bounces that clip and no other.
#[test]
fn an_edit_that_wants_audio_bounces_one_clip_first() -> Result<()> {
    let mut a = Rig::new()?;
    a.now.track = 1;
    a.now.session.duplicate_clips_along(&[(1, 0)], false)?;
    a.arrange_refresh();
    a.now.clip = 1;
    a.pick_clips(vec![(1, 1)]);
    a.wave_normalize(false)?;
    assert!(a.desk.ask.is_some(), "{}", a.status);
    a.desk.ask = None;
    a.bounce_answer(0)?;
    a.wait()?;
    let t = &a.now.session.tracks[1];
    let kinds: Vec<_> = t.lane.clips.iter().map(|c| c.audio).collect();
    assert_eq!(kinds, [false, true], "{}", a.status);
    assert!(t.lane.clips[1].level.gain != 1., "{}", a.status);
    // Now that it is audio nobody asks again.
    a.wave_normalize(false)?;
    assert!(a.desk.ask.is_none());
    a.wait()
}
