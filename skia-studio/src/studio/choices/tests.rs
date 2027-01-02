// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of a choice as it is used: by the pointer, by keys and by what is
//! typed, for sends and outputs, and in a large project.
use super::super::{
    mixer::{Lane, Part},
    shell_tests::*,
    *,
};
use super::{Choices, Row};
use crate::{
    audio::{
        pace::Watch,
        routing::{Output, Send, MAX_BUSES, MAX_SENDS},
    },
    bridge::Spot,
};

fn open(a: &Studio) -> &Choices {
    a.desk.choices.as_ref().unwrap_or_else(|| panic!("no list: {}", a.status))
}
fn names(a: &Studio) -> Vec<&str> {
    let c = open(a);
    c.found.iter().map(|i| c.rows[*i].name.as_str()).collect()
}
fn row<'a>(a: &'a Studio, name: &str) -> &'a Row {
    let found = open(a).rows.iter().find(|r| r.name == name);
    found.unwrap_or_else(|| panic!("no {name}"))
}
/// Six tracks, two buses and a third one that the first track plays to.
fn song(tracks: usize) -> Result<Studio> {
    let mut a = wide(tracks)?;
    for name in ["Echo", "Room", "Drums"] {
        a.now.session.routing.add(name)?;
    }
    a.rebuild()?;
    a.undo.clear();
    a.layout_show(layout::Kind::Mix)?;
    see(&mut a);
    Ok(a)
}
fn bus(a: &Studio, name: &str) -> u16 {
    let all = &a.now.session.routing.buses;
    all.iter().find(|b| b.name == name).unwrap().id
}
fn sends(a: &Studio, track: usize) -> Vec<u16> {
    let all = &a.now.session.tracks[track].lane.routing.sends;
    all.iter().map(|s| s.bus).collect()
}
/// Press a row by its name.
fn take(a: &mut Studio, name: &str) -> Result<()> {
    see(a);
    let c = open(a);
    let line = |l: &super::Line| match l {
        super::Line::Row(k) => c.rows[c.found[*k]].name == name,
        _ => false,
    };
    let at = c.lines.iter().position(line).unwrap_or_else(|| panic!("no {name}"));
    let n = at.checked_sub(c.top).unwrap_or_else(|| panic!("{name} is not in view"));
    click(a, Overlay(Spot::Row(n as u16)))
}

#[test]
fn a_list_marks_what_it_is_and_takes_one_by_pointer_and_keys() -> Result<()> {
    let mut a = song(3)?;
    let output = |a: &Studio| a.now.session.tracks[0].lane.routing.output;
    click(&mut a, Strip(Part::Output(0)))?;
    assert_eq!(output(&a), Output::Master, "nothing is set by asking");
    assert_eq!(names(&a), ["Master", "Echo", "Room", "Drums", "Sends only"]);
    assert_eq!((open(&a).now, steps(&a)), (Some(0), 0));
    take(&mut a, "Room")?;
    assert_eq!(output(&a), Output::Bus(bus(&a, "Room")));
    assert!(a.desk.choices.is_none());
    assert_eq!(steps(&a), 1);
    // By keys: the arrows, Home and End go through it, and Esc leaves it.
    see(&mut a);
    key(&mut a, "Enter")?;
    assert_eq!(open(&a).now, Some(2));
    keys(&mut a, "Down Up End")?;
    assert_eq!(open(&a).at, 4);
    keys(&mut a, "Down")?;
    assert_eq!(open(&a).at, 0, "it goes round");
    keys(&mut a, "End Home Esc")?;
    assert!(a.desk.choices.is_none());
    assert_eq!((output(&a), steps(&a)), (Output::Bus(bus(&a, "Room")), 1));
    // What it is already is no edit.
    keys(&mut a, "Enter Enter")?;
    assert!(a.desk.choices.is_none());
    assert_eq!(steps(&a), 1);
    keys(&mut a, "Enter Down Enter")?;
    assert_eq!((output(&a), steps(&a)), (Output::Bus(bus(&a, "Drums")), 2));
    // A press beside it closes it and presses nothing else.
    click(&mut a, Strip(Part::Output(0)))?;
    see(&mut a);
    a.press(1430., 890.)?;
    a.release()?;
    assert!(a.desk.choices.is_none());
    assert_eq!(steps(&a), 2);
    // The right button and the keys beside Enter go by steps.
    see(&mut a);
    let (x, y) = middle(find(&a, Strip(Part::Output(0))));
    a.secondary(x, y)?;
    assert_eq!((output(&a), steps(&a)), (Output::Bus(bus(&a, "Room")), 3));
    key(&mut a, "Up")?;
    assert_eq!((output(&a), steps(&a)), (Output::Bus(bus(&a, "Drums")), 4));
    Ok(())
}

