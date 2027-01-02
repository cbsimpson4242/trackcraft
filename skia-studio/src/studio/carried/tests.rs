// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves of notes and events as they are used: with every key, with the
//! pointer in the piano roll and over events, for settings chosen from the list
//! or by moving them, and drawn in every theme and scale.
use super::super::{keymap::Chord, shell_tests::*};
use super::{Key, Part, *};
use crate::{
    audio::routing::Send,
    session::{edits::Cut, stretch::Progress, Note, Sequence, Session},
};
use std::time::Duration;

const BEAT: u64 = 24_000;
/// The least that a control has across and down.
const LEAST: (f32, f32) = (60., 12.);

/// A track of four notes with a send, a second one, and eight beats of audio
/// cut up into an event for every beat.
fn stage() -> Result<Studio> {
    let track = |name: &str, first: u8| {
        let mut q = Sequence::new(120, 2);
        q.notes = (0..4)
            .map(|k| Note {
                tick: k * PPQ,
                key: first + 2 * k as u8,
                len: PPQ,
                velocity: 90,
                expression: Default::default(),
                ops: Default::default(),
            })
            .collect();
        session::sequence_track(name.into(), q, Voice::Saw, 0, &[])
    };
    let sound = session::create("Hits".into(), |w| {
        for i in 0..8 * BEAT {
            let x = (i as f32 * 0.03).sin() * (-((i % BEAT) as f32) / 6_000.).exp() * 0.6;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        tracks: vec![track("Lead", 60)?, track("Pad", 48)?, sound],
        ..Session::default()
    };
    let bus = s.routing.add("Echo")?;
    for t in [0, 2] {
        let send = Send {
            bus,
            level: 0.5,
            pre: false,
        };
        s.tracks[t].lane.routing.sends.push(send);
    }
    let cut = Op::Slice(Cut::Grid(1.), None);
    s.edit_events(2, Place::Clip(0), &[0], &cut, &Progress::default())?;
    let mut a = Studio::from_session(s, "Curves".into());
    a.action(Action::Tab(Tab::Notes))?;
    settle(&mut a)?;
    assert!(a.roll_ready());
    Ok(a)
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
/// Both places where curves are edited.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Roll,
    Events,
}
/// The editor with the first notes or events chosen, and the keys.
fn open(at: At, count: usize) -> Result<Studio> {
    let mut a = stage()?;
    if at == At::Events {
        a.now.track = 2;
        settle(&mut a)?;
        assert!(a.events_shown());
    }
    pick(&mut a, count);
    a.action(Action::Carried(Part::Do(Key::Open)))?;
    see(&mut a);
    assert!(a.carried_shown() && a.carried_focused(), "{}", a.status);
    assert_eq!(a.carried().all.len(), count);
    Ok(a)
}
fn pick(a: &mut Studio, count: usize) {
    if a.roll_ready() {
        a.midi.roll.choose_first(count);
    } else {
        a.events.picks = (0..count).collect();
        a.events.point = None;
    }
    see(a);
}
/// With a curve for the volume on all of them, which rises.
fn rising(at: At, count: usize) -> Result<Studio> {
    let mut a = open(at, count)?;
    a.carried_new(Owner::Track(a.now.track), Param::Volume)?;
    tap(&mut a, "F")?;
    assert_eq!(times(&a), [(0, 0.5), (480, 1.)]);
    Ok(a)
}
/// Press a key once and let go of it.
fn tap(a: &mut Studio, k: &str) -> Result<()> {
    key(a, k)?;
    a.key_up(None)?;
    settle(a)
}
fn taps(a: &mut Studio, all: &str) -> Result<()> {
    all.split_whitespace().try_for_each(|k| tap(a, &k.replace('_', " ")))
}
fn bytes(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    Ok(std::fs::read(path)?)
}
/// What the notes or events of the open track carry, in their order.
fn carries(a: &Studio) -> Vec<Carry> {
    let t = &a.now.session.tracks[a.now.track];
    match t.sequence() {
        Ok(q) => q.notes.iter().map(|n| n.expression.carry).collect(),
        Err(_) => t.lane.clips[0].events().unwrap_or(&[]).iter().map(|e| e.carry()).collect(),
    }
}
/// The shown curve.
fn now(a: &Studio) -> Trace {
    a.carried().trace.expect("a curve")
}
fn times(a: &Studio) -> Vec<(u64, f32)> {
    now(a).points.iter().map(|p| (p.at, p.value)).collect()
}
/// What is done is one step, and goes back and forth to the byte.
fn one_step(a: &mut Studio, what: &str, f: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    settle(a)?;
    let (before, count) = (bytes(&a.now.session)?, steps(a));
    f(a).with_context(|| what.to_string())?;
    settle(a)?;
    let chosen = a.carried().all.len();
    ensure!(steps(a) == count + 1, "{what} is {} steps: {}", steps(a) - count, a.status);
    let after = bytes(&a.now.session)?;
    ensure!(after != before, "{what} changed nothing: {}", a.status);
    a.action(Action::Undo)?;
    settle(a)?;
    ensure!(bytes(&a.now.session)? == before, "{what} is not undone");
    a.action(Action::Redo)?;
    settle(a)?;
    ensure!(bytes(&a.now.session)? == after, "{what} is not redone");
    // Undo in the piano roll chooses the notes that it changed.
    pick(a, chosen);
    Ok(())
}
fn canvas(a: &mut Studio) -> Canvas {
    see(a);
    a.carried_canvas().expect("a place for curves")
}
/// Where a time and a value of the shown curve are, on the chosen one with this
/// place among them.
fn spot(a: &mut Studio, k: usize, time: f64, value: f32) -> (f32, f32) {
    let g = canvas(a);
    let (h, t) = (a.carried().all[k], now(a));
    (g.x(h.place(&t, time)), g.y(value))
}

type Setup = fn(&mut Studio) -> Result<()>;
fn plain(_: &mut Studio) -> Result<()> {
    Ok(())
}
fn first(a: &mut Studio) -> Result<()> {
    tap(a, "Right")
}
fn copied(a: &mut Studio) -> Result<()> {
    taps(a, "Ctrl+C Ctrl+Down")
}
/// Two curves that are not the same.
fn apart(a: &mut Studio) -> Result<()> {
    pick(a, 1);
    tap(a, "Ctrl+Up")?;
    pick(a, 2);
    assert_eq!(a.carried().same, [0]);
    Ok(())
}
/// Every key that edits, and what comes before it.
const EDITS: &[(&str, Setup)] = &[
    ("Shift+Delete", plain),
    ("Ctrl+Shift+Delete", plain),
    ("E", apart),
    ("Ctrl+V", copied),
    ("N", first),
    ("Delete", first),
    ("Up", first),
    ("Down", first),
    ("Shift+Up", first),
    ("Shift+Down", first),
    ("Ctrl+Right", first),
    ("Ctrl+Left", |a| taps(a, "Left")),
    ("Ctrl+Shift+Right", first),
    ("Ctrl+Shift+Left", |a| taps(a, "Left")),
    ("S", first),
    ("Shift+S", plain),
    ("Alt+Up", first),
    ("Alt+Down", first),
    ("F", plain),
    ("Shift+F", plain),
    ("Ctrl+Up", plain),
    ("Ctrl+Down", plain),
    ("Ctrl+Shift+Up", plain),
    ("Ctrl+Shift+Down", plain),
    ("Alt+Right", plain),
    ("Alt+Left", plain),
    ("Alt+Shift+Right", plain),
    ("Alt+Shift+Left", plain),
    ("C", plain),
    ("O", plain),
    ("T", plain),
];

#[test]
fn every_key_is_one_step_and_undone_to_the_byte() -> Result<()> {
    for at in [At::Roll, At::Events] {
        for (k, setup) in EDITS {
            let mut a = rising(at, 2)?;
            setup(&mut a)?;
            one_step(&mut a, &format!("{at:?} {k}"), |a| tap(a, k))?;
            // The others keep what they have.
            assert!(carries(&a)[2..].iter().all(Carry::is_empty), "{at:?} {k}");
        }
    }
    Ok(())
}
#[test]
fn every_command_that_edits_is_tried() {
    let map = keymap::Keymap::default();
    let tried: Vec<Chord> = EDITS.iter().map(|e| Chord::parse(e.0).unwrap()).collect();
    for (k, c) in commands::registry().list.iter().enumerate() {
        let commands::Run::Carried(run) = c.run else { continue };
        if c.context == commands::Context::Carried && !run.views() {
            let some = map.keys(k).iter().any(|k| tried.contains(k));
            assert!(some, "{} is not tried", c.id);
        }
    }
}
#[test]
fn keys_that_only_look_change_nothing() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 2)?;
        a.carried_new(Owner::Track(a.now.track), Param::Balance)?;
        settle(&mut a)?;
        let (before, count) = (bytes(&a.now.session)?, steps(&a));
        taps(&mut a, "Page_Up")?;
        assert_eq!(now(&a).to, Param::Volume);
        taps(&mut a, "Page_Down")?;
        assert_eq!(now(&a).to, Param::Balance);
        taps(&mut a, "Page_Down Right")?;
        assert_eq!(a.carried.chosen, [0]);
        taps(&mut a, "Right")?;
        assert_eq!(a.carried.chosen, [480]);
        taps(&mut a, "Shift+Left")?;
        assert_eq!(a.carried.chosen, [0, 480]);
        taps(&mut a, "Esc")?;
        assert!(a.carried.chosen.is_empty() && a.carried_focused());
        taps(&mut a, "Ctrl+A Shift+Right Ctrl+C H")?;
        assert!(a.carried.help && a.carried.copies() == 2);
        taps(&mut a, "Esc M")?;
        assert!(!a.carried.help && a.carried.learning());
        taps(&mut a, "M A Esc")?;
        assert!(!a.carried.learning() && !a.carried_choosing());
        // The last one gives the keys back, and the curves stay.
        taps(&mut a, "Esc Esc")?;
        assert!(!a.carried_focused() && a.carried_shown());
        a.action(Action::Carried(Part::Do(Key::Open)))?;
        assert!(a.carried_focused() && a.carried_shown());
        a.action(Action::Carried(Part::Do(Key::Open)))?;
        assert!(!a.carried_focused() && !a.carried_shown());
        settle(&mut a)?;
        assert!(bytes(&a.now.session)? == before && steps(&a) == count, "{at:?}");
    }
    Ok(())
}
#[test]
fn a_held_key_is_one_step_and_escape_takes_it_back() -> Result<()> {
    for at in [At::Roll, At::Events] {
        for k in ["Down", "Ctrl+Up", "Alt+Right", "Ctrl+Right"] {
            let mut a = rising(at, 2)?;
            tap(&mut a, "Right")?;
            let chord = Chord::parse(k).unwrap();
            let held = |a: &mut Studio| -> Result<()> {
                (0..6).try_for_each(|n| a.key(chord, n > 0))?;
                see(a);
                Ok(())
            };
            let (before, count) = (bytes(&a.now.session)?, steps(&a));
            held(&mut a)?;
            // All that is there is a draft, which shows.
            let old = carries(&a)[0].traces()[0].clone();
            assert!(now(&a) != old && steps(&a) == count, "{at:?} {k}");
            tap(&mut a, "Esc")?;
            assert!(now(&a) == old && steps(&a) == count, "{at:?} {k}");
            assert!(bytes(&a.now.session)? == before && a.carried.chosen == [0]);
            one_step(&mut a, k, |a| {
                held(a)?;
                a.key_up(None)
            })?;
        }
    }
    let mut a = rising(At::Roll, 1)?;
    let up = Chord::parse("Ctrl+Up").unwrap();
    (0..6).try_for_each(|n| a.key(up, n > 0))?;
    a.key_up(None)?;
    assert!((now(&a).amount - 0.8).abs() < 1e-6);
    // Points stop at the ends, all of them together.
    taps(&mut a, "Ctrl+A Ctrl+Right Up")?;
    assert_eq!(times(&a), [(0, 0.51), (480, 1.)]);
    Ok(())
}

