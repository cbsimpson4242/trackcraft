// SPDX-License-Identifier: GPL-3.0-or-later
//! Followers and modules of patches with a source of their own.
use super::{Home, Kind, Modulator, Route};
use crate::{
    audio::{
        automation::Param,
        modular,
        plugins::Tap as Ear,
        routing::{track_key, Key, Output, Send},
        sound::{Kind as Fx, Module},
        Graph, BLOCK,
    },
    session::{import, spec, Session},
};
use anyhow::Result;

const LEN: usize = 12_000;
fn session(sounds: &[&dyn Fn(usize) -> f32]) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (i, sound) in sounds.iter().enumerate() {
        let path = dir.path().join(format!("{i}.wav"));
        let mut wav = hound::WavWriter::create(&path, spec())?;
        for n in 0..LEN {
            wav.write_sample(sound(n))?;
            wav.write_sample(-0.5 * sound(n))?;
        }
        wav.finalize()?;
        let mut t = import(&path)?;
        t.lane.volume = 1.;
        s.tracks.push(t);
    }
    Ok(s)
}
fn render(s: &Session) -> Result<Vec<[f32; 2]>> {
    let mut graph = Graph::new(s, 0, false)?;
    let mut out = vec![];
    let mut block = [[0.; 2]; BLOCK];
    loop {
        let n = graph.block(&mut block)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend(&block[..n]);
    }
}
fn ear(key: Key, pre: bool, first: bool) -> Option<Ear> {
    Some(Ear { key, pre, first })
}
/// A steady tone, and a burst from 4000 to 8000 on a track that goes nowhere.
/// The burst is quiet behind its fader, and loud ahead of its devices.
fn burst() -> Result<Session> {
    let mut s = session(&[&|_| 0.5, &|n| {
        f32::from((4_000..8_000).contains(&n)) * 0.8
    }])?;
    track_key(&mut s, 1)?;
    s.tracks[1].lane.routing.output = Output::Off;
    s.tracks[1].lane.volume = 0.25;
    let mut m = Module::new(Fx::Tool);
    let at = m.kind.specs().iter().position(|s| s.name == "Gain");
    m.params[at.unwrap()] = -6.0206;
    s.tracks[1].lane.sound.enabled = true;
    s.tracks[1].lane.sound.insert(None, m)?;
    Ok(s)
}
/// Closes the fader of the first track as far as it hears something.
fn follower() -> Modulator {
    let mut m = Modulator::new(Kind::Follower, Home::Track).with(&[
        ("Listen to", 1.),
        ("Attack", 1.),
        ("Release", 1.),
    ]);
    m.routes.push(Route {
        id: 1,
        to: Param::Volume,
        amount: -0.5,
        on: true,
        output: 0,
        label: String::new(),
        around: false,
        down: false,
        eased: false,
    });
    m
}
/// The level of the first track in the middle of the burst.
fn low(s: &Session) -> Result<f32> {
    let out = render(s)?;
    assert!((out[3_000][0] - 0.5).abs() < 1e-3, "{:?}", out[3_000]);
    assert!((out[11_500][0] - 0.5).abs() < 0.02, "{:?}", out[11_500]);
    // It hears the block before, and begins no later than with the next one.
    let from = (3_900..).find(|&i| out[i][0] < 0.499).unwrap();
    assert!((4_000..4_000 + 2 * BLOCK).contains(&from), "{from}");
    Ok(out[7_000][0])
}

