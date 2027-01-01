// SPDX-License-Identifier: GPL-3.0-or-later
//! The check of the system, on computers that say what a test wants.
use super::super::tests::{desk, track, Desk};
use super::*;
use audio::io::{checkup::Holder, double::Double, rig::Shape};
use std::sync::Mutex;

/// A computer that has everything.
fn good() -> Seen {
    let threads = [("playback", 10), ("mix 2", 10), ("trackcraft", 0)];
    Seen {
        priority: Some(95),
        privileged: false,
        threads: threads.map(|t| (t.0.into(), t.1)).into(),
        locked: Some(None),
        files: Some(Some(8_192)),
        open: 40,
        processes: Some(Some(30_000)),
        run: Some(None),
        governors: vec!["performance".into()],
        clock: Some("tsc".into()),
        grain: Some(1),
        shut: 0,
        nodes: 6,
        holders: vec![],
    }
}
fn shape(rate: u32, block: u32) -> Report {
    Report {
        output: Some(Shape {
            channels: 2,
            rate,
            block,
        }),
        ..Report::default()
    }
}
/// A line in one state: what it shows, whether it is marked, and a word of what
/// it says.
fn is(all: &[Line], label: &str, (value, bad, word): (&str, bool, &str)) {
    let l = all.iter().find(|l| l.label == label).unwrap_or_else(|| panic!("no {label}"));
    assert_eq!((l.value.as_str(), l.bad), (value, bad), "{label}");
    assert!(l.says.contains(word), "{label}: {}", l.says);
    // Whatever is marked says what to do.
    let does = ["Add ", "Allow ", "Choose ", "choose ", "Use ", "look ", "Look ", "Connect ", "End "];
    assert!(!bad || does.iter().any(|d| l.says.contains(d)), "{label}: {}", l.says);
}