#[test]
fn the_pointer_edits_curves() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 2)?;
        a.snap = false;
        // A click adds a point, and the same press moves it. Every note and
        // event shows the curve, so any of them will do.
        let (p, q) = (spot(&mut a, 1, 240., 0.9), spot(&mut a, 1, 300., 0.3));
        one_step(&mut a, "a new point", |a| drag(a, p, q))?;
        let new = times(&a)[1];
        assert!(new.0.abs_diff(300) < 6 && (new.1 - 0.3).abs() < 0.02, "{at:?} {new:?}");
        assert_eq!(a.carried.chosen, [new.0]);
        let both = carries(&a);
        assert!(both[0] == both[1] && both[2].is_empty());
        // The flag at the end lies to the left of it.
        let (mut p, q) = (spot(&mut a, 1, 480., 0.1), spot(&mut a, 1, 360., 0.1));
        p.0 -= 3.;
        one_step(&mut a, "the end", |a| drag(a, p, q))?;
        assert!(now(&a).len.abs_diff(360) < 6, "{at:?} {}", now(&a).len);
        // A frame, and then all of these at once.
        let (p, q) = (spot(&mut a, 0, 200., 0.05), spot(&mut a, 0, 420., 0.95));
        hold(&mut a, "Shift");
        let count = steps(&a);
        drag(&mut a, p, q)?;
        hold(&mut a, "");
        assert!(steps(&a) == count && !a.carried.chosen.is_empty(), "{}", a.status);
        let t = now(&a);
        let some = t.points[1];
        let (p, q) = (spot(&mut a, 0, some.at as f64, some.value), spot(&mut a, 0, some.at as f64, 0.5));
        one_step(&mut a, "points", |a| drag(a, p, q))?;
        assert!((times(&a)[1].1 - 0.5).abs() < 0.02);
        // Alt bends the way between two points.
        let (p, q) = (spot(&mut a, 0, 100., 0.9), spot(&mut a, 0, 100., 0.6));
        hold(&mut a, "Alt");
        one_step(&mut a, "a bend", |a| drag(a, p, q))?;
        hold(&mut a, "");
        assert!(matches!(now(&a).points[0].shape, Shape::Curve(b) if b.abs() > 0.1));
        // Ctrl draws, and leaves the points that a hand means.
        let (p, q) = (spot(&mut a, 0, 20., 0.9), spot(&mut a, 0, 340., 0.1));
        hold(&mut a, "Ctrl");
        one_step(&mut a, "a line", |a| {
            a.press(p.0, p.1)?;
            for k in 1..=60 {
                let t = k as f32 / 60.;
                a.motion(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
            }
            a.release()
        })?;
        hold(&mut a, "");
        let line = now(&a);
        assert!(line.points.len() < 12, "{:?}", line.points);
        assert!((line.points[1].value - 0.9).abs() < 0.05);
        // A right click takes a point away.
        let gone = line.points[1];
        let p = spot(&mut a, 0, gone.at as f64, gone.value);
        one_step(&mut a, "a point removed", |a| a.secondary(p.0, p.1))?;
        assert_eq!(now(&a).points.len(), line.points.len() - 1);
        // Escape ends a drag without a trace.
        let (before, count) = (bytes(&a.now.session)?, steps(&a));
        a.press(p.0, p.1)?;
        a.motion(p.0 + 30., p.1 + 10.);
        key(&mut a, "Esc")?;
        a.motion(p.0 + 40., p.1 + 10.);
        a.release()?;
        settle(&mut a)?;
        assert!(bytes(&a.now.session)? == before && steps(&a) == count, "{at:?}");
    }
    Ok(())
}
#[test]
fn points_go_to_the_grid_unless_that_is_off() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 1)?;
        assert!(a.snap);
        let grid = match at {
            At::Roll => u64::from(a.midi.roll.grid),
            At::Events => (a.wave.grid_beats() * PPQ as f64) as u64,
        };
        let (p, q) = (spot(&mut a, 0, 200., 0.9), spot(&mut a, 0, grid as f64 + 14., 0.8));
        drag(&mut a, p, q)?;
        settle(&mut a)?;
        assert_eq!(times(&a)[1].0, grid.min(480), "{at:?}");
    }
    Ok(())
}
#[test]
fn values_are_turned_with_the_pointer_and_buttons_do_what_keys_do() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 2)?;
        tap(&mut a, "Right")?;
        for dial in [Dial::Amount, Dial::Length, Dial::Value, Dial::Bend] {
            see(&mut a);
            let (x, y) = middle(find(&a, Action::Carried(Part::Knob(dial))));
            one_step(&mut a, &format!("{dial:?}"), |a| drag(a, (x, y), (x, y - 40.)))?;
        }
        let t = now(&a);
        assert!((t.amount - 0.7).abs() < 1e-5 && t.len > 480 && t.points[0].value > 0.55);
        for k in [Key::Clock, Key::Loop, Key::Steady, Key::Figure(1), Key::Shape(1)] {
            one_step(&mut a, &format!("{k:?}"), |a| {
                click(a, Action::Carried(Part::Do(k)))?;
                go_on(a)
            })?;
            assert!(a.carried_focused());
        }
        let t = now(&a);
        assert!(t.seconds && t.loops && carries(&a)[0].steady());
        // To the right it goes back.
        let was = figure_name(&t);
        see(&mut a);
        let p = middle(find(&a, Action::Carried(Part::Do(Key::Figure(1)))));
        a.press(p.0, p.1)?;
        a.release()?;
        if a.desk.choices.as_ref().is_some_and(|c| c.now.is_none()) {
            // A drawn one is none of them, and a step goes to the second.
            a.choices_go(1)?;
            key(&mut a, "Enter")?;
        }
        go_on(&mut a)?;
        see(&mut a);
        a.secondary(p.0, p.1)?;
        assert_eq!(figure_name(&now(&a)), if was == "Drawn" { "Flat" } else { was });
        one_step(&mut a, "removed", |a| click(a, Action::Carried(Part::Do(Key::Drop))))?;
        assert!(a.carried().list.is_empty());
    }
    Ok(())
}