#[test]
fn typing_narrows_a_list_to_what_begins_so() -> Result<()> {
    let mut a = song(3)?;
    click(&mut a, Strip(Part::Output(0)))?;
    a.type_text("ro")?;
    assert_eq!(names(&a), ["Room"]);
    key(&mut a, "Backspace")?;
    assert_eq!(names(&a), ["Room"]);
    key(&mut a, "Backspace")?;
    assert_eq!(names(&a).len(), 5);
    // A word inside of a name counts as its beginning, and else any part.
    a.type_text("only")?;
    assert_eq!(names(&a), ["Sends only"]);
    keys(&mut a, "Ctrl+Backspace")?;
    a.type_text("zz")?;
    see(&mut a);
    assert!(names(&a).is_empty());
    key(&mut a, "Enter")?;
    assert!(a.desk.choices.is_some(), "there was nothing to take");
    keys(&mut a, "Ctrl+Backspace")?;
    a.type_text("drum")?;
    key(&mut a, "Enter")?;
    let output = a.now.session.tracks[0].lane.routing.output;
    assert_eq!(output, Output::Bus(bus(&a, "Drums")));
    Ok(())
}

/// The keys may be at a send that is not drawn, or that the next strip does
/// not have. The list is at the strip all the same and says what it is for.
#[test]
fn a_new_send_is_asked_for_at_its_strip() -> Result<()> {
    let mut a = song(3)?;
    click(&mut a, Strip(Part::AddSend(0)))?;
    take(&mut a, "Room")?;
    for n in [0, 1] {
        a.mixer_select(n)?;
        see(&mut a);
        let out = Strip(Part::Output(n as u16));
        let out = *a.hits.iter().rev().find(|h| h.action == out).unwrap();
        key(&mut a, "N")?;
        let c = a.desk.choices.as_ref().context("no list")?;
        assert_eq!(c.title, "Add strip send");
        let [x, ..] = c.spot.context("not at a control")?;
        assert!((out.x - 20. ..out.x + out.w).contains(&x), "{x} {out:?}");
        key(&mut a, "Esc")?;
    }
    assert_eq!(a.mixer.spot, mixer::Spot::Volume);
    Ok(())
}

/// What is typed stays where it is, also in a list that is above its control.
#[test]
fn the_field_stays_in_place_while_a_list_gets_shorter() -> Result<()> {
    let mut a = song(3)?;
    for n in 0..30 {
        a.now.session.routing.add(&format!("Return {n}"))?;
    }
    see(&mut a);
    click(&mut a, Strip(Part::Output(0)))?;
    for (spot, below) in [(40., true), (600., false)] {
        let c = a.desk.choices.as_mut().context("no list")?;
        c.spot = Some([100., spot, 120., 20.]);
        let (y, high) = c.place(740.);
        assert_eq!(y > spot, below);
        for text in ["room", "zz"] {
            a.type_text(text)?;
            let c = a.desk.choices.as_ref().context("no list")?;
            let now = c.place(740.);
            assert_eq!(now.0, y, "{text}");
            assert_eq!(now.1 < high, below, "{text}");
            keys(&mut a, "Ctrl+Backspace")?;
        }
        assert_eq!(a.desk.choices.as_ref().unwrap().place(740.), (y, high));
    }
    Ok(())
}

#[test]
fn a_send_asks_for_its_bus() -> Result<()> {
    let mut a = song(3)?;
    click(&mut a, Strip(Part::AddSend(0)))?;
    assert_eq!(names(&a), ["New bus", "Echo", "Room", "Drums"]);
    take(&mut a, "Room")?;
    assert_eq!((sends(&a, 0), steps(&a)), (vec![bus(&a, "Room")], 1));
    // By its key, and what is sent to already is left out.
    see(&mut a);
    key(&mut a, "N")?;
    assert_eq!(names(&a), ["New bus", "Echo", "Drums"]);
    key(&mut a, "Enter")?;
    let made = bus(&a, "Return 4");
    assert_eq!((sends(&a, 0), steps(&a)), (vec![bus(&a, "Room"), made], 2));
    a.action(Undo)?;
    assert_eq!(a.now.session.routing.buses.len(), 3);
    Ok(())
}

