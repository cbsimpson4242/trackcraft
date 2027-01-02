// SPDX-License-Identifier: GPL-3.0-or-later
//! The launcher as it is used: keys, pointer, takes and overdubs against a
//! simulated device whose time the tests set themselves.
use super::launch::{Key, Knob, Now, Part};
use super::*;
use crate::session::{Beat, LiveMidi, MidiInput};
use audio::simulated::{Mouth, Output};
use session::{
    launcher::{After, Mode, Quantum},
    Instrument, Track,
};
use std::time::Duration;

/// Seconds of audio at 48 kHz, one frame at a time.
fn track(name: &str, frames: u64, x: impl Fn(u64) -> f32) -> Result<Track> {
    let mut t = session::create(name.into(), |w| {
        for n in 0..frames {
            w.write_sample(x(n))?;
            w.write_sample(x(n))?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
fn mark(n: u64) -> f32 {
    ((n % 60_000) + 1) as f32 / 131_072.
}
/// Two bars at 120 BPM: marked audio, silence, and a note track. Slot 1 of the
/// first track holds one bar.
fn studio() -> Result<Studio> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks.push(track("Marks", 192_000, mark)?);
    s.tracks.push(track("Voice", 192_000, |_| 0.)?);
    let mut keys = session::Sequence::new(120, 2);
    keys.instrument = Instrument::Synth;
    let mut keys = session::sequence_track("Keys".into(), keys, Voice::Saw, 0, &[])?;
    keys.lane.volume = 1.;
    s.tracks.push(keys);
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.slots = Some(vec![None; 16]);
        if i == 0 {
            t.lane.clips[0].silent = true;
            let clip = session::Clip {
                len: 96_000,
                ..Default::default()
            };
            t.lane.slots.as_mut().unwrap()[0] = Some(clip);
        }
    }
    s.set_launch_quantum(Quantum::Bar);
    let mut app = Studio::from_session(s, "Test".into());
    app.tab = Tab::Tools(9);
    app.looping = false;
    app.grid_tidy();
    Ok(app)
}
/// Plays the project through a device that exists only here.
struct Rig {
    app: Studio,
    out: Output,
    began: Instant,
    played: u64,
    heard: Vec<f32>,
    mic: Option<(Mouth, u64)>,
    _takes: tempfile::TempDir,
}
impl Rig {
    fn new(mut app: Studio) -> Result<Self> {
        let takes = tempfile::tempdir()?;
        app.shelf.root = Some(takes.path().into());
        app.tape.room = Some((RATE, 2, vec![]));
        let s = &app.now.session;
        let (p, out) = Playback::simulated(s, app.cursor, app.looping, RATE)?;
        app.live.base = Some(s.clone());
        app.play = Some(p);
        let began = Instant::now();
        app.live.moment = Some(began);
        out.settle();
        Ok(Self {
            app,
            out,
            began,
            played: 0,
            heard: vec![],
            mic: None,
            _takes: takes,
        })
    }
    fn time(&self, frame: u64) -> Instant {
        self.began + Duration::from_nanos(frame * 1_000_000_000 / RATE as u64)
    }
    /// Callbacks up to a frame, with a refresh of the editor after each.
    fn run(&mut self, to: u64) -> Result<()> {
        const BLOCK: u64 = 512;
        while self.played < to && self.app.play.is_some() {
            let at = self.time(self.played);
            if let Some((mic, from)) = &mut self.mic {
                // The input delivers what was played during the last block.
                let first = self.played.saturating_sub(BLOCK).max(*from);
                let data: Vec<f32> = (first..self.played).flat_map(|n| [sung(n); 2]).collect();
                mic.hear(&data, 2, 0, at);
                let until = Instant::now() + Duration::from_secs(20);
                while self.app.tape_waits() > 0 {
                    assert!(Instant::now() < until, "the take writer never caught up");
                    std::thread::yield_now();
                }
            }
            self.heard.extend(self.out.play(BLOCK as usize, at));
            self.played += BLOCK;
            self.app.live.moment = Some(at);
            self.app.tick()?;
        }
        Ok(())
    }
    /// Record into an empty slot, from an input that opens now.
    fn sing(&mut self, i: usize, j: usize, from: u64) -> Result<()> {
        self.app.take_begin(i, j)?;
        let room = self.app.tape.room.as_mut().unwrap();
        self.mic = Some((room.2.pop().unwrap(), from));
        Ok(())
    }
    /// Refresh until background work is done, without letting time pass.
    fn finish(&mut self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.app.live.take.is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
            self.app.tick()?;
        }
        Ok(())
    }
    fn key(&mut self, k: Key) -> Result<()> {
        self.app.grid_key(k, false)?;
        self.out.settle();
        Ok(())
    }
    fn at(&self, frame: u64) -> f32 {
        self.heard[frame as usize]
    }
    fn state(&self, i: usize, j: usize) -> Now {
        self.app.live.state(i, j)
    }
}
/// A project with every state of the grid in view: a playing, a stopping and a
/// queued clip, a take in progress, names, colours and an armed track.
pub fn stage() -> Result<(Studio, Box<dyn std::any::Any>)> {
    let mut app = studio()?;
    let demo = Studio::new(None)?.now.session.tracks;
    let s = &mut app.now.session;
    let count = s.tracks.len();
    for t in demo {
        let i = s.tracks.len();
        s.tracks.push(t);
        s.tracks[i].lane.slots = None;
        for j in 0..5 {
            s.set_slot(i, (i + 2 * j) % 11, Some(j % 3))?;
        }
    }
    for name in ["Intro", "Verse", "", "Chorus"] {
        let j = name.len() % 5;
        s.scenes_mut()[j].name = name.into();
        s.scenes_mut()[j].color = (j * 2) as u32;
    }
    s.edit_slot(0, 0, |c| {
        c.set_cue(|c| {
            c.name = "Marked".into();
            c.color = 7;
            c.loop_start = 24_000;
            c.loop_len = 48_000;
        })
    })?;
    app.grid_tidy();
    app.arm(2)?;
    let mut rig = Rig::new(app)?;
    rig.app
        .set_midi_input(MidiInput::start(std::io::empty())?);
    rig.app.action(Grid(Part::Cell(0, 0)))?;
    rig.app
        .action(Grid(Part::Play(count + 1, (count + 1) % 11)))?;
    rig.app.action(Grid(Part::Play(count, count % 11)))?;
    rig.app.action(Grid(Part::Cell(2, 3)))?;
    rig.run(150_016)?;
    rig.app.action(Grid(Part::Stop(count + 1)))?;
    rig.app
        .action(Grid(Part::Play(count + 2, (count + 2) % 11)))?;
    rig.app.grid_secondary(Part::Cell(0, 0))?;
    rig.run(152_064)?;
    let Rig { app, out, .. } = rig;
    Ok((app, Box::new(out)))
}
/// What a singer sings at each frame of the performance.
fn sung(n: u64) -> f32 {
    ((n * 7) % 50_000 + 1) as f32 / 131_072.
}
fn filled(app: &Studio, i: usize) -> Vec<usize> {
    let s = &app.now.session;
    let held = |j: &usize| s.tracks[i].lane.slot(*j).is_some();
    (0..s.scene_count()).filter(held).collect()
}

#[test]
fn slots_are_independent_of_the_arrangement() -> Result<()> {
    let mut app = Studio::new(None)?;
    // As they are after a first edit, which gives them notes of their own.
    let before = app.now.session.phrased()?.tracks[0].lane.clips.clone();
    app.pin(0, 0)?;
    app.knob(Knob::Length, -1, false)?;
    let lane = &app.now.session.tracks[0].lane;
    assert_eq!(lane.clips, before);
    assert_eq!(lane.slot(0).unwrap().len, before[0].len - 6_000);
    app.live.events.push(audio::Launch {
        slot: Some(0),
        ..Default::default()
    });
    let len = lane.slot(0).unwrap().len;
    app.finish_launch(len + 12, false)?;
    assert_eq!(app.now.session.tracks[0].lane.clips[1].len, 12);
    app.action(Undo)?;
    assert_eq!(app.now.session.tracks[0].lane.clips, before);
    Ok(())
}

#[test]
fn a_performance_runs_past_the_end_and_prints_as_one_undo_step() -> Result<()> {
    let mut app = studio()?;
    app.action(Grid(Part::Chip(app.grid_chips().len() - 1)))?;
    app.grid_key(Key::Escape, false)?;
    assert!(app.live.capture);
    let undo = app.undo.len();
    let before = app.now.session.clone();
    let mut rig = Rig::new(app)?;
    rig.key(Key::Enter(false))?;
    assert!(rig.app.performing());
    rig.run(1_024)?;
    assert_eq!(rig.state(0, 0), Now::Queued);
    // Two bars of arrangement, and the clip goes on for ten.
    rig.run(960_000)?;
    assert_eq!(rig.state(0, 0), Now::Playing);
    assert_eq!(rig.app.cursor, rig.played);
    for n in (96_200..960_000).step_by(997) {
        assert_eq!(rig.at(n), mark((n - 96_000) % 96_000), "frame {n}");
    }
    let end = rig.played;
    rig.app.action(Play)?;
    let app = &mut rig.app;
    assert!(!app.performing() && app.play.is_none());
    assert_eq!(app.now.session.end(), end);
    assert_eq!(app.undo.len(), undo + 1);
    assert_eq!(app.now.session.tracks[1].lane, before.tracks[1].lane);
    app.action(Undo)?;
    assert_eq!(app.now.session.end(), before.end());
    assert_eq!(app.now.session.tracks[0].lane, before.tracks[0].lane);
    Ok(())
}

/// A track of notes plays a slot of audio to the frame, and printing keeps it.
#[test]
fn a_track_of_notes_plays_and_prints_a_slot_of_audio() -> Result<()> {
    let mut app = studio()?;
    let from = app.now.session.tracks[0].clone();
    let clip = from.lane.slot(0).cloned().unwrap();
    // Its own notes are far shorter than the audio.
    app.now.session.paste_slot(&from, &clip, 2, 0)?;
    app.now.session.tracks[0].lane.slots.as_mut().unwrap()[0] = None;
    app.live.capture = true;
    app.now.track = 2;
    let mut rig = Rig::new(app)?;
    rig.key(Key::Enter(false))?;
    rig.run(960_000)?;
    assert_eq!(rig.state(2, 0), Now::Playing);
    for n in (96_200..960_000).step_by(997) {
        assert_eq!(rig.at(n), mark((n - 96_000) % 96_000), "frame {n}");
    }
    let end = rig.played;
    rig.app.action(Play)?;
    let s = &rig.app.now.session;
    assert_eq!(s.end(), end);
    let l = &s.tracks[2].lane;
    let sounds = l.clips.iter().filter(|c| c.audio && c.heard());
    assert_eq!(sounds.map(|c| c.len).sum::<u64>(), end - 96_000);
    let heard = crate::audio::tests::render(s)?;
    for n in (96_200..950_000).step_by(997) {
        assert_eq!(heard[n * 2], rig.at(n as u64), "frame {n} of the print");
    }
    Ok(())
}

#[test]
fn a_loop_stays_on_below_a_performance() -> Result<()> {
    let mut app = studio()?;
    app.looping = true;
    app.live.capture = true;
    let mut rig = Rig::new(app)?;
    rig.key(Key::Enter(false))?;
    rig.run(500_000)?;
    assert!(rig.app.looping && rig.app.play.is_some());
    assert_eq!(rig.app.cursor, rig.played % 192_000);
    assert_eq!(rig.at(400_000), mark(400_000 - 384_000));
    rig.app.action(Play)?;
    // Every lap is written out.
    assert_eq!(rig.app.now.session.end(), rig.played);
    let voice = &rig.app.now.session.tracks[1].lane.clips;
    assert_eq!(voice.len(), 3);
    Ok(())
}

#[test]
fn a_short_loop_mode_and_gate_follow_the_keys() -> Result<()> {
    let mut rig = Rig::new(studio()?)?;
    let set = |s: &mut Session, mode| {
        s.edit_slot(0, 0, |c| {
            c.set_cue(|c| {
                c.mode = mode;
                c.quantum = Some(Quantum::Off);
            })
        })
    };
    rig.app.grid_change("Gate", |s| set(s, Mode::Gate))?;
    rig.key(Key::Enter(false))?;
    rig.run(20_480)?;
    assert_eq!(rig.state(0, 0), Now::Playing);
    // Another key repeats nothing. Letting go stops.
    rig.app.grid_key(Key::Enter(false), true)?;
    rig.app.grid_key_up()?;
    rig.app.grid_key_up()?;
    rig.run(40_960)?;
    assert_eq!(rig.state(0, 0), Now::Idle);
    assert!(rig.app.live.owns(0));
    rig.app.grid_change("Toggle", |s| set(s, Mode::Toggle))?;
    rig.key(Key::Enter(false))?;
    rig.run(61_440)?;
    assert_eq!(rig.state(0, 0), Now::Playing);
    rig.key(Key::Enter(false))?;
    rig.run(81_920)?;
    assert_eq!(rig.state(0, 0), Now::Idle);
    // Back to the arrangement on the bar.
    rig.key(Key::Back(false))?;
    rig.run(100_000)?;
    assert!(!rig.app.live.owns(0));
    Ok(())
}

#[test]
fn stop_keys_are_quantized_and_show_what_is_about_to_happen() -> Result<()> {
    let mut app = studio()?;
    app.now.session.put_slot(1, 3, Some(Default::default()))?;
    app.now.session.tracks[1].lane.slots.as_mut().unwrap()[3] =
        Some(app.now.session.tracks[1].lane.clips[0].clone());
    let mut rig = Rig::new(app)?;
    assert!(rig.key(Key::Stop(false)).is_err());
    rig.app.action(Grid(Part::Play(0, 0)))?;
    rig.app.action(Grid(Part::Play(1, 3)))?;
    rig.run(100_352)?;
    assert_eq!(
        (rig.state(0, 0), rig.state(1, 3)),
        (Now::Playing, Now::Playing)
    );
    rig.app.action(Grid(Part::Stop(0)))?;
    rig.run(102_400)?;
    assert_eq!(
        (rig.state(0, 0), rig.state(1, 3)),
        (Now::Stopping, Now::Playing)
    );
    rig.key(Key::Stop(true))?;
    rig.run(192_000 + 4_096)?;
    assert_eq!((rig.state(0, 0), rig.state(1, 3)), (Now::Idle, Now::Idle));
    assert_eq!(rig.at(191_999), mark(95_999));
    assert_eq!(rig.at(192_000 + 200), 0.);
    // The transport stays for the next launch.
    rig.run(400_000)?;
    assert!(rig.app.play.is_some());
    Ok(())
}

/// The keys of the grid work on the selected track, so it has to be in view
/// whenever it was chosen somewhere else.
#[test]
fn the_grid_shows_a_track_that_was_chosen_elsewhere() -> Result<()> {
    let mut app = studio()?;
    let plain = app.now.session.tracks[1].clone();
    app.now.session.tracks.resize(60, plain);
    app.tab = Tab::Tools(0);
    app.now.track = 40;
    app.refresh_tools(260.);
    app.tab = Tab::Tools(9);
    app.refresh_tools(260.);
    let rows = app.grid_layout().rows;
    let seen = |a: &Studio| (a.live.top..a.live.top + rows).contains(&a.now.track);
    assert!(seen(&app), "{} at {}", app.now.track, app.live.top);
    // Somebody looks at the first tracks, and nothing is taken away from them.
    app.grid_wheel(Part::Area, 0., 1000.)?;
    app.refresh_tools(260.);
    assert_eq!(app.live.top, 0);
    app.now.track = 30;
    app.refresh_tools(260.);
    assert!(seen(&app), "{} at {}", app.now.track, app.live.top);
    Ok(())
}
/// A right click on the chosen slot clears it, and nobody is told otherwise.
#[test]
fn the_hint_of_a_slot_says_what_a_right_click_does() -> Result<()> {
    use crate::paint::audit;
    let mut app = studio()?;
    let hint = |a: &mut Studio| -> String {
        a.hover = Some(Grid(Part::Cell(0, 0)));
        audit::begin();
        super::shell_tests::see(a);
        let all = audit::end().into_iter().map(|t| t.0);
        all.filter(|t| t.contains("right-click")).collect()
    };
    app.grid_focus(1, 0);
    assert!(hint(&mut app).contains("right-click for settings"));
    app.grid_secondary(Part::Cell(0, 0))?;
    assert_eq!(filled(&app, 0), [0]);
    let says = hint(&mut app);
    assert!(says.contains("right-click to clear"), "{says}");
    app.grid_secondary(Part::Cell(0, 0))?;
    assert!(filled(&app, 0).is_empty());
    Ok(())
}
#[test]
fn focus_moves_over_the_whole_project_and_stays_in_view() -> Result<()> {
    let mut app = studio()?;
    let plain = app.now.session.tracks[1].clone();
    while app.now.session.tracks.len() < session::MAX_TRACKS {
        app.now.session.tracks.push(plain.clone());
    }
    for _ in 16..70 {
        let count = app.now.session.scene_count();
        app.now.session.insert_scene(count)?;
    }
    app.grid_tidy();
    let last = session::MAX_TRACKS - 1;
    let l = launch::Layout::default();
    let seen = |a: &Studio| {
        let (i, j) = (a.now.track, a.live.slot);
        (a.live.left..a.live.left + l.cols).contains(&j)
            && (a.live.head || (a.live.top..a.live.top + l.rows).contains(&i))
    };
    let mut go = |k: Key, n: usize, want: (usize, usize)| -> Result<()> {
        for _ in 0..n {
            app.grid_key(k, true)?;
            assert!(seen(&app), "{k:?} at {:?}", (app.now.track, app.live.slot));
        }
        assert_eq!((app.now.track, app.live.slot), want, "{k:?}");
        Ok(())
    };
    go(Key::Move(1, 0), 80, (0, 69))?;
    go(Key::Move(0, 1), last + 45, (last, 69))?;
    go(Key::Page(0, -1), 3, (last - 3 * l.rows, 69))?;
    go(Key::Page(-1, 0), 2, (last - 3 * l.rows, 69 - 2 * l.cols))?;
    go(Key::Page(0, -1), last / l.rows + 1, (0, 69 - 2 * l.cols))?;
    go(Key::Page(-1, 0), 100, (0, 0))?;
    app.grid_key(Key::Edge(true), false)?;
    assert_eq!(app.live.slot, 69);
    // Above the first track lie the scenes, and one more step changes nothing.
    for _ in 0..2 {
        app.grid_key(Key::Move(0, -1), false)?;
        assert!(app.live.head);
    }
    app.grid_key(Key::Move(0, 1), false)?;
    assert!(!app.live.head && app.now.track == 0);
    // Tab walks the settings and comes back to the grid.
    let count = app.grid_chips().len();
    for k in 0..count {
        app.grid_key(Key::Tab(1), false)?;
        assert_eq!(app.live.chip, Some(k));
    }
    app.grid_key(Key::Tab(1), false)?;
    assert_eq!(app.live.chip, None);
    app.grid_key(Key::Tab(-1), false)?;
    assert_eq!(app.live.chip, Some(count - 1));
    app.grid_key(Key::Escape, false)?;
    assert_eq!(app.live.chip, None);
    // The wheel scrolls both ways and never past the end.
    app.grid_wheel(Part::Area, 0., -40.)?;
    assert_eq!(app.live.top, 40);
    app.grid_wheel(Part::Area, 0., -(last as f32) - 1000.)?;
    assert_eq!(app.live.top, last + 1 - l.rows);
    app.grid_wheel(Part::Across, 0., 1000.)?;
    assert_eq!(app.live.left, 0);
    app.grid_wheel(Part::Scene(3), 0., -1000.)?;
    assert_eq!(app.live.left, 70 - l.cols);
    Ok(())
}

#[test]
fn slots_and_scenes_are_copied_cut_pasted_and_moved_by_keys() -> Result<()> {
    let mut app = studio()?;
    let steps = |a: &Studio| a.undo.len();
    let first = app.now.session.tracks[0].lane.slot(0).cloned();
    assert!(app.grid_key(Key::Paste, false).is_err());
    app.grid_key(Key::Copy, false)?;
    app.live.slot = 5;
    app.grid_key(Key::Paste, false)?;
    assert_eq!(filled(&app, 0), [0, 5]);
    assert_eq!(app.now.session.tracks[0].lane.slot(5), first.as_ref());
    // Duplicate takes the next free slot, and Alt+arrows carry it along.
    app.live.slot = 0;
    app.grid_key(Key::Duplicate, false)?;
    assert_eq!((filled(&app, 0), app.live.slot), (vec![0, 1, 5], 1));
    app.grid_key(Key::Carry(1, 0), false)?;
    assert_eq!((filled(&app, 0), app.live.slot), (vec![0, 2, 5], 2));
    assert_eq!(steps(&app), 3);
    app.grid_key(Key::Carry(0, 1), false)?;
    assert_eq!((filled(&app, 0), filled(&app, 1)), (vec![0, 5], vec![2]));
    // The audio came along, behind what the track had.
    let c = app.now.session.tracks[1].lane.slot(2).unwrap();
    assert_eq!((c.offset, c.len), (192_000, 96_000));
    // On a track with notes it stays audio, and it comes back as it was.
    app.grid_key(Key::Carry(0, 1), false)?;
    let t = &app.now.session.tracks[2];
    assert!(t.takes_notes() && t.lane.slot(2).is_some_and(|c| c.audio));
    app.grid_key(Key::Carry(0, -1), false)?;
    assert!(app.now.session.tracks[1].lane.slot(2).is_some_and(|c| !c.audio));
    app.grid_key(Key::Carry(0, -1), false)?;
    app.live.slot = 5;
    app.grid_key(Key::Cut, false)?;
    assert_eq!(filled(&app, 0), [0, 2]);
    app.grid_key(Key::Paste, false)?;
    app.grid_key(Key::Delete, false)?;
    assert!(app.grid_key(Key::Delete, false).is_err());

    // The same keys work on the whole scene from the row above.
    app.live.slot = 2;
    app.now.track = 0;
    app.grid_key(Key::Move(0, -1), false)?;
    app.grid_rename(None, 2, " Drop ")?;
    app.grid_key(Key::Color(1), false)?;
    app.grid_key(Key::Duplicate, false)?;
    let s = &app.now.session;
    assert_eq!((s.scene_count(), s.scene(3).name.as_str()), (17, "Drop"));
    assert_eq!(filled(&app, 0), [0, 2, 3]);
    app.grid_key(Key::Copy, false)?;
    app.grid_key(Key::Delete, false)?;
    app.live.slot = 0;
    app.grid_key(Key::Paste, false)?;
    let s = &app.now.session;
    assert_eq!((s.scene_count(), app.live.slot), (17, 1));
    assert_eq!((s.scene(1).name.as_str(), s.scene(1).color), ("Drop", 1));
    assert_eq!(filled(&app, 0), [0, 1, 3]);
    app.grid_key(Key::Carry(1, 0), false)?;
    assert_eq!((filled(&app, 0), app.live.slot), (vec![0, 2, 3], 2));
    app.grid_key(Key::Insert(false), false)?;
    assert_eq!(filled(&app, 0), [0, 3, 4]);
    app.grid_key(Key::Insert(true), false)?;
    assert_eq!((app.now.session.scene_count(), app.live.slot), (19, 18));
    // Everything was undoable, one step at a time.
    for _ in 0..steps(&app) {
        app.action(Undo)?;
    }
    assert_eq!(
        (app.now.session.scene_count(), filled(&app, 0)),
        (16, vec![0])
    );
    assert!(!app.dirty());
    Ok(())
}

#[test]
fn slots_go_to_the_arrangement_at_the_cursor_and_back() -> Result<()> {
    let mut app = studio()?;
    app.cursor = 48_000;
    app.grid_key(Key::Arrange, false)?;
    let clips = &app.now.session.tracks[0].lane.clips;
    let placed: Vec<_> = clips.iter().map(|c| (c.start, c.offset, c.len)).collect();
    assert_eq!(
        placed,
        [
            (0, 0, 48_000),
            (48_000, 0, 96_000),
            (144_000, 144_000, 48_000)
        ]
    );
    assert_eq!((app.now.clip, app.cursor), (1, 144_000));
    app.live.slot = 7;
    app.now.clip = 2;
    app.grid_key(Key::Pin, false)?;
    let c = app.now.session.tracks[0].lane.slot(7).unwrap();
    assert_eq!((c.offset, c.len), (144_000, 48_000));
    assert_eq!(app.undo.len(), 2);
    Ok(())
}

/// A lane below the track, or its curve over the clips, is the timeline too.
#[test]
fn a_slot_can_be_dropped_on_a_curve_in_the_arrangement() -> Result<()> {
    use super::{arrange::Part as Spot, shell_tests::*, strands};
    use audio::automation::{Owner, Param};
    let mut app = studio()?;
    app.strand_show(Owner::Track(0), Param::Volume)?;
    see(&mut app);
    let graph = |a: &Action| matches!(a, Action::Arrange(Spot::Strand(strands::Part::Graph(_))));
    let to = middle(*app.hits.iter().rfind(|h| graph(&h.action)).expect("a lane"));
    let from = middle(find(&app, Grid(Part::Cell(0, 0))));
    let before = app.now.session.tracks[0].lane.clips.len();
    drag(&mut app, from, to)?;
    assert!(app.status.starts_with("Slot written"), "{}", app.status);
    let clips = &app.now.session.tracks[0].lane.clips;
    assert!(clips.len() > before && clips.iter().any(|c| c.start > 0 && c.offset == 0));
    Ok(())
}
#[test]
fn settings_step_both_ways_and_survive_reopening() -> Result<()> {
    let mut app = studio()?;
    let at = |a: &Studio, label: &str| {
        let chips = a.grid_chips();
        chips.iter().position(|c| c.label == label).unwrap()
    };
    let value = |a: &Studio, label: &str| a.grid_chips().swap_remove(at(a, label)).value;
    // Keyboard: Tab to a setting, Enter raises it and Shift+Enter lowers it.
    while app.live.chip != Some(at(&app, "Launch at")) {
        app.grid_key(Key::Tab(1), false)?;
    }
    assert_eq!(value(&app, "Launch at"), "Default");
    app.grid_key(Key::Enter(false), false)?;
    app.grid_key(Key::Enter(false), false)?;
    assert_eq!(value(&app, "Launch at"), "1/16");
    for _ in 0..3 {
        app.grid_key(Key::Enter(true), false)?;
    }
    assert_eq!(value(&app, "Launch at"), "8 bars");
    // Pointer: left raises, right lowers, and the wheel does both.
    let left = |a: &mut Studio, label: &str| a.action(Grid(Part::Chip(at(a, label))));
    let right = |a: &mut Studio, label: &str| a.grid_secondary(Part::Chip(at(a, label)));
    left(&mut app, "Mode")?;
    assert_eq!(value(&app, "Mode"), "Gate");
    right(&mut app, "Mode")?;
    right(&mut app, "Mode")?;
    assert_eq!(value(&app, "Mode"), "Toggle");
    right(&mut app, "Loop for")?;
    assert_eq!(value(&app, "Loop for"), "15/16");
    left(&mut app, "Loop from")?;
    assert_eq!(
        (value(&app, "Loop from"), value(&app, "Loop for")),
        ("1/16".into(), "15/16".into())
    );
    left(&mut app, "Start at")?;
    left(&mut app, "Legato")?;
    app.grid_wheel(Part::Chip(at(&app, "Then")), 0., 1.)?;
    app.grid_wheel(Part::Chip(at(&app, "After")), 0., 1.)?;
    assert_eq!(
        (value(&app, "Then"), value(&app, "After")),
        ("Next".into(), "2 plays".into())
    );
    left(&mut app, "Color")?;
    app.grid_rename(Some(0), 0, "Hook")?;
    left(&mut app, "Record for")?;
    right(&mut app, "Default")?;
    assert_eq!(value(&app, "Default"), "1/2");
    let cue = app.now.session.tracks[0]
        .lane
        .slot(0)
        .unwrap()
        .cue()
        .clone();
    assert_eq!((cue.loop_start, cue.loop_len, cue.entry), (6_000, 0, 6_000));
    assert_eq!((cue.next, cue.plays), (Some(After::Next), 2));
    assert!(cue.legato && cue.name == "Hook" && cue.color == 1);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("launch.tcs");
    app.now.session.save(&path, false)?;
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane.slot(0).unwrap().cue(), &cue);
    assert_eq!(open.launcher, app.now.session.launcher);
    assert_eq!(open.launch_quantum(), Quantum::Half);
    // An empty slot has other choices, and those of the project stay put.
    app.live.slot = 9;
    assert_eq!(value(&app, "Pin clip"), "Selected");
    app.arm(0)?;
    assert_eq!(value(&app, "Record"), "Into slot");
    Ok(())
}

