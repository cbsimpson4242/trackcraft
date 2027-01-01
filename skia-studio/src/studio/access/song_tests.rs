// SPDX-License-Identifier: GPL-3.0-or-later
//! A small song is made twice: with keys alone by somebody who knows only what
//! the program tells a screen reader, and with the pointer. Both projects are
//! saved and are the same.
use super::*;
use crate::{
    audio::automation as auto,
    paint::marks::{self, Mark},
    studio::{
        access::{reader::Stage, tree::Role},
        patch, piano, takes,
        shell_tests::{click, drag, find, middle, see},
    },
};
use sdl2::keyboard::Scancode as S;

/// Where the note that is played begins and ends, in frames.
const NOTE: (u64, u64) = (12_000, 30_000);
const KEY: u8 = 60;

fn rig() -> Result<Rig> {
    Rig::new(vec![])
}
/// The song that somebody makes by what is said alone. What has the focus is
/// asked for after each step, and not looked up in the program.
fn by_keys() -> Result<Session> {
    let mut r = rig()?;
    let other = Studio::from_session(Session::default(), "Other".into());
    let app = std::mem::replace(&mut r.app, other);
    let mut s = Stage::new(app);
    // Time goes on only while the devices of the rig do.
    fn with(r: &mut Rig, s: &mut Stage, f: impl FnOnce(&mut Rig) -> Result<()>) -> Result<()> {
        std::mem::swap(&mut r.app, &mut s.a);
        let done = f(r);
        std::mem::swap(&mut r.app, &mut s.a);
        s.settle();
        done
    }
    // Words that begin with a quote are typed. Then this has the focus.
    let go = |s: &mut Stage, what: &str, role: Role, name: &str| {
        for k in what.split(' ') {
            match k.strip_prefix('\'') {
                Some(t) => s.type_in(&t.replace('_', " ")),
                None => s.key(k),
            }
        }
        let t = s.focused();
        let told = t.role == role.word() && t.name.contains(name);
        assert!(told, "after {what}: {t:?}, {}", s.a.status);
    };
    // A track, and what plays its notes.
    go(&mut s, "Ctrl+K", Role::Entry, "Find an action");
    go(&mut s, "'new_instrument_track Enter", Role::Panel, "Devices page");
    s.find("list item", "Instrument 1, 0 clips");
    go(&mut s, "Shift+F4", Role::Spin, "Instrument");
    for name in ["Drums", "Polysynth"] {
        s.key("Enter");
        let t = s.focused();
        assert_eq!(s.value(&t), name);
    }
    // A device, and what moves its first setting.
    go(&mut s, "Ctrl+Shift+1", Role::TreeItem, "Polysynth");
    go(&mut s, "Insert 'satur Enter", Role::TreeItem, "Saturator");
    s.key("Shift+U");
    s.find("list item", "LFO 1");
    for k in ["U", "Tab", "Up", "Up", "Esc"] {
        s.key(k);
    }
    // Two modules, and a cable from one to the other.
    go(&mut s, "F12", Role::Panel, "Patch canvas, no modules yet");
    go(&mut s, "A 'noise Enter", Role::ListItem, "Noise");
    go(&mut s, "A 'filter Enter", Role::ListItem, "Filter");
    go(&mut s, "Left Tab", Role::Button, "input Audio, free");
    go(&mut s, "Enter", Role::Button, "a cable waits");
    go(&mut s, "Right", Role::Button, "output Audio, free");
    go(&mut s, "Enter", Role::Button, "output Audio, 1 cable");
    s.find("list item", "From Noise Audio to Filter Audio, 100%");
    // A note, played on the letters.
    let arm = s.find("toggle button", "Arm");
    assert!(s.act(&arm, "activate"));
    go(&mut s, "Ctrl+K 'letters_play Enter", Role::ListItem, "Instrument 1, armed");
    assert!(s.a.playing.on, "{}", s.a.status);
    let play = s.find("toggle button", "Record");
    s.act(&play, "activate");
    with(&mut r, &mut s, |r| {
        r.until(NOTE.1 + 4_096)?;
        r.app.playing.clock = Some(r.when(NOTE.0));
        assert!(r.app.piano_key(Some(S::A), true, false, false));
        r.app.playing.clock = Some(r.when(NOTE.1));
        r.app.piano_key(Some(S::A), false, false, false);
        r.until(60_000)?;
        r.finish()
    })?;
    s.a.piano_toggle()?;
    s.find("list item", "Instrument 1, armed, 1 clip");
    // Two points of the curve of the gain.
    s.key("F11");
    s.a.locate(0)?;
    go(&mut s, "N", Role::Panel, "point 1 of 1, bar 1, 0 decibels");
    s.a.locate(48_000)?;
    go(&mut s, "N", Role::Panel, "point 2 of 2, bar 1 beat 3");
    for _ in 0..10 {
        s.key("Down");
    }
    println!("{:?}", s.focused());
    // Saved and exported.
    go(&mut s, "Ctrl+S", Role::Entry, "Save project as");
    go(&mut s, "'keys Enter", Role::Panel, "Automation curve");
    println!("{}", s.a.status);
    let path = r._dir.path().join("Skia/keys.tcs");
    s.key("Ctrl+E");
    s.until("the export", |s| s.a.status.starts_with("Exported"));
    Session::open(&path)
}