#[test]
fn a_setting_is_chosen_from_the_list() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = open(at, 3)?;
        // By keys.
        let count = steps(&a);
        key(&mut a, "A")?;
        see(&mut a);
        assert!(a.carried_choosing());
        let all = a.carried_found();
        // Only what notes play in voices of their own is marked.
        assert_eq!(all.iter().any(|i| i.alone), at == At::Roll);
        assert!(all.iter().all(|i| !i.name.is_empty() && !i.group.is_empty() && !i.used));
        a.type_text("echo")?;
        let found = a.carried_found();
        assert!(found.len() == 1 && matches!(found[0].to, Param::Send(_)), "{at:?}");
        assert_eq!(steps(&a), count);
        key(&mut a, "Enter")?;
        settle(&mut a)?;
        assert_eq!(steps(&a), count + 1);
        assert!(carries(&a)[..3].iter().all(|c| matches!(c.traces(), [t] if t.to == found[0].to)));
        assert!(now(&a).len == 480 && !a.carried_choosing());
        // By pointer, with the filter as it is.
        one_step(&mut a, "chosen", |a| {
            click(a, Action::Carried(Part::Do(Key::Choose)))?;
            see(a);
            let at = a.carried_found().iter().position(|i| i.to == Param::Volume);
            click(a, Action::Carried(Part::Pick(at.unwrap() as u16)))
        })?;
        assert!(a.carried().list.len() == 2 && now(&a).to == Param::Volume);
        // A press beside it puts it away, and Escape does.
        click(&mut a, Action::Carried(Part::Do(Key::Choose)))?;
        see(&mut a);
        assert!(a.carried_found().iter().any(|i| i.used));
        click(&mut a, Action::Play)?;
        assert!(!a.carried_choosing() && a.play.is_none());
        keys(&mut a, "A Down Down Up Esc")?;
        assert!(!a.carried_choosing() && a.carried().list.len() == 2);
        // Pages of it, and what is not there.
        key(&mut a, "A")?;
        a.type_text("nothing of this name")?;
        see(&mut a);
        assert!(key(&mut a, "Enter").is_err() && a.carried_choosing());
        key(&mut a, "Esc")?;
    }
    Ok(())
}
#[test]
fn the_control_that_is_moved_gets_a_curve() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = open(at, 2)?;
        let track = a.now.track;
        a.arrange.strands.touched = Some((Owner::Track(track), Param::Balance));
        tap(&mut a, "M")?;
        settle(&mut a)?;
        assert!(a.carried.learning() && a.carried().list.is_empty(), "what was moved before");
        // Some page further on.
        a.action(Action::Tab(Tab::Mixer))?;
        see(&mut a);
        let hit = find(&a, Action::Volume(track));
        let (x, y) = middle(hit);
        let before = a.now.session.tracks[track].lane.volume;
        a.press(x, y)?;
        a.motion(x, y - 20.);
        a.tick()?;
        assert!(a.carried.learning(), "the hand has not let go");
        a.release()?;
        settle(&mut a)?;
        assert!(!a.carried.learning() && a.tab == Tab::Mixer, "{}", a.status);
        assert_ne!(a.now.session.tracks[track].lane.volume, before);
        assert!(carries(&a)[..2].iter().all(|c| c.trace(&Param::Volume).is_some()));
        assert!(carries(&a)[2].is_empty());
        a.action(Action::Tab(Tab::Notes))?;
        settle(&mut a)?;
        assert_eq!(now(&a).to, Param::Volume);
        // It is not waited for on another track.
        tap(&mut a, "M")?;
        a.now.track = 1;
        a.tick()?;
        assert!(!a.carried.learning());
    }
    Ok(())
}