#[test]
fn edits_while_playing_neither_restart_nor_interrupt() -> Result<()> {
    let mut rig = Rig::new(studio()?)?;
    rig.key(Key::Enter(false))?;
    rig.run(120_832)?;
    // Scenes, slots, names and settings change around the playing clip.
    rig.key(Key::Duplicate)?;
    rig.app.grid_rename(Some(0), 1, "Copy")?;
    rig.run(130_048)?;
    rig.app.live.slot = 0;
    rig.app.live.head = true;
    rig.key(Key::Insert(false))?;
    rig.run(140_288)?;
    assert_eq!(rig.state(0, 1), Now::Playing);
    // Mixing in between does not make the next edit a restart.
    rig.app.action(Mute(1))?;
    rig.app.action(Undo)?;
    assert!(!rig.app.now.session.tracks[1].lane.mute);
    rig.app.action(Undo)?;
    rig.app.action(Undo)?;
    rig.app.action(Redo)?;
    rig.run(300_032)?;
    assert!(rig.app.performing());
    // The clip went with its slot when a scene was inserted before it, and not
    // one frame of it is missing.
    for n in 96_200..300_032u64 {
        assert_eq!(rig.at(n), mark((n - 96_000) % 96_000), "frame {n}");
    }
    // The arrangement itself waits for the end.
    assert!(rig.app.action(Split).is_err());
    assert!(rig.key(Key::Arrange).is_err());
    Ok(())
}

