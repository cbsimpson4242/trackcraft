// SPDX-License-Identifier: GPL-3.0-or-later
//! The events of a clip as they are used: with every key, with the pointer in
//! the editor and in the arrangement, and drawn in every theme and scale.
use super::super::shell_tests::*;
use super::{Part, *};
use crate::session::{clips::Looping, level::Fade, stretch::{Curved, Mode}, Session};
use std::time::Duration;

#[path = "acts_tests.rs"]
mod acts_tests;
#[path = "curves_tests.rs"]
mod curves_tests;

const BEAT: u64 = 24_000;

/// Eight beats with a hit on each, cut up into one event for every beat, and a
/// second track with a tone. The editor has the keys.
fn studio() -> Result<Studio> {
    let sound = |name: &str, f: fn(u64) -> f32| {
        session::create(name.into(), |w| {
            for i in 0..8 * BEAT {
                w.write_sample(f(i))?;
                w.write_sample(f(i) * 0.8)?;
            }
            Ok(())
        })
    };
    let hits = sound("Hits", |i| {
        let t = (i % BEAT) as f32 / RATE as f32;
        let hz = 180. + 40. * (i / BEAT % 4) as f32;
        (std::f32::consts::TAU * hz * t).sin() * (-9. * t).exp() * 0.7
    })?;
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        tracks: vec![hits, sound("Tone", |i| (i as f32 * 0.02).sin() * 0.1)?],
        ..Session::default()
    };
    let cut = Op::Slice(Cut::Grid(1.), None);
    s.edit_events(0, Place::Clip(0), &[0], &cut, &Progress::default())?;
    let mut a = Studio::from_session(s, "Events".into());
    a.action(Tab(Tab::Notes))?;
    settle(&mut a)?;
    assert!(a.events_shown() && list(&a).len() == 8);
    Ok(a)
}
impl Studio {
    /// The middle of the second event in the editor, for walks through the whole
    /// program.
    pub(crate) fn second_event(&self) -> Option<(f32, f32)> {
        let shown = self.hits.iter().any(|h| h.action == Action::Event(Part::Area));
        let stage = self.events_stage().filter(|_| shown)?;
        let c = self.now.session.tracks.get(self.now.track)?.lane.clips.get(self.now.clip)?;
        let e = c.events()?.get(1)?;
        let mid = e.start as f64 + e.len as f64 / 2.;
        Some((stage.x(mid), stage.area.y + stage.area.h * 0.4))
    }
}
/// Let work in the background finish, and draw.
fn settle(a: &mut Studio) -> Result<()> {
    for _ in 0..30_000 {
        a.tick()?;
        if !a.wave_active() && !a.events_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!a.wave_active() && !a.events_active());
    see(a);
    Ok(())
}
fn clip(a: &Studio) -> Audio {
    a.now.session.tracks[0].lane.clips[0].clone()
}
fn list(a: &Studio) -> Vec<Audio> {
    clip(a).events().unwrap_or(&[]).to_vec()
}
fn starts(a: &Studio) -> Vec<u64> {
    let zero = clip(a).offset;
    list(a).iter().map(|e| e.start - zero).collect()
}
fn bytes(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    Ok(std::fs::read(path)?)
}
/// Press a key once and let go of it.
fn tap(a: &mut Studio, k: &str) -> Result<()> {
    key(a, k)?;
    a.key_up(None)?;
    settle(a)
}
fn pick(a: &mut Studio, picks: &[usize]) {
    a.events.picks = picks.to_vec();
    a.events.point = None;
    see(a);
}
/// Where something is in the editor: a frame of the clip, and a height from
/// the top of the events.
fn spot(a: &Studio, at: f64, y: f32) -> (f32, f32) {
    let s = a.events_stage().unwrap();
    (s.x(clip(a).offset as f64 + at), s.area.y + y)
}
fn pull(a: &mut Studio, from: (f32, f32), to: (f32, f32)) -> Result<()> {
    drag(a, from, to)?;
    settle(a)
}
fn twice(a: &mut Studio, (x, y): (f32, f32)) -> Result<()> {
    for n in 1..=2 {
        a.wave_clicks(n);
        a.press(x, y)?;
        a.release()?;
    }
    settle(a)
}
/// What was done is one step, and goes back and forth to the byte.
fn one_step(a: &mut Studio, before: &[u8], steps_before: usize, what: &str) -> Result<()> {
    ensure!(steps(a) == steps_before + 1, "{what} is no step: {}", a.status);
    let after = bytes(&a.now.session)?;
    ensure!(after != before, "{what} changed nothing: {}", a.status);
    a.action(Undo)?;
    settle(a)?;
    ensure!(bytes(&a.now.session)? == before, "{what} is not undone");
    a.action(Redo)?;
    settle(a)?;
    ensure!(bytes(&a.now.session)? == after, "{what} is not redone");
    Ok(())
}

