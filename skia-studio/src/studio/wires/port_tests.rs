// SPDX-License-Identifier: GPL-3.0-or-later
//! Ports that are hidden, marked and named, wherever one is chosen, and kept
//! by what a device is.
use super::tests::{desk, track, Desk};
use super::*;
use audio::{
    io::double::Double,
    sound::{Kind as Fx, Module},
};
use Jack::{Mono, Pair};

/// Eight channels each way: 3-4 is hidden, 5-6 a favourite with a name, and 7
/// and 8 are apart.
fn marked() -> Result<Desk> {
    let tone = || track("Tone", 4_800, |_| 0.25);
    let mut a = desk(Double::new(8, 8), vec![tone(), tone()])?;
    for input in [false, true] {
        a.ask_channels(input);
        a.port_edit(input, (Pair(2), 8), |s, j, _| s.mark(j, Mark::Hidden, true));
        a.port_edit(input, (Pair(4), 8), |s, j, _| s.mark(j, Mark::Favourite, true));
        a.port_edit(input, (Pair(6), 8), |s, j, _| s.split(j));
        a.port_named(input, Pair(4), "Desk")?;
    }
    Ok(a)
}
/// Everything that a chooser comes to, from what is there on.
fn round<T: PartialEq + Copy>(
    a: &mut Desk,
    mut step: impl FnMut(&mut Desk) -> Result<T>,
) -> Result<Vec<T>> {
    let mut all: Vec<T> = vec![];
    loop {
        let next = step(a)?;
        if all.contains(&next) {
            return Ok(all);
        }
        assert!(all.len() < 40);
        all.push(next);
    }
}
/// Without what is no port, from the favourite on.
fn ports(all: &[Option<Jack>]) -> Vec<Jack> {
    let all: Vec<Jack> = all.iter().flatten().copied().collect();
    let at = all.iter().position(|j| j.first() == 4).expect("no favourite");
    [&all[at..], &all[..at]].concat()
}
const WHOLE: [Jack; 4] = [Pair(4), Pair(0), Mono(6), Mono(7)];
const SINGLE: [Jack; 6] = [Mono(4), Mono(5), Mono(0), Mono(1), Mono(6), Mono(7)];