/// Tracks, devices and clips of the arrangement are deactivated and come back
/// while a clip plays, and not one frame of the clip is another one.
#[test]
fn deactivation_leaves_what_plays_alone() -> Result<()> {
    use crate::audio::{automation::Owner, sound};
    let mut app = studio()?;
    let l = &mut app.now.session.tracks[1].lane;
    l.sound.enabled = true;
    l.sound.insert(None, sound::Module::new(sound::Kind::Eq))?;
    let id = l.sound.modules[0].id;
    let mut rig = Rig::new(app)?;
    rig.key(Key::Enter(false))?;
    rig.run(110_592)?;
    let part = super::rest::Part::Module(id);
    let clean = rig.app.now.session.clone();
    rig.app.part_turn(Owner::Track(1), part)?;
    rig.run(120_832)?;
    rig.app.strips_turn(&[1, 2], &[])?;
    rig.run(130_048)?;
    rig.app.strips_turn(&[1, 2], &[])?;
    rig.app.part_turn(Owner::Track(1), part)?;
    rig.run(140_288)?;
    assert!(rig.app.now.session.tracks[1].lane == clean.tracks[1].lane);
    // A clip of the arrangement, and all of it back again.
    rig.app.pick_clips(vec![(1, 0)]);
    rig.app.arrange.focus = true;
    rig.app.clips_turn_here()?;
    assert!(rig.app.now.session.tracks[1].lane.clips[0].off);
    rig.run(150_016)?;
    rig.app.action(Undo)?;
    assert!(!rig.app.now.session.tracks[1].lane.clips[0].off);
    rig.run(200_192)?;
    assert!(rig.app.performing());
    assert_eq!(rig.state(0, 0), Now::Playing);
    for n in 96_200..200_192u64 {
        assert_eq!(rig.at(n), mark((n - 96_000) % 96_000), "frame {n}");
    }
    // The track of the clip itself goes silent, and the clip has ended when it
    // comes back.
    rig.app.strips_turn(&[0], &[])?;
    rig.run(230_400)?;
    assert_eq!(rig.at(229_000), 0.);
    rig.app.strips_turn(&[0], &[])?;
    rig.run(250_880)?;
    assert!(rig.app.performing());
    Ok(())
}
#[test]
fn notes_recorded_into_a_slot_loop_from_the_next_frame() -> Result<()> {
    let mut app = studio()?;
    app.now.session.launcher.take_bars = 1;
    app.arm(2)?;
    let mut rig = Rig::new(app)?;
    // The controller is ready before the transport gets to the first bar.
    rig.app
        .set_midi_input(MidiInput::start(std::io::empty())?);
    rig.app.now.track = 2;
    rig.app.live.slot = 4;
    rig.key(Key::Enter(false))?;
    assert_eq!(rig.state(2, 4), Now::Armed);
    rig.run(50_176)?;
    let note = |rig: &mut Rig, frame: u64, key: u8, on: bool| {
        let (at, channel) = (rig.time(frame), 0);
        let message = if on {
            LiveMidi::On {
                channel,
                key,
                velocity: 100,
            }
        } else {
            LiveMidi::Off { channel, key }
        };
        rig.app.live_midi(at, message, 0);
    };
    // Too early to count, a little early for the first beat, on the second
    // beat, and one held over the end.
    note(&mut rig, 50_000, 40, true);
    note(&mut rig, 52_000, 40, false);
    rig.run(96_256)?;
    note(&mut rig, 95_000, 60, true);
    note(&mut rig, 108_000, 60, false);
    rig.run(120_832)?;
    assert_eq!(rig.state(2, 4), Now::Recording);
    note(&mut rig, 120_000, 64, true);
    note(&mut rig, 132_000, 64, false);
    rig.run(180_224)?;
    note(&mut rig, 180_000, 67, true);
    rig.run(400_384)?;
    assert_eq!(rig.state(2, 4), Now::Playing);
    let t = &rig.app.now.session.tracks[2];
    let clip = t.lane.slot(4).unwrap();
    // The clip has notes of its own, wherever the track keeps them.
    assert_eq!(clip.len, 96_000);
    let seq = t.content(session::takes::Place::Slot(4))?;
    let got: Vec<_> = seq.notes.iter().map(|n| (n.tick, n.key, n.len)).collect();
    assert_eq!(got, [(0, 60, 240), (480, 64, 240), (1_680, 67, 240)]);
    // What sounds is the track's own rendering of it, from the first frame
    // after the take, and again a bar later. Old clips did not move.
    assert_eq!(t.lane.clips[0].len, 192_000);
    let sound = t.excerpt_frames(clip.offset, clip.len)?;
    for n in 0..96_000u64 {
        assert!(
            (rig.at(192_000 + n) - sound[n as usize]).abs() < 0.02 || n < 128,
            "{n}"
        );
        if n > 24_000 {
            assert_eq!(rig.at(288_000 + n), sound[n as usize], "second pass {n}");
        }
    }
    assert_eq!(rig.app.undo.len(), 1);
    rig.app.action(Undo)?;
    assert!(filled(&rig.app, 2).is_empty());
    Ok(())
}