type Setup = fn(&mut Studio) -> Result<()>;
/// Keys, the events they are for, the cursor in frames, and what is there first.
const EDITS: &[(&str, &[usize], u64, Setup)] = &[
    ("Ctrl+Right", &[2], 0, plain),
    ("Ctrl+Left", &[2, 5], 0, plain),
    ("Ctrl+Shift+Right", &[2], 0, plain),
    ("Ctrl+Shift+Left", &[2], 0, plain),
    ("Alt+Right", &[2], 0, plain),
    ("Alt+Left", &[2], 0, plain),
    ("Alt+Shift+Right", &[2], 0, plain),
    ("Alt+Shift+Left", &[2], 0, plain),
    ("Ctrl+Alt+Right", &[2], 0, plain),
    ("Ctrl+Alt+Left", &[2], 0, plain),
    ("Q", &[1, 2], 0, |a| tap(a, "Ctrl+Shift+Right")),
    ("W", &[1, 3], 0, plain),
    ("R", &[0, 1, 2, 3, 4, 5], 0, plain),
    ("B", &[2], 0, plain),
    ("Shift+B", &[2], 0, plain),
    ("S", &[1], 30_000, plain),
    ("C", &[0], 0, whole),
    ("Alt+C", &[1], 0, plain),
    ("Shift+C", &[1], 0, |a| {
        // Clips that begin with the song count like the song.
        let edit = Edit::Pin(36_000, 37_000);
        a.events_op(false, Op::Warp(vec![edit]), "Stretching", "Pinned")?;
        settle(a)
    }),
    ("G", &[1, 2], 0, plain),
    ("Shift+G", &[1, 3], 0, plain),
    ("D", &[2], 0, plain),
    ("Delete", &[2], 0, plain),
    ("Shift+Delete", &[2], 0, plain),
    ("Ctrl+X", &[2], 0, plain),
    ("Ctrl+V", &[2], 30_000, |a| tap(a, "Ctrl+C")),
    ("T", &[2], 0, plain),
    ("Shift+T", &[2], 0, plain),
    ("Alt+T", &[2], 0, plain),
    ("Alt+Shift+T", &[2], 0, plain),
    ("L", &[1, 2], 0, |a| {
        pick(a, &[1]);
        tap(a, "T")?;
        pick(a, &[1, 2]);
        Ok(())
    }),
    ("M", &[2], 0, plain),
    ("Shift+M", &[2], 0, |a| tap(a, "M")),
    ("Shift+F", &[2], 0, plain),
    ("Ctrl+Up", &[2], 0, plain),
    ("Ctrl+Down", &[2, 3], 0, plain),
    ("Ctrl+Shift+Up", &[2], 0, plain),
    ("Ctrl+Shift+Down", &[2], 0, plain),
    ("Ctrl+Page Up", &[2], 0, plain),
    ("Ctrl+Page Down", &[2], 0, plain),
    ("V", &[2], 0, plain),
    ("O", &[2], 0, plain),
    ("Shift+O", &[2], 0, plain),
    ("0", &[2], 0, |a| tap(a, "Ctrl+Up")),
    ("Alt+Up", &[2], 0, plain),
    ("Alt+Down", &[2], 0, plain),
    ("Alt+Shift+Up", &[2], 0, plain),
    ("Alt+Shift+Down", &[2], 0, plain),
    (".", &[2], 0, plain),
    (",", &[2], 0, plain),
    ("U", &[2, 4], 0, plain),
    ("Z", &[2], 0, plain),
    ("Shift+Z", &[2], 0, plain),
    ("A", &[1, 2], 0, plain),
    ("A", &[1], 0, plain),
    ("Ctrl+]", &[2], 0, plain),
    ("Ctrl+[", &[2], 0, |a| tap(a, "Ctrl+]")),
    ("Ctrl+Shift+]", &[2], 0, plain),
    ("Ctrl+Shift+[", &[2], 0, |a| tap(a, "Ctrl+Shift+]")),
    ("Alt+F", &[2], 0, |a| tap(a, "Ctrl+]")),
    ("Alt+Shift+F", &[2], 0, |a| tap(a, "Ctrl+Shift+]")),
    ("Enter", &[2], 60_000, |a| lane(a, Lane::Gain)),
    ("Enter", &[2], 60_000, |a| lane(a, Lane::Pan)),
    ("Enter", &[2], 60_000, |a| lane(a, Lane::Pitch)),
    ("Enter", &[2], 60_000, |a| lane(a, Lane::Onsets)),
    ("Up", &[2], 60_000, point),
    ("Down", &[2], 60_000, point),
    ("Shift+Up", &[2], 60_000, point),
    ("Shift+Down", &[2], 60_000, point),
    ("Shift+Enter", &[2], 60_000, point),
    ("Delete", &[2], 60_000, point),
    ("0", &[2], 60_000, point),
    ("Shift+U", &[2], 0, plain),
    ("P", &[2], 0, plain),
    ("X", &[2], 0, plain),
    ("K", &[2], 0, plain),
    ("Y", &[2], 0, plain),
    ("Alt+L", &[2, 3], 0, |a| tap(a, "Alt+Shift+L")),
    ("Alt+Shift+L", &[2, 3], 0, plain),
    ("Ctrl+Alt+E", &[2, 3], 0, plain),
    ("Ctrl+Alt+Shift+E", &[2], 0, plain),
    ("Ctrl+Alt+B", &[2, 3], 0, plain),
    ("Ctrl+Alt+Shift+B", &[2], 0, |a| tap(a, "Ctrl+Alt+B")),
    ("Alt+Shift+Z", &[2], 0, |a| tap(a, "Ctrl+Alt+B")),
    ("Alt+R", &[2, 3], 0, plain),
    ("Alt+Shift+R", &[2], 0, |a| tap(a, "Alt+R")),
    ("Alt+G", &[2, 3], 0, plain),
    ("Alt+Shift+G", &[2], 0, |a| tap(a, "Alt+G")),
    ("Alt+S", &[2], 0, plain),
    ("Alt+Shift+S", &[2], 0, plain),
    ("Ctrl+Alt+S", &[2], 0, plain),
    ("Ctrl+Alt+Shift+S", &[2], 0, plain),
    ("Ctrl+Shift+O", &[2], 0, |a| tap(a, "Alt+R")),
    ("Ctrl+Shift+N", &[2], 0, |a| tap(a, "Alt+Shift+L")),
    ("Ctrl+Alt+O", &[2], 0, |a| tap(a, "Alt+R")),
    ("Ctrl+Alt+Shift+O", &[2], 0, |a| {
        tap(a, "Alt+R")?;
        a.arrange.range = Some((BEAT, 3 * BEAT));
        Ok(())
    }),
    ("Ctrl+Shift+Y", &[2], 0, plain),
];
fn plain(_: &mut Studio) -> Result<()> {
    Ok(())
}
/// One event again.
fn whole(a: &mut Studio) -> Result<()> {
    tap(a, "Ctrl+A")?;
    tap(a, "G")?;
    assert_eq!(list(a).len(), 1);
    Ok(())
}
fn lane(a: &mut Studio, lane: Lane) -> Result<()> {
    for _ in 0..a.events_lanes(&a.events_scene()?).len() {
        if a.events.lane == lane {
            break;
        }
        tap(a, "E")?;
    }
    assert!(a.events.lane == lane);
    Ok(())
}
/// Two points of a pitch curve, with the second one chosen.
fn point(a: &mut Studio) -> Result<()> {
    lane(a, Lane::Pitch)?;
    for at in [54_000, 60_000] {
        (a.wave.cursor, a.cursor) = (at as f64, at);
        tap(a, "Enter")?;
    }
    assert_eq!(a.events.point, Some(1));
    Ok(())
}