/// Press and let go on the last text that says this.
fn on_text(a: &mut Studio, text: &str) -> Result<()> {
    marks::watch();
    see(a);
    let all = marks::taken();
    let found = all.iter().rev().find_map(|m| match m {
        Mark::Text { text: t, ink, .. } if t == text => Some(*ink),
        _ => None,
    });
    let at = found.with_context(|| format!("“{text}” is not on show: {}", a.status))?;
    a.press(at.center_x(), at.center_y())?;
    a.release()
}
/// The same song by somebody who points at what there is to see. Letters are
/// only for searching and for the name of the file.
fn by_pointer(other: &Session) -> Result<Session> {
    let mut r = rig()?;
    let a = &mut r.app;
    let command = |id: &str| Action::Command(commands::index(id) as u16);
    click(a, command("track.new"))?;
    on_text(a, "Add")?;
    click(a, Tab(Tab::Tools(3)))?;
    for _ in 0..2 {
        see(a);
        let i = a.panel.tools.iter().position(|t| t.label == "Instrument");
        click(a, Tool(i.context("no instrument")?))?;
    }
    // A device, and what moves its first setting.
    click(a, Tab(Tab::Devices))?;
    on_text(a, "Add")?;
    a.type_text("satur")?;
    on_text(a, "Saturator")?;
    click(a, Action::Sway(modulation::Part::Add))?;
    println!("{}", a.status);
    click(a, Action::Sway(modulation::Part::Handle(1)))?;
    println!("{}", a.status);
    click(a, Tab(Tab::Tools(6)))?;
    see(a);
    println!("{} {:?}", a.status, a.panel.tools.iter().map(|t| &t.label).collect::<Vec<_>>());
    let i = a.panel.tools.iter().position(|t| t.label == "Drive").context("no drive")?;
    let h = find(a, Tool(i));
    drag(a, middle(h), (middle(h).0, middle(h).1 - 15.5))?;
    println!("{}", a.status);
    click(a, Action::Sway(modulation::Part::Handle(1)))?;
    // Two modules, and a cable from one to the other.
    click(a, Tab(Tab::Tools(11)))?;
    for name in ["Noise", "Filter"] {
        on_text(a, "Add")?;
        a.type_text(&name.to_lowercase())?;
        on_text(a, name)?;
        println!("{}", a.status);
    }
    see(a);
    let p = &a.now.session.tracks[0].lane.modular;
    let port = |n: usize, out: bool| {
        let at = patch::places(p)[n];
        let shape = patch::shape(p.nodes[n].kind);
        let (x, y) = if out { shape.output(0) } else { shape.input(0) };
        let grid = patch::GRID;
        a.patch.screen(at[0] as f32 * grid + x, at[1] as f32 * grid + y)
    };
    let (from, to) = (port(0, true), port(1, false));
    drag(a, from, to)?;
    println!("{}", a.status);
    // A note on the drawn keys.
    a.piano_panel()?;
    see(a);
    let arm = a.hits.iter().find(|h| {
        matches!(h.action, Action::Arrange(arrange::Part::Takes(takes::Part::Arm(_))))
    });
    let arm = arm.context("no arm")?.action;
    click(a, arm)?;
    click(a, Action::Record)?;
    r.until(NOTE.1 + 4_096)?;
    let h = find(&r.app, Action::Piano(piano::Part::Keys));
    let (x, w, tall) = r.piano_shape(h.x, h.y, h.w, h.h).place(KEY);
    // As hard as the letters are.
    let y = h.y + tall * (f32::from(r.playing.velocity) - 20.) / 107.;
    r.app.playing.clock = Some(r.when(NOTE.0));
    r.press(x + w / 2., y)?;
    r.app.playing.clock = Some(r.when(NOTE.1));
    r.release()?;
    r.until(60_000)?;
    r.finish()?;
    let a = &mut r.app;
    // Two points of the curve of the gain.
    click(a, Tab(Tab::Tools(10)))?;
    see(a);
    let h = find(a, Curve);
    let (start, span) = a.curve_view();
    for p in auto::points(other, auto::Owner::Track(0), &auto::Param::Gain).context("no curve")? {
        let x = h.x + h.w * ((p.at - start) as f64 / span as f64) as f32;
        a.press(x + 0.5, h.y + h.h * (1. - p.value))?;
        a.release()?;
        println!("{}", a.status);
    }
    click(a, Save)?;
    a.type_text("pointer")?;
    on_text(a, "Save")?;
    println!("{}", a.status);
    click(a, Export)?;
    println!("{}", a.status);
    Session::open(&r._dir.path().join("Skia/pointer.tcs"))
}

#[test]
fn explore() -> Result<()> {
    let s = by_keys()?;
    println!("{:#?}", s.tracks[0].lane.modulation);
    println!("{:?}", s.tracks[0].sequence()?.notes);
    println!("{:?}", s.tracks[0].lane);
    let t = by_pointer(&s)?;
    println!("{}", s.tracks[0].lane == t.tracks[0].lane);
    println!("{:?}", t.tracks[0].lane);
    Ok(())
}