#[test]
fn every_chooser_has_favourites_first_and_no_hidden_port() -> Result<()> {
    let mut a = marked()?;
    let port = |o: Output| match o {
        Output::Port(jack) => Some(jack),
        _ => None,
    };
    // Outputs, which tracks and buses choose from on every page.
    let all: Vec<_> = a.output_ports(Output::Master).into_iter().map(port).collect();
    assert_eq!(all, WHOLE.map(Some));
    let all = round(&mut a, |a| {
        let s = a.now.session.clone();
        let ways = a.app.outputs(&s, &[0], None);
        let next = a.app.output_turn(&ways, s.tracks[0].lane.routing.output, true, 1)?;
        a.now.session.tracks[0].lane.routing.output = next;
        Ok(port(next))
    })?;
    assert_eq!(ports(&all), WHOLE);
    // One that is hidden stays where it is in use.
    a.now.session.tracks[0].lane.routing.output = Output::Port(Pair(2));
    assert!(a.output_ports(Output::Port(Pair(2))).contains(&Output::Port(Pair(2))));
    a.now.session.tracks[0].lane.routing.output = Output::Master;
    // The input of a track: favourites, pairs, channels.
    a.now.session.tracks[0].lane.record.input = Input::None;
    let all = round(&mut a, |a| {
        a.app.source_step(0, 1)?;
        Ok(a.now.session.tracks[0].lane.record.input)
    })?;
    // All else that is recorded from is no port.
    let all: Vec<_> = all.into_iter().map(jack_of).collect();
    let want = [Pair(4), Pair(0), Mono(4), Mono(5), Mono(0), Mono(1), Mono(6), Mono(7)];
    assert_eq!(ports(&all), want);
    a.now.session.tracks[0].lane.record.input = Input::Pair(2);
    a.app.source_step(0, 1)?;
    // It stands behind the others for as long as it is chosen, and not longer.
    assert_eq!(a.now.session.tracks[0].lane.record.input, Input::Master);
    a.app.source_step(0, -1)?;
    assert_eq!(a.now.session.tracks[0].lane.record.input, Input::Mono(7));
    // The key of a device: whole ports, then channels, and the one in use.
    let all = a.app.source_jacks(None);
    assert_eq!(all, [Pair(4), Pair(0), Mono(6), Mono(7), Mono(4), Mono(5), Mono(0), Mono(1)]);
    assert_eq!(a.app.source_jacks(Some(Pair(2))).last(), Some(&Pair(2)));
    // Speakers, and what is heard ahead of the mix.
    a.face(Face::Monitors)?;
    let all = round(&mut a, |a| {
        a.press("Main speakers", "Plays on", 1)?;
        Ok(Some(a.section().main.jack))
    })?;
    assert_eq!(ports(&all), WHOLE);
    let all = round(&mut a, |a| {
        a.press("For all", "Preview on", 1)?;
        Ok(a.section().cue)
    })?;
    assert_eq!(ports(&all), WHOLE);
    a.section_set(|s| (s.main.jack, s.cue) = (Pair(0), None));
    // The test signal.
    a.face(Face::Hardware)?;
    let all = round(&mut a, |a| {
        a.press("Test signal", "Plays on", 1)?;
        Ok(Some(a.wires.test.0))
    })?;
    assert_eq!(ports(&all), WHOLE);
    let all = round(&mut a, |a| {
        a.press("Test signal", "Comes back on", 1)?;
        Ok(Some(a.wires.test.1))
    })?;
    assert_eq!(ports(&all), SINGLE);
    // Connectors of devices: sound both ways, and voltages by the channel.
    // No voltage goes where the mix is, not even to speakers that are off.
    a.section_set(|s| s.main.jack = Pair(2));
    for (kind, name, want) in [
        (Fx::HardwareFx, "Send to", &WHOLE[..]),
        (Fx::HardwareFx, "Return", &WHOLE[..]),
        (Fx::VoltClock, "Clock to", &SINGLE[..]),
    ] {
        let mut m = Module::new(kind);
        m.id = 3;
        let at = m.kind.specs().iter().position(|s| s.name == name);
        let at = at.with_context(|| format!("no {name}"))?;
        m.params[at] = 0.;
        let all = round(&mut a, |a| {
            m.params[at] = a.app.setting_step(&m, at, 1).context("no connector")??;
            Ok(Jack::of_code(m.params[at]))
        })?;
        assert_eq!(ports(&all), want, "{name}");
        m.params[at] = Jack::code(Some(Pair(4)));
        if want == WHOLE {
            assert_eq!(a.setting_text(&m, at), "Desk");
        }
    }
    // A modulator that reads a voltage.
    let mut code = 0.;
    let all = round(&mut a, |a| {
        code = a.app.gauge_step(code, 1)?;
        Ok(Jack::of_code(code))
    })?;
    assert_eq!(ports(&all), SINGLE);
    Ok(())
}

#[test]
fn ports_are_marked_on_the_page() -> Result<()> {
    let mut a = desk(Double::new(4, 4), vec![track("Tone", 4_800, |_| 0.25)])?;
    a.face(Face::Connectors)?;
    a.press("Connector", "Side", 1)?;
    a.press("Outputs", "3-4", 1)?;
    a.press("Connector", "Hidden", 1)?;
    assert_eq!(a.shows("Outputs", "3-4"), "Hidden");
    assert_eq!(a.shows("Connector", "Hidden"), "On");
    assert_eq!(a.port_choice(false), [Pair(0)]);
    a.press("Connector", "Favourite", 1)?;
    assert_eq!((a.shows("Connector", "Hidden"), a.shows("Outputs", "3-4")), ("Off".into(), "Favourite".into()));
    a.port_named(false, Pair(2), "Desk")?;
    assert_eq!(a.shows("Outputs", "3-4"), "Desk • Favourite");
    assert_eq!(a.port_choice(false), [Pair(2), Pair(0)]);
    a.press("Connector", "Favourite", 1)?;
    assert_eq!(a.port_choice(false), [Pair(0), Pair(2)]);
    // The row that was clicked is the one that is chosen.
    a.press("Outputs", "1-2", 1)?;
    assert_eq!(a.wires.at, 0);
    a.press("Outputs", "3-4", 1)?;
    assert_eq!(a.wires.at, 1);
    Ok(())
}

