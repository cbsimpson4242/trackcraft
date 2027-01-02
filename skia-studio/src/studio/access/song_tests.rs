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
    // It lists all of them, and a few letters are enough to find one.
    go(&mut s, "Enter", Role::ListItem, "Synth");
    go(&mut s, "'polys Enter", Role::Spin, "Instrument");
    let t = s.focused();
    assert_eq!(s.value(&t), "Polysynth");
    // A device, and what moves its first setting.
    go(&mut s, "Ctrl+Shift+1", Role::TreeItem, "Polysynth");
    go(&mut s, "Insert 'satur Enter", Role::TreeItem, "Saturator");
    s.key("Shift+U");
    s.find("list item", "LFO 1");
    for k in ["U", "Tab", "Up", "Up"] {
        s.key(k);
    }
    let knob = s.focused();
    assert_eq!((&*knob.role, &*knob.name), ("slider", "Sound 1 Saturator, Drive"));
    assert!(knob.about.contains("LFO 1"), "{}", knob.about);
    s.key("Esc");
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
    go(&mut s, "Ctrl+K 'letters_play Enter", Role::ListItem, "Instrument 1, armed");
    assert!(!s.a.playing.on);
    s.find("list item", "Instrument 1, armed, 1 clip");
    // Two points of the curve of the gain. The first goes two beats on, and
    // then the other one is put where the song begins.
    s.key("Home");
    go(&mut s, "F11 N", Role::Panel, "point 1 of 1, bar 1, 0 decibels");
    for _ in 0..10 {
        s.key("Down");
    }
    for _ in 0..8 {
        s.key("Ctrl+Right");
    }
    go(&mut s, "N", Role::Panel, "point 1 of 2, bar 1, -1.9 decibels");
    for _ in 0..10 {
        s.key("Up");
    }
    go(&mut s, "Right", Role::Panel, "point 2 of 2, bar 1 beat 3, -1.9 decibels");
    go(&mut s, "Left", Role::Panel, "point 1 of 2, bar 1, 0 decibels");
    // Saved and exported.
    go(&mut s, "Ctrl+S", Role::Entry, "Save project as");
    go(&mut s, "'song Enter", Role::Panel, "Automation curve");
    while s.a.busy() {
        s.a.tick()?;
    }
    s.settle();
    s.heard();
    s.key("Ctrl+E");
    while s.a.mastering_busy() {
        s.a.mastering_tick()?;
        s.settle();
    }
    // What goes by itself is said a little later.
    s.until("word of the export", |s| s.r.announced("Exported"));
    kept(&r)
}
/// What was saved. Letters do not say how fast a key comes up and the pointer
/// does, by where it is on the key, so that alone is set aside.
fn kept(r: &Rig) -> Result<Session> {
    let mut s = Session::open(&r._dir.path().join("Skia/song.tcs"))?;
    let mut notes = 0;
    for t in &mut s.tracks {
        let all = t.lane.sequence.iter_mut().flat_map(|q| &mut q.notes);
        let takes = t.lane.clips.iter_mut().filter_map(|c| c.takes.as_mut());
        let takes = takes.flat_map(|t| &mut t.takes).flat_map(|t| &mut t.notes);
        for n in all.chain(takes) {
            n.expression.lift = None;
            notes += 1;
        }
    }
    ensure!(notes == 2, "{notes} notes, in the clip and in its take");
    Ok(s)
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
/// Press and let go on a part of a page.
fn on_part(a: &mut Studio, part: &str) -> Result<()> {
    see(a);
    let found = a.hits.iter().find(|h| format!("{:?}", h.action) == part);
    let hit = *found.with_context(|| format!("{part} is not on show: {}", a.status))?;
    let (x, y) = middle(hit);
    a.press(x, y)?;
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
    see(a);
    let i = a.panel.tools.iter().position(|t| t.label == "Instrument");
    click(a, Tool(i.context("no instrument")?))?;
    on_text(a, "Polysynth")?;
    // A device, and what moves its first setting.
    click(a, Tab(Tab::Devices))?;
    on_part(a, "Nest(Do(Add))")?;
    a.type_text("satur")?;
    on_text(a, "Saturator")?;
    click(a, Action::Sway(modulation::Part::Add))?;
    click(a, Action::Sway(modulation::Part::Handle(1)))?;
    click(a, Tab(Tab::Tools(6)))?;
    see(a);
    let i = a.panel.tools.iter().position(|t| t.label == "Drive").context("no drive")?;
    let h = find(a, Tool(i));
    drag(a, middle(h), (middle(h).0, middle(h).1 - 15.5))?;
    click(a, Action::Sway(modulation::Part::Handle(1)))?;
    // Two modules, and a cable from one to the other.
    click(a, Tab(Tab::Tools(11)))?;
    for name in ["Noise", "Filter"] {
        on_part(a, "Patch(Do(Add))")?;
        a.type_text(&name.to_lowercase())?;
        on_text(a, name)?;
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
        }
    click(a, Save)?;
    a.type_text("song")?;
    on_part(a, "Overlay(Choice(0))")?;
    while a.busy() {
        a.tick()?;
    }
    click(a, Export)?;
    while a.mastering_busy() {
        a.mastering_tick()?;
    }
    assert!(a.status.starts_with("Exported"), "{}", a.status);
    kept(&r)
}

#[test]
fn a_song_made_by_ear_is_the_one_made_by_pointer() -> Result<()> {
    let by_ear = by_keys()?;
    let by_eye = by_pointer(&by_ear)?;
    let lane = &by_ear.tracks[0].lane;
    assert_eq!(lane.modular.cables.len(), 1);
    assert_eq!(lane.modulation.list[0].routes.len(), 1);
    assert_eq!(lane.sequence.iter().map(|q| q.notes.len()).sum::<usize>(), 1);
    let gain = auto::points(&by_ear, auto::Owner::Track(0), &auto::Param::Gain);
    let gain: Vec<u64> = gain.into_iter().flatten().map(|p| p.at).collect();
    assert_eq!(gain, [0, 48_000]);
    // To the last byte of the file.
    let dir = tempfile::tempdir()?;
    let [a, b] = [("ear.tcs", by_ear), ("eye.tcs", by_eye)].map(|(name, s)| {
        let path = dir.path().join(name);
        s.save(&path, false).and_then(|()| Ok(std::fs::read(path)?))
    });
    let (a, b) = (a?, b?);
    assert!(a.len() > 1_000);
    assert!(a == b, "{} and {} bytes", a.len(), b.len());
    Ok(())
}
