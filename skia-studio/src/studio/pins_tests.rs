// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar in one window. What several windows have is in
//! `pins_windows_tests.rs`.
use super::{
    super::{
        control::net::host::allowed,
        shell_tests::*,
        touch::tests::{hand, tap},
    },
    *,
};
use crate::bridge::Spot;

fn button(id: &str) -> Action {
    Action::Pins(Part::Button(index(id) as u16))
}
fn names(a: &Studio) -> Vec<String> {
    let all = a.desk.pins.commands().into_iter();
    all.map(|i| registry().list[i].id.to_string()).collect()
}
fn with(ids: &[&str]) -> Result<Studio> {
    let mut a = wide(4)?;
    for id in ids {
        a.pins_toggle(index(id))?;
    }
    see(&mut a);
    Ok(a)
}
/// The buttons in view, from left to right.
fn shown(a: &Studio) -> Vec<usize> {
    let all = a.hits.iter().filter_map(|h| match h.action {
        Action::Pins(Part::Button(i)) => Some((h.x, usize::from(i))),
        _ => None,
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|b| b.1).collect()
}

#[test]
fn any_command_is_pinned_from_the_palette_and_the_shortcuts_page() -> Result<()> {
    let mut a = wide(4)?;
    see(&mut a);
    assert_eq!(a.pins_room(), 0.);
    // By key.
    key(&mut a, "Ctrl+K")?;
    a.type_text("solo track alone")?;
    key(&mut a, "Insert")?;
    assert_eq!(names(&a), ["track.solo-only"]);
    assert!(a.desk.palette.is_some(), "the list stays");
    // By pointer, and off again.
    key(&mut a, "Ctrl+Backspace")?;
    a.type_text("solo safe track")?;
    click(&mut a, Overlay(Spot::Pin(0)))?;
    assert_eq!(names(&a), ["track.solo-only", "track.solo-safe"]);
    click(&mut a, Overlay(Spot::Pin(0)))?;
    assert_eq!(names(&a), ["track.solo-only"]);
    // A track is no command.
    key(&mut a, "Ctrl+Backspace")?;
    a.type_text("track 3")?;
    let mut row = a.desk.palette.as_ref().unwrap().rows.iter();
    let row = row.position(|r| matches!(r.pick, Pick::Track(..))).unwrap();
    a.desk.palette.as_mut().unwrap().at = row;
    assert!(key(&mut a, "Insert").is_err());
    key(&mut a, "Esc")?;

    key(&mut a, "Ctrl+F8")?;
    a.type_text("export selected clips")?;
    key(&mut a, "Insert")?;
    assert!(a.desk.editor.as_ref().unwrap().note.ends_with("is on the bar"));
    let at = palette::BUTTONS.iter().position(|b| *b == "Pin to the bar");
    let pin = Overlay(Spot::Button(at.unwrap() as u8));
    click(&mut a, pin)?;
    assert!(a.desk.editor.as_ref().unwrap().note.ends_with("is off the bar"));
    click(&mut a, pin)?;
    assert_eq!(names(&a), ["track.solo-only", "file.export-clips"]);
    key(&mut a, "Esc")?;
    see(&mut a);
    assert_eq!(shown(&a), a.desk.pins.commands());
    // The list of the bar's own button stays open too.
    click(&mut a, Action::Pins(Part::Add))?;
    a.type_text("mute track")?;
    let first = a.desk.palette.as_ref().unwrap().rows[0].name.clone();
    assert_eq!(first, "Mute track");
    key(&mut a, "Enter")?;
    assert!(a.desk.palette.is_some());
    assert_eq!(names(&a).last().unwrap(), "track.mute");
    // Nothing of this is a change of the project.
    assert!(!a.dirty() && steps(&a) == 0);
    Ok(())
}

#[test]
fn a_button_does_what_its_command_does_where_the_keys_were() -> Result<()> {
    let mut a = with(&["track.mute", "track.solo-only", "arrange.all", "notes.all"])?;
    click(&mut a, button("track.mute"))?;
    assert!(a.now.session.tracks[a.now.track].lane.mute && steps(&a) == 1);
    click(&mut a, button("track.solo-only"))?;
    assert_eq!(steps(&a), 2);
    // About the arrangement, which has to have the keys.
    a.arrange.focus = false;
    assert!(click(&mut a, button("arrange.all")).is_err());
    a.arrange.focus = true;
    click(&mut a, button("arrange.all"))?;
    assert_eq!(a.picked().len(), 32);
    // By the keys of the bar it is the same.
    a.pick_clips(vec![(0, 0)]);
    a.arrange.focus = true;
    a.perform(index("pins.focus"))?;
    keys(&mut a, "Right Right Enter")?;
    assert_eq!((a.picked().len(), a.pins_focused()), (32, false));
    // One that cannot run says why, and the bar gives the keys back.
    assert!(a.command_blocked(index("notes.all")).is_some());
    let e = click(&mut a, button("notes.all")).unwrap_err().to_string();
    assert!(e.contains("Open Notes"), "{e}");
    Ok(())
}

#[test]
fn the_keys_choose_move_and_take_off_and_leave_the_page_alone() -> Result<()> {
    let ids = ["track.mute", "track.solo", "view.theme"];
    let mut a = with(&ids)?;
    a.perform(index("pins.focus"))?;
    assert_eq!(a.pins_point(), Some(Part::Button(index(ids[0]) as u16)));
    // The arrows do not reach the arrangement.
    let (track, clip) = (a.now.track, a.now.clip);
    keys(&mut a, "Ctrl+Right Ctrl+Right Ctrl+Right")?;
    assert_eq!(names(&a), ["track.solo", "view.theme", "track.mute"]);
    keys(&mut a, "Home Ctrl+Left Right Ctrl+Left")?;
    assert_eq!(names(&a), ["view.theme", "track.solo", "track.mute"]);
    assert_eq!((a.now.track, a.now.clip), (track, clip));
    // The transport keeps its keys, and the bar its focus.
    let looping = a.looping;
    key(&mut a, "L")?;
    assert!(a.looping != looping && a.pins_focused());
    key(&mut a, "Delete")?;
    assert_eq!(names(&a), ["track.solo", "track.mute"]);
    // The last place adds another one.
    key(&mut a, "End")?;
    assert_eq!(a.pins_point(), Some(Part::Add));
    assert!(key(&mut a, "Delete").is_err());
    key(&mut a, "Enter")?;
    assert_eq!(a.desk.palette.as_ref().unwrap().scope, Scope::Pins);
    key(&mut a, "Esc")?;
    a.perform(index("pins.focus"))?;
    key(&mut a, "Esc")?;
    assert!(!a.pins_focused() && steps(&a) == 0);
    // So does a click elsewhere.
    a.perform(index("pins.focus"))?;
    click(&mut a, Select(1))?;
    assert!(!a.pins_focused());
    a.perform(index("pins.show"))?;
    see(&mut a);
    assert!(shown(&a).is_empty() && names(&a).len() == 2);
    Ok(())
}

#[test]
fn the_pointer_and_a_finger_run_move_and_ask() -> Result<()> {
    let ids = ["track.mute", "track.solo", "view.theme"];
    let mut a = with(&ids)?;
    let from = middle(find(&a, button("track.mute")));
    let to = find(&a, button("view.theme"));
    hold(&mut a, "Ctrl");
    a.press(from.0, from.1)?;
    for x in [from.0 + 40., to.x + 4., to.x + to.w - 4.] {
        a.motion(x, from.1);
        see(&mut a);
    }
    a.release()?;
    hold(&mut a, "");
    assert_eq!(names(&a), ["track.solo", "view.theme", "track.mute"]);
    assert!(!a.now.session.tracks[0].lane.mute, "it was only moved");
    // The right button asks what to do with it.
    see(&mut a);
    let (x, y) = middle(find(&a, button("view.theme")));
    a.adjust_at(x, y, -1)?;
    assert_eq!(a.desk.palette.as_ref().unwrap().scope, Scope::PinMenu);
    a.type_text("take button off")?;
    key(&mut a, "Enter")?;
    assert_eq!(names(&a), ["track.solo", "track.mute"]);

    a.prefs.set.fingers = settings::Fingers::On;
    a.touch_window(1440., 900.);
    see(&mut a);
    see(&mut a);
    let h = find(&a, button("track.mute"));
    assert!(h.h >= crate::touch::room::LEAST - 1. && h.w >= crate::touch::room::LEAST, "{h:?}");
    let (x, y) = middle(h);
    a.desk.pins.focus = None;
    tap(&mut a, 1000, (x, y))?;
    assert!(a.now.session.tracks[a.now.track].lane.mute, "{}", a.status);
    see(&mut a);
    hand(&mut a, &format!("3000 down finger 1 {x} {y}"))?;
    a.touch_tick(std::time::Duration::from_millis(4500))?;
    assert_eq!(a.desk.palette.as_ref().map(|p| p.scope), Some(Scope::PinMenu));
    hand(&mut a, &format!("4600 up finger 1 {x} {y}"))?;
    Ok(())
}

#[test]
fn more_than_fits_is_reached_and_the_bar_has_an_end() -> Result<()> {
    let mut a = wide(2)?;
    let some = (0..registry().list.len()).filter(|i| fits(*i));
    let some: Vec<usize> = some.step_by(17).take(MOST + 1).collect();
    for i in &some[..MOST] {
        a.pins_toggle(*i)?;
    }
    assert!(a.pins_toggle(some[MOST]).is_err());
    assert!(a.pins_toggle(index("list.up")).is_err());
    assert!(a.pins_toggle(index("pins.next")).is_err());
    for size in SIZES {
        a.desk.pins.first.set(0);
        look(&mut a, size);
        let mut seen: Vec<usize> = vec![];
        for _ in 0..MOST {
            let now = shown(&a);
            assert!(!now.is_empty());
            seen.extend(now.iter().filter(|i| !seen.contains(i)).collect::<Vec<_>>());
            let (x, y) = middle(find(&a, Action::Pins(Part::More(true))));
            a.press(x, y)?;
            a.release()?;
            look(&mut a, size);
        }
        assert_eq!(seen, some[..MOST], "all of them, in order");
        let (x, y) = middle(find(&a, Action::Pins(Part::Ground)));
        for _ in 0..MOST {
            a.wheel(x, y, 0., 1.)?;
        }
        look(&mut a, size);
        assert_eq!(shown(&a)[0], some[0]);
        // The one with the keys comes into view.
        a.perform(index("pins.focus"))?;
        for i in &some[..MOST] {
            look(&mut a, size);
            assert!(shown(&a).contains(i));
            key(&mut a, "Right")?;
        }
        key(&mut a, "Esc")?;
        let right = a.hits.iter().filter(|h| matches!(h.action, Action::Pins(_)));
        assert!(right.into_iter().all(|h| h.x >= 0. && h.x + h.w <= size.0 as f32));
    }
    Ok(())
}

#[test]
fn a_bar_from_a_file_is_taken_as_far_as_it_makes_sense() {
    let mut list: Vec<String> = vec!["future.thing".into(), "edit.undo".into(), "edit.undo".into()];
    list.extend(registry().list.iter().take(100).map(|c| c.id.to_string()));
    let bar = Bar::again(&Kept { shown: true, list });
    assert_eq!(bar.kept.list.len(), MOST);
    // What a later version knows stays for it, and is not shown.
    assert_eq!(bar.kept.list[0], "future.thing");
    assert_eq!(bar.commands().len(), MOST - 1);
    let mut bar = Bar::again(&Kept {
        shown: true,
        list: ["edit.undo", "future.thing", "edit.redo"].map(String::from).to_vec(),
    });
    bar.put(0, 1);
    assert_eq!(bar.kept.list, ["future.thing", "edit.redo", "edit.undo"]);
}

#[test]
fn nobody_on_the_network_pins_or_uses_the_bar() {
    let all: Vec<_> = registry().list.iter().filter(|c| c.id.starts_with("pins.")).collect();
    assert_eq!(all.len(), 12);
    for c in all {
        assert!(!allowed(&c.id), "{}", c.id);
        assert!(c.context == Context::Pins || c.defaults.is_empty(), "{}", c.id);
    }
    assert!(!allowed("list.pin"));
}
