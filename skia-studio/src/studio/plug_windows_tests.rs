// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows of plug-ins as the program sees them.
use super::*;
use crate::{
    audio::{
        automation::Owner,
        plugins::{
            guest_tests::{guest, guest_with_view, with_views},
            studio_tests::studio_of,
            tests::{setup, Screen},
        },
    },
    session::hosted as seats,
    studio::hosted::tests::{click, play, project, uid, until, value},
};
use std::sync::atomic::Ordering::Relaxed;

fn with(p: Plugin) -> Result<Studio> {
    let mut a = project(&[])?;
    seats::insert(&mut a.now.session, Owner::Track(0), p, None)?;
    a.now.session.settle_plugins();
    a.open_plugins()?;
    a.refresh_tools(900.);
    Ok(a)
}
fn page(a: &mut Studio, name: &str) -> Result<()> {
    while value(a, "Page") != name {
        click(a, "Page", 1)?;
    }
    Ok(())
}
fn command(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))?;
    a.refresh_tools(900.);
    Ok(())
}
fn editing(a: &Studio) -> bool {
    live::find(uid(a, 0)).is_some_and(|i| i.editing.load(Relaxed))
}

/// Without a window of its own a plug-in is worked on the program's page.
#[test]
fn a_plugin_without_a_window_is_worked_here() -> Result<()> {
    let _dir = setup();
    let mut a = with(guest("purpose"))?;
    page(&mut a, "Hosting")?;
    until(&mut a, &mut None, "what it has", |a| {
        let i = live::find(uid(a, 0));
        i.is_some_and(|i| i.status() == live::Status::Running)
    })?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Opens as"), "Controls, has no window");
    a.plugin_window_now()?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Page"), "Parameters");
    assert!(
        a.status.contains("has no window of its own"),
        "{}",
        a.status
    );
    assert!(!editing(&a));
    let level = value(&a, "Level");
    click(&mut a, "Level", 1)?;
    assert_ne!(value(&a, "Level"), level);
    Ok(())
}

/// A window opens as it is wanted, for all or for one, and keeps its size with
/// the project.
#[test]
fn a_window_is_shown_as_somebody_wants_it() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    let _dir = setup();
    let mut a = with(guest_with_view("purpose"))?;
    let mut out = play(&mut a)?;
    page(&mut a, "Hosting")?;
    assert_eq!(value(&a, "Opens as"), "Its own window, as all");
    click(&mut a, "All open as", 1)?;
    assert_eq!(value(&a, "Opens as"), "Controls here, as all");
    a.plugin_window_now()?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Page"), "Parameters");
    assert!(!a.status.contains("has no window"), "{}", a.status);
    page(&mut a, "Hosting")?;
    click(&mut a, "Opens as", 1)?;
    assert_eq!(value(&a, "Opens as"), "Its own window");
    // They belong to this computer, and are there for the next project.
    let kept = Habits::load();
    let p = a.now.session.seats()[0].2.clone();
    assert!(kept.plain && kept.above && !kept.prefers_plain(&p));

    // Somebody made it larger the last time.
    let seat = a.now.session.seats()[0].0;
    a.now.session.plugin_mut(seat).context("gone")?.sized = Some((640, 480));
    a.plugin_window_now()?;
    until(&mut a, &mut Some(&mut out), "a window", |a| {
        a.status.contains("in its own window")
    })?;
    assert!(editing(&a));
    assert_eq!(a.window_desk(&p).size, None);
    let p = a.now.session.seats()[0].2.clone();
    assert_eq!(a.window_desk(&p).size, Some((640, 480)));
    let text = serde_json::to_string(&p)?;
    assert_eq!(serde_json::from_str::<Plugin>(&text)?, p);

    // Whatever is changed while it is open reaches it.
    a.main_window(Some(7));
    assert_eq!(a.window_desk(&p).above, Some(7));
    click(&mut a, "In front", 1)?;
    assert_eq!(a.window_desk(&p).above, None);
    for (name, typing) in [
        ("All to the plug-in", Typing::Plugin),
        ("Transport first", Typing::Program),
        ("Shared", Typing::Shared),
    ] {
        click(&mut a, "Keys", 1)?;
        assert_eq!(value(&a, "Keys"), name);
        assert_eq!(a.window_desk(&p).typing, typing);
    }
    a.plugin_window_now()?;
    until(&mut a, &mut Some(&mut out), "no window", |a| !editing(a))?;
    // The command shows the controls whatever is wanted of the window.
    command(&mut a, "plugin.controls")?;
    assert_eq!(value(&a, "Page"), "Parameters");
    assert!(a.status.contains("parameter"), "{}", a.status);
    Ok(())
}

