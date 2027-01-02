// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that are launched and let go by pads, buttons, scripts and places:
//! both ways to launch, and what the release of each of them does.
use super::{
    place_tests::Hand,
    station_tests::own,
    tests::{wide, Rig},
    *,
};
use launch::Now;
use session::{
    control::Signal,
    launcher::{Quantum, Release},
};

/// Slots on the first two tracks that stop when they are let go, launched the
/// first way on the bar and the second way at once.
fn stage() -> Result<Studio> {
    let mut a = wide()?;
    let s = &mut a.now.session;
    for i in 0..2 {
        s.tracks[i].lane.slots = Some(vec![None; 16]);
        s.set_slot(i, 0, Some(0))?;
        s.edit_slot(i, 0, |c| {
            c.set_cue(|c| {
                c.quantum = Some(Quantum::Bar);
                (c.release, c.other.release) = (Some(Release::Stop), Some(Release::Stop));
            })
        })?;
    }
    a.grid_tidy();
    Ok(a)
}
/// The song runs, in the middle of a bar.
fn plays(r: &mut Rig) -> Result<()> {
    r.play()?;
    r.run(14_400)
}
/// It begins at once the second way, and waits the first way.
fn pressed(r: &mut Rig, second: bool) -> Result<()> {
    // The mix runs a little ahead of the device.
    r.run(7_200)?;
    let want = if second { Now::Playing } else { Now::Queued };
    assert_eq!(r.live.state(0, 0), want);
    assert_eq!(r.live.how(0, 0).map(|h| h.second), Some(second));
    assert_eq!(r.live.how(0, 0).unwrap().release, Some(Release::Stop));
    Ok(())
}
fn gone(r: &mut Rig, second: bool) -> Result<()> {
    r.run(9_600)?;
    if second {
        assert_eq!(r.live.state(0, 0), Now::Idle, "it was let go");
        assert!(r.live.owns(0));
    } else {
        assert!(r.live.how(0, 0).unwrap().gone);
    }
    r.pause()
}

#[test]
fn a_button_beside_the_pads_makes_them_launch_the_second_way() -> Result<()> {
    let text = r#"{ "format": 1, "name": "Nine", "grids": [ {
        "rows": 2, "columns": 2, "send": { "note": 10 }, "across": 1, "down": 2,
        "tracks": "columns", "colors": {} } ],
        "controls": [ { "send": { "cc": 20 }, "do": "grid.second", "light": { "off": 0, "on": 9 } } ] }"#;
    for second in [false, true] {
        let mut r = Rig::new(stage()?, &[("dev", "Device")])?;
        let dir = r.control.folder.as_ref().unwrap().join("controllers");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("nine.json"), text)?;
        r.control_profiles();
        let setup = r.control.ports.setup_mut("dev");
        (setup.roles.surface, setup.profile) = (true, Some("Nine".into()));
        r.tick()?;
        plays(&mut r)?;
        r.back();
        if second {
            r.send(&[0xb0, 20, 127])?;
            assert!(r.back().windows(3).any(|w| w == [0xb0, 20, 9]), "its light");
        }
        r.send(&[0x90, 10, 100])?;
        // The button may come up before the pad does.
        r.send(&[0xb0, 20, 0])?;
        pressed(&mut r, second)?;
        r.send(&[0x80, 10, 0])?;
        gone(&mut r, second)?;
    }
    Ok(())
}

#[test]
fn a_script_presses_and_lets_go_both_ways() -> Result<()> {
    let text = "pad one note 10\npad two note 11\nbutton way cc 20\n\
        bind one to grid.cell[1][1].press\nbind two to grid.cell[1][1].second\n\
        on way pressed(v)\n  grid.second = on\nend\non way released\n  grid.second = off\nend";
    // The pad for the second way, and the other one while the button is held.
    for (key, button, second) in [(10, false, false), (11, false, true), (10, true, true)] {
        let mut r = own(stage()?, text)?;
        plays(&mut r)?;
        if button {
            r.send(&[0xb0, 20, 127])?;
        }
        r.send(&[0x90, key, 100])?;
        r.send(&[0xb0, 20, 0])?;
        pressed(&mut r, second)?;
        r.send(&[0x80, key, 0])?;
        gone(&mut r, second)?;
    }
    Ok(())
}

#[test]
fn a_button_with_a_launch_command_lets_go_when_it_comes_up() -> Result<()> {
    for (id, second) in [("launcher.launch", false), ("launcher.second", true)] {
        let mut a = stage()?;
        (a.now.track, a.live.slot, a.live.head) = (0, 0, false);
        let from = Source {
            port: "dev".into(),
            channel: None,
            signal: Signal::Note(30),
        };
        let mut m = Mapping::new(from, Goal::Command(id.into()));
        m.takeover = session::control::Takeover::Jump;
        a.now.session.mappings.push(m);
        let mut r = Rig::new(a, &[("dev", "Device")])?;
        r.control.ports.setup_mut("dev").roles.surface = true;
        r.tick()?;
        plays(&mut r)?;
        r.send(&[0x90, 30, 100])?;
        pressed(&mut r, second)?;
        // The focus may have gone elsewhere meanwhile.
        r.live.slot = 4;
        r.send(&[0x80, 30, 0])?;
        gone(&mut r, second)?;
    }
    Ok(())
}

/// From the network a place is pressed like a pad, and nothing else is new.
#[test]
fn whoever_goes_away_lets_go() -> Result<()> {
    let mut a = stage()?;
    a.live.desk = Some(vec![]);
    let mut h = Hand::new(a);
    h.far = true;
    h.put("grid.cell.1.1.second", 1.);
    assert!(h.a.performing() || h.a.play.is_some());
    assert_eq!(h.a.live.how(0, 0).map(|h| h.second).unwrap_or(true), true);
    let held = h.a.live.held.clone();
    assert_eq!(held, [(0, 0)]);
    h.put("grid.cell.1.1.second", 0.);
    assert!(h.a.live.held.is_empty());
    h.put("grid.second", true);
    assert!(h.yes("grid.second"));
    h.act("grid.row.1.second", &[]);
    h.a.pause()
}