/// Every key that changes something.
fn every_key(arranger: bool) -> Result<()> {
    let mut wrong = vec![];
    for (k, picks, cursor, setup) in EDITS {
        let what = format!("{k} {picks:?}");
        let run = || -> Result<()> {
            let mut a = studio()?;
            let zero = clip(&a).start;
            if arranger {
                a.arrange.focus = true;
                tap(&mut a, "Alt+I")?;
                ensure!(a.events_focused(), "{}", a.status);
            }
            pick(&mut a, picks);
            setup(&mut a).context("before it")?;
            a.wave.cursor = *cursor as f64;
            a.cursor = zero + cursor;
            see(&mut a);
            let (before, n) = (bytes(&a.now.session)?, steps(&a));
            tap(&mut a, k).context("the key")?;
            one_step(&mut a, &before, n, &what)?;
            a.now.session.check_whole()
        };
        if let Err(e) = run() {
            wrong.push(format!("{what}: {e:#}"));
        }
    }
    ensure!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}
#[test]
fn every_key_in_the_editor_is_one_step_and_undone_to_the_byte() -> Result<()> {
    every_key(false)
}
#[test]
fn every_key_in_the_arrangement_is_one_step_and_undone_to_the_byte() -> Result<()> {
    every_key(true)
}
/// No command of the events is left out above, unless it changes nothing.
#[test]
fn every_command_that_edits_is_tried() {
    for c in &commands::registry().list {
        let commands::Run::Event(k) = &c.run else { continue };
        if k.views() || c.context != commands::Context::Events {
            continue;
        }
        let tried = |d: &&str| EDITS.iter().any(|e| e.0 == *d);
        let all = c.defaults.iter().map(|d| d.to_string()).collect::<Vec<_>>();
        assert!(all.iter().any(|d| tried(&d.as_str())), "{} {all:?}", c.id);
    }
}

#[test]
fn keys_that_only_look_change_nothing() -> Result<()> {
    let mut a = studio()?;
    let before = bytes(&a.now.session)?;
    let all = "Tab Tab Shift+Tab Shift+Right Shift+Left Ctrl+A Esc Left Right Ctrl+End Ctrl+Home \
               Ctrl+A N N Shift+N J [ ] ; ' Shift+A Alt+A Alt+] Alt+[ E E E E E E Shift+E E Page_Up \
               Page_Down + - F H H Ctrl+C / / Alt+Z Ctrl+Shift+I";
    for k in all.split_whitespace() {
        tap(&mut a, &k.replace('_', " ")).with_context(|| k.to_string())?;
    }
    assert_eq!(steps(&a), 0);
    assert!(bytes(&a.now.session)? == before);
    // The cursor goes by the grid, and a choice by the events.
    tap(&mut a, "Ctrl+Home")?;
    tap(&mut a, "Right")?;
    assert_eq!(a.wave.cursor, a.wave.grid_beats() * BEAT as f64);
    a.events.picks.clear();
    tap(&mut a, "Tab")?;
    assert_eq!(a.events.picks, [1]);
    tap(&mut a, "Shift+Right")?;
    assert_eq!(a.events.picks, [1, 2]);
    Ok(())
}

#[test]
fn a_held_key_is_one_step_and_escape_takes_it_back() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[3]);
    let before = bytes(&a.now.session)?;
    let chord = |k| keymap::Chord::parse(k).unwrap();
    for k in ["Ctrl+Right", "Alt+Up", "Ctrl+Up", "."] {
        let n = steps(&a);
        key(&mut a, k)?;
        for _ in 0..4 {
            a.key(chord(k), true)?;
            a.tick()?;
        }
        key(&mut a, "Esc")?;
        a.key_up(None)?;
        settle(&mut a)?;
        assert_eq!(steps(&a), n, "{k}");
        assert!(bytes(&a.now.session)? == before, "{k}");
        key(&mut a, k)?;
        for _ in 0..4 {
            a.key(chord(k), true)?;
        }
        a.key_up(None)?;
        settle(&mut a)?;
        one_step(&mut a, &before, n, k)?;
        let e = &list(&a)[a.events.picks[0]];
        match k {
            "Ctrl+Right" => {
                let to = 3 * BEAT + (5. * a.wave.grid_beats() * BEAT as f64) as u64;
                assert!(starts(&a).contains(&to), "{:?}", starts(&a));
            }
            "Alt+Up" => assert!((20. * e.level.gain.log10() - 5.).abs() < 0.01),
            "Ctrl+Up" => assert_eq!(e.elastic.as_ref().unwrap().cents(), 500),
            _ => assert!((e.level.pan - 0.25).abs() < 0.01, "{}", e.level.pan),
        }
        // What was chosen then is chosen again.
        a.action(Undo)?;
        settle(&mut a)?;
        assert_eq!(a.events.picks, [3], "{k}");
    }
    Ok(())
}

/// A hand moves by less than it takes for a drag at first. What it holds stays
/// in it: a move, a trim, a gain, a fade and a stretch.
#[test]
fn a_drag_that_begins_slowly_is_one_all_the_same() -> Result<()> {
    let mut a = studio()?;
    let beat = BEAT as f64;
    let (edge, mid) = (3. * beat - 300., 2.5 * beat);
    let pulls: [(&str, f64, f32, (f32, f32)); 5] = [
        ("", mid, 60., (70., 0.)),
        ("", edge, 60., (-50., 0.)),
        ("", mid, 2., (0., -24.)),
        ("", 2. * beat + 300., 4., (40., 0.)),
        ("Ctrl", edge, 60., (-50., 0.)),
    ];
    for (mods, at, y, by) in pulls {
        let mut left = vec![];
        for slow in [false, true] {
            pick(&mut a, &[2]);
            let (x, y) = spot(&a, at, y);
            hold(&mut a, mods);
            a.press(x, y)?;
            if slow {
                let (dx, dy) = (by.0.signum(), by.1.signum());
                a.motion(x + dx * f32::from(by.0 != 0.), y + dy * f32::from(by.1 != 0.));
            }
            a.motion(x + by.0, y + by.1);
            a.release()?;
            hold(&mut a, "");
            settle(&mut a)?;
            assert_eq!(steps(&a), 1, "{mods} {by:?} {slow}: {}", a.status);
            left.push(list(&a));
            a.action(Undo)?;
            settle(&mut a)?;
        }
        assert!(left[0] == left[1], "{mods} {by:?}");
    }
    Ok(())
}

