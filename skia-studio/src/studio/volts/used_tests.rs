// SPDX-License-Identifier: GPL-3.0-or-later
//! Who uses which connector, and what the user knows about them.
use super::*;
use crate::audio::{
    io::double::Double,
    modular::{self, Node},
    sound::Kind as Fx,
};
use crate::studio::{
    volts::tests::{made, note, place, to, with_on},
    wires::tests::{track, Desk},
};

fn rows(a: &Desk, group: &str) -> Vec<(String, String, bool)> {
    let all = a.wires_tools().into_iter().filter(|t| t.group == group);
    all.map(|t| (t.label.into(), t.value, t.active)).collect()
}
fn row(label: &str, value: &str, wrong: bool) -> (String, String, bool) {
    (label.into(), value.into(), wrong)
}
/// Two clocks that want the same output, a gate where the speakers are, and a
/// patch with a voltage of its own.
fn crowded() -> Result<Desk> {
    let one = made(Fx::VoltClock, &[("Clock to", to(4)), ("Run to", to(1))]);
    let two = made(Fx::VoltClock, &[("Clock to", to(4)), ("Offset", 2.)]);
    let mut a = with_on(Double::new(8, 6), vec![one, two])?;
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let mut n = Node::new(modular::Kind::VoltsOut);
    n.params[0] = to(6);
    p.add(n)?;
    a.now.session.tracks[0].lane.modular = p;
    let mut voice = track("Voice", 48_000, |_| 0.);
    voice.lane.record.input = Input::Mono(3);
    voice.lane.routing.output = Output::Port(Jack::Pair(2));
    a.now.session.tracks.push(voice);
    a.tick()?;
    a.face(Face::Used)?;
    Ok(a)
}

#[test]
fn everything_that_uses_a_connector_is_listed_with_what_is_in_its_way() -> Result<()> {
    let mut a = crowded()?;
    assert_eq!(
        rows(&a, OUTPUTS),
        [
            row(
                "Gear, CV clock: Run to",
                "Out 2 • taken by Main speakers",
                true
            ),
            row(
                "Gear, CV clock: Clock to",
                "Out 5 • taken by Gear, CV clock",
                true
            ),
            row("Main speakers", "Out 1-2", false),
            row("Voice", "Out 3-4", false),
            row("Gear, CV clock: Clock to", "Out 5 • voltage", false),
            row("Gear, Voltage out", "Out 7 • voltage", false),
        ]
    );
    assert_eq!(rows(&a, INPUTS), [row("Voice", "In 4", false)]);
    assert_eq!(a.shows("Audio", "Clashes"), "2");
    a.press("Audio", "Clashes", 1)?;
    assert!(
        a.status.contains("is silent: Main speakers has Out 2"),
        "{}",
        a.status
    );

    // The other button gives a connector up, and it can be had back.
    a.press(OUTPUTS, "Gear, CV clock: Run to", -1)?;
    assert_eq!(a.shows("Audio", "Clashes"), "1");
    a.press(OUTPUTS, "Voice", -1)?;
    assert_eq!(a.now.session.tracks[1].lane.routing.output, Output::Master);
    a.press(OUTPUTS, "Gear, Voltage out", -1)?;
    let patched = |a: &Desk| a.now.session.tracks[0].lane.modular.nodes[0].params[0];
    assert_eq!(patched(&a), 0.);
    a.press(INPUTS, "Voice", -1)?;
    assert_eq!(rows(&a, INPUTS), [row("Nothing", "–", false)]);
    a.press(INPUTS, "Nothing", 1)?;
    (0..2).try_for_each(|_| a.app.action(Action::Undo))?;
    assert_eq!(patched(&a), to(6));
    // The speakers are chosen elsewhere.
    a.face(Face::Used)?;
    assert!(a.press(OUTPUTS, "Main speakers", -1).is_err());
    a.press(OUTPUTS, "Main speakers", 1)?;
    assert_eq!(a.wires_face(), Face::Monitors);
    Ok(())
}

#[test]
fn a_row_leads_to_what_it_is_about() -> Result<()> {
    let mut a = crowded()?;
    a.press(OUTPUTS, "Gear, Voltage out", 1)?;
    assert_eq!(a.tab, patch::PAGE);
    let id = a.now.session.tracks[0].lane.modular.nodes[0].id;
    assert_eq!(a.patch.focus, Some(id));
    a.face(Face::Used)?;
    a.press(OUTPUTS, "Voice", 1)?;
    assert_eq!(a.now.track, 1);
    a.face(Face::Used)?;
    // The first of them is the one that has to do without its output.
    a.press(OUTPUTS, "Gear, CV clock: Clock to", 1)?;
    assert_eq!(a.now.track, 0);
    assert!(a.status.contains("silent"), "{}", a.status);
    assert!(!a.wires.open || a.sheet() != Some(controls::Sheet::Wires));
    Ok(())
}

#[test]
fn clocks_are_moved_from_the_page() -> Result<()> {
    let mut a = crowded()?;
    let mut midi = made(Fx::MidiClock, &[]);
    midi.port = Some("Drums".into());
    a.now.session.tracks[1].lane.sound.enabled = true;
    a.now.session.tracks[1].lane.sound.insert(None, midi)?;
    a.rebuild()?;
    let shown = |a: &Desk| rows(a, CLOCKS).into_iter().map(|r| r.1).collect::<Vec<_>>();
    assert_eq!(
        shown(&a),
        ["+0.0 ms • Out 5", "+2.0 ms • Out 5", "+0.0 ms • Drums"]
    );
    let last = rows(&a, CLOCKS)[2].0.clone();
    a.press(CLOCKS, &last, -1)?;
    a.press(CLOCKS, &last, -1)?;
    assert_eq!(shown(&a)[2], "-2.0 ms • Drums");
    let m = &a.now.session.tracks[1].lane.sound.modules[0];
    assert_eq!(m.params[place(Fx::MidiClock, "Offset")], -2.);
    a.app.action(Action::Undo)?;
    a.face(Face::Used)?;
    assert_eq!(shown(&a)[2], "-1.0 ms • Drums");
    Ok(())
}

#[test]
fn a_port_is_marked_for_voltages_and_the_program_remembers_it() -> Result<()> {
    let mut a = with_on(
        Double::new(8, 6),
        vec![made(Fx::VoltClock, &[("Clock to", to(4))])],
    )?;
    assert!(note(&a).0.contains("It needs DC-coupled"));
    let before = serde_json::to_value(&a.now.session.tracks[0].lane)?;
    a.face(Face::Connectors)?;
    a.press("Connector", "Side", 1)?;
    a.press("Outputs", "5-6", 1)?;
    assert_eq!(a.shows("Connector", "DC-coupled"), "Off");
    a.press("Connector", "DC-coupled", 1)?;
    assert_eq!(a.shows("Connector", "DC-coupled"), "On");
    assert_eq!(a.shows("Outputs", "5-6"), "DC-coupled");
    assert!(a.port_dc(false, Jack::Mono(5)) && !a.port_dc(true, Jack::Mono(5)));
    // It is a matter of the machine. The project does not change.
    assert_eq!(before, serde_json::to_value(&a.now.session.tracks[0].lane)?);
    let text = serde_json::to_string(&a.wires_kept())?;
    let back: Kept = serde_json::from_str(&text)?;
    assert_eq!(back, a.wires_kept());
    a.open_device(0)?;
    a.tick()?;
    let (text, wrong) = note(&a);
    assert!(text.contains("you marked") && !wrong, "{text}");
    Ok(())
}