#[test]
fn curves_that_differ_are_edited_one_by_one_until_they_are_the_same() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 3)?;
        apart(&mut a)?;
        pick(&mut a, 4);
        // The first one leads, two are the same, and one has none.
        assert!((now(&a).amount - 0.55).abs() < 1e-6);
        tap(&mut a, "Ctrl+Up")?;
        let of = |a: &Studio, k: usize| carries(a)[k].trace(&Param::Volume).map(|t| t.amount);
        let all: Vec<_> = (0..4).map(|k| of(&a, k)).collect();
        assert_eq!(all, [Some(0.6), Some(0.5), Some(0.5), None]);
        // A press on another one goes over to it, and to its like.
        let p = spot(&mut a, 2, 240., 0.2);
        one_step(&mut a, "a point on the third", |a| drag(a, p, p))?;
        assert!((now(&a).amount - 0.5).abs() < 1e-6 && now(&a).points.len() == 3);
        let all = carries(&a);
        assert!(all[1] == all[2] && all[0].traces()[0].points.len() == 2);
        // Nothing is there on the fourth, until all are the same.
        let p = spot(&mut a, 3, 240., 0.2);
        assert!(a.press(p.0, p.1).is_err());
        a.release()?;
        one_step(&mut a, "the same", |a| tap(a, "E"))?;
        let all = carries(&a);
        assert!(all[..4].iter().all(|c| *c == all[1]));
        assert!(a.carried_refusal(Key::Same).is_some());
    }
    Ok(())
}
#[test]
fn curves_are_copied_between_notes_and_events() -> Result<()> {
    let mut a = rising(At::Roll, 1)?;
    key(&mut a, "A")?;
    let alone = a.carried_found().into_iter().find(|i| i.alone).context("no voices")?.to;
    key(&mut a, "Esc")?;
    a.carried_new(Owner::Track(0), alone)?;
    taps(&mut a, "T Ctrl+C")?;
    let first = carries(&a)[0];
    assert!(first.steady() && first.traces().len() == 2);
    pick(&mut a, 4);
    one_step(&mut a, "pasted", |a| tap(a, "Ctrl+V"))?;
    assert!(carries(&a).iter().all(|c| *c == first));
    // Audio has no voices, so that one stays behind, and it says so.
    a.now.track = 2;
    settle(&mut a)?;
    pick(&mut a, 2);
    if !a.carried_focused() {
        a.action(Action::Carried(Part::Do(Key::Open)))?;
    }
    one_step(&mut a, "pasted on events", |a| {
        tap(a, "Ctrl+V")?;
        ensure!(a.status.contains("1 left out"), "{}", a.status);
        Ok(())
    })?;
    let all = carries(&a);
    assert!(all[0] == all[1] && all[2].is_empty() && all[0].steady());
    assert_eq!(all[0].traces(), [first.trace(&Param::Volume).unwrap().clone()]);
    Ok(())
}
#[test]
fn eight_curves_are_the_most_and_refusals_say_why() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = open(at, 1)?;
        assert_eq!(a.carried_refusal(Key::Drop), Some(NONE));
        assert!(key(&mut a, "F").is_err());
        let owner = Owner::Track(a.now.track);
        key(&mut a, "A")?;
        let all: Vec<Param> = a.carried_found().into_iter().map(|i| i.to).collect();
        key(&mut a, "Esc")?;
        ensure!(all.len() > MAX_TRACES, "too few settings");
        for to in &all[..MAX_TRACES] {
            a.carried_new(owner, to.clone())?;
        }
        settle(&mut a)?;
        let (before, count) = (bytes(&a.now.session)?, steps(&a));
        assert!(full(&a.carried()));
        assert!(a.carried_new(owner, all[MAX_TRACES].clone()).is_err());
        assert!(a.carried_new(Owner::Track(1), Param::Volume).is_err());
        assert!(a.carried_new(owner, Param::Tempo).is_err());
        settle(&mut a)?;
        assert!(bytes(&a.now.session)? == before && steps(&a) == count);
        assert_eq!(a.carried().list.len(), MAX_TRACES);
        pick(&mut a, 0);
        if at == At::Events {
            assert_eq!(a.carried_refusal(Key::Choose), Some(NOBODY));
        }
    }
    // On another page there is nothing to show.
    let mut a = stage()?;
    a.action(Action::Tab(Tab::Mixer))?;
    assert!(a.action(Action::Carried(Part::Do(Key::Open))).is_err());
    Ok(())
}
#[test]
fn curves_keep_their_place_when_their_clock_changes() -> Result<()> {
    let mut a = rising(At::Roll, 1)?;
    tap(&mut a, "C")?;
    assert_eq!(times(&a), [(0, 0.5), (BEAT, 1.)]);
    assert_eq!((now(&a).len, length_name(&now(&a))), (BEAT, "500 ms".into()));
    tap(&mut a, "C")?;
    assert_eq!(times(&a), [(0, 0.5), (480, 1.)]);
    assert_eq!(length_name(&now(&a)), "1 beat");
    // Shapes of ready-made curves are what they are called.
    taps(&mut a, "F F")?;
    let t = now(&a);
    assert_eq!((figure_name(&t), shape_name(t.points[0].shape)), ("Hill", "S-shape"));
    // A line would have a quarter there.
    let quarter = t.read(60.) / t.amount;
    assert!(t.points.len() == 3 && (0.01..0.2).contains(&quarter), "{quarter}");
    taps(&mut a, "Shift+F Shift+F")?;
    // A shorter one is cut where it ends.
    tap(&mut a, "Alt+Left")?;
    let t = now(&a);
    let end = t.points.last().unwrap();
    assert!(t.len < 480 && end.at == t.len);
    assert!((end.value - (0.5 + 0.5 * t.len as f32 / 480.)).abs() < 1e-3);
    Ok(())
}
#[test]
fn a_ring_shows_what_curves_do() -> Result<()> {
    for at in [At::Roll, At::Events] {
        let mut a = rising(at, 1)?;
        let track = a.now.track;
        a.action(Action::Tab(Tab::Mixer))?;
        see(&mut a);
        assert!(a.sway_strip(), "the modulators are not on show");
        let mark = a.sway_mark(Action::Volume(track)).expect("a ring");
        let way = &mark.ways[0];
        assert_eq!((way.hue, way.both, way.on), (crate::theme::CARRIED, true, true));
        assert!(mark.ways.len() == 1 && (way.amount - 0.5).abs() < 1e-6);
        // Another track has none.
        assert!(a.carried_moved(1).is_empty());
        assert_eq!(*a.carried_moved(track), vec![(Param::Volume, 0.5)]);
    }
    Ok(())
}
#[test]
fn letters_play_the_piano_while_it_is_on() -> Result<()> {
    let mut a = rising(At::Roll, 1)?;
    assert_eq!(a.layers()[0], commands::Context::Carried);
    use sdl2::keyboard::Scancode as S;
    a.piano_toggle()?;
    let count = steps(&a);
    for k in [S::A, S::M, S::E, S::S, S::F, S::C, S::L, S::R, S::N, S::H] {
        assert!(a.piano_key(Some(k), true, false, false), "{k:?}");
        a.piano_key(Some(k), false, false, false);
    }
    // Text for the list of settings goes before that.
    a.action(Action::Carried(Part::Do(Key::Choose)))?;
    assert!(!a.piano_key(Some(S::E), true, false, false));
    assert!(steps(&a) == count);
    Ok(())
}

