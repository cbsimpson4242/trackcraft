// SPDX-License-Identifier: GPL-3.0-or-later
//! The audition tool: what is heard, that it ends with the pointer or the key,
//! and that the project is the same to the byte afterwards.
use super::super::{
    super::{browser::tests as shelf, shell_tests::*},
    tests::{bytes, in_roll, nothing, studio, BAR, BASS, BEAT, KEYS, SOUND},
    Part,
};
use super::*;
use crate::audio::simulated::Output;

/// What would be heard since this was asked last.
fn made(a: &mut Studio) -> Result<Show> {
    a.browser.hear.made.take().context("nothing was made")?
}
fn silent(a: &mut Studio) -> bool {
    a.browser.hear.made.is_none() && !a.listens()
}
fn sounding(a: &Studio) -> Vec<u8> {
    let Some(Stroke::Listen(l)) = &a.hands.stroke else {
        return vec![];
    };
    let mut all: Vec<u8> = l.notes.iter().map(|n| n.1).collect();
    all.sort_unstable();
    all
}
fn on(a: &Studio, tick: f64, key: u8) -> (f32, f32) {
    let f = a.midi.roll.frame(a.roll_grid());
    (f.x(tick), f.y(key.into()) + f.row / 2.)
}
/// The song with nothing in it that is heard by itself, and an output that
/// belongs to the test.
fn playing(a: &mut Studio) -> Result<Output> {
    for t in &mut a.now.session.tracks {
        t.lane.mute = true;
    }
    let (p, out) = audio::Playback::simulated(&a.now.session, 0, true, session::RATE)?;
    a.play = Some(p);
    out.settle();
    Ok(out)
}
fn loudest(a: &mut Studio, out: &mut Output, blocks: usize) -> Result<f32> {
    let mut top = 0f32;
    for _ in 0..blocks {
        let x = out.play(512, Instant::now());
        top = x.iter().fold(top, |m, v| m.max(v.abs()));
        a.tick()?;
        std::thread::sleep(Duration::from_micros(500));
    }
    Ok(top)
}

#[test]
fn a_clip_is_heard_from_the_place_under_the_pointer() -> Result<()> {
    let mut a = studio()?;
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    see(&mut a);
    let from = at(&a, BAR / 2, KEYS);
    nothing(&mut a, "hearing a clip", |a| {
        a.press(from.0, from.1)?;
        assert!(a.listens());
        let show = made(a)?;
        // About a pixel of the lanes.
        assert!(show.from.abs_diff(BAR / 2) < 1_000, "{}", show.from);
        assert_eq!(show.from + show.frames, BAR, "up to the end of the clip");
        assert_eq!(show.session.tracks.len(), 1, "with its own track alone");
        // On the same clip it goes on, and over another one that one plays.
        a.motion(from.0 + 9., from.1);
        assert!(a.browser.hear.made.is_none());
        let next = at(a, BEAT, BASS);
        a.motion(next.0, next.1);
        let show = made(a)?;
        assert_eq!(show.session.tracks[0].lane.name, "Bass");
        // Over nothing it is silent, and it comes back.
        let none = at(a, 6 * BAR, BASS);
        a.motion(none.0, none.1);
        assert!(a.listens() && a.browser.hear.made.is_none());
        a.motion(next.0, next.1);
        made(a)?;
        a.release()?;
        assert!(silent(a));
        // With Alt from the beginning, wherever the pointer is.
        hold(a, "Alt");
        a.press(from.0, from.1)?;
        assert_eq!(made(a)?.from, 0);
        a.release()?;
        // Muted tracks and clips can be heard as well.
        hold(a, "");
        Ok(())
    })?;
    a.now.session.tracks[KEYS].lane.mute = true;
    a.now.session.tracks[KEYS].lane.clips[0].off = true;
    see(&mut a);
    a.press(from.0, from.1)?;
    let show = made(&mut a)?;
    let l = &show.session.tracks[0].lane;
    assert!(!l.mute && l.clips.iter().all(|c| c.heard()));
    assert!(render(&show.session)?.iter().any(|x| x.abs() > 0.01));
    Ok(())
}

/// The keys with a clip of audio in their second bar and one of notes that
/// ends below it.
fn both() -> Result<Studio> {
    let mut a = in_roll()?;
    let s = &mut a.now.session;
    s.move_clips(&[(SOUND, 0)], BEAT as i64, |_| Some(KEYS), false)?;
    assert!(s.tracks[KEYS].lane.mixed());
    a.now.id += 1;
    Ok(a)
}