/// Once a clip is cut up, all of its pieces are chosen, and there is no empty
/// place left to click on.
#[test]
fn a_plain_click_keeps_one_of_several_events() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[1, 2, 3, 4]);
    let (x, y) = spot(&a, 2.5 * BEAT as f64, 60.);
    a.press(x, y)?;
    a.release()?;
    settle(&mut a)?;
    assert_eq!(a.events.picks, [2]);
    assert_eq!(steps(&a), 0);
    // A drag takes all of them along.
    pick(&mut a, &[1, 2, 3, 4]);
    pull(&mut a, (x, y), (x + 70., y))?;
    assert_eq!(a.events.picks.len(), 4);
    assert_eq!(steps(&a), 1);
    Ok(())
}

/// The same edits by hand. `strip` is the clip in the arrangement.
#[test]
fn the_pointer_does_what_keys_do_in_the_editor() -> Result<()> {
    let mut a = studio()?;
    let grid = (a.wave.grid_beats() * BEAT as f64) as u64;
    let beat = BEAT as f64;
    let mut done = 0;
    // Every edit begins with the same project, and is undone after it.
    let mut step = |a: &mut Studio, what: &str, f: &mut dyn FnMut(&mut Studio) -> Result<()>| {
        done += 1;
        let (before, n) = (bytes(&a.now.session)?, steps(a));
        f(a).with_context(|| what.to_string())?;
        hold(a, "");
        one_step(a, &before, n, what)
    };
    let back = |a: &mut Studio| -> Result<()> {
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        pick(a, &[]);
        settle(a)
    };
    step(&mut a, "move", &mut |a| {
        let (from, to) = (spot(a, 2.5 * beat, 60.), spot(a, 2.5 * beat + grid as f64 * 1.1, 60.));
        pull(a, from, to)
    })?;
    assert!(starts(&a).contains(&(2 * BEAT + grid)));
    back(&mut a)?;
    step(&mut a, "trim", &mut |a| {
        pull(a, spot(a, 3. * beat - 300., 60.), spot(a, 3. * beat - grid as f64, 60.))
    })?;
    assert_eq!((list(&a)[2].len, starts(&a)[3]), (BEAT - grid, 3 * BEAT));
    back(&mut a)?;
    step(&mut a, "trim the start", &mut |a| {
        pick(a, &[2]);
        pull(a, spot(a, 2. * beat + 300., 60.), spot(a, 2. * beat + grid as f64, 60.))
    })?;
    assert_eq!((list(&a)[2].len, starts(&a)[2]), (BEAT - grid, 2 * BEAT + grid));
    back(&mut a)?;
    step(&mut a, "stretch", &mut |a| {
        pick(a, &[2]);
        hold(a, "Ctrl");
        pull(a, spot(a, 3. * beat - 300., 60.), spot(a, 3. * beat + grid as f64, 60.))
    })?;
    assert_eq!((list(&a)[2].len, starts(&a)[3]), (BEAT + grid, 3 * BEAT + grid));
    assert_eq!(list(&a)[3].end() - clip(&a).offset, 4 * BEAT);
    back(&mut a)?;
    step(&mut a, "slide", &mut |a| {
        pick(a, &[2]);
        hold(a, "Ctrl+Alt");
        pull(a, spot(a, 2.5 * beat, 60.), spot(a, 2.6 * beat, 60.))
    })?;
    assert!(list(&a)[2].offset < 2 * BEAT + session::events::LEAD && starts(&a)[2] == 2 * BEAT);
    back(&mut a)?;
    step(&mut a, "gain", &mut |a| {
        let (x, y) = spot(a, 2.5 * beat, 2.);
        pull(a, (x, y), (x, y + 24.))
    })?;
    assert!(list(&a)[2].level.gain < 0.9);
    back(&mut a)?;
    for out in [false, true] {
        step(&mut a, "fade", &mut |a| {
            pick(a, &[2]);
            let s = a.events_stage().unwrap();
            let e = &list(a)[2];
            let x = s.grip(e, out);
            let by = if out { -40. } else { 40. };
            pull(a, (x, s.area.y + 6.), (x + by, s.area.y + 6.))
        })?;
        assert!(fade_len(&list(&a)[2], out) > 2_000);
        // A right click takes another shape.
        let s = a.events_stage().unwrap();
        let x = s.grip(&list(&a)[2], out);
        let y = s.area.y + 6.;
        step(&mut a, "fade shape", &mut |a| {
            a.secondary(x, y)?;
            settle(a)
        })?;
        let shape = list(&a)[2].level.shape;
        assert!(if out { shape.1 } else { shape.0 } != Fade::Linear);
        back(&mut a)?;
    }
    step(&mut a, "split", &mut |a| twice(a, spot(a, 2.5 * beat + 90., 60.)))?;
    assert_eq!(starts(&a)[3], 2 * BEAT + BEAT / 2);
    back(&mut a)?;
    step(&mut a, "mute", &mut |a| {
        let (x, y) = spot(a, 4.5 * beat, 60.);
        a.secondary(x, y)?;
        settle(a)
    })?;
    assert!(list(&a)[4].silent);
    back(&mut a)?;
    // A drag over empty ground chooses what it goes over, and changes nothing.
    pick(&mut a, &[2, 3]);
    tap(&mut a, "Delete")?;
    let n = steps(&a);
    let (from, to) = (spot(&a, 3.9 * beat, 60.), spot(&a, 1.5 * beat, 60.));
    pull(&mut a, from, to)?;
    assert_eq!((steps(&a), a.events.picks.clone()), (n, vec![1]));
    // Shift and a click add one.
    hold(&mut a, "Shift");
    let (x, y) = spot(&a, 5.5 * beat, 60.);
    a.press(x, y)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!(a.events.picks, [1, 3]);
    assert!(done == 12, "{done}");
    Ok(())
}