/// Cards that can be told apart, by the name that each has now.
struct Known(std::sync::Mutex<Vec<(&'static str, &'static str)>>);
impl Shelf for Known {
    fn names(&self, _: bool) -> Result<Vec<String>> {
        Ok(self.0.lock().unwrap().iter().map(|c| c.0.into()).collect())
    }
    fn channels(&self, _: &str, _: bool) -> Option<usize> {
        Some(4)
    }
    fn identity(&self, name: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        all.iter().find(|c| c.0 == name).map(|c| c.1.into())
    }
    fn renamed(&self, _: &str, identity: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        all.iter().find(|c| c.1 == identity).map(|c| c.0.into())
    }
}

#[test]
fn names_stay_with_the_device_whatever_the_system_calls_it() -> Result<()> {
    let mut a = desk(Double::new(4, 4), vec![track("Tone", 4_800, |_| 0.25)])?;
    let shelf = Arc::new(Known(vec![("desk", "S1")].into()));
    // Set up before anybody asked what the device is.
    a.panel.io.output = Some("desk".into());
    a.port_named(false, Pair(2), "Phones")?;
    assert!(a.wires.book.devices.contains_key("desk"));
    a.wires.shelf = shelf.clone();
    a.wires_learn(false);
    assert_eq!(a.jack_name(false, Pair(2)), "Phones");
    assert_eq!(a.wires.book.devices.keys().collect::<Vec<_>>(), ["S1"]);
    // Another one was there first the next time and has its name now.
    *shelf.0.lock().unwrap() = vec![("desk", "S2"), ("desk_1", "S1")];
    assert!(a.wires_learn(false));
    assert_eq!(a.panel.io.output.as_deref(), Some("desk_1"));
    assert_eq!(a.jack_name(false, Pair(2)), "Phones");
    // The other one is chosen by hand and has names of its own.
    a.panel.io.output = Some("desk".into());
    a.wires_learn(true);
    assert_eq!(a.jack_name(false, Pair(2)), "Out 3-4");
    a.port_named(false, Pair(2), "Booth")?;
    // Both change places while they make a set.
    let part = |device: &str| audio::io::joint::Part {
        device: device.into(),
        outs: 4,
        ..Default::default()
    };
    a.panel.io.system = Kind::Joint;
    a.panel.io.output = None;
    a.panel.io.parts = vec![part("desk"), part("desk_1")];
    a.wires_learn(true);
    let names = |a: &Desk| [2, 6].map(|n| a.jack_name(false, Pair(n)).replace(" (missing)", ""));
    assert_eq!(names(&a), ["Booth", "Phones"]);
    *shelf.0.lock().unwrap() = vec![("desk", "S1"), ("desk_1", "S2")];
    assert!(a.wires_learn(false));
    let called: Vec<_> = a.panel.io.parts.iter().map(|p| p.device.as_str()).collect();
    assert_eq!(called, ["desk_1", "desk"]);
    assert_eq!(names(&a), ["Booth", "Phones"]);
    // One that is not there keeps its names, and is found when it is back.
    *shelf.0.lock().unwrap() = vec![("desk", "S1")];
    assert!(!a.wires_learn(false));
    assert_eq!(names(&a), ["Booth", "Phones"]);
    *shelf.0.lock().unwrap() = vec![("desk", "S1"), ("booth", "S2")];
    assert!(a.wires_learn(false));
    assert_eq!(a.panel.io.parts[0].device, "booth");
    // All of that is in the file.
    let kept = serde_json::to_string(&a.wires_kept())?;
    let kept: Kept = serde_json::from_str(&kept)?;
    assert_eq!(kept.book.devices, a.wires.book.devices);
    Ok(())
}