/// The page is opened by its tab too. The keys stay with the events then, where
/// the letters of this page do other things.
#[test]
fn the_page_names_its_key_only_while_it_has_the_keys() -> Result<()> {
    let mut a = open(At::Events, 1)?;
    a.carried.focus = false;
    a.events.focus = true;
    a.events.panel = events::Side::Operators;
    tap(&mut a, "/")?;
    assert!(a.carried_shown());
    assert!(!a.carried_focused());
    assert!(a.status.contains("button Add"), "{}", a.status);
    a.carried_command(Key::Open)?;
    assert!(a.carried_focused());
    assert!(a.status.contains("A chooses"), "{}", a.status);
    Ok(())
}

#[test]
fn curves_are_reached_from_events_in_the_arrangement() -> Result<()> {
    let mut a = stage()?;
    a.now.track = 2;
    settle(&mut a)?;
    pick(&mut a, 2);
    a.action(Action::Tab(Tab::Mixer))?;
    a.arrange.focus = true;
    a.events_enter()?;
    settle(&mut a)?;
    assert!(a.events_focused() && !a.events_shown());
    tap(&mut a, "Alt+K")?;
    assert!(a.events_shown() && a.carried_focused(), "{}", a.status);
    let some = a.carried().all.len();
    assert!(some > 0);
    a.carried_new(Owner::Track(2), Param::Volume)?;
    settle(&mut a)?;
    assert_eq!(carries(&a).iter().filter(|c| !c.is_empty()).count(), some);
    // Keys that the curves leave free go to the events: the next one of these.
    let was = a.events.picks.clone();
    tap(&mut a, "Tab")?;
    assert!(a.events.picks != was && a.carried_shown());
    Ok(())
}