#[test]
fn curves_and_onsets_are_drawn_by_hand() -> Result<()> {
    let beat = BEAT as f64;
    for l in [Lane::Gain, Lane::Pan, Lane::Pitch, Lane::Formant] {
        let mut a = studio()?;
        pick(&mut a, &[2]);
        lane(&mut a, l)?;
        // A click adds a point, and a drag moves it.
        let (before, n) = (bytes(&a.now.session)?, steps(&a));
        let (from, to) = (spot(&a, 2.25 * beat, 30.), spot(&a, 2.25 * beat, 50.));
        pull(&mut a, from, to)?;
        one_step(&mut a, &before, n, l.name())?;
        pick(&mut a, &[2]);
        let (x, y) = spot(&a, 2.75 * beat, 20.);
        a.press(x, y)?;
        a.release()?;
        settle(&mut a)?;
        let all = |a: &Studio| points(&list(a)[2], l);
        assert_eq!(all(&a).len(), 2, "{l:?}");
        assert!(all(&a)[0].1.value < all(&a)[1].1.value);
        let place = |a: &Studio, i: usize| {
            let (s, p) = (a.events_stage().unwrap(), all(a)[i]);
            (s.x(p.0), s.y(p.1.value))
        };
        let (before, n) = (bytes(&a.now.session)?, steps(&a));
        let (from, was) = (place(&a, 1), all(&a)[1]);
        pull(&mut a, from, (from.0 - 20., from.1 + 25.))?;
        assert!(all(&a)[1].0 < was.0 && all(&a)[1].1.value < was.1.value);
        one_step(&mut a, &before, n, "point")?;
        // It never passes the point before it.
        let (from, first) = (place(&a, 1), place(&a, 0));
        pull(&mut a, from, (first.0 - 30., first.1))?;
        assert_eq!(all(&a).len(), 2);
        assert!(all(&a)[0].0 < all(&a)[1].0);
        // A right click removes it.
        let (x, y) = place(&a, 0);
        a.secondary(x, y)?;
        settle(&mut a)?;
        assert_eq!(all(&a).len(), 1, "{}", a.status);
        // Escape in the middle of a drag leaves it where it was.
        let before = bytes(&a.now.session)?;
        let (x, y) = place(&a, 0);
        a.press(x, y)?;
        a.motion(x + 9., y + 9.);
        key(&mut a, "Esc")?;
        a.release()?;
        settle(&mut a)?;
        assert!(bytes(&a.now.session)? == before);
    }
    // Onsets are found, moved, added and removed.
    let mut a = studio()?;
    whole(&mut a)?;
    lane(&mut a, Lane::Onsets)?;
    let onsets = |a: &Studio| a.events.onsets().map(|o| o.1.to_vec()).next().unwrap();
    let found = onsets(&a).len();
    assert!((7..=8).contains(&found), "{found}");
    let o = onsets(&a)[2];
    let (n, before) = (steps(&a), bytes(&a.now.session)?);
    let first = list(&a)[0].start - clip(&a).offset;
    let (from, to) = (o.at as f64, o.at as f64 + 2_000.);
    let (from, to) = (spot(&a, first as f64 + from, 60.), spot(&a, first as f64 + to, 60.));
    pull(&mut a, from, to)?;
    one_step(&mut a, &before, n, "onset")?;
    assert!(onsets(&a).iter().any(|x| x.own && x.at.abs_diff(o.at + 2_000) < 400));
    let free = spot(&a, 5.5 * beat, 60.);
    twice(&mut a, free)?;
    assert_eq!(onsets(&a).len(), found + 1);
    // Slicing takes them as they are now.
    tap(&mut a, "C")?;
    assert!(starts(&a).iter().any(|s| s.abs_diff(first + o.at + 2_000) < 400));
    // A warp marker on an onset, dragged.
    let mut a = studio()?;
    whole(&mut a)?;
    let mark = |a: &Studio, at: f64| {
        let h = find(a, Action::Event(Part::Marks));
        (spot(a, at, 0.).0, h.y + h.h / 2.)
    };
    let at = mark(&a, 3. * beat);
    twice(&mut a, at)?;
    let markers = |a: &Studio| list(a)[0].elastic.as_ref().map(|w| w.markers().to_vec());
    assert_eq!(markers(&a).unwrap().len(), 1);
    let (from, to) = (mark(&a, 3. * beat), mark(&a, 3.25 * beat));
    pull(&mut a, from, to)?;
    let m = markers(&a).unwrap()[0];
    assert!(m.1.abs_diff(3 * BEAT + BEAT / 4) < 10, "{m:?}");
    let at = mark(&a, 3.25 * beat);
    twice(&mut a, at)?;
    assert!(markers(&a).is_none_or(|m| m.is_empty()));
    Ok(())
}

#[test]
fn events_are_edited_in_the_arrangement() -> Result<()> {
    let mut a = studio()?;
    a.action(Tab(Tab::Mixer))?;
    a.pick_clips(vec![(0, 0)]);
    a.arrange.focus = true;
    a.span = 8 * BEAT;
    see(&mut a);
    // Alt+I gives them the keys, and a clip that is low gets room for them.
    tap(&mut a, "Alt+I")?;
    let strip = find(&a, Action::Event(Part::Clip(0, 0)));
    assert!(strip.h >= 12.);
    let x = |a: &Studio, at: u64| self::at(a, at, 0).0;
    let y = strip.y + strip.h / 2.;
    let (before, n) = (bytes(&a.now.session)?, steps(&a));
    let (from, to) = (x(&a, 2 * BEAT + BEAT / 2), x(&a, 3 * BEAT));
    drag(&mut a, (from, y), (to, y))?;
    settle(&mut a)?;
    one_step(&mut a, &before, n, "move")?;
    assert!(a.events_focused());
    assert!(starts(&a).contains(&(2 * BEAT + BEAT / 2)), "{:?}", starts(&a));
    // The clip itself stays where it is.
    assert_eq!(clip(&a).start, 0);
    tap(&mut a, "U")?;
    assert_eq!(list(&a).iter().filter(|e| e.silent).count(), 1);
    // A double click opens the editor, with the same event chosen.
    let at = (x(&a, 5 * BEAT + 9_000), y);
    twice(&mut a, at)?;
    assert!(a.tab == Tab::Notes && a.events_shown() && !a.events.focus);
    assert_eq!(a.events.picks.len(), 1);
    // Esc gives the keys back, step by step. Then they are for clips again.
    a.arrange.focus = true;
    tap(&mut a, "Alt+I")?;
    for _ in 0..4 {
        tap(&mut a, "Esc")?;
    }
    assert!(!a.events.focus && a.arrange.focus);
    let n = steps(&a);
    tap(&mut a, "Ctrl+D")?;
    assert_eq!(steps(&a), n + 1);
    assert_eq!(a.now.session.tracks[0].lane.clips.len(), 2);
    // A clip that nobody cut up gets its one event, and sounds the same.
    let mut a = studio()?;
    a.pick_clips(vec![(1, 0)]);
    a.now.track = 1;
    a.arrange.focus = true;
    see(&mut a);
    let mix = render(&a.now.session)?;
    tap(&mut a, "Alt+I")?;
    let c = &a.now.session.tracks[1].lane.clips[0];
    assert_eq!(c.events().map(<[_]>::len), Some(1));
    near(&render(&a.now.session)?, &mix, 0.);
    Ok(())
}

