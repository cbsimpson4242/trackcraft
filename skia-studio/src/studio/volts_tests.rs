// SPDX-License-Identifier: GPL-3.0-or-later
//! Voltages in the editor, on a device that is not there.
use super::*;
use crate::audio::{io::double::Double, routing::Output, sound::Kind};
use wires::tests::{desk, Desk, Face};

pub(in crate::studio) fn place(kind: Kind, name: &str) -> usize {
    let at = kind.specs().iter().position(|s| s.name == name);
    at.unwrap_or_else(|| panic!("{kind:?} has no {name}"))
}
pub(in crate::studio) fn made(kind: Kind, set: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    set.iter()
        .for_each(|(name, v)| m.params[place(kind, name)] = *v);
    m
}
pub(in crate::studio) fn to(n: u8) -> f32 {
    Jack::code(Some(Jack::Mono(n)))
}
/// An editor with one track that has these devices, on its page of the first.
fn with(all: Vec<Module>) -> Result<Desk> {
    with_on(Double::new(8, 6), all)
}
pub(in crate::studio) fn with_on(d: Double, all: Vec<Module>) -> Result<Desk> {
    let mut a = desk(d, vec![wires::tests::track("Gear", 90_000, |_| 0.)])?;
    let p = &mut a.now.session.tracks[0].lane.sound;
    p.enabled = true;
    for m in all {
        p.insert(None, m)?;
    }
    a.open_device(0)?;
    a.tick()?;
    Ok(a)
}
pub(in crate::studio) fn note(a: &Desk) -> (String, bool) {
    let shown = a.viewer.shown.first().expect("nothing on show");
    shown.note.clone().expect("no note")
}

#[test]
fn a_voltage_is_only_offered_outputs_that_nobody_hears() -> Result<()> {
    let clock = made(Kind::VoltClock, &[]);
    let other = made(Kind::VoltClock, &[("Clock to", to(3))]);
    let mut a = with(vec![clock, other])?;
    let (text, wrong) = note(&a);
    assert!(text.contains("DC-coupled") && !wrong, "{text}");
    // The speakers are on the first two, and the other clock is on the fourth.
    a.press("Settings", "Clock to", 1)?;
    assert_eq!(a.shows("Settings", "Clock to"), "Out 3");
    assert!(a.status.contains("Main speakers"), "{}", a.status);
    a.press("Settings", "Clock to", 1)?;
    assert_eq!(a.shows("Settings", "Clock to"), "Out 5");
    assert!(a.status.contains("Gear, CV clock"), "{}", a.status);
    a.press("Settings", "Run to", -1)?;
    assert_eq!(a.shows("Settings", "Run to"), "Out 8");
    a.press("Settings", "Reset to", -1)?;
    assert_eq!(a.shows("Settings", "Reset to"), "Out 7");
    a.tick()?;
    assert!(!note(&a).1);

    // Tracks are not offered any of them.
    let choices = a.output_ports(Output::Master);
    assert_eq!(choices, [Output::Port(Jack::Pair(0))]);
    // Nor do speakers and headphones go there.
    let e = a.place_toggle(audio::io::Place::Phones).unwrap_err();
    assert!(e.to_string().contains("carries a voltage"), "{e}");
    assert!(!a.section().phones.on);
    a.face(Face::Monitors)?;
    assert!(a.press("Second speakers", "Heard", 1).is_err());
    a.press("Main speakers", "Plays on", 1)?;
    assert_eq!(a.shows("Main speakers", "Plays on"), "Out 1-2");
    assert!(a.status.contains("carries a voltage"), "{}", a.status);
    a.press("For all", "Preview on", 1)?;
    assert_eq!(a.section().cue, Some(Jack::Pair(0)));

    // All of it can be undone.
    a.app.action(Action::Undo)?;
    a.open_device(0)?;
    assert_eq!(a.shows("Settings", "Reset to"), "None");
    Ok(())
}

#[test]
fn a_project_with_a_conflict_says_so_on_the_device() -> Result<()> {
    let mut a = with(vec![made(Kind::VoltClock, &[("Clock to", to(1))])])?;
    let (text, wrong) = note(&a);
    assert!(
        wrong && text.contains("output 2 has Main speakers"),
        "{text}"
    );
    let p = &mut a.now.session.tracks[0].lane.sound.modules[0];
    p.params[place(Kind::VoltClock, "Clock to")] = to(20);
    a.tick()?;
    let (text, wrong) = note(&a);
    assert!(wrong && text.contains("missing"), "{text}");
    Ok(())
}

#[test]
fn a_missing_output_of_a_voltage_is_listed_and_given_up() -> Result<()> {
    let mut a = with(vec![made(Kind::VoltOut, &[("Volts to", to(20))])])?;
    a.face(Face::Missing)?;
    let tools = a.wires_tools();
    let row = tools
        .iter()
        .position(|t| t.label.contains("volts") || t.value.contains("volts"));
    let row = row.context("not listed")?;
    a.app.adjust(row, -1)?;
    let p = &a.now.session.tracks[0].lane.sound.modules[0].params;
    assert_eq!(p[place(Kind::VoltOut, "Volts to")], 0.);
    Ok(())
}