#[test]
fn audio_recorded_into_a_slot_loops_in_place_without_a_gap() -> Result<()> {
    for fixed in [true, false] {
        let mut app = studio()?;
        app.now.session.launcher.take_bars = if fixed { 2 } else { 0 };
        app.arm(1)?;
        app.now.track = 1;
        let mut rig = Rig::new(app)?;
        rig.run(10_240)?;
        // The input opens some time after playback began.
        let dir = tempfile::tempdir()?;
        rig.sing(1, 2, rig.played)?;
        rig.out.settle();
        rig.run(150_016)?;
        assert_eq!(rig.state(1, 2), Now::Recording);
        if !fixed {
            // Pressing the slot again ends it at the next bar.
            rig.run(230_400)?;
            rig.app.action(Grid(Part::Cell(1, 2)))?;
        }
        rig.run(320_000)?;
        rig.mic = None;
        rig.finish()?;
        rig.run(700_416)?;
        assert_eq!(rig.state(1, 2), Now::Playing);
        let t = &rig.app.now.session.tracks[1];
        let clip = t.lane.slot(2).unwrap();
        // It began on the bar at 96000 and lasted two.
        assert_eq!((clip.offset, clip.len), (192_000, 192_000));
        let kept = t.excerpt_frames(clip.offset, clip.len)?;
        for n in 0..192_000u64 {
            let want = sung(96_000 + n);
            assert_eq!(kept[n as usize], want, "{fixed}: kept {n}");
            if n >= 128 {
                // Straight after the take, before its file was finished.
                assert_eq!(rig.at(288_000 + n), want, "{fixed}: heard {n}");
            }
            assert_eq!(rig.at(480_000 + n), want, "{fixed}: again {n}");
        }
        assert_eq!(rig.app.undo.len(), 1);
        // Stopping prints nothing unless asked, and the take stays.
        rig.app.action(Play)?;
        assert_eq!(filled(&rig.app, 1), [2]);
        let path = dir.path().join("take.tcs");
        rig.app.now.session.save(&path, false)?;
        let open = Session::open(&path)?;
        let c = open.tracks[1].lane.slot(2).unwrap();
        assert_eq!(open.tracks[1].excerpt_frames(c.offset, c.len)?, kept);
    }
    Ok(())
}

#[test]
fn a_take_ends_for_another_clip_or_with_the_transport() -> Result<()> {
    // Another clip on the same track takes over at the bar, and the take is
    // kept without playing.
    let mut app = studio()?;
    app.arm(0)?;
    let mut rig = Rig::new(app)?;
    rig.sing(0, 3, 0)?;
    rig.out.settle();
    rig.run(150_016)?;
    rig.app.action(Grid(Part::Play(0, 0)))?;
    rig.run(260_096)?;
    rig.mic = None;
    rig.finish()?;
    assert_eq!(
        (rig.state(0, 0), rig.state(0, 3)),
        (Now::Playing, Now::Idle)
    );
    assert_eq!(filled(&rig.app, 0), [0, 3]);
    let t = &rig.app.now.session.tracks[0];
    let c = t.lane.slot(3).unwrap();
    assert_eq!(c.len, 96_000);
    assert_eq!(t.excerpt_frames(c.offset, 1)?, [sung(96_000)]);

    // The transport stops in the second bar: one whole bar remains.
    let mut app = studio()?;
    app.arm(1)?;
    app.now.track = 1;
    let mut rig = Rig::new(app)?;
    rig.sing(1, 0, 0)?;
    rig.run(230_400)?;
    rig.mic = None;
    rig.app.action(Play)?;
    let t = &rig.app.now.session.tracks[1];
    let c = t.lane.slot(0).unwrap();
    assert_eq!(c.len, 96_000);
    assert_eq!(t.excerpt_frames(c.offset + 95_999, 1)?, [sung(191_999)]);

    // Pressed again before it began, nothing happens at all.
    let mut app = studio()?;
    app.arm(1)?;
    let mut rig = Rig::new(app)?;
    rig.sing(1, 0, 0)?;
    rig.app.take_finish(true)?;
    assert!(rig.app.live.take.is_none() && rig.app.undo.is_empty());
    rig.run(200_192)?;
    assert!(!rig.app.live.owns(1));
    Ok(())
}