#[test]
fn every_line_about_the_computer_has_both_states() {
    let all = |change: fn(&mut Seen), granted| {
        let mut s = good();
        change(&mut s);
        let mut all: Vec<Line> = priority(&s, granted, (false, None)).into();
        all.extend(limits(&s));
        all.extend(machine(&s));
        all
    };
    let yes = (Some(true), Some(true));
    let fine = all(|_| {}, yes);
    assert!(fine.iter().all(|l| !l.bad), "{fine:?}");
    type State = (&'static str, bool, &'static str);
    type Case = (&'static str, State, fn(&mut Seen), State);
    let cases: [Case; 10] = [
        ("Your right to it", ("Up to 95", false, "ahead"), |s| s.priority = Some(0), ("No", true, "group for audio")),
        ("Threads that mix", ("All 2 have it", false, "ahead"), |s| s.threads[1].1 = 0, ("1 of 2 have it", true, "1 of 2 threads")),
        ("Longest run", ("None", false, "as long"), |s| s.run = Some(Some(20_000)), ("20 ms", true, "ends a program")),
        ("Locked memory", ("None", false, "enough"), |s| s.locked = Some(Some(8 << 20)), ("8 MB", true, "128 MB")),
        ("Open files", ("40 of 8192", false, "room"), |s| s.open = 5_000, ("5000 of 8192", true, "plug-ins")),
        ("Processes", ("30000", false, "room"), |s| s.processes = Some(Some(500)), ("500", true, "2048")),
        ("Sound cards", ("Can be opened", false, "may open"), |s| s.shut = 4, ("4 of 6 closed", true, "log in")),
        ("Power saving", ("Off", false, "performance"), |s| s.governors.push("powersave".into()), ("On", true, "power settings")),
        ("Clock of the system", ("tsc", false, "quick"), |s| s.clock = Some("hpet".into()), ("hpet", true, "slow")),
        ("Timer", ("Exact", false, "any moment"), |s| s.grain = Some(4_000_000), ("4.0 ms", true, "high resolution")),
    ];
    for (label, well, change, ill) in cases {
        is(&fine, label, well);
        let all = all(change, yes);
        is(&all, label, ill);
        assert_eq!(all.iter().filter(|l| l.bad).count(), 1, "{label}");
    }
    // Plug-ins, by what the system said when they were to get it.
    let guests = "Plug-in processes";
    is(&fine, guests, ("Have it", false, "one step"));
    is(&all(|_| {}, (Some(true), Some(false))), guests, ("Refused", true, "wait long"));
    is(&all(|_| {}, (None, None)), guests, ("None yet", false, "since the start"));
    // Threads that are over by now.
    let mix = "Threads that mix";
    is(&all(|s| s.threads.clear(), (None, None)), mix, ("None yet", false, "Play the song"));
    is(&all(|s| s.threads.clear(), yes), mix, ("Had it", false, "last played"));
    is(&all(|s| s.threads.clear(), (Some(false), None)), mix, ("Refused", true, "log in"));
    let one = all(|s| s.threads = vec![("playback".into(), 0)], (None, None));
    is(&one, mix, ("One, ordinary", false, "one core"));
    let served = all(|s| s.threads.push(("cpal_alsa_out".into(), 0)), yes);
    is(&served, mix, ("All 2 have it", false, "serves the device is an ordinary one"));
    is(&all(|s| s.nodes = 0, yes), "Sound cards", ("None", true, "driver"));
    is(&all(|s| (s.priority, s.privileged) = (None, true), yes), "Your right to it", ("Yes", false, "ahead"));
    // A system that says nothing gets no advice.
    let none = all(|s| *s = Seen { nodes: 1, ..Seen::default() }, (None, None));
    assert!(none.iter().all(|l| !l.bad && !l.says.is_empty()), "{none:?}");
}

#[test]
fn what_is_played_live_has_a_line_of_its_own() {
    let all = |threads: &[(&str, u32)], hands| {
        let mut s = good();
        s.threads.extend(threads.iter().map(|t| (t.0.into(), t.1)));
        [live(&s, hands)]
    };
    let name = "Live playing";
    is(&all(&[], (false, None)), name, ("Not now", false, "MIDI cue"));
    is(&all(&[("cpal_alsa_out", 11)], (true, Some(true))), name, ("At the device", false, "one block"));
    is(&all(&[("cpal_alsa_out", 0)], (true, Some(false))), name, ("Refused", true, "group for audio"));
    is(&all(&[], (false, Some(false))), name, ("Refused", true, "wait in line"));
    is(&all(&[], (false, Some(true))), name, ("Had it", false, "last played"));
    is(&all(&[], (true, None)), name, ("By the server", false, "sound server"));
}

#[test]
fn every_line_about_the_device_has_both_states() {
    let io = AudioConfig {
        rate: 48_000,
        buffer: 256,
        ..AudioConfig::default()
    };
    let ok = device(&good(), &io, &shape(48_000, 64));
    is(&ok, "Sample rate", ("48 kHz", false, "asked for"));
    is(&ok, "Block size", ("64 samples", false, "asked for"));
    is(&ok, "Other programs", ("None", false, "No other"));
    let other = device(&good(), &io, &shape(44_100, 480));
    is(&other, "Sample rate", ("44.1 kHz, not 48 kHz", true, "resampled"));
    is(&other, "Block size", ("480, not 64", true, "latency"));
    // Twice the rate is twice the frames in the same time.
    let fast = AudioConfig { rate: 96_000, ..io.clone() };
    let all = device(&good(), &fast, &shape(96_000, 128));
    assert!(all.iter().all(|l| !l.bad), "{all:?}");
    // Neither is wrong, but the page says when sound is converted.
    is(&ok, "Project rate", ("48 kHz", false, "nothing is resampled"));
    is(&all, "Project rate", ("48 kHz, converted", false, "set to another rate"));
    let auto = AudioConfig { rate: 0, near: crate::session::Rate::ALL[3], ..io.clone() };
    is(&device(&good(), &auto, &shape(96_000, 128)), "Project rate", ("96 kHz", false, "nothing"));
    is(&device(&good(), &auto, &shape(48_000, 64)), "Project rate", ("96 kHz, converted", false, "exported without"));
    // A server decides about both.
    let server = AudioConfig { system: Kind::Jack, ..io.clone() };
    let all = device(&good(), &server, &shape(44_100, 1_024));
    assert!(all.iter().all(|l| !l.bad), "{all:?}");
    is(&device(&good(), &io, &shape(48_000, 0)), "Block size", ("Not told", false, "Look again"));
    // Another program is in the way only if this one has no device.
    let mut seen = good();
    seen.holders = vec![Holder {
        card: "Desk".into(),
        program: "player".into(),
    }];
    is(&device(&seen, &io, &shape(48_000, 64)), "Other programs", ("player", false, "player has Desk"));
    let lost = Report {
        lost: Some("busy".into()),
        ..Report::default()
    };
    let all = device(&seen, &io, &lost);
    is(&all, "Other programs", ("player", true, "End what holds"));
    is(&all, "Sample rate", ("Not open", true, "Look at"));
}

struct Says(Mutex<Seen>);
impl Look for Says {
    fn look(&self) -> Seen {
        self.0.lock().unwrap().clone()
    }
}
fn page(seen: Seen) -> Result<(Desk, Arc<Says>)> {
    let mut a = desk(Double::new(2, 2), vec![track("Tone", 4_800, |_| 0.25)])?;
    let says = Arc::new(Says(seen.into()));
    a.check_use(says.clone());
    a.app.open_face(Face::Check)?;
    a.app.tick()?;
    Ok((a, says))
}

#[test]
fn the_page_reads_again_and_says_what_to_do() -> Result<()> {
    let (mut a, says) = page(good())?;
    assert_eq!(a.shows(LIMITS, "Open files"), "40 of 8192");
    says.0.lock().unwrap().open = 5_000;
    assert_eq!(a.shows(LIMITS, "Open files"), "40 of 8192");
    a.press(CHECK, "Look again", 1)?;
    assert_eq!(a.shows(LIMITS, "Open files"), "5000 of 8192");
    assert!(a.status.contains("Open files"), "{}", a.status);
    a.press(LIMITS, "Open files", 1)?;
    assert!(a.status.starts_with("Open files   •   Large projects"), "{}", a.status);
    // It also looks by itself after a while.
    *says.0.lock().unwrap() = good();
    a.wires.check.at = Instant::now().checked_sub(AGAIN);
    a.app.tick()?;
    assert_eq!(a.shows(LIMITS, "Open files"), "40 of 8192");
    // Every line can be clicked and says more than it shows.
    a.app.refresh_tools(900.);
    let tools = a.app.panel.tools.iter();
    let all: Vec<_> = tools.map(|t| (t.group, t.label.to_string())).collect();
    for (group, label) in all {
        if !["Audio", CHECK].contains(&group) {
            a.press(group, &label, 1)?;
            assert!(a.status.starts_with(&label) && a.status.len() > 30, "{}", a.status);
        }
    }
    Ok(())
}

#[test]
fn the_silent_test_counts_gaps_and_is_not_heard() -> Result<()> {
    let (mut a, _says) = page(good())?;
    let gaps = "Gaps in the test";
    a.d.bench().tape = Some(vec![]);
    assert_eq!(a.shows(CHECK, gaps), "Not tested");
    let run = |a: &mut Desk, hurt: bool| -> Result<()> {
        a.press(CHECK, "Silent test", 1)?;
        assert_eq!(a.shows(CHECK, "Silent test"), "Stop");
        let mut turns = 0;
        while a.wires.check.testing() {
            turns += 1;
            assert!(turns < 60_000, "it does not end");
            if hurt && turns == 40 {
                a.d.fail();
            }
            a.d.run(64);
            a.app.tick()?;
        }
        Ok(())
    };
    run(&mut a, false)?;
    assert!(a.tape(0).iter().chain(&a.tape(1)).all(|x| *x == 0.), "it is heard");
    assert_eq!(a.shows(CHECK, gaps), "None");
    assert!(a.status.contains("woken"), "{}", a.status);
    run(&mut a, true)?;
    let hurt = a.shows(CHECK, gaps);
    assert!(hurt != "None", "a device that fell over has a gap");
    // It can be stopped, and does not run beside a song.
    a.press(CHECK, "Silent test", 1)?;
    a.press(CHECK, "Silent test", 1)?;
    assert!(!a.wires.check.testing());
    a.app.start_playing()?;
    assert!(a.press(CHECK, "Silent test", 1).is_err());
    Ok(())
}

#[test]
fn midi_ports_that_do_not_open_are_named() -> Result<()> {
    use crate::studio::control::ports::{Backend, Port as Midi};
    /// A port that somebody else has.
    struct Busy;
    impl Backend for Busy {
        fn list(&self) -> Vec<Midi> {
            vec![Midi {
                id: "keys:0".into(),
                name: "Keys".into(),
                input: true,
                output: false,
                path: "/path/to/port".into(),
            }]
        }
        fn input(&self, _: &Midi) -> Result<Box<dyn std::io::Read + Send>> {
            anyhow::bail!("Keys is busy")
        }
        fn output(&self, _: &Midi) -> Result<Box<dyn std::io::Write + Send>> {
            anyhow::bail!("Keys is busy")
        }
    }
    let (mut a, _says) = page(good())?;
    assert_eq!(a.shows(PORTS, "All of them"), "None there");
    a.control.ports = crate::studio::control::ports::Ports::new(Arc::new(Busy));
    a.control.ports.refresh();
    assert_eq!(a.shows(PORTS, "All of them"), "0 of 1 in use");
    a.control.ports.setup_mut("keys:0").roles.notes = true;
    a.control.ports.sync();
    assert_eq!(a.shows(PORTS, "Keys"), "Not open");
    a.press(PORTS, "Keys", 1)?;
    assert!(a.status.contains("busy"), "{}", a.status);
    // One that somebody took home is no fault of the computer.
    a.control.ports.setup_mut("drums:0").roles.notes = true;
    a.control.ports.sync();
    assert_eq!(a.shows(PORTS, "drums:0"), "Not there");
    Ok(())
}