#[test]
fn a_follower_hears_a_track_ahead_of_its_fader_and_a_bus() -> Result<()> {
    let mut s = burst()?;
    s.tracks[0].lane.modulation.add(follower())?;
    let set = |s: &mut Session, ear| {
        let all = &mut s.tracks[0].lane.modulation;
        all.list[0].listen_to(ear);
        assert!(all.valid());
    };
    let mut found = vec![];
    for (pre, first) in [(false, false), (true, false), (false, true)] {
        set(&mut s, ear(Key::Track(1), pre, first));
        assert_eq!(s.tracks[0].lane.modulation.list[0].tap.is_none(), !pre && !first);
        found.push(low(&s)?);
    }
    // Louder each time, as the levels ahead of the fader and the devices are.
    let fall: Vec<f32> = found.iter().map(|x| 1. - x / 0.5).collect();
    assert!((fall[1] / fall[0] - 4.).abs() < 0.1, "{fall:?}");
    assert!((fall[2] / fall[1] - 2.).abs() < 0.1, "{fall:?}");
    // A bus that has the same sound says the same, on either side of a fader.
    let bus = s.routing.add("Key")?;
    s.routing.buses[0].output = Output::Off;
    s.routing.buses[0].gain = 0.5;
    s.tracks[1].lane.routing.sends.push(Send {
        bus,
        level: 1.,
        pre: true,
    });
    set(&mut s, ear(Key::Bus(bus), true, false));
    assert!((low(&s)? - found[1]).abs() < 1e-3);
    set(&mut s, ear(Key::Bus(bus), false, false));
    assert!((1. - low(&s)? / 0.5 - fall[1] / 2.).abs() < 0.01);
    // It makes no ring, not even with a bus that the track plays to.
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    crate::audio::routing::check(&s)?;
    render(&s)?;
    Ok(())
}
#[test]
fn a_follower_on_a_bus_or_the_master_hears_the_same() -> Result<()> {
    let mut s = burst()?;
    let mut m = follower();
    m.listen_to(ear(Key::Track(1), false, true));
    s.tracks[0].lane.modulation.add(m.clone())?;
    let want = low(&s)?;
    s.tracks[0].lane.modulation.list.clear();
    let bus = s.routing.add("Bus")?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.routing.buses[0].modulation.add(m)?;
    assert!((low(&s)? - want).abs() < 2e-3);
    Ok(())
}
#[test]
fn a_follower_hears_what_comes_into_the_chain_of_its_track() -> Result<()> {
    let mut s = session(&[&|n| if n < 6_000 { 0.1 } else { 0.8 }])?;
    let mut m = Module::new(Fx::Tool);
    let at = m.kind.specs().iter().position(|s| s.name == "Gain");
    m.params[at.unwrap()] = -20.;
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, m)?;
    let plain = render(&s)?;
    let mut m = follower();
    m.listen_to(Some(Ear::OWN));
    s.tracks[0].lane.modulation.add(m)?;
    let out = render(&s)?;
    // The gain of 20 dB down behind the tap does not matter to it.
    let left = |i: usize| out[i][0] / plain[i][0];
    let (soft, loud) = (1. - left(5_000), 1. - left(11_000));
    assert!((loud / soft - 8.).abs() < 0.2, "{soft} {loud}");
    assert!(soft > 0.05, "{soft}");
    Ok(())
}