#[test]
fn overdubbed_notes_join_the_clip_as_it_goes_round() -> Result<()> {
    let mut app = studio()?;
    app.now.session.tracks[2].lane.slots.as_mut().unwrap()[0] = Some(session::Clip {
        len: 96_000,
        ..Default::default()
    });
    app.now.track = 2;
    let mut rig = Rig::new(app)?;
    rig.app
        .set_midi_input(MidiInput::start(std::io::empty())?);
    assert!(rig.key(Key::Overdub).is_err(), "nothing plays yet");
    rig.key(Key::Enter(false))?;
    rig.run(100_352)?;
    rig.key(Key::Overdub)?;
    assert!(rig.app.live.overdubbing());
    let hit = |rig: &mut Rig, from: u64, to: u64, key: u8| -> Result<()> {
        let on = LiveMidi::On {
            channel: 0,
            key,
            velocity: 90,
        };
        rig.run(from)?;
        rig.app.live_midi(rig.time(from), on, 0);
        rig.run(to)?;
        let off = LiveMidi::Off { channel: 0, key };
        rig.app.live_midi(rig.time(to), off, 0);
        rig.run(to + 2_048)
    };
    // On the second beat, on the third beat a cycle later, and one that is
    // held over the loop point and ends there.
    hit(&mut rig, 96_000 + 24_064, 96_000 + 30_208, 60)?;
    hit(&mut rig, 192_000 + 48_128, 192_000 + 54_272, 62)?;
    hit(&mut rig, 288_000 + 90_112, 384_000 + 6_144, 64)?;
    let seq = rig.app.now.session.tracks[2].sequence()?;
    let got: Vec<_> = seq.notes.iter().map(|n| (n.key, n.tick, n.len)).collect();
    let near = |x: u32, y: u32| x.abs_diff(y) <= 3;
    assert_eq!(got.len(), 3);
    for ((key, tick, len), want) in
        got.iter()
            .zip([(60, 480, 122), (62, 960, 122), (64, 1_800, 120)])
    {
        assert!(
            *key == want.0 && near(*tick, want.1) && near(*len, want.2),
            "{got:?}"
        );
    }
    // Still one bar of clip, one undo step for all of it, no restart.
    assert_eq!(rig.app.undo.len(), 1);
    assert!(rig.app.performing());
    rig.run(600_064)?;
    let t = &rig.app.now.session.tracks[2];
    let sound = t.excerpt_frames(0, 96_000)?;
    assert!(sound.iter().any(|x| x.abs() > 0.05));
    for n in (0..96_000).step_by(7) {
        assert_eq!(rig.at(480_000 + n), sound[n as usize], "{n}");
    }
    rig.key(Key::Overdub)?;
    assert!(!rig.app.live.overdubbing());
    rig.app.action(Undo)?;
    assert!(rig.app.now.session.tracks[2].sequence()?.notes.is_empty());
    Ok(())
}

#[test]
fn controller_messages_reach_a_take_through_the_input_port() -> Result<()> {
    let mut app = studio()?;
    app.arm(2)?;
    app.now.track = 2;
    let mut rig = Rig::new(app)?;
    let bytes: &[u8] = &[0x90, 60, 100, 0x80, 60, 0];
    rig.app
        .set_midi_input(MidiInput::start(bytes)?);
    rig.key(Key::Enter(false))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while rig.app.live.take.as_ref().unwrap().received() < 2 {
        assert!(Instant::now() < deadline);
        rig.app.tick()?;
    }
    Ok(())
}

#[test]
fn an_external_stop_ends_playback_and_two_clocks_never_chase() -> Result<()> {
    let mut rig = Rig::new(studio()?)?;
    let bytes: &[u8] = &[0xfa, 0xf8, 0xf8, 0xfc];
    rig.app
        .set_midi_input(MidiInput::start(std::io::empty())?);
    rig.app.follow_toggle()?;
    assert_eq!(rig.app.follow_text(), "Waiting");
    assert!(rig.app.sync_toggle().is_err());
    rig.run(4_096)?;
    assert!(rig.app.play.is_some());
    rig.app
        .set_midi_input(MidiInput::start(bytes)?);
    let deadline = Instant::now() + Duration::from_secs(10);
    while rig.app.play.is_some() {
        assert!(Instant::now() < deadline);
        rig.app.tick()?;
    }
    rig.app.follow_toggle()?;
    assert_eq!(rig.app.follow_text(), "Off");
    Ok(())
}

#[test]
fn a_stopped_transport_starts_together_with_the_clip() -> Result<()> {
    let mut app = studio()?;
    app.live.desk = Some(vec![]);
    app.cursor = 30_000;
    app.grid_key(Key::Enter(false), false)?;
    let mut out = app.live.desk.as_mut().unwrap().pop().unwrap();
    let mut heard = vec![];
    for _ in 0..40 {
        heard.extend(out.play(512, Instant::now()));
        app.tick()?;
    }
    assert_eq!(app.live.state(0, 0), Now::Playing);
    for (n, x) in heard.iter().enumerate() {
        assert_eq!(*x, mark(n as u64));
    }
    // Space ends it, and a scene starts the same way.
    app.action(Play)?;
    app.launch(None, Some(0))?;
    let mut out = app.live.desk.as_mut().unwrap().pop().unwrap();
    assert_eq!(out.play(512, Instant::now())[0], mark(0));
    Ok(())
}

#[test]
fn slots_and_scenes_are_dragged_by_the_pointer() -> Result<()> {
    let mut app = studio()?;
    let hit = |part, i: usize| Hit {
        action: Grid(part),
        x: 100. * i as f32,
        y: 500.,
        w: 90.,
        h: 30.,
    };
    let ruler = Hit {
        action: Seek,
        x: 0.,
        y: 0.,
        w: 800.,
        h: 60.,
    };
    app.hits = vec![
        ruler,
        hit(Part::Cell(0, 0), 0),
        hit(Part::Cell(0, 6), 1),
        hit(Part::Cell(1, 1), 2),
        hit(Part::Cell(2, 1), 3),
        hit(Part::Scene(0), 4),
        hit(Part::Scene(5), 5),
    ];
    let drag = |a: &mut Studio, from: f32, to: (f32, f32), ctrl: bool| -> Result<()> {
        a.press(from, 510.)?;
        a.motion(from + 30., 505.);
        a.motion(to.0, to.1);
        a.modifiers(false, ctrl, false);
        let result = a.release();
        a.modifiers(false, false, false);
        result
    };
    let held = |a: &Studio| (filled(a, 0), filled(a, 1), filled(a, 2));
    drag(&mut app, 50., (150., 510.), true)?;
    assert_eq!(held(&app), (vec![0, 6], vec![], vec![]));
    drag(&mut app, 150., (250., 510.), false)?;
    assert_eq!(held(&app), (vec![0], vec![1], vec![]));
    // Onto a track with notes as well.
    drag(&mut app, 250., (350., 510.), false)?;
    assert_eq!(held(&app), (vec![0], vec![], vec![1]));
    app.action(Undo)?;
    // Not outside, and not while the button is still down.
    drag(&mut app, 50., (700., 300.), false)?;
    app.press(50., 510.)?;
    app.motion(150., 510.);
    app.grid_key(Key::Escape, false)?;
    app.release()?;
    assert_eq!(held(&app), (vec![0], vec![1], vec![]));
    assert_eq!(app.undo.len(), 2);
    // A scene goes to its new place whole, or as a copy.
    drag(&mut app, 450., (550., 510.), false)?;
    assert_eq!((held(&app), app.live.slot), ((vec![5], vec![0], vec![]), 5));
    drag(&mut app, 550., (450., 510.), true)?;
    assert_eq!(held(&app), (vec![0, 6], vec![1], vec![]));
    assert_eq!(app.now.session.scene_count(), 17);
    // Dropped on the timeline, a clip is written there.
    drag(&mut app, 150., (400., 30.), false)?;
    let c = &app.now.session.tracks[0].lane.clips[1];
    assert_eq!((c.start, c.offset, c.len), (96_000, 0, 96_000));
    assert_eq!(app.undo.len(), 5);
    Ok(())
}

#[test]
fn the_transport_follows_an_external_clock() -> Result<()> {
    let mut app = studio()?;
    app.now.session.bpm = 128.into();
    for t in &mut app.now.session.tracks {
        // Room to play for a while.
        let mut late = t.lane.clips[0].clone();
        late.start = 2_000_000;
        t.lane.clips.push(late);
    }
    app.live.desk = Some(vec![]);
    app.set_midi_input(MidiInput::start(std::io::empty())?);
    app.follow_toggle()?;
    let base = Instant::now();
    let time = |s: f64| base + Duration::from_secs_f64(s);
    // Ticks at 119.98 BPM, read up to 2 ms late.
    let period = 60. / 119.98 / 24.;
    let tick = |k: u64| time(k as f64 * period + (k * 7 % 11) as f64 * 0.0002);
    let (begin, end) = (60, 60 + 48 * 20);
    let (mut k, mut n, mut playing) = (0u64, 0u64, vec![]);
    // A refresh every 10 ms, and a device callback with each.
    for step in 0..2_300u64 {
        let now = time(step as f64 * 0.01);
        app.live.moment = Some(now);
        let mut beats = vec![];
        while tick(k) <= now {
            if k == begin {
                beats.push((tick(k) - Duration::from_millis(1), Beat::Start));
            }
            if k == end {
                beats.push((tick(k), Beat::Stop));
            }
            beats.push((tick(k), Beat::Tick));
            k += 1;
        }
        app.follow_beats(beats)?;
        if let Some(out) = app.live.desk.as_mut().unwrap().last_mut() {
            if app.play.is_some() {
                out.play(480, now);
                n += 1;
            }
        }
        app.tick()?;
        if let Some(p) = &app.play {
            let theirs = (step as f64 * 0.01 - begin as f64 * period) * 119.98 / 60.;
            let ours = p.clock().frame_at(now).unwrap() / 24_000.;
            playing.push((theirs, (ours - theirs) * 500.));
        }
    }
    // It took over the tempo, stayed within hearing distance and stopped.
    assert_eq!(app.now.session.bpm, 120);
    assert!(app.play.is_none() && n > 1_900);
    assert_eq!(app.status, "Stopped by the external clock");
    let settled = playing.iter().filter(|(beat, _)| *beat > 4.);
    let worst = settled.map(|(_, ms)| ms.abs()).fold(0., f64::max);
    assert!(worst < 32., "{worst:.1} ms apart");
    // It starts once, perhaps again to correct itself, and then only for the
    // slow drift between the two crystals.
    let starts = app.live.desk.as_ref().unwrap().len();
    assert!((1..=4).contains(&starts), "{starts} starts");
    Ok(())
}