#[test]
fn either_kind_of_clip_on_one_track_is_heard_alone() -> Result<()> {
    let mut a = both()?;
    for keys in [true, false] {
        let t = &a.now.session.tracks[KEYS];
        let j = t.lane.clips.iter().position(|c| t.keys(c) == keys && !c.is_blank());
        let j = j.context("no such clip")?;
        let (start, end) = (t.lane.clips[j].start, t.lane.clips[j].end());
        nothing(&mut a, "hearing one kind", |a| {
            let mut l = Listen::new(true, false);
            l.now = Some(Heard::Clip(KEYS, j));
            a.listen_to(&mut l, None)?;
            let show = made(a)?;
            assert_eq!((show.from, show.from + show.frames), (start, end), "{keys}");
            let t = &show.session.tracks[0];
            let real: Vec<_> = t.lane.clips.iter().filter(|c| !c.is_blank()).collect();
            assert!(real.len() == 1 && t.keys(real[0]) == keys);
            assert!(render(&show.session)?.iter().any(|x| x.abs() > 0.01));
            a.listen_done(l);
            Ok(())
        })?;
    }
    Ok(())
}

/// What a clip of either kind gives alone does not depend on what else its
/// track has.
#[test]
fn clips_of_both_kinds_on_one_track_are_heard_alone() -> Result<()> {
    let mut a = studio()?;
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    let song = &mut a.now.session;
    song.copy_clips_along(&[(SOUND, 0)], 4 * BAR as i64, |_| Some(BASS), false)?;
    song.copy_clips_along(&[(BASS, 0)], 6 * BAR as i64, |_| Some(SOUND), false)?;
    a.now.id += 1;
    see(&mut a);
    let mut played = |track: usize, frame: u64| -> Result<Vec<f32>> {
        let (x, y) = at(&a, frame, track);
        hold(&mut a, "Alt");
        a.press(x, y)?;
        let show = made(&mut a)?;
        a.release()?;
        let all = render(&show.session)?;
        Ok(all[show.from as usize..(show.from + show.frames) as usize].to_vec())
    };
    let (sound, notes) = (played(SOUND, BEAT)?, played(BASS, BEAT)?);
    let (among_notes, among_sound) = (played(BASS, 5 * BAR)?, played(SOUND, 6 * BAR + BEAT)?);
    let top = |x: &[f32]| x.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(top(&sound) > 0.05 && top(&notes) > 0.05);
    assert_eq!(among_notes.len(), sound.len());
    let far = sound.iter().zip(&among_notes).fold(0f32, |m, (p, q)| m.max((p - q).abs()));
    assert!(far < 1e-6, "{far}");
    // No instrument was chosen there, so nothing plays them.
    assert_eq!((among_sound.len(), top(&among_sound)), (notes.len(), 0.));
    Ok(())
}

#[test]
fn it_ends_with_the_button_the_escape_key_and_the_focus() -> Result<()> {
    let mut a = studio()?;
    let mut out = playing(&mut a)?;
    let before = bytes(&a.now.session)?;
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    see(&mut a);
    assert_eq!(loudest(&mut a, &mut out, 20)?, 0.);
    let p = at(&a, BEAT / 2, SOUND);
    for end in ["button", "escape", "tool"] {
        a.press(p.0, p.1)?;
        // A thread makes it ready.
        let begun = Instant::now();
        while loudest(&mut a, &mut out, 1)? < 0.01 {
            assert!(begun.elapsed() < Duration::from_secs(30), "never heard");
        }
        assert!(a.listen_clip_line().is_some_and(|l| l.0 == SOUND));
        match end {
            "button" => a.release()?,
            "escape" => key(&mut a, "Esc")?,
            _ => key(&mut a, "4")?,
        }
        assert!(!a.listens(), "{end}");
        assert!(a.listen_clip_line().is_none());
        // It fades within a moment, and then there is nothing at all.
        loudest(&mut a, &mut out, 20)?;
        assert_eq!(loudest(&mut a, &mut out, 20)?, 0., "{end}");
        a.tool_pick(Editor::Arrange, Tool::Audition)?;
        a.release()?;
    }
    assert!(steps(&a) == 0 && bytes(&a.now.session)? == before);
    Ok(())
}