#[test]
fn events_go_to_other_tracks_and_slots_and_loop() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[1, 2]);
    tap(&mut a, "Ctrl+C")?;
    // Into the clip of the other track, over its tone.
    a.pick_clips(vec![(1, 0)]);
    (a.now.track, a.now.clip) = (1, 0);
    a.action(Tab(Tab::Notes))?;
    settle(&mut a)?;
    assert!(!a.events_shown());
    tap(&mut a, "I")?;
    assert!(a.events_shown() && steps(&a) == 0);
    a.wave.cursor = 4. * BEAT as f64;
    tap(&mut a, "Ctrl+V")?;
    let of = |a: &Studio, i: usize| a.now.session.tracks[i].lane.clips[0].clone();
    // What was there goes on behind them.
    assert_eq!(of(&a, 1).events().unwrap().len(), 4);
    let (all, one) = (render(&a.now.session)?, {
        let mut s = a.now.session.clone();
        s.tracks[0].lane.mute = true;
        render(&s)?
    });
    assert!(all.len() == one.len());
    // The hits of the second and third beat are heard at the fifth.
    let hits = |a: &Studio| {
        let mut s = a.now.session.clone();
        s.tracks[1].lane.mute = true;
        render(&s)
    };
    let (hits, mut tone) = (hits(&a)?, {
        let s = studio()?;
        let mut s = s.now.session.clone();
        s.tracks[0].lane.mute = true;
        render(&s)?
    });
    // An event that is put over others takes their place.
    let (from, n) = (BEAT as usize, 2 * BEAT as usize);
    for k in 0..n {
        tone[4 * BEAT as usize + k] = hits[from + k];
    }
    near(&one, &tone, 1e-4);

    // A slot holds the same clip. It opens in the editor and is edited there.
    let mut a = studio()?;
    let c = clip(&a);
    let mut slot = c.clone();
    slot.start = 0;
    let mut slots = vec![None; 8];
    slots[1] = Some(slot);
    a.now.session.tracks[0].lane.slots = Some(slots);
    a.live.slot = 1;
    a.slot_open()?;
    settle(&mut a)?;
    assert!(a.events_shown());
    assert_eq!(a.events_host(), Some((0, Place::Slot(1))));
    pick(&mut a, &[3]);
    let (before, n) = (bytes(&a.now.session)?, steps(&a));
    tap(&mut a, "Shift+Delete")?;
    one_step(&mut a, &before, n, "slot")?;
    let slot = a.now.session.tracks[0].lane.slot(1).unwrap().clone();
    assert_eq!((slot.events().unwrap().len(), list(&a).len()), (7, 8));

    // A loop repeats the events. A press in a later round is about the first.
    let mut a = studio()?;
    a.now.session.loop_clips(&[(0, 0)], Looping::Shown)?;
    a.now.session.resize_clips(&[(0, 0)], false, 8 * BEAT as i64)?;
    settle(&mut a)?;
    let at = spot(&a, 10.5 * BEAT as f64, 60.);
    a.secondary(at.0, at.1)?;
    settle(&mut a)?;
    assert!(list(&a)[2].silent, "{}", a.status);
    let mix = render(&a.now.session)?;
    let beat = |k: usize| {
        let of = |t: usize| mix[k * BEAT as usize + t * 100].abs();
        (0..200).map(of).fold(0f32, f32::max)
    };
    assert!(beat(2) < 0.12 && beat(10) < 0.12 && beat(3) > 0.2 && beat(11) > 0.2);
    Ok(())
}

#[test]
fn refusals_say_why_and_change_nothing() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[2]);
    let before = bytes(&a.now.session)?;
    for (k, why) in [
        ("W", "two events"),
        ("G", "two or more"),
        ("L", "two or more"),
        ("R", "two or more"),
        ("Ctrl+V", "Copy some"),
        ("Enter", "curve"),
        ("Shift+Enter", "point"),
        ("S", "inside an event"),
        ("I", "events of its own"),
    ] {
        a.wave.cursor = 0.;
        let e = key(&mut a, k).expect_err(k);
        assert!(format!("{e:#}").contains(why), "{k}: {e:#}");
        a.key_up(None)?;
    }
    pick(&mut a, &[7]);
    assert!(key(&mut a, "A").is_err() && key(&mut a, "Shift+B").is_err());
    a.key_up(None)?;
    assert!(bytes(&a.now.session)? == before && steps(&a) == 0);
    // Nothing to edit: every command says so and nothing breaks.
    a.now.session.tracks.clear();
    a.tick()?;
    for c in &commands::registry().list {
        if let commands::Run::Event(k) = c.run {
            let _ = a.events_key(k, false);
            a.key_up(None)?;
        }
    }
    Ok(())
}

/// Two takes of a clip, with a part of the first in the second. The comp is a
/// list of events, and either can be edited as what it is.
#[test]
fn takes_are_events_in_the_editor() -> Result<()> {
    use session::takes::{Pass, Take};
    let mut a = studio()?;
    let t = &mut a.now.session.tracks[0];
    t.lane.clips = vec![Audio::blank()];
    a.now.session.tracks.truncate(1);
    for x in [0.1f32, 0.2] {
        let from = a.now.session.tracks[0].append_audio(8 * BEAT, |_, out| {
            out.fill(x);
            Ok(())
        })?;
        let take = Take {
            from: Some(from),
            file: "take.wav".into(),
            ..Take::default()
        };
        let pass = Pass {
            start: 0,
            len: 8 * BEAT,
            take,
            over: false,
        };
        a.now.session.lay_passes(0, &[pass])?;
    }
    let p = Place::Clip(0);
    a.now.session.edit_takes(0, p, |t| {
        t.choose(2 * BEAT, 5 * BEAT, Some(0))?;
        Ok(vec![(2 * BEAT, 5 * BEAT)])
    })?;
    settle(&mut a)?;
    assert!(a.events_shown());
    let takes = |a: &Studio| {
        let all = list(a);
        all.iter().map(|e| e.tag.as_ref().and_then(|t| t.take)).collect::<Vec<_>>()
    };
    assert_eq!(takes(&a), [Some(1), Some(0), Some(1)]);
    let regions = |a: &Studio| {
        let t = a.now.session.takes(0, p).unwrap();
        t.regions().collect::<Vec<_>>()
    };
    pick(&mut a, &[1]);
    let (before, n) = (bytes(&a.now.session)?, steps(&a));
    a.wave.cursor = 3. * BEAT as f64;
    tap(&mut a, "S")?;
    one_step(&mut a, &before, n, "split")?;
    assert_eq!(takes(&a), [Some(1), Some(0), Some(0), Some(1)]);
    assert_eq!(regions(&a).len(), 4);
    // The takes are gone once the comp is kept, and the events are not.
    let mix = render(&a.now.session)?;
    let was = list(&a).len();
    a.now.session.flatten_takes(0, p)?;
    assert!(a.now.session.takes(0, p).is_err());
    assert_eq!(list(&a).len(), was);
    near(&render(&a.now.session)?, &mix, 0.);
    Ok(())
}

