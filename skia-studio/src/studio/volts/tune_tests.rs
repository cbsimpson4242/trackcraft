// SPDX-License-Identifier: GPL-3.0-or-later
//! A calibration as the user does it, on an oscillator that is not there.
use super::*;
use crate::audio::io::double::Double;
use crate::studio::volts::tests::{made, note, place, to, with_on};

fn gear(d: &Double) {
    let mut phase = 0f64;
    d.bench().gear = Some(Box::new(move |out, ins| {
        let volts = out[4] * 5. * 0.96 + 0.07;
        phase = (phase + 65.406 * (volts as f64).exp2() / 48_000.).fract();
        ins[1] += out[5] * 0.3 * (phase * std::f64::consts::TAU).sin() as f32;
    }));
}
fn synth() -> Module {
    let set = [
        ("Pitch to", to(4)),
        ("Gate to", to(5)),
        ("Return", to(1)),
        ("Full scale", 5.),
    ];
    made(Kind::VoltSynth, &set)
}

#[test]
fn a_calibration_is_made_named_and_found_again() -> Result<()> {
    let d = Double::new(8, 4);
    d.bench().block = 1_024;
    gear(&d);
    let mut a = with_on(d, vec![synth(), made(Kind::VoltSynth, &[])])?;
    // Begun and ended by the same control.
    a.press("Chain", "Calibrate", 1)?;
    a.run(20_000)?;
    assert_eq!(a.shows("Chain", "Calibrate"), "Stop");
    assert!(note(&a).0.starts_with("Calibrating"), "{:?}", note(&a));
    a.press("Chain", "Calibrate", 1)?;
    assert!(a.status.contains("Nothing was changed"));
    assert_eq!(a.shows("Chain", "Tuned by"), "None");

    a.press("Chain", "Calibrate", 1)?;
    let mut turns = 0;
    while a.tuner_active() {
        a.run(4_096)?;
        turns += 1;
        assert!(turns < 4_000, "no end");
    }
    assert!(a.status.contains("in tune within"), "{}", a.status);
    a.tick()?;
    assert_eq!(a.shows("Chain", "Tuned by"), "Gear");
    let m = a.now.session.tracks[0].lane.sound.modules[0].clone();
    let t = m.tuning.clone().context("no table")?;
    assert!(t.points.len() > 8);
    assert_eq!(a.wires.book.tunings, std::slice::from_ref(&t));
    a.tuning_named((Owner::Track(0), Way::default()), m.id, " Low oscillator ")?;
    a.tick()?;
    assert_eq!(a.shows("Slots", "Name tuning"), "Low oscillator");
    assert!(a
        .wires
        .book
        .tunings
        .iter()
        .any(|t| t.name == "Low oscillator"));

    // Another device takes it by its name, and both ways lead there.
    a.open_device(1)?;
    a.tick()?;
    a.press("Chain", "Tuned by", -1)?;
    assert_eq!(a.shows("Chain", "Tuned by"), "Low oscillator");
    let other = &a.now.session.tracks[0].lane.sound.modules[1];
    assert_eq!(other.tuning.as_ref().map(|t| &t.points), Some(&t.points));
    a.app.action(Action::Undo)?;
    assert_eq!(a.now.session.tracks[0].lane.sound.modules[1].tuning, None);
    // One without its table says so, as a preset from elsewhere would have it.
    a.now.session.tracks[0].lane.sound.modules[1].tuning = Some(Tuning {
        name: "Elsewhere".into(),
        points: vec![],
    });
    a.tick()?;
    let (text, wrong) = note(&a);
    assert!(wrong && text.contains("not on this computer"), "{text}");
    Ok(())
}

#[test]
fn a_calibration_needs_free_connectors_and_a_stopped_song() -> Result<()> {
    let mut a = with_on(Double::new(8, 4), vec![synth()])?;
    let at = |name| place(Kind::VoltSynth, name);
    let put = |a: &mut wires::tests::Desk, name, v| {
        a.now.session.tracks[0].lane.sound.modules[0].params[at(name)] = v;
        a.tick()
    };
    for (name, bad, good, says) in [
        ("Return", 0., to(1), "input that the gear is heard on"),
        ("Pitch to", 0., to(4), "output for the pitch"),
        ("Gate to", to(1), to(5), "not free: Main speakers"),
    ] {
        put(&mut a, name, bad)?;
        let e = a.press("Chain", "Calibrate", 1).unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
        put(&mut a, name, good)?;
    }
    a.app.action(Action::Play)?;
    let e = a.press("Chain", "Calibrate", 1).unwrap_err().to_string();
    assert!(e.contains("Stop playback"), "{e}");
    Ok(())
}
