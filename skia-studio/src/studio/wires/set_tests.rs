// SPDX-License-Identifier: GPL-3.0-or-later
//! Several devices as one on the audio page, with cards that are not there.
use super::*;
use audio::io::joint::tests::{Bench, Fake};
use super::super::tests::{desk, track, Desk};

/// The cards that a test has, to choose from.
struct Few(Vec<(&'static str, usize, usize)>, Vec<(&'static str, &'static str)>);
impl Shelf for Few {
    fn names(&self, input: bool) -> Result<Vec<String>> {
        let there = self.0.iter().filter(|c| if input { c.2 } else { c.1 } > 0);
        Ok(there.map(|c| c.0.to_string()).collect())
    }
    fn channels(&self, name: &str, input: bool) -> Option<usize> {
        let c = self.0.iter().find(|c| c.0 == name)?;
        Some(if input { c.2 } else { c.1 })
    }
    fn identity(&self, name: &str) -> Option<String> {
        let c = self.1.iter().find(|c| c.0 == name)?;
        Some(c.1.into())
    }
    fn renamed(&self, _: &str, identity: &str) -> Option<String> {
        let c = self.1.iter().find(|c| c.1 == identity)?;
        Some(c.0.into())
    }
}
const FEW: [(&str, usize, usize); 3] = [("First", 4, 0), ("Second", 2, 6), ("Third", 0, 2)];

/// An editor that plays on some cards. The page has only looked at them so far.
fn page(cards: &[(&'static str, usize, usize)]) -> Result<(Desk, Bench)> {
    let mut a = desk(
        audio::io::double::Double::new(2, 2),
        vec![track("Tone", 480_000, |_| 0.25)],
    )?;
    let fakes = cards.iter().map(|c| Fake::new(c.0, c.1, c.2)).collect();
    let bench = Bench::new(fakes);
    a.shelf_use(Arc::new(Few(cards.to_vec(), vec![])));
    a.wires.plug(bench.rig_of(vec![]));
    a.panel.io.system = Kind::Joint;
    a.panel.output_rate = None;
    a.device_changed();
    a.app.open_face(Face::Set)?;
    Ok((a, bench))
}
fn rows(a: &mut Desk) -> Vec<(String, String, bool)> {
    a.app.refresh_tools(900.);
    let all = a.app.panel.tools.iter().filter(|t| t.group == LIST);
    all.map(|t| (t.label.to_string(), t.value.clone(), t.active)).collect()
}
fn parts(a: &Desk) -> Vec<(&str, u16, u16, bool)> {
    let all = a.panel.io.parts.iter();
    all.map(|p| (p.device.as_str(), p.outs, p.ins, p.clock)).collect()
}
/// Time goes by, with a look of the window at everything now and then.
fn wait(a: &mut Desk, bench: &Bench, seconds: f64) -> Result<()> {
    for _ in 0..(seconds / 0.02) as usize {
        std::thread::sleep(std::time::Duration::from_micros(300));
        bench.pass(0.02);
        a.app.tick()?;
    }
    Ok(())
}

#[test]
fn a_set_is_put_together_on_the_page() -> Result<()> {
    let (mut a, _bench) = page(&FEW)?;
    a.panel.io.system = Kind::Direct;
    (a.panel.io.output, a.panel.io.input) = (Some("First".into()), Some("Second".into()));
    assert_eq!(rows(&mut a), [("None".into(), "–".into(), false)]);
    // It begins with what was in use.
    a.press("The set", "Use it", 1)?;
    assert_eq!(a.panel.io.system, Kind::Joint);
    assert_eq!(parts(&a), [("First", 2, 0, true), ("Second", 0, 2, false)]);
    assert_eq!(a.status, "Used as one device: First, Second");
    a.press("The set", "Add a device", 1)?;
    assert_eq!(parts(&a)[2], ("Third", 0, 2, false));
    assert_eq!(a.shows(ONE, "Which one"), "Third");
    // No device is there twice, whichever way one looks for another.
    a.press(ONE, "Which one", 1)?;
    assert_eq!(parts(&a)[2].0, DEFAULT);
    a.press(ONE, "Which one", -1)?;
    assert_eq!(parts(&a)[2].0, "Third");
    assert!(a.press(ONE, "Gives the clock", 1).is_err(), "it has no outputs");
    assert!(a.press(ONE, "Its outputs", 1).is_ok());
    assert_eq!(parts(&a)[2].1, 0, "it has none to give");
    // Another one is chosen, gets more to do and the clock.
    a.press(LIST, "Second", 1)?;
    a.press(ONE, "Its outputs", 1)?;
    (0..9).try_for_each(|_| a.press(ONE, "Its inputs", 1))?;
    a.press(ONE, "Gives the clock", 1)?;
    assert_eq!(
        parts(&a),
        [("First", 2, 0, false), ("Second", 1, 6, true), ("Third", 0, 2, false)]
    );
    a.press(ONE, "Added delay", 1)?;
    assert_eq!(a.shows(ONE, "Added delay"), "0.1 ms");
    // A right click in the list takes one out, like the button of the card.
    a.press(LIST, "First", -1)?;
    assert_eq!(parts(&a), [("Second", 1, 6, true), ("Third", 0, 2, false)]);
    a.press(LIST, "Third", 1)?;
    a.press(ONE, "Take it out", 1)?;
    assert_eq!(parts(&a), [("Second", 1, 6, true)]);
    a.press("The set", "Use it", 1)?;
    assert_eq!((a.panel.io.system, parts(&a).len()), (Kind::Direct, 1));
    // The device page has it among the systems, and leads here.
    a.app.open_face(Face::Device)?;
    a.press("Device", "Sound system", 1)?;
    assert_eq!(a.panel.io.system, Kind::Joint);
    assert_eq!(a.shows("Device", "Output device"), "1 in a set");
    a.press("Device", "Output device", 1)?;
    assert_eq!(a.wires.face, Face::Set);
    Ok(())
}

#[test]
fn ports_of_a_set_are_those_of_its_devices() -> Result<()> {
    let (mut a, _bench) = page(&FEW)?;
    a.set_change(|all| {
        let p = |device: &str, outs, ins| Part {
            device: device.into(),
            outs,
            ins,
            ..Default::default()
        };
        *all = vec![p("First", 3, 0), p("Second", 2, 4)];
        Ok(())
    })?;
    let jacks = |a: &Desk, input| a.ports(input).iter().map(|p| p.jack).collect::<Vec<_>>();
    a.ask_channels(false);
    a.ask_channels(true);
    // No pair goes from one device to the next.
    use Jack::{Mono, Pair};
    assert_eq!(jacks(&a, false), [Pair(0), Mono(2), Pair(3)]);
    assert_eq!(jacks(&a, true), [Pair(0), Pair(2)]);
    a.port_named(false, Pair(3), "Phones")?;
    a.port_named(true, Pair(2), "Synth")?;
    a.port_edit(true, (Pair(0), 4), |s, j, _| s.split(j));
    assert_eq!(a.jack_name(false, Pair(3)), "Phones");
    assert_eq!(jacks(&a, true), [Mono(0), Mono(1), Pair(2)]);
    a.app.open_face(Face::Connectors)?;
    (a.wires.input, a.wires.at) = (false, 1);
    assert!(a.press("Connector", "Width", 1).is_err(), "the next one is another device");
    // They belong to the device, wherever it stands in the set or without one.
    a.set_change(|all| {
        all.swap(0, 1);
        Ok(())
    })?;
    assert_eq!(a.jack_name(false, Pair(0)), "Phones");
    a.panel.io.system = Kind::Direct;
    (a.panel.io.output, a.panel.io.input) = (Some("Second".into()), Some("Second".into()));
    assert_eq!(a.jack_name(false, Pair(0)), "Phones");
    assert_eq!(a.jack_name(true, Pair(2)), "Synth");
    Ok(())
}

#[test]
fn a_device_that_is_pulled_out_is_told_and_the_song_goes_on() -> Result<()> {
    let (mut a, bench) = page(&[("First", 2, 0), ("Second", 2, 2)])?;
    a.set_change(|all| {
        *all = bench.parts();
        Ok(())
    })?;
    a.app.start_playing()?;
    wait(&mut a, &bench, 2.)?;
    assert!(a.play.is_some());
    a.app.open_face(Face::Set)?;
    assert_eq!(rows(&mut a)[0].1, "Gives the clock • 2 out");
    assert_eq!(rows(&mut a)[1].1, "Follows • 2 out, 2 in");
    a.press(LIST, "Second", 1)?;
    assert_eq!(a.shows(RUNS, "Its state"), "Follows");
    // 300 frames, less what a callback is late.
    let late = a.shows(RUNS, "Latency out");
    assert!(["5.7 ms", "5.8 ms", "5.9 ms", "6.0 ms"].contains(&late.as_str()), "{late}");
    assert!(a.shows(RUNS, "Its clock").ends_with("ppm"));
    assert!(a.shows(RUNS, "Off the clock").contains("most"));
    bench.pull(1);
    wait(&mut a, &bench, 1.)?;
    assert!(a.status.starts_with("Second is not there"), "{}", a.status);
    assert!(a.play.is_some(), "the others play on");
    assert_eq!(rows(&mut a)[1].1, "Not there • 2 out, 2 in");
    assert_eq!(a.shows(RUNS, "Latency out"), "–");
    a.press(RUNS, "Its state", 1)?;
    assert!(a.status.contains("It is looked for"), "{}", a.status);
    bench.plug(1);
    wait(&mut a, &bench, 3.)?;
    assert!(a.status.starts_with("Second is back"), "{}", a.status);
    assert!(a.play.is_some());
    // Nothing is changed under a song that plays.
    assert!(a.press(ONE, "Its inputs", 1).is_err());
    a.pause()?;
    Ok(())
}

#[test]
fn a_round_trip_is_made_up_for_in_the_device_that_was_measured() -> Result<()> {
    let (mut a, bench) = page(&[("First", 2, 2), ("Second", 2, 2)])?;
    {
        let mut w = bench.world();
        w.cards.iter_mut().for_each(|c| c.cable = Some(0));
        w.cards[1].hidden = 0.003;
    }
    a.set_change(|all| {
        *all = bench.parts();
        Ok(())
    })?;
    a.app.open_face(Face::Hardware)?;
    a.wires.test = (Jack::Pair(0), Jack::Mono(2));
    assert!(a.press("Round trip", "Use for its device", 1).is_err());
    let measure = |a: &mut Desk| -> Result<i64> {
        a.measure()?;
        while a.wires.probe.is_some() {
            wait(a, &bench, 0.1)?;
        }
        Ok(a.found()?.offset())
    };
    let first = measure(&mut a)?;
    assert!((first - 144).abs() <= 6, "{first}");
    a.press("Round trip", "Use for its device", 1)?;
    let parts = &a.panel.io.parts;
    assert!((parts[1].extra - 3_000).abs() < 150 && parts[0].extra == 0);
    let again = measure(&mut a)?;
    assert!(again.abs() <= 6, "{again}");
    // One device alone has the offset of the recorder instead.
    a.app.open_face(Face::Hardware)?;
    a.panel.io.system = Kind::Direct;
    a.app.refresh_tools(900.);
    assert!(!a.panel.tools.iter().any(|t| t.label == "Use for its device"));
    Ok(())
}

#[test]
fn a_set_is_kept_with_the_settings_of_the_program() -> Result<()> {
    let (mut a, bench) = page(&[("First", 2, 0), ("Second", 2, 2)])?;
    let file = a.dir.path().join("audio.json");
    a.app.load_audio(Some(file.clone()));
    a.set_change(|all| {
        *all = bench.parts();
        all[1].extra = 700;
        Ok(())
    })?;
    a.port_named(true, Jack::Pair(0), "Mic")?;
    a.wires_store();
    let (mut b, _) = page(&[])?;
    b.app.load_audio(Some(file.clone()));
    assert_eq!(b.panel.io, a.panel.io);
    assert_eq!(b.wires.book, a.wires.book);
    // What nobody could have set is not used.
    let text = std::fs::read_to_string(&file)?.replace("\"First\"", "\"Second\"");
    std::fs::write(&file, text)?;
    let (mut c, _) = page(&[])?;
    let was = c.panel.io.clone();
    c.app.load_audio(Some(file));
    assert_eq!(c.panel.io, was);
    // One device is written as it always was.
    let one = serde_json::to_string(&AudioConfig::default())?;
    assert!(!one.contains("parts"), "{one}");
    Ok(())
}