#[test]
fn several_tracks_get_the_same_send_in_one_step() -> Result<()> {
    let mut a = song(4)?;
    let echo = bus(&a, "Echo");
    let (bus_, level, pre) = (echo, 0.25, true);
    a.now.session.tracks[1].lane.routing.sends.push(Send { bus: bus_, level, pre });
    a.rebuild()?;
    a.undo.clear();
    a.pick_tracks(vec![0, 1, 2]);
    see(&mut a);
    click(&mut a, Strip(Part::AddSend(0)))?;
    take(&mut a, "Echo")?;
    assert_eq!(steps(&a), 1);
    for i in 0..3 {
        assert_eq!(sends(&a, i), [echo], "track {i}");
    }
    assert!(sends(&a, 3).is_empty());
    let kept = a.now.session.tracks[1].lane.routing.sends[0];
    assert_eq!((kept.level, kept.pre), (0.25, true), "the send that was there stays");
    // All of them send there now. One that only some of them have is offered.
    see(&mut a);
    click(&mut a, Strip(Part::AddSend(1)))?;
    assert_eq!(names(&a), ["New bus", "Room", "Drums"]);
    take(&mut a, "New bus")?;
    assert_eq!(steps(&a), 2);
    assert_eq!(a.now.session.routing.buses.len(), 4, "one bus for all of them");
    a.action(Undo)?;
    for i in 0..3 {
        assert_eq!(sends(&a, i), [echo], "track {i}");
    }
    // A strip that is not among the chosen ones is alone.
    see(&mut a);
    click(&mut a, Strip(Part::AddSend(3)))?;
    take(&mut a, "Room")?;
    assert_eq!((sends(&a, 3).len(), sends(&a, 0).len()), (1, 1));
    Ok(())
}

#[test]
fn what_cannot_be_taken_says_why() -> Result<()> {
    let mut a = song(2)?;
    // Echo plays to Room, so Room cannot send to Echo.
    let (echo, room) = (bus(&a, "Echo"), bus(&a, "Room"));
    let at = a.now.session.routing.index(echo).unwrap();
    a.now.session.routing.buses[at].output = Output::Bus(room);
    a.rebuild()?;
    a.undo.clear();
    a.mixer_refresh();
    let strip = a.mixer.strips.iter().position(|s| s.lane == Lane::Bus(room)).unwrap();
    see(&mut a);
    for part in [Part::AddSend(strip as u16), Part::Output(strip as u16)] {
        click(&mut a, Strip(part))?;
        assert!(row(&a, "Echo").why.is_some(), "{part:?}");
        assert!(row(&a, "Room").why.is_some(), "{part:?}");
        assert!(row(&a, "Drums").why.is_none(), "{part:?}");
        take(&mut a, "Echo")?;
        assert!(a.desk.choices.is_some(), "the list stays");
        assert!(a.status.contains("feed back"), "{}", a.status);
        a.type_text("echo")?;
        key(&mut a, "Enter")?;
        assert!(a.desk.choices.is_some());
        key(&mut a, "Esc")?;
        assert_eq!(steps(&a), 0);
    }
    // No more sends or buses than there can be.
    let ids: Vec<u16> = (0..MAX_SENDS)
        .map(|n| a.now.session.routing.add(&format!("Return {n}")))
        .collect::<Result<_>>()?;
    let full = |bus: &u16| Send { bus: *bus, level: 0.5, pre: false };
    a.now.session.tracks[0].lane.routing.sends = ids.iter().map(full).collect();
    for n in a.now.session.routing.buses.len()..MAX_BUSES {
        a.now.session.routing.add(&format!("Further {n}"))?;
    }
    a.rebuild()?;
    a.mixer_select(0)?;
    let why = key(&mut a, "N").unwrap_err().to_string();
    assert!(why.contains(&MAX_SENDS.to_string()), "{why}");
    a.mixer_select(1)?;
    see(&mut a);
    key(&mut a, "N")?;
    let why = row(&a, "New bus").why.clone().unwrap();
    assert!(why.contains(&MAX_BUSES.to_string()), "{why}");
    Ok(())
}

/// Tracks are chosen, sent to a bus and given a send without the pointer and
/// with few keys.
#[test]
fn ten_tracks_are_routed_by_keys_alone() -> Result<()> {
    let mut a = song(10)?;
    a.layout_show(layout::Kind::Arrange)?;
    see(&mut a);
    let mut used = 0;
    let mut press = |a: &mut Studio, all: &str| -> Result<()> {
        used += all.split_whitespace().count();
        keys(a, all)?;
        see(a);
        Ok(())
    };
    press(&mut a, "Ctrl+Home")?;
    a.action(Select(0))?;
    a.arrange.focus = true;
    for _ in 1..10 {
        press(&mut a, "Shift+Down")?;
    }
    assert_eq!(a.chosen().0.len(), 10);
    press(&mut a, "2")?;
    let find = |a: &Studio| a.mixer.spot == mixer::Spot::Output;
    for _ in 0..12 {
        if find(&a) {
            break;
        }
        press(&mut a, "Tab")?;
    }
    assert!(find(&a));
    press(&mut a, "Enter")?;
    a.type_text("d")?;
    press(&mut a, "Enter N")?;
    a.type_text("e")?;
    press(&mut a, "Enter")?;
    let (drums, echo) = (bus(&a, "Drums"), bus(&a, "Echo"));
    for i in 0..10 {
        let r = &a.now.session.tracks[i].lane.routing;
        assert_eq!(r.output, Output::Bus(drums), "track {i}");
        assert_eq!(sends(&a, i), [echo], "track {i}");
    }
    assert_eq!(steps(&a), 2);
    // And the two letters.
    println!("{} keys", used + 2);
    assert!(used <= 22, "{} keys", used + 2);
    Ok(())
}