/// Pages for the pictures: the editor with each lane, its key list, a loop, a
/// slot, and the arrangement with events in use.
fn gallery(a: &mut Studio, visit: &mut dyn FnMut(&mut Studio, &str)) -> Result<()> {
    let run = |a: &mut Studio, picks: &[usize], op: Op| {
        let s = &mut a.now.session;
        s.edit_events(0, Place::Clip(0), picks, &op, &Progress::default())
    };
    let zigzag = |from: u64| {
        let at = |k: u64| Point::new(from + k * 5_000, [0.2, 0.9, 0.5, 0.7][k as usize], Shape::Linear);
        (0..4).map(at).collect::<Vec<_>>()
    };
    let e = list(a);
    run(a, &[1], Op::Curve(Param::Gain, zigzag(e[1].offset)))?;
    run(a, &[1], Op::Curve(Param::Pan, zigzag(e[1].offset)))?;
    run(a, &[1], Op::Warp(vec![Edit::Mode(Mode::Stretch), Edit::Pitch(700)]))?;
    let from = e[1].offset - session::events::LEAD.min(e[1].offset);
    run(a, &[1], Op::Warp(vec![Edit::Glide(zigzag(from)), Edit::Throat(zigzag(from))]))?;
    let held = Edit::Curve(Curved::Formants, zigzag(from));
    run(a, &[1], Op::Warp(vec![held, Edit::Curve(Curved::Sense, zigzag(from))]))?;
    run(a, &[3], Op::Mute(Some(true)))?;
    run(a, &[4], Op::SetGain(0.5))?;
    run(a, &[4], Op::Name("A long name for one of these events".into()))?;
    run(a, &[5], Op::Color(3))?;
    run(a, &[4, 5], Op::Cross(Cross { len: 6_000, shape: Fade::Power }))?;
    run(a, &[0], Op::Fade { out: true, len: 9_000, shape: Fade::Smooth })?;
    settle(a)?;
    a.events.picks = vec![1];
    for l in a.events_lanes(&a.events_scene()?) {
        a.events.lane = l;
        a.events.point = l.curved().then_some(1);
        settle(a)?;
        visit(a, l.name());
    }
    a.events.lane = Lane::Events;
    a.events.point = None;
    acts_tests::dress(a)?;
    a.events.panel = Side::Operators;
    a.events.picks = vec![1, 2, 5];
    settle(a)?;
    visit(a, "operators");
    a.events.panel = Side::Event;
    a.events.picks = vec![2, 4];
    for k in 0..2 {
        a.wave.zoom(0.1, 5. * BEAT as f64, a.events_scene()?.limits());
        settle(a)?;
        visit(a, ["close", "closer"][k]);
    }
    a.events.help = true;
    visit(a, "keys");
    a.events.help = false;
    a.wave.whole = true;
    a.now.session.loop_clips(&[(0, 0)], Looping::Shown)?;
    a.now.session.resize_clips(&[(0, 0)], false, 5 * BEAT as i64)?;
    a.arrange.focus = true;
    a.events_enter()?;
    settle(a)?;
    visit(a, "arrangement");
    a.events.lane = Lane::Gain;
    a.events.picks = vec![1];
    visit(a, "arrangement curve");
    a.events.lane = Lane::Events;
    Ok(())
}

/// Contrast and scale. Without optimization there is time for two.
#[cfg(not(debug_assertions))]
const SCALES: [(i8, f32); 5] = [(0, 1.), (3, 1.), (0, 1.25), (0, 1.5), (0, 2.)];
#[cfg(debug_assertions)]
const SCALES: [(i8, f32); 2] = [(3, 1.), (0, 1.25)];

#[test]
fn events_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::{
        paint::audit,
        theme::{self, Theme},
    };
    let fonts = fonts();
    let mut poor = vec![];
    let mut count = 0;
    for theme in Theme::ALL {
        for (contrast, scale) in SCALES {
            for size in SIZES {
                let (w, h) = (size.0 as f32, size.1 as f32);
                let mut a = studio()?;
                a.dress(theme, contrast);
                gallery(&mut a, &mut |a, page| {
                    a.tick().unwrap();
                    a.refresh_tools(h);
                    let what = format!("{theme:?} {contrast} {scale} {page}");
                    let size = ((w * scale) as i32, (h * scale) as i32);
                    let mut surface = skia_safe::surfaces::raster_n32_premul(size).unwrap();
                    surface.canvas().scale((scale, scale));
                    let mut hits = vec![];
                    audit::begin();
                    let mut d = crate::paint::Draw {
                        canvas: surface.canvas(),
                        fonts: &fonts,
                        hits: &mut hits,
                        sx: scale,
                        sy: scale,
                    };
                    crate::workspace::draw(&mut d, &a.view(), w, h);
                    a.hits = hits;
                    for (text, color, r) in audit::end() {
                        count += 1;
                        if color != theme::FAINT && r < 4.5 {
                            poor.push(format!("{r:.2} {what}: {text}"));
                        }
                    }
                    let out = |x: &&Hit| {
                        x.x < -0.1 || x.y < -0.1 || x.x + x.w > w + 0.1 || x.y + x.h > h + 0.1
                    };
                    poor.extend(a.hits.iter().filter(out).map(|x| format!("{what}: {x:?}")));
                    // Controls keep a size to hit, and lie beside each other.
                    let own = |h: &&Hit| matches!(h.action, Action::Event(Part::Do(_) | Part::Knob(_)));
                    let all: Vec<&Hit> = a.hits.iter().filter(own).collect();
                    for (i, x) in all.iter().enumerate() {
                        assert!(x.w >= 60. && x.h >= 13. || page == "keys", "{what}: {x:?}");
                        for y in &all[i + 1..] {
                            let apart = x.x + x.w <= y.x || y.x + y.w <= x.x;
                            let apart = apart || x.y + x.h <= y.y || y.y + y.h <= x.y;
                            assert!(apart, "{what}: {x:?} {y:?}");
                        }
                    }
                    let strips = a.hits.iter().filter(|h| matches!(h.action, Action::Event(Part::Clip(..))));
                    assert!(strips.count() > 0 || !page.starts_with("arr"), "{what}");
                })?;
            }
        }
    }
    poor.sort();
    poor.dedup();
    assert!(count > 5_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}