/// On Wayland the windows of plug-ins are asked for in another way, and the page
/// says what is different there. What was wanted on X11 stays as it was.
#[test]
fn windows_beside_wayland_say_what_they_can() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    let _dir = setup();
    let mut a = with(guest_with_view("purpose"))?;
    let mut out = play(&mut a)?;
    page(&mut a, "Hosting")?;
    assert_eq!(value(&a, "In front"), "Of TrackCraft");
    display_page::tests::known(&mut a, true);
    // No window of the program has a number there.
    a.main_window(None);
    a.refresh_tools(900.);
    assert_eq!(value(&a, "In front"), "Of TrackCraft, on X11");
    let p = a.now.session.seats()[0].2.clone();
    assert_eq!(a.window_desk(&p).above, None);
    assert!(!a.window_desk(&p).chords.is_empty(), "its keys still come back");
    click(&mut a, "In front", 1)?;
    assert!(a.status.contains("Display system page"), "{}", a.status);
    click(&mut a, "In front", 1)?;
    assert!(Habits::load().above);

    // It opens through the X server beside it, and closes.
    a.plugin_window_now()?;
    until(&mut a, &mut Some(&mut out), "a window", |a| {
        a.status.contains("in its own window")
    })?;
    assert!(editing(&a));
    a.plugin_window_now()?;
    until(&mut a, &mut Some(&mut out), "no window", |a| !editing(a))?;

    // Without one, this format may still have a window. The other has none,
    // unless its controls are wanted anyway.
    a.prefs.display.known.x_server = false;
    assert_eq!(a.window_refusal(&p), None);
    let other = studio_of(&with_views().1, "545241434B4755455354000000000004");
    assert_eq!(a.window_refusal(&other), Some("Needs XWayland"));
    Habits::change(|h| h.plain = true)?;
    a.hosted.windows.habits = Default::default();
    assert_eq!(a.window_refusal(&other), None);
    Ok(())
}

/// The keys that come back from a window do what they do in the program, except
/// that letters belong to the piano while that is on.
#[test]
fn keys_from_a_window_work_the_transport() -> Result<()> {
    let _dir = setup();
    let mut a = with(guest("purpose"))?;
    let find = |a: &Studio, id: &str| {
        let all = a.window_keys();
        let at = all.iter().position(|k| k.0 == commands::index(id));
        at.map(|n| (n, all[n].1))
    };
    let (play, chord) = find(&a, "transport.play").context("no key")?;
    assert_eq!(chord, Chord { key: 0x20, mods: 0 });
    assert_eq!(
        a.window_desk(a.now.session.seats()[0].2).chords[play],
        chord
    );
    let (turn, chord) = find(&a, "transport.loop").context("no key")?;
    let looping = a.looping;
    a.guest_key(turn)?;
    assert_ne!(a.looping, looping);
    if (0x61..=0x7a).contains(&chord.key) && chord.mods == 0 {
        a.playing.on = true;
        a.guest_key(turn)?;
        assert_ne!(a.looping, looping);
        assert!(a.status.contains("Letters play notes"), "{}", a.status);
        a.playing.on = false;
    }
    assert!(a.guest_key(99).is_err());
    Ok(())
}

/// Keys have the numbers of the window system there.
#[test]
fn chords_are_known_by_their_numbers() {
    let on = |key, mods| on_x11(keymap::Chord { key, mods }).map(|c| (c.key, c.mods));
    assert_eq!(on(K::SPACE, 0), Some((0x20, 0)));
    assert_eq!(on(K::HOME, keymap::CTRL), Some((0xff50, Chord::CTRL)));
    assert_eq!(on(K::F12, keymap::SHIFT), Some((0xffc9, Chord::SHIFT)));
    assert_eq!(on(K::R, keymap::ALT), Some((u32::from('r'), Chord::ALT)));
    assert_eq!(on(K::KP_1, 0), Some((0xffb1, 0)));
    assert_eq!(on(K::KP_9, 0), Some((0xffb9, 0)));
    assert_eq!(on(K::AUDIOMUTE, 0), None);
}