/// From the press to the picture, and for each letter that narrows the list.
#[test]
fn a_list_of_a_large_project_opens_and_narrows_at_once() -> Result<()> {
    let fonts = fonts();
    let limit = if cfg!(debug_assertions) { 1_500. } else { 100. };
    for (tracks, buses) in [(1_000, 200), (crate::session::MAX_TRACKS, MAX_BUSES)] {
        let mut a = wide(tracks)?;
        for n in a.now.session.routing.buses.len()..buses {
            a.now.session.routing.add(&format!("Return {}", n + 1))?;
        }
        let ids: Vec<u16> = a.now.session.routing.buses.iter().map(|b| b.id).collect();
        for (i, t) in a.now.session.tracks.iter_mut().enumerate() {
            t.lane.routing.output = Output::Bus(ids[i % ids.len()]);
        }
        a.layout_show(layout::Kind::Mix)?;
        mixer::size_tests::frame(&mut a, &fonts)?;
        for part in [Part::AddSend(0), Part::Output(0)] {
            let h = a.hits.iter().rev().find(|h| h.action == Strip(part)).copied();
            let (x, y) = middle(h.context("The strip is not in view")?);
            let took = Watch::start();
            a.press(x, y)?;
            a.release()?;
            mixer::size_tests::frame(&mut a, &fonts)?;
            let first = took.elapsed().as_secs_f64() * 1000.;
            assert!(open(&a).rows.len() >= buses);
            let took = Watch::start();
            a.type_text("return 19")?;
            mixer::size_tests::frame(&mut a, &fonts)?;
            let next = took.elapsed().as_secs_f64() * 1000.;
            println!("{tracks} tracks, {buses} buses, {part:?}: {first:.1} ms to open, {next:.1} ms to narrow");
            assert!(first < limit && next < limit);
            key(&mut a, "Esc")?;
            mixer::size_tests::frame(&mut a, &fonts)?;
        }
    }
    Ok(())
}

/// The second press of a double click still types a value, though the first one
/// opened a list.
#[test]
fn a_double_click_on_a_row_goes_through_its_list() -> Result<()> {
    let mut a = song(3)?;
    a.layout_show(layout::Kind::Arrange)?;
    a.action(Select(0))?;
    see(&mut a);
    let row = |a: &Studio| {
        let at = |r: &inspector::Row| r.label.trim() == "Stem type";
        a.inspector.rows.iter().position(at).unwrap()
    };
    a.inspector.top = row(&a).saturating_sub(2);
    see(&mut a);
    let want = Action::Inspect(inspector::Part::Row(row(&a)));
    let (x, y) = middle(find(&a, want));
    a.wave_clicks(1);
    a.press(x, y)?;
    a.release()?;
    assert!(a.desk.choices.is_some());
    see(&mut a);
    a.wave_clicks(2);
    a.press(x, y)?;
    a.release()?;
    assert!(a.desk.choices.is_none());
    assert!(a.desk.ask.is_some() || a.entering(), "{}", a.status);
    assert_eq!(steps(&a), 0);
    Ok(())
}

/// A field of a dialog with several answers, by the keys that it has for itself.
#[test]
fn a_field_of_a_dialog_steps_and_lists() -> Result<()> {
    let mut a = song(3)?;
    a.perform(commands::index("track.new"))?;
    let at = |a: &Studio| {
        let f = a.desk.dialog.as_ref().unwrap();
        f.picked(f.at)
    };
    let pick = |a: &Studio| {
        let f = a.desk.dialog.as_ref().unwrap();
        matches!(f.items[f.at].field, dialog::Field::Pick { .. })
    };
    while !pick(&a) {
        key(&mut a, "Tab")?;
    }
    see(&mut a);
    let first = at(&a);
    key(&mut a, "Right")?;
    let next = at(&a);
    assert_ne!(next, first);
    key(&mut a, "Left")?;
    assert_eq!(at(&a), first);
    a.type_text(" ")?;
    assert_eq!(open(&a).now, Some(first));
    see(&mut a);
    key(&mut a, "Esc")?;
    assert!(a.desk.choices.is_none() && a.desk.dialog.is_some());
    a.type_text(" ")?;
    go_on(&mut a)?;
    assert_eq!(at(&a), next);
    assert!(a.desk.dialog.is_some());
    Ok(())
}