#[test]
fn notes_under_the_line_sound_together() -> Result<()> {
    let mut a = in_roll()?;
    let mut out = playing(&mut a)?;
    let chord = |tick, key| session::Note {
        tick,
        key,
        len: 480,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    };
    let all = vec![chord(0, 60), chord(0, 64), chord(0, 67), chord(960, 72)];
    a.now.session.tracks[KEYS].lane.clips = vec![session::Clip::blank()];
    a.now.session.lay_notes(KEYS, 0, BAR, all)?;
    a.now.id += 1;
    see(&mut a);
    a.tool_pick(Editor::Notes, Tool::Audition)?;
    let before = bytes(&a.now.session)?;
    let grid = a.roll_grid();
    let x = |a: &Studio, tick: f64| a.midi.roll.frame(a.roll_grid()).x(tick);
    let hit = Hit {
        x: grid.x,
        y: grid.y,
        w: grid.w,
        h: grid.h,
        ..find(&a, Roll(roll::Part::Grid))
    };
    a.hits = vec![hit];
    let y = grid.y + grid.h / 2.;
    let from = x(&a, 100.);
    a.press(from, y)?;
    assert_eq!(sounding(&a), [60, 64, 67]);
    assert_eq!(a.tools_rings(), 3);
    assert_eq!(a.listen_roll_line().map(|t| t.round()), Some(100.));
    assert!(loudest(&mut a, &mut out, 40)? > 0.001);
    // They last for as long as the line stays, and end where it leaves them.
    a.motion(x(&a, 300.), y);
    assert_eq!(sounding(&a), [60, 64, 67]);
    a.motion(x(&a, 700.), y);
    assert!(sounding(&a).is_empty() && a.tools_rings() == 0);
    // A quick pointer leaves nothing out.
    a.motion(x(&a, 1800.), y);
    assert_eq!(sounding(&a), [72]);
    let passed = Instant::now();
    while !sounding(&a).is_empty() {
        assert!(passed.elapsed() < Duration::from_secs(20), "it stays");
        std::thread::sleep(Duration::from_millis(2));
        a.tick()?;
    }
    a.motion(x(&a, 1000.), y);
    assert_eq!(sounding(&a), [72]);
    a.release()?;
    assert!(!a.listens() && a.tools_rings() == 0);
    assert!(steps(&a) == 0 && bytes(&a.now.session)? == before);
    Ok(())
}

#[test]
fn a_clip_plays_on_from_the_line_in_time() -> Result<()> {
    let mut a = in_roll()?;
    a.tool_pick(Editor::Notes, Tool::Audition)?;
    see(&mut a);
    let p = on(&a, 975., 62);
    let q = on(&a, 1455., 62);
    // Alt does the other of the two, whichever is set.
    for (in_time, held) in [(false, "Alt"), (true, "")] {
        a.midi.roll.tools.in_time = in_time;
        nothing(&mut a, "hearing in time", |a| {
            hold(a, held);
            a.press(p.0, p.1)?;
            let show = made(a)?;
            assert!(show.from.abs_diff(2 * BEAT) < 1_500, "{}", show.from);
            // It begins again where the line goes, in steps of the grid.
            a.motion(p.0 + 0.5, p.1);
            assert!(a.browser.hear.made.is_none());
            a.motion(q.0 + 1., q.1);
            let show = made(a)?;
            assert!(show.from.abs_diff(3 * BEAT) < 1_500, "{}", show.from);
            a.release()?;
            assert!(silent(a));
            Ok(())
        })?;
    }
    a.midi.roll.tools.in_time = true;
    hold(&mut a, "Alt");
    a.press(p.0, p.1)?;
    assert_eq!(sounding(&a), [64]);
    a.release()
}

#[test]
fn slots_and_results_are_heard_where_they_are_held() -> Result<()> {
    let mut a = studio()?;
    for t in &mut a.now.session.tracks {
        let c = t.lane.clips[0].clone();
        t.lane.slots = Some(vec![None; 16]);
        t.lane.slots.as_mut().unwrap()[1] = Some(session::Clip { start: 0, ..c });
    }
    a.action(Tab(Tab::Tools(9)))?;
    a.arrange.focus = false;
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    see(&mut a);
    let cell = |a: &Studio, i, j| middle(find(a, Grid(launch::Part::Cell(i, j))));
    let (x, y) = cell(&a, SOUND, 1);
    // Pointing at it shows the tool, as on a clip.
    a.motion(x, y);
    assert_eq!(a.tool_mark().map(|m| m.0), Some(Tool::Audition));
    hold(&mut a, "Ctrl");
    assert_eq!(a.tool_mark().map(|m| m.0), None);
    hold(&mut a, "");
    let empty = cell(&a, SOUND, 0);
    nothing(&mut a, "hearing a slot", |a| {
        a.press(x, y)?;
        assert_eq!(made(a)?.session.tracks[0].lane.name, "Sound");
        assert!(!a.live.running, "it is not launched");
        a.motion(empty.0, empty.1);
        assert!(a.status.contains("empty"));
        a.release()?;
        assert!(silent(a));
        // With the keys: the slot that has the focus.
        (a.now.track, a.live.slot) = (BASS, 1);
        key(a, "9")?;
        assert_eq!(made(a)?.session.tracks[0].lane.name, "Bass");
        a.release()
    })?;

    let dir = tempfile::tempdir()?;
    shelf::begin(&mut a, dir.path());
    a.browser_panel()?;
    shelf::search(&mut a, "Drum machine")?;
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Library(browser::Part::Row(0))));
    nothing(&mut a, "hearing a result", |a| {
        a.press(x, y)?;
        assert!(made(a)?.frames > 0);
        a.release()?;
        assert!(silent(a));
        // The pointer chooses and carries results again.
        hold(a, "Ctrl");
        a.press(x, y)?;
        assert!(!a.listens());
        a.release()
    })
}