/// Frames of the window and edits of thousands of events, beside those of as
/// many clips.
#[test]
#[ignore = "measures the speed of drawing and editing thousands of events"]
fn thousands_of_events_are_drawn_and_edited_as_quickly_as_clips() -> Result<()> {
    use crate::audio::event_tests::{pieces, timed};
    let fonts = fonts();
    let (w, h) = (1440, 900);
    let mut surface = skia_safe::surfaces::raster_n32_premul((w, h)).unwrap();
    for (tracks, each) in [(1, 2_000), (10, 2_000)] {
        for joined in [false, true] {
            let s = pieces(tracks, each, joined)?;
            let all = s.end();
            let mut a = Studio::from_session(s, "Pieces".into());
            let mut frame = |a: &mut Studio| {
                a.tick()?;
                a.refresh_tools(h as f32);
                let mut hits = vec![];
                let mut d = crate::paint::Draw {
                    canvas: surface.canvas(),
                    fonts: &fonts,
                    hits: &mut hits,
                    sx: 1.,
                    sy: 1.,
                };
                crate::workspace::draw(&mut d, &a.view(), w as f32, h as f32);
                a.hits = hits;
                Ok(())
            };
            a.arrange.focus = true;
            let mut times = vec![];
            for (tab, span) in [
                (Tab::Mixer, all),
                (Tab::Mixer, all / 40),
                (Tab::Notes, all),
                (Tab::Notes, all / 40),
            ] {
                a.action(Tab(tab))?;
                a.span = span;
                a.wave.whole = span == all;
                a.wave.span = span as f64;
                // Until nothing is worked out beside the program any more.
                let end = Instant::now() + Duration::from_secs(60);
                frame(&mut a)?;
                while a.animating() {
                    assert!(Instant::now() < end, "{tab:?} never rests");
                    std::thread::sleep(Duration::from_millis(5));
                    frame(&mut a)?;
                }
                frame(&mut a)?;
                times.push(timed(21, || frame(&mut a))?);
            }
            // One edit, from the key to the frame that shows it.
            a.action(Tab(Tab::Notes))?;
            a.arrange.focus = !joined;
            let mut k = 0;
            let edit = timed(11, || {
                k += 90;
                if joined {
                    a.events.picks = vec![k];
                    a.events_command(Key::Mute)?;
                } else {
                    a.pick_clips(vec![(0, k)]);
                    key(&mut a, "M")?;
                }
                while a.wave.working() {
                    a.tick()?;
                    std::thread::yield_now();
                }
                frame(&mut a)
            })?;
            println!(
                "{} {}: a frame with all of them in {:.1} ms, close in {:.1} ms, with the editor \
                 {:.1} ms, close {:.1} ms, one muted and drawn in {edit:.1} ms",
                tracks * each as usize,
                if joined { "events" } else { "clips" },
                times[0],
                times[1],
                times[2],
                times[3],
            );
        }
    }
    Ok(())
}

/// With a curve over the clips, the pointer finds the curve below their
/// titles. Only a clip whose events have the keys keeps it for these.
#[test]
fn events_under_a_curve_have_the_pointer_while_they_have_the_keys() -> Result<()> {
    use crate::audio::automation::{self as auto, Owner, Param};
    use strands::Part as Lane_;
    let mut a = studio()?;
    let (first, p) = (Owner::Track(0), Param::Volume);
    let v = |at, v| Point::new(at, v, Shape::Linear);
    auto::store(&mut a.now.session, first, &p, vec![v(0, 0.9), v(6 * BEAT, 0.5)])?;
    a.strand_show(first, p.clone())?;
    a.strand_cover()?;
    a.arrange.strands.focus = false;
    (a.start, a.span) = (0, 12 * BEAT);
    a.arrange.heights.iter().for_each(|h| assert!(*h > 0.));
    see(&mut a);
    let n = a.arrange.strands.seen.iter().position(|s| s.place.cover);
    let n = n.context("no curve over the clips")?;
    let graph = Action::Arrange(arrange::Part::Strand(Lane_::Graph(n as u16)));
    let (x, y) = {
        let h = find(&a, graph);
        // Over the third event, where its gain is dragged at the top.
        (h.x + h.w * 2.5 / 12., h.y + 3.)
    };
    assert_eq!(a.hit(x, y).unwrap().action, graph);
    a.arrange.focus = true;
    a.events_enter()?;
    settle(&mut a)?;
    assert_eq!(a.events_on_top(), Some((0, 0)));
    assert_eq!(a.hit(x, y).unwrap().action, Action::Event(Part::Clip(0, 0)));
    // Behind the end of the clip the curve has the pointer still.
    let far = find(&a, graph);
    assert!(far.x > x && a.hit(far.x + far.w - 20., y).unwrap().action == graph);
    // Its title, and everything else, is as it was once the keys leave.
    a.events.focus = false;
    see(&mut a);
    assert_eq!(a.hit(x, y).unwrap().action, graph);
    Ok(())
}
#[test]
fn a_curve_of_an_event_can_be_an_s() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[2]);
    lane(&mut a, Lane::Gain)?;
    for at in [54_000, 60_000] {
        (a.wave.cursor, a.cursor) = (at as f64, at);
        tap(&mut a, "Enter")?;
    }
    a.events.point = Some(0);
    let shape = |a: &Studio| {
        let e = &list(a)[2];
        e.curves.iter().find(|c| c.param == Param::Gain).map(|c| c.points[0].shape)
    };
    let mut seen = vec![];
    for _ in 0..5 {
        a.events_key(Key::Bend, false)?;
        settle(&mut a)?;
        seen.push(shape(&a).context("no curve")?);
    }
    assert!(seen.contains(&Shape::smooth(0.5)), "{seen:?}");
    assert!(seen.contains(&Shape::Hold) && seen.contains(&Shape::Linear), "{seen:?}");
    Ok(())
}