/// Everything that the editor can look like.
fn gallery(at: At, visit: &mut dyn FnMut(&mut Studio, &str)) -> Result<()> {
    let mut a = open(at, 3)?;
    let owner = Owner::Track(a.now.track);
    visit(&mut a, "none");
    a.carried_choose()?;
    let alone = a.carried_found().into_iter().find(|i| i.alone).map(|i| i.to);
    visit(&mut a, "list");
    a.carried_find("vol");
    visit(&mut a, "list filtered");
    a.carried_find("xyz");
    visit(&mut a, "list empty");
    a.carried.finder = None;
    for to in alone.into_iter().chain([Param::Balance, Param::Volume]) {
        a.carried_new(owner, to)?;
    }
    settle(&mut a)?;
    taps(&mut a, "F F F F F")?;
    apart(&mut a)?;
    taps(&mut a, "Right Right")?;
    pick(&mut a, 3);
    visit(&mut a, "wave");
    taps(&mut a, "E Alt+Left Alt+Left O Shift+Right")?;
    visit(&mut a, "loop");
    let steps = "C O Shift+F Right Alt+Up Ctrl+C Right";
    taps(&mut a, steps)?;
    visit(&mut a, "seconds");
    taps(&mut a, "Shift+F Shift+F Shift+F")?;
    let (p, q) = (spot(&mut a, 0, 100., 0.9), spot(&mut a, 0, 20_000., 0.1));
    hold(&mut a, "Shift");
    a.press(p.0, p.1)?;
    a.motion(q.0, q.1);
    visit(&mut a, "frame");
    a.release()?;
    hold(&mut a, "");
    a.carried.help = true;
    visit(&mut a, "keys");
    a.carried.help = false;
    // As it is when the keys are elsewhere.
    a.carried.focus = false;
    visit(&mut a, "rest");
    if at == At::Events {
        a.events.panel = events::Side::Event;
        visit(&mut a, "signs");
    } else {
        a.carried.open = false;
        visit(&mut a, "signs");
        a.midi.roll.tools.release = true;
        a.carried.open = true;
        visit(&mut a, "release");
    }
    Ok(())
}