#[test]
fn a_finger_that_rests_on_a_slot_plays_it() -> Result<()> {
    use super::super::super::touch::tests::hand;
    let mut a = studio()?;
    for t in &mut a.now.session.tracks {
        let c = t.lane.clips[0].clone();
        t.lane.slots = Some(vec![None; 16]);
        t.lane.slots.as_mut().unwrap()[1] = Some(session::Clip { start: 0, ..c });
    }
    a.prefs.set.fingers = settings::Fingers::On;
    a.prefs.set.glass = false;
    a.touch_window(1440., 900.);
    a.action(Tab(Tab::Tools(9)))?;
    a.arrange.focus = false;
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    nothing(&mut a, "a finger on a slot", |a| {
        see(a);
        let (x, y) = middle(find(a, Grid(launch::Part::Cell(BASS, 1))));
        hand(a, &format!("1000 down finger 1 {x} {y}\n1600 move finger 1 {x} {y}"))?;
        assert!(a.listens(), "{}", a.status);
        assert_eq!(made(a)?.session.tracks[0].lane.name, "Bass");
        hand(a, &format!("1700 up finger 1 {x} {y}"))?;
        assert!(silent(a) && a.play.is_none());
        Ok(())
    })
}

#[test]
fn the_clip_in_the_audio_editor_is_heard_from_the_pointer() -> Result<()> {
    let mut a = studio()?;
    a.action(Select(SOUND))?;
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    see(&mut a);
    a.tool_pick(Editor::Audio, Tool::Audition)?;
    let area = a.wave_area();
    let at = |a: &Studio, t: f64| area.x + ((t - a.wave.start) / a.wave.span) as f32 * area.w;
    let x = at(&a, BAR as f64);
    nothing(&mut a, "hearing the editor", |a| {
        a.press(x, area.y + area.h / 2.)?;
        let from = made(a)?.from;
        assert!(from.abs_diff(BAR) < 1_000, "{from}");
        a.release()?;
        assert!(silent(a));
        key(a, "Shift+9")?;
        made(a)?;
        a.release()
    })?;
    // It has nothing to spray.
    assert!(a.tool_pick(Editor::Audio, Tool::Spray).is_err());
    Ok(())
}

#[test]
fn a_key_plays_until_it_is_let_go_or_used_again() -> Result<()> {
    let mut a = studio()?;
    let mut out = playing(&mut a)?;
    let own = Some(sdl2::keyboard::Keycode::Num9);
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    (a.now.track, a.cursor) = (SOUND, BEAT);
    see(&mut a);
    // A tap plays on, and the next one ends it.
    key(&mut a, "9")?;
    a.key_up(own)?;
    assert!(a.listens());
    a.tick()?;
    assert!(a.listens());
    key(&mut a, "9")?;
    a.key_up(own)?;
    assert!(!a.listens());
    // Held for longer, it ends with the key.
    key(&mut a, "9")?;
    loudest(&mut a, &mut out, 5)?;
    std::thread::sleep(lent::TAP + Duration::from_millis(20));
    assert!(a.listens());
    // The pointer is free meanwhile.
    assert!(!a.tool_motion(10., 10.));
    a.key_up(own)?;
    assert!(!a.listens());
    Ok(())
}

#[test]
fn recordings_go_on_while_something_is_heard() -> Result<()> {
    // Nothing is edited, so the tool asks for no permission to edit.
    let mut a = studio()?;
    a.live.running = true;
    assert!(a.editable().is_err());
    a.tool_pick(Editor::Arrange, Tool::Audition)?;
    see(&mut a);
    let p = at(&a, BEAT, KEYS);
    a.press(p.0, p.1)?;
    made(&mut a)?;
    a.release()?;
    a.live.running = false;
    click(&mut a, Action::Hand(Part::Pick(Editor::Arrange, Tool::Pointer)))?;
    a.press(p.0, p.1)?;
    assert!(a.browser.hear.made.is_none());
    a.release()
}