/// The third track of `studio` with effects and conditions that play live, a
/// bar of notes in its first slot, and a groove over everything.
fn live_keys() -> Result<Studio> {
    use session::notefx::{Chain, Device, Groove, Kind, Occurrence};
    let mut app = studio()?;
    let s = &mut app.now.session;
    let mut seq = s.tracks[2].sequence()?;
    let note = |tick, key, occurrence| session::Note {
        tick,
        key,
        len: 120,
        velocity: 100,
        expression: Default::default(),
        ops: session::notefx::Operators {
            occurrence,
            ..Default::default()
        },
    };
    seq.notes = vec![
        note(0, 40, Occurrence::First),
        note(1_440, 45, Occurrence::NotFirst),
    ];
    seq.fx = Chain(vec![Device::new(Kind::Chord)]);
    s.resequence(2, seq, Voice::Saw, 20)?;
    s.play.groove = Groove {
        on: true,
        shuffle: 50,
        ..Groove::default()
    };
    s.put_slot(
        2,
        0,
        Some(session::Clip {
            len: 96_000,
            ..Default::default()
        }),
    )?;
    app.now.track = 2;
    Ok(app)
}
fn strike(rig: &mut Rig, key: u8, from: u64, to: u64) -> Result<()> {
    let channel = 0;
    rig.run(from)?;
    rig.app.live_midi(
        rig.time(from),
        LiveMidi::On {
            channel,
            key,
            velocity: 90,
        },
        0,
    );
    rig.run(to)?;
    rig.app
        .live_midi(rig.time(to), LiveMidi::Off { channel, key }, 0);
    rig.run(to + 2_048)
}
fn power(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

#[test]
fn notes_played_into_a_clip_with_effects_and_groove_land_where_they_were_played() -> Result<()> {
    let mut app = live_keys()?;
    app.live.capture = true;
    app.now.session.launcher.take_bars = 1;
    app.arm(2)?;
    let mut rig = Rig::new(app)?;
    rig.app
        .set_midi_input(MidiInput::start(std::io::empty())?);
    rig.key(Key::Enter(false))?;
    rig.run(100_352)?;
    rig.key(Key::Overdub)?;
    // The second sixteenth. Swing moves it from 6000 to 7200 frames, and the
    // groove, which puts 6000 at 9000, moves that to 9600.
    let late = 9_600;
    strike(&mut rig, 60, 2 * 96_000 + late, 2 * 96_000 + 20_000)?;
    let seq = rig.app.now.session.tracks[2].sequence()?;
    let n = seq.notes.iter().find(|n| n.key == 60).unwrap();
    assert!(n.tick.abs_diff(120) <= 1, "{n:?}");
    // The clip never stopped, and its plays count on: the first note stays
    // out, the other one and the new one sound with their chord.
    let heard = |rig: &Rig, at: u64| power(&rig.heard[at as usize..at as usize + 3_000]);
    rig.run(5 * 96_000)?;
    assert!(rig.app.performing() && rig.app.live.overdubbing());
    assert!(heard(&rig, 96_000) > 1.);
    for bar in [3, 4] {
        let at = bar * 96_000;
        assert_eq!(heard(&rig, at + 3_000), 0., "bar {bar}");
        assert!(heard(&rig, at + late) > 1. && heard(&rig, at + 72_000) > 1.);
    }
    rig.key(Key::Overdub)?;

    // A take goes through the same groove, and through the track's effects.
    rig.app.live.slot = 3;
    rig.key(Key::Enter(false))?;
    let start = 6 * 96_000;
    strike(&mut rig, 64, start + late, start + 20_000)?;
    rig.run(start + 3 * 96_000)?;
    assert_eq!(rig.state(2, 3), Now::Playing);
    let t = &rig.app.now.session.tracks[2];
    let (seq, clip) = (t.sequence()?, t.lane.slot(3).unwrap());
    let first = clip.offset / 96_000 * session::BAR as u64;
    let n = seq.notes.iter().find(|n| n.key == 64).unwrap();
    assert!((n.tick as u64 - first).abs_diff(120) <= 1, "{n:?}");
    assert_eq!(seq.fx.0.len(), 1);
    assert_eq!(heard(&rig, start + 96_000 + 3_000), 0.);
    assert!(heard(&rig, start + 96_000 + late) > 1.);

    // What was heard since the last edit is what the capture prints.
    let from = rig.played as usize;
    rig.run(start + 5 * 96_000)?;
    rig.app.action(Play)?;
    let s = &rig.app.now.session;
    assert_eq!(s.end(), rig.played);
    let (_play, mut out) = Playback::simulated(s, from as u64, false, RATE)?;
    let printed: Vec<_> = (0..180).flat_map(|_| out.play(512, rig.time(0))).collect();
    assert!(power(&printed) > 1.);
    for (n, x) in printed.iter().enumerate() {
        assert!((x - rig.heard[from + n]).abs() < 1e-4, "frame {}", from + n);
    }
    Ok(())
}

#[test]
fn note_effects_and_groove_change_while_clips_play() -> Result<()> {
    use session::notefx::{Chain, Kind};
    let mut rig = Rig::new(live_keys()?)?;
    rig.key(Key::Enter(false))?;
    rig.run(3 * 96_000 + 80_000)?;
    let chord = power(&rig.heard[3 * 96_000 + 72_000..][..6_000]);
    // Another chord, straight timing, and at last no live notes at all. Each
    // time the clip goes on in the same place and in the same play.
    let edit = |rig: &mut Rig, change: &dyn Fn(&mut Session)| {
        rig.app.grid_change("Edit", |s| {
            change(s);
            Ok(())
        })
    };
    edit(&mut rig, &|s| {
        let seq = s.tracks[2].lane.sequence.as_mut().unwrap();
        assert_eq!(seq.fx.0[0].kind, Kind::Chord);
        seq.fx = Chain::default();
    })?;
    rig.run(5 * 96_000)?;
    assert_eq!(rig.state(2, 0), Now::Playing);
    let single = power(&rig.heard[4 * 96_000 + 72_000..][..6_000]);
    assert!(single > 1. && single < chord * 0.8, "{single} {chord}");
    assert_eq!(power(&rig.heard[4 * 96_000 + 3_000..][..60_000]), 0.);
    edit(&mut rig, &|s| {
        s.play.groove.on = false;
        let seq = s.tracks[2].lane.sequence.as_mut().unwrap();
        for n in &mut seq.notes {
            n.ops = Default::default();
        }
    })?;
    rig.run(7 * 96_000)?;
    assert!(rig.app.performing());
    assert_eq!(rig.state(2, 0), Now::Playing);
    // Both notes play in every round now, from the stored audio.
    let t = &rig.app.now.session.tracks[2];
    let sound = t.excerpt_frames(0, 96_000)?;
    for (n, (x, y)) in rig.heard[6 * 96_000..].iter().zip(&sound).enumerate() {
        assert!((x - y).abs() < 1e-6, "{n}");
    }
    Ok(())
}

/// A curve of a note effect is drawn anew while clips play. They go on, and from
/// the next round on it is as if it had been like that from the start, also on
/// a track that follows the chords of the one it belongs to.
#[test]
fn curves_of_note_effects_change_while_clips_play() -> Result<()> {
    use crate::audio::{
        automation::{self as auto, Param},
        routing,
    };
    use session::notefx::{Chain, Device, Kind};
    let owner = auto::Owner::Track(2);
    let up = Param::Notes {
        effect: 1,
        kind: Kind::Transpose,
        param: 0,
    };
    let draw = |s: &mut Session, value: f32| {
        let flat = vec![auto::Point::new(0, value, auto::Shape::Linear)];
        auto::store(s, owner, &up, flat)
    };
    let stage = |value: f32| -> Result<Rig> {
        let mut app = live_keys()?;
        let s = &mut app.now.session;
        let guide = match routing::track_key(s, 2)? {
            routing::Key::Track(id) => id,
            _ => 0,
        };
        for (i, kind) in [(2, Kind::Transpose), (1, Kind::ChordFit)] {
            let mut seq = s.tracks[2].sequence()?;
            if s.tracks[i].sequence().is_err() {
                s.tracks[i] =
                    session::sequence_track("Chords".into(), seq.clone(), Voice::Saw, 20, &[])?;
            }
            let mut fx = Device::new(kind);
            fx.id = 1;
            if kind == Kind::ChordFit {
                fx.values[1] = guide as i16;
            }
            seq.fx = Chain(vec![fx]);
            s.resequence(i, seq, Voice::Saw, 20)?;
            let clip = session::Clip {
                len: 96_000,
                ..Default::default()
            };
            s.put_slot(i, 0, Some(clip))?;
        }
        draw(s, value)?;
        let mut rig = Rig::new(app)?;
        rig.key(Key::Enter(false))?;
        rig.app.now.track = 1;
        rig.key(Key::Enter(false))?;
        rig.run(3 * 96_000 + 40_000)?;
        Ok(rig)
    };
    let mut rig = stage(0.5)?;
    let play = rig.app.play.as_ref().map(std::ptr::from_ref);
    rig.app.grid_change("Edit", |s| draw(s, 0.75).map(|_| ()))?;
    assert!(rig.app.performing());
    assert_eq!(rig.app.play.as_ref().map(std::ptr::from_ref), play);
    let (mut old, mut new) = (stage(0.5)?, stage(0.75)?);
    for r in [&mut rig, &mut old, &mut new] {
        r.run(6 * 96_000)?;
        assert_eq!([r.state(2, 0), r.state(1, 0)], [Now::Playing; 2]);
    }
    let last = |r: &Rig| r.heard[5 * 96_000..].to_vec();
    let far = |a: Vec<f32>, b: Vec<f32>| {
        let all = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
        all.fold(0f32, f32::max)
    };
    let d = far(last(&rig), last(&new));
    assert!(d < 1e-5, "{d}");
    assert!(far(last(&rig), last(&old)) > 0.01);
    Ok(())
}

#[test]
fn takes_overdubs_and_prints_work_on_every_new_instrument() -> Result<()> {
    use crate::audio::instruments::{factory, zones, Kind};
    for kind in Kind::ALL {
        let mut app = live_keys()?;
        let s = &mut app.now.session;
        let mut patch = factory(kind).swap_remove(0);
        let mut samples = vec![];
        if kind == Kind::Sampler {
            let sound: Vec<f32> = (0..48_000).map(|n| sung(n / 2)).collect();
            samples.push(session::bank::keep(&sound)?);
            patch.zones = zones::map(&[("tone C3".into(), 24_000)]);
        }
        let mut seq = s.tracks[2].sequence()?;
        seq.play_with(patch);
        s.reinstrument(2, seq, samples)?;
        app.live.capture = true;
        app.now.session.launcher.take_bars = 1;
        app.arm(2)?;
        let mut rig = Rig::new(app)?;
        rig.app
            .set_midi_input(MidiInput::start(std::io::empty())?);
        rig.key(Key::Enter(false))?;
        rig.run(100_352)?;
        rig.key(Key::Overdub)?;
        let late = 9_600;
        // Drum pads begin at the kick.
        let (one, two) = match kind {
            Kind::Drums => (36, 38),
            _ => (60, 64),
        };
        strike(&mut rig, one, 2 * 96_000 + late, 2 * 96_000 + 20_000)?;
        let own = |rig: &Rig| {
            let seq = rig.app.now.session.tracks[2].sequence().unwrap();
            assert_eq!(seq.patch.as_ref().unwrap().kind, kind);
            assert_eq!(seq.fx.0.len(), 1);
            seq
        };
        let count = |rig: &Rig, key: u8| own(rig).notes.iter().filter(|n| n.key == key).count();
        assert_eq!(count(&rig, one), 1, "{kind:?}");
        rig.run(4 * 96_000)?;
        assert!(rig.app.performing() && rig.app.live.overdubbing());
        let heard = |rig: &Rig, at: u64| power(&rig.heard[at as usize..at as usize + 6_000]);
        assert!(heard(&rig, 3 * 96_000 + late) > 0.05, "{kind:?}");
        rig.key(Key::Overdub)?;
        // A take into another slot, on the same instrument.
        rig.app.live.slot = 3;
        rig.key(Key::Enter(false))?;
        let start = 5 * 96_000;
        strike(&mut rig, two, start + late, start + 20_000)?;
        rig.run(start + 3 * 96_000)?;
        assert_eq!(rig.state(2, 3), Now::Playing, "{kind:?}");
        assert_eq!(count(&rig, two), 1, "{kind:?}");
        assert!(heard(&rig, start + 2 * 96_000 + late) > 0.05, "{kind:?}");
        let bank = rig.app.now.session.tracks[2].bank.len();
        assert_eq!(bank, usize::from(kind == Kind::Sampler));
        // What was heard since the last edit is what the capture prints.
        let from = rig.played as usize;
        rig.run(start + 5 * 96_000)?;
        rig.app.action(Play)?;
        let s = &rig.app.now.session;
        assert_eq!(s.end(), rig.played);
        let (_play, mut out) = Playback::simulated(s, from as u64, false, RATE)?;
        let printed: Vec<_> = (0..180).flat_map(|_| out.play(512, rig.time(0))).collect();
        assert!(power(&printed) > 0.05, "{kind:?}");
        for (n, x) in printed.iter().enumerate() {
            let y = rig.heard[from + n];
            assert!((x - y).abs() < 1e-4, "{kind:?}, {}: {x} {y}", from + n);
        }
    }
    Ok(())
}

// ------------------------------------------------ writing while clips play

/// A steady signal, so that what is heard is the gain. Slot 1 brings a curve
/// of its own, slot 2 has none.
fn steady(looping: bool) -> Result<Studio> {
    let mut app = studio()?;
    let mut t = track("One", 480_000, |_| 0.5)?;
    t.lane.clips[0].len = 96_000;
    let clip = |offset| session::Clip {
        offset,
        len: 48_000,
        ..Default::default()
    };
    let mut own = clip(100_000);
    own.curves = vec![audio::automation::Curve {
        param: Param::Gain,
        label: String::new(),
        points: vec![
            Point::new(100_000, 0.1, Shape::Linear),
            Point::new(147_999, 0.3, Shape::Linear),
        ],
    }];
    let mut slots = vec![None; 16];
    (slots[0], slots[1]) = (Some(own), Some(clip(200_000)));
    t.lane.slots = Some(slots);
    app.now.session.tracks[0] = t;
    app.now.session.set_launch_quantum(Quantum::Off);
    app.looping = looping;
    app.live.capture = true;
    app.envelope.mode = 2;
    Ok(app)
}
use audio::automation::{self, Owner, Param, Point, Shape};
use envelope::Hold;

#[test]
fn a_hand_writes_on_while_clips_and_takes_come_and_go() -> Result<()> {
    for looping in [false, true] {
        let mut rig = Rig::new(steady(looping)?)?;
        let gain = Param::Gain;
        // With a loop, the hand is there as the song starts over.
        let late = if looping { 105_000 } else { 0 };
        assert_eq!(rig.app.now.session.end(), 192_000);
        rig.run(late + 20_000)?;
        rig.key(Key::Enter(false))?;
        rig.app.grid_key_up()?;
        // Before the hand, the clip's own curve is heard.
        rig.run(late + 60_000)?;
        assert!(rig.app.armed() && !rig.app.envelope_writing());
        let undo = rig.app.undo.len();
        rig.app
            .take_hold(Owner::Track(0), gain.clone(), 0.45, Hold::Drag);
        assert!(rig.app.envelope_writing());
        rig.run(late + 80_000)?;
        // Moving over the grid, another clip, and a change to a slot.
        rig.key(Key::Move(1, 0))?;
        rig.key(Key::Enter(false))?;
        rig.app.grid_key_up()?;
        rig.app.grid_change("Renamed", |s| {
            s.edit_slot(1, 3, |_| {}).unwrap_err();
            s.edit_slot(0, 0, |c| c.set_cue(|c| c.name = "Mine".into()))
        })?;
        rig.out.settle();
        assert!(rig.app.envelope_writing(), "writing goes on");
        rig.run(late + 100_000)?;
        rig.app.finish_write();
        rig.out.settle();
        // A step for the hand, one for the slot, and one for the hand again.
        assert_eq!(rig.app.undo.len(), undo + 3);
        rig.run(late + 150_000)?;
        let slots = rig.app.now.session.tracks[0].lane.slots.clone();
        // Nothing went into a slot. The track has it, below the clips.
        let own = &slots.as_ref().unwrap()[0].as_ref().unwrap().curves[0].points;
        assert_eq!((own.len(), own[0].value), (2, 0.1));
        let points = automation::points(&rig.app.now.session, Owner::Track(0), &gain);
        let points = points.unwrap();
        let at = |x| automation::value(&points, x).unwrap();
        assert!((at(late + 70_000) - 0.45).abs() < 1e-3);
        assert!((at((late + 95_000) % 192_000) - 0.45).abs() < 1e-3);
        rig.app.action(Play)?;
        assert!(rig.app.play.is_none() && rig.app.status.starts_with("Performance printed"));
        let s = &rig.app.now.session;
        assert_eq!(s.tracks[0].lane.slots, slots);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mix.wav");
        audio::export(s, &path)?;
        let mix: Vec<f32> = hound::WavReader::open(&path)?
            .into_samples()
            .step_by(2)
            .collect::<hound::Result<_>>()?;
        // A hand is heard a little after it moved, by what is queued. Both ends
        // of what it did, and the launches, are left out by that much.
        let quiet = [
            18_000..30_000,
            58_000..70_000,
            78_000..92_000,
            98_000..112_000,
        ];
        let mut checked = 0;
        let all = rig.heard.iter().enumerate();
        for (n, x) in all.take(late as usize + 140_000) {
            let since = n.checked_sub(late as usize);
            let near = since.is_some_and(|k| quiet.iter().any(|q| q.contains(&k)));
            if near || looping && n >= 192_000 && n % 192_000 < 700 {
                continue;
            }
            checked += 1;
            let y = mix[n];
            assert!((x - y).abs() < 3e-3, "loop {looping}, {n}: {x} {y}");
        }
        assert!(checked > 80_000);
        // Taken back step by step, the first curve is there again.
        for _ in 0..4 {
            rig.app.action(Undo)?;
        }
        let s = &rig.app.now.session;
        assert!(automation::points(s, Owner::Track(0), &gain)
            .unwrap()
            .is_empty());
    }
    Ok(())
}

#[test]
fn an_audio_take_keeps_what_a_hand_wrote_meanwhile() -> Result<()> {
    let mut rig = Rig::new(steady(false)?)?;
    rig.run(10_000)?;
    rig.key(Key::Enter(false))?;
    rig.app.grid_key_up()?;
    rig.run(20_000)?;
    // A curve on the track that is about to get a take.
    let volume = Param::Volume;
    rig.app
        .take_hold(Owner::Track(1), volume.clone(), 0.3, Hold::Drag);
    rig.run(30_000)?;
    let old = rig.app.now.session.tracks[1].clone();
    let t = old.clone();
    // What a take does once its audio is there.
    let grown = {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("take.wav");
        let mut w = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 2,
                sample_rate: RATE,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )?;
        (0..48_000).try_for_each(|_| w.write_sample(0.25f32))?;
        w.finalize()?;
        t.append_take(&path, 0, 24_000)?
    };
    rig.run(40_000)?;
    let lane = rig.app.now.session.tracks[1].lane.clone();
    rig.app.grid_change("Take kept in its slot", |s| {
        let mut t = grown;
        t.lane = session::Lane {
            has_appended_audio: true,
            ..lane
        };
        s.tracks[1] = t;
        Ok(())
    })?;
    rig.out.settle();
    assert!(rig.app.envelope_writing());
    rig.run(60_000)?;
    rig.app.finish_write();
    let points = automation::points(&rig.app.now.session, Owner::Track(1), &volume);
    let points = points.unwrap();
    let at = |x| automation::value(&points, x).unwrap();
    for x in [22_000, 35_000, 45_000, 58_000] {
        assert!((at(x) - 0.3).abs() < 1e-3, "{x}: {}", at(x));
    }
    // The clip never stopped.
    assert!(rig.app.performing());
    assert_eq!(rig.state(0, 0), Now::Playing);
    rig.app.action(Play)?;
    Ok(())
}

