// SPDX-License-Identifier: GPL-3.0-or-later
//! Modules for hardware on the patch page, on a device that is not there.
use super::*;
use crate::{
    audio::{
        io::double::Double,
        sound::{volts::tuning::Tuning, Kind as Dev},
    },
    studio::{
        volts::tests::{made, to, with_on},
        wires::tests::Desk,
    },
};

/// The patch page with one module of each of these kinds.
fn page(kinds: &[Kind]) -> Result<Desk> {
    let clock = made(Dev::VoltClock, &[("Clock to", to(3))]);
    let mut a = with_on(Double::new(8, 6), vec![clock])?;
    let mut p = Patch {
        enabled: true,
        ..Default::default()
    };
    for (i, k) in kinds.iter().enumerate() {
        p.add(Node {
            at: Some([4 + 14 * i as i16, 4]),
            ..Node::new(*k)
        })?;
    }
    a.now.session.tracks[0].lane.modular = p;
    a.app.action(Action::Tab(PAGE))?;
    a.hits = vec![Hit {
        action: Action::Patch(Part::Canvas),
        x: 0.,
        y: 0.,
        w: 1000.,
        h: 600.,
    }];
    a.patch_tick();
    a.patch_tick();
    assert!(a.patch_ready() && a.patch_home() == Home::Track);
    Ok(a)
}
/// Open the list of a module's connector by keyboard.
fn list(a: &mut Desk, id: u16, k: Key) -> Result<Vec<(String, String)>> {
    (a.patch.focus, a.patch.at, a.patch.panel) = (Some(id), At::Knob(0), None);
    a.patch_key(k, false)?;
    a.patch_offer();
    let popup = a.patch.popup.as_ref().context("no list")?;
    let row = |i: &usize| {
        let r = &popup.all[*i];
        (r.label.clone(), r.side.clone())
    };
    Ok(popup.rows.iter().map(row).collect())
}
fn choose(a: &mut Desk, label: &str) -> Result<()> {
    let popup = a.patch.popup.as_mut().context("no list")?;
    let at = popup.rows.iter().position(|i| popup.all[*i].label == label);
    popup.pick = at.with_context(|| format!("no {label}"))?;
    let done = a.patch_key(Key::Accept(false), false);
    a.patch.popup = None;
    done
}
fn code(a: &Desk, i: usize) -> f32 {
    a.now.session.tracks[0].lane.modular.nodes[i].params[0]
}

#[test]
fn a_module_is_connected_from_a_list_that_knows_what_is_taken() -> Result<()> {
    let mut a = page(&[Kind::VoltsOut, Kind::GearOut, Kind::VoltsIn, Kind::GearIn])?;
    let ids: Vec<u16> = patch(&a).nodes.iter().map(|n| n.id).collect();
    let rows = list(&mut a, ids[0], Key::Enter)?;
    let used: Vec<&str> = rows
        .iter()
        .filter(|r| r.1 == "In use")
        .map(|r| &*r.0)
        .collect();
    // The speakers have the first two, and a clock the fourth.
    assert_eq!(used, ["Out 1", "Out 2", "Out 4"]);
    assert_eq!((rows.len(), &*rows[0].0), (9, "Not connected"));
    let e = choose(&mut a, "Out 4").unwrap_err().to_string();
    assert!(e.contains("has a voltage already: Gear, CV clock"), "{e}");
    list(&mut a, ids[0], Key::Enter)?;
    choose(&mut a, "Out 6")?;
    assert_eq!(code(&a, 0), Jack::code(Some(Jack::Mono(5))));
    assert!(a.status.contains("DC-coupled"), "{}", a.status);
    assert_eq!(knob_text(&patch(&a).nodes[0], 0), "Out 6");
    assert_eq!(setting(patch(&a), 0, Default::default()), "To gear");
    // A sound goes to pairs as well, but not to a voltage.
    let rows = list(&mut a, ids[1], Key::Enter)?;
    let used: Vec<&str> = rows
        .iter()
        .filter(|r| r.1 == "In use")
        .map(|r| &*r.0)
        .collect();
    assert_eq!(used, ["Out 3-4", "Out 5-6", "Out 4", "Out 6"]);
    choose(&mut a, "Out 7-8")?;
    assert_eq!(code(&a, 1), Jack::code(Some(Jack::Pair(6))));
    // And no voltage goes to the sound.
    list(&mut a, ids[0], Key::Enter)?;
    let e = choose(&mut a, "Out 7").unwrap_err().to_string();
    assert!(e.contains("is heard: Gear, Hardware out"), "{e}");
    // Inputs are for everybody.
    for (i, label) in [(2, "In 3"), (3, "In 3-4")] {
        let rows = list(&mut a, ids[i], Key::Enter)?;
        assert!(rows.iter().all(|r| r.1.is_empty()));
        choose(&mut a, label)?;
        assert!(code(&a, i) > 0.);
    }
    // Raising it goes nowhere: the list is the way.
    (a.patch.focus, a.patch.at) = (Some(ids[0]), At::Knob(0));
    let why = a.patch.refusal(patch(&a), Key::Adjust(1, false));
    assert_eq!(why, Some("Enter lists the connectors of the audio device"));
    // Taken away and brought back.
    list(&mut a, ids[0], Key::Enter)?;
    choose(&mut a, "Not connected")?;
    assert_eq!(code(&a, 0), 0.);
    a.app.action(Action::Undo)?;
    assert_eq!(code(&a, 0), 6.);
    // The speakers cannot go where the module is.
    let e = a.place_toggle(audio::io::Place::Phones);
    assert!(e.is_err() || !a.section().phones.on);
    Ok(())
}

#[test]
fn a_pitch_takes_a_calibration_by_its_name() -> Result<()> {
    let mut a = page(&[Kind::PitchVoltsOut, Kind::VoltsOut])?;
    let table = Tuning {
        name: "Low oscillator".into(),
        points: vec![[0., 0.1], [5., 5.2]],
    };
    a.wires.book.tunings.push(table.clone());
    let ids: Vec<u16> = patch(&a).nodes.iter().map(|n| n.id).collect();
    let rows = list(&mut a, ids[0], Key::Record)?;
    assert_eq!(rows[1], ("Low oscillator".into(), "2 steps".into()));
    choose(&mut a, "Low oscillator")?;
    assert_eq!(patch(&a).nodes[0].tuning, Some(table));
    list(&mut a, ids[0], Key::Record)?;
    choose(&mut a, "No calibration")?;
    assert_eq!(patch(&a).nodes[0].tuning, None);
    // Other modules have none.
    assert!(list(&mut a, ids[1], Key::Record).is_err());
    Ok(())
}
fn patch(a: &Desk) -> &Patch {
    &a.now.session.tracks[0].lane.modular
}