/// Contrast and scale. Without optimization there is time for two.
#[cfg(not(debug_assertions))]
const SCALES: [(i8, f32); 5] = [(0, 1.), (3, 1.), (0, 1.25), (0, 1.5), (0, 2.)];
#[cfg(debug_assertions)]
const SCALES: [(i8, f32); 2] = [(3, 1.), (0, 1.25)];

#[test]
fn curves_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::{
        paint::audit,
        theme::{self, Theme},
    };
    let fonts = fonts();
    let mut poor = vec![];
    let mut count = 0;
    let looks = Theme::ALL.into_iter().flat_map(|t| SCALES.map(|s| (t, s)));
    for (theme, (contrast, scale)) in looks {
        for (size, at) in SIZES.into_iter().flat_map(|s| [(s, At::Roll), (s, At::Events)]) {
            let (w, h) = (size.0 as f32, size.1 as f32);
            gallery(at, &mut |a, page| {
                a.dress(theme, contrast);
                a.tick().unwrap();
                a.refresh_tools(h);
                let what = format!("{theme:?} {contrast} {scale} {at:?} {page} {}", size.0);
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
                let own = |h: &&Hit| {
                    let own = |p| matches!(p, Part::Do(_) | Part::Knob(_) | Part::Trace(_));
                    matches!(h.action, Action::Carried(p) if own(p))
                };
                let all: Vec<&Hit> = a.hits.iter().filter(own).collect();
                let page = !matches!(page, "keys" | "signs");
                assert!(!page || all.len() >= 18, "{what}: {} controls", all.len());
                for (i, x) in all.iter().enumerate().filter(|_| page) {
                    let small = x.action == Action::Carried(Part::Do(Key::Open));
                    assert!(small || x.w >= LEAST.0 && x.h >= LEAST.1, "{what}: {x:?}");
                    for y in &all[i + 1..] {
                        let apart = x.x + x.w <= y.x || y.x + y.w <= x.x;
                        let apart = apart || x.y + x.h <= y.y || y.y + y.h <= x.y;
                        assert!(apart, "{what}: {x:?} {y:?}");
                    }
                }
            })?;
        }
    }
    poor.sort();
    poor.dedup();
    assert!(count > 5_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}