/// More settings than there is room for are on pages, and the one with the
/// focus is always on show.
/// The settings of the project share their row by need, and by what they can
/// say: a click that makes one longer leaves all of them in their places.
#[test]
fn settings_of_the_project_stay_under_the_pointer() -> Result<()> {
    use super::shell_tests::{click, look};
    let mut app = studio()?;
    for size in [(1160, 740), (1440, 900)] {
        for label in ["Default", "Record for", "Edits", "Print", "Overdub"] {
            look(&mut app, size);
            let places = |a: &Studio| -> Vec<(f32, f32)> {
                let chips = a.grid_chips();
                let ours = chips.iter().enumerate().filter(|(_, c)| c.global);
                let hit = |k| a.hits.iter().find(move |h| h.action == Grid(Part::Chip(k)));
                ours.filter_map(|(k, _)| hit(k)).map(|h| (h.x, h.w)).collect()
            };
            let chips = app.grid_chips();
            let k = chips.iter().position(|c| c.label == label);
            let k = k.with_context(|| format!("no setting {label}"))?;
            let there = places(&app);
            assert!(there.len() > 5, "{size:?}");
            for _ in 0..10 {
                // One that cannot be changed now says why, and stays as well.
                let _ = click(&mut app, Grid(Part::Chip(k)));
                look(&mut app, size);
                assert_eq!(places(&app), there, "{label} at {size:?}");
            }
        }
    }
    Ok(())
}
#[test]
fn follow_actions_are_set_by_keys_and_no_setting_is_out_of_reach() -> Result<()> {
    use super::shell_tests::{click, find, keys, look, middle, steps};
    use session::follow::Then;
    let mut app = studio()?;
    app.now
        .session
        .put_slot(0, 0, app.now.session.tracks[0].lane.slot(0).cloned())?;
    (app.arrange.focus, app.inspector.focus) = (false, false);
    app.live.slot = 0;
    let at = |a: &Studio, label: &str| {
        let chips = a.grid_chips();
        let found = chips.iter().position(|c| c.label == label);
        found.unwrap_or_else(|| panic!("no setting {label}"))
    };
    let mut turn = |label: &str, d: i32| -> Result<String> {
        app.live.chip = Some(at(&app, label));
        keys(&mut app, if d > 0 { "Enter" } else { "Shift+Enter" })?;
        super::shell_tests::go_on(&mut app)?;
        Ok(app.grid_chips().swap_remove(app.live.chip.unwrap()).value)
    };
    assert_eq!(turn("Then", 1)?, "Next");
    assert_eq!(turn("Or bars", 1)?, "1");
    assert_eq!(turn("And beats", 1)?, "1");
    assert_eq!(turn("Chance", -1)?, "95%");
    assert_eq!(turn("Else", 1)?, "Next");
    assert_eq!(turn("Seed", 1)?, "1");
    let c = app.now.session.tracks[0]
        .lane
        .slot(0)
        .unwrap()
        .cue()
        .clone();
    assert_eq!((c.next, c.second), (Some(After::Next), Some(After::Next)));
    assert_eq!((c.bars, c.beats, c.chance, c.grid), (1, 1, 95, true));
    // Neither does a click on the settings move them away under the pointer.
    // It goes through everything, whatever comes and goes beside them.
    let before = app.now.session.clone();
    for size in [(1160, 740), (1440, 900)] {
        for label in ["Then", "Or bars", "Chance", "Then"] {
            app.now.session.edit_slot(0, 0, |c| {
                c.set_cue(|c| {
                    (c.bars, c.beats, c.chance) = (0, 0, 100);
                    c.next = (label != "Then").then_some(After::Next);
                })
            })?;
            let k = at(&app, label);
            let place = |a: &Studio| {
                let hit = a.hits.iter().find(|h| h.action == Grid(Part::Chip(k)));
                hit.map(|h| (h.x, h.y, h.w, h.h))
            };
            app.live.chip = Some(k);
            look(&mut app, size);
            let there = place(&app).context("not drawn")?;
            for _ in 0..12 {
                click(&mut app, Grid(Part::Chip(k)))?;
                super::shell_tests::go_on(&mut app)?;
                look(&mut app, size);
                assert_eq!(place(&app), Some(there), "{label} at {size:?}");
            }
        }
    }
    app.now.session = before;
    let size = (1160, 740);
    let count = app.grid_chips().len();
    let last = app.grid_chips().iter().rposition(|c| !c.global).unwrap();
    app.live.chip = None;
    let mut pages = 0;
    for k in 0..count {
        keys(&mut app, "Tab")?;
        look(&mut app, size);
        let chip = |a: &Studio, k| a.hits.iter().any(|h| h.action == Grid(Part::Chip(k)));
        assert_eq!(app.live.chip, Some(k));
        assert!(chip(&app, k), "setting {k} is not drawn");
        pages += (k == 0 && !chip(&app, last)) as usize;
    }
    assert_eq!(pages, 1);
    // The pointer turns the pages, all the way round.
    app.live.chip = None;
    look(&mut app, size);
    let mut seen = std::collections::HashSet::new();
    let n = steps(&app);
    for _ in 0..4 {
        let more = app.hits.iter().find_map(|h| match h.action {
            Grid(p @ Part::More(_)) => Some(p),
            _ => None,
        });
        seen.extend(app.hits.iter().filter_map(|h| match h.action {
            Grid(Part::Chip(k)) => Some(k),
            _ => None,
        }));
        // As it is drawn at this size: a larger window has fewer pages.
        let more = Grid(more.context("no key for more")?);
        let (x, y) = middle(find(&app, more));
        app.press(x, y)?;
        app.release()?;
        look(&mut app, size);
    }
    assert_eq!((seen.len(), steps(&app)), (count, n));
    // Scenes have an action of their own.
    app.live.head = true;
    let mut turn = |label: &str| -> Result<String> {
        app.live.chip = Some(at(&app, label));
        keys(&mut app, "Enter")?;
        super::shell_tests::go_on(&mut app)?;
        Ok(app.grid_chips().swap_remove(app.live.chip.unwrap()).value)
    };
    assert_eq!(turn("Then")?, "Next");
    assert_eq!(turn("After")?, "5 bars");
    let follow = app.now.session.scene(0).follow.context("no action")?;
    assert_eq!((follow.then, follow.bars), (Then::Next, 5));
    Ok(())
}
/// What the actions did is printed like everything else that was launched, and
/// comes out the same each time.
#[test]
fn a_print_has_what_followed_the_launch() -> Result<()> {
    let run = || -> Result<Session> {
        let mut app = studio()?;
        let first = app.now.session.tracks[0].lane.slot(0).cloned();
        for j in 1..4 {
            app.now.session.put_slot(0, j, first.clone())?;
        }
        for j in 0..4 {
            app.now.session.edit_slot(0, j, |c| {
                c.offset = j as u64 * 24_000;
                c.len = 48_000;
                c.set_cue(|c| c.then(Some(After::Other)));
            })?;
        }
        app.now.session.launcher.seed = 3;
        app.live.capture = true;
        let mut rig = Rig::new(app)?;
        rig.key(Key::Enter(false))?;
        rig.run(1_400_000)?;
        rig.app.action(Play)?;
        Ok(rig.app.now.session.clone())
    };
    let (one, two) = (run()?, run()?);
    let clips = &one.tracks[0].lane.clips;
    let heard: Vec<u64> = clips
        .iter()
        .filter(|c| !c.silent)
        .map(|c| c.offset)
        .collect();
    assert!(heard.len() > 10, "{heard:?}");
    assert!(heard.iter().any(|x| *x != heard[0]));
    assert_eq!(clips, &two.tracks[0].lane.clips);
    Ok(())
}