fn patch(ears: &[Option<Ear>]) -> modular::Patch {
    use modular::{Cable, Kind::*, Node};
    let mut p = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let out = p.add(Node::new(Output)).unwrap();
    let out = p.nodes[out].id;
    for ear in ears {
        let id = p.add(Node::new(Sidechain)).unwrap();
        let id = p.nodes[id].id;
        p.connect(Cable {
            from: id,
            output: 0,
            to: out,
            input: 0,
            amount: 1.,
        })
        .unwrap();
        p.listen_to(id, *ear);
    }
    p.check().unwrap();
    p
}
#[test]
fn modules_of_a_patch_each_hear_a_source_of_their_own() -> Result<()> {
    // Three steady levels tell who is heard.
    let mut s = session(&[&|_| 0., &|_| 0.1, &|_| 0.2])?;
    for i in [1, 2] {
        track_key(&mut s, i)?;
        s.tracks[i].lane.routing.output = Output::Off;
    }
    s.tracks[2].lane.volume = 0.5;
    let level = |s: &Session| -> Result<f32> { Ok(render(s)?[6_000][0]) };
    let one = ear(Key::Track(1), false, false);
    let two = ear(Key::Track(2), false, false);
    let ahead = ear(Key::Track(2), true, false);
    for (ears, want) in [
        (&[one][..], 0.1),
        (&[two], 0.1),
        (&[ahead], 0.2),
        (&[one, two], 0.2),
        (&[one, ahead], 0.3),
        (&[ahead, one, two], 0.4),
        (&[None, ahead], 0.2),
        (&[one, None], 0.1),
        (&[None, None, two], 0.1),
    ] {
        s.tracks[0].lane.modular = patch(ears);
        let got = level(&s)?;
        assert!((got - want).abs() < 1e-4, "{ears:?}: {got}");
        // It is kept, and opens again.
        let p = &s.tracks[0].lane.modular;
        let again: modular::Patch = serde_json::from_str(&serde_json::to_string(p)?)?;
        assert_eq!(*p, again);
    }
    let bus = s.routing.add("Key")?;
    s.tracks[2].lane.routing.output = Output::Bus(bus);
    s.routing.buses[0].output = Output::Off;
    s.routing.buses[0].gain = 0.5;
    s.tracks[0].lane.modular = patch(&[ear(Key::Bus(bus), false, false), one]);
    assert!((level(&s)? - 0.15).abs() < 1e-4);
    // Without the bus the first one hears nothing, and not what the other does.
    crate::audio::routing::remove_bus(&mut s, bus)?;
    s.tracks[2].lane.routing.output = Output::Off;
    s.tracks[0].lane.modular.check()?;
    assert!((level(&s)? - 0.1).abs() < 1e-4);
    Ok(())
}
#[test]
fn modules_in_the_old_way_all_hear_the_first_one() -> Result<()> {
    use modular::Kind::Sidechain;
    let one = ear(Key::Track(1), false, false);
    let two = ear(Key::Track(2), false, false);
    let mut p = patch(&[one]);
    let word = serde_json::to_string(&p)?;
    assert!(!word.contains("tap"), "{word}");
    // As an older program left it: the second one names another track.
    let mut n = modular::Node::new(Sidechain);
    n.params[0] = 2.;
    let id = p.add(n)?;
    let id = p.nodes[id].id;
    let sides = |p: &modular::Patch| -> Vec<Option<Ear>> {
        let all = p.nodes.iter().filter(|n| n.kind == Sidechain);
        all.map(|n| p.hears(n)).collect()
    };
    assert_eq!(sides(&p), [one, one]);
    // Now that it is chosen, it has its own, and the first one stays.
    p.listen_to(id, two);
    assert_eq!(sides(&p), [one, two]);
    // The others keep what they heard when the first one changes.
    let mut n = modular::Node::new(Sidechain);
    n.params[0] = 5.;
    p.add(n)?;
    let first = p.nodes.iter().find(|n| n.kind == Sidechain).unwrap().id;
    p.listen_to(first, two);
    assert_eq!(sides(&p), [two, two, one]);
    p.check()?;
    // None hears its own chain, which comes in by another module.
    p.listen_to(id, Some(Ear::OWN));
    assert!(p.check().is_err());
    Ok(())
}
#[test]
fn a_project_without_other_sources_is_saved_as_before() -> Result<()> {
    let mut m = follower();
    m.id = 1;
    m.listen_to(ear(Key::Track(3), false, false));
    assert_eq!((m.key, m.tap), (3, None));
    let word = serde_json::to_string(&m)?;
    assert!(!word.contains("tap"), "{word}");
    m.listen_to(ear(Key::Track(3), true, false));
    let again: Modulator = serde_json::from_str(&serde_json::to_string(&m)?)?;
    assert_eq!((again.key, again), (0, m));
    Ok(())
}