/// Along a ramp the clip of the arrangement is bent, and the settings of the
/// slot it stands in for are those of what is launched.
#[test]
fn settings_of_a_slot_are_as_long_as_what_it_plays() -> Result<()> {
    use session::tempo::{Meter, Point, QUARTER};
    let mut app = studio()?;
    let s = &mut app.now.session;
    s.tracks[2].lane.slots = None;
    let point = |beats: u64, bpm: u32, ramp| Point {
        at: beats * QUARTER,
        bpm: bpm.into(),
        ramp,
    };
    let meter = Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    s.retime(&[point(0, 120, true), point(6, 180, false)], &[meter])?;
    let lane = &s.tracks[2].lane;
    assert!(lane.slots.is_none() && lane.clips[0].len < 192_000);
    (app.now.track, app.live.slot) = (2, 0);
    let value = |a: &Studio, label: &str| {
        let chips = a.grid_chips();
        let chip = chips.into_iter().find(|c| c.label == label);
        chip.unwrap().value
    };
    assert_eq!(value(&app, "Length"), "2 bars");
    assert_eq!(value(&app, "Loop for"), "2 bars");
    // Steps go from there as well, and the arrangement stays as it is.
    let clips = app.now.session.phrased()?.tracks[2].lane.clips.clone();
    app.grid_knob(Knob::LoopFor, -1)?;
    assert_eq!(value(&app, "Loop for"), "31/16");
    app.grid_knob(Knob::Length, -1)?;
    assert_eq!(value(&app, "Length"), "31/16");
    assert_eq!(app.now.session.tracks[2].lane.clips, clips);
    Ok(())
}

#[path = "launch/group_tests.rs"]
mod groups;
#[path = "launch/count_tests.rs"]
mod counts;
#[path = "launch/again_tests.rs"]
mod again;
#[path = "launch/take_tests.rs"]
mod taking;
#[path = "launch/sweep_tests.rs"]
mod sweeps;
