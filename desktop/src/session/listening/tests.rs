// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::{
    io::Jack,
    modular,
    modulation::{Kind as Mod, Modulator},
    sound::{Kind, Module, Patch},
};

fn song() -> Result<Session> {
    let mut s = Session {
        tracks: vec![],
        ..Session::default()
    };
    for name in ["Kick", "Bass", "Pad"] {
        let notes = Sequence::new(120, 1);
        s.tracks
            .push(sequence_track(name.into(), notes, Voice::Saw, 0, &[])?);
    }
    s.routing.add("Drums")?;
    Ok(s)
}

#[test]
fn everything_that_can_listen_gets_a_source_and_is_listed_with_it() -> Result<()> {
    let mut s = song()?;
    assert_eq!(s.listeners(), []);
    let mut rack = Patch {
        enabled: true,
        ..Patch::default()
    };
    rack.insert(None, Module::new(Kind::CompPlus))?;
    rack.insert(None, Module::new(Kind::Receiver))?;
    rack.insert(None, Module::new(Kind::Reverb))?;
    s.tracks[1].lane.sound = rack.clone();
    s.routing.buses[0].effects = rack.clone();
    let ids: Vec<u16> = rack.modules.iter().map(|m| m.id).collect();
    let mut patch = modular::Patch {
        enabled: true,
        ..Default::default()
    };
    let at = patch.add(modular::Node::new(modular::Kind::Sidechain))?;
    let node = patch.nodes[at].id;
    s.tracks[1].lane.modular = patch;
    let m = &mut s.tracks[2].lane.modulation;
    let follower = m.add(Modulator::new(Mod::Follower, Default::default()))?;
    let lfo = m.add(Modulator::new(Mod::Lfo, Default::default()))?;

    let (bus, way) = (Owner::Bus(s.routing.buses[0].id), Way::default());
    let kick = s.source_of(Owner::Track(0))?;
    let drums = s.source_of(bus)?;
    assert_eq!(s.source_owner(kick), Some(Owner::Track(0)));
    assert_eq!(s.source_owner(drums), Some(bus));
    let ahead = Tap {
        first: true,
        ..kick
    };
    let input = Tap::input(Jack::Mono(1));
    let bass = Owner::Track(1);
    let all = [
        (Who::Channel(bass), kick),
        (Who::Module(1, way, node), drums),
        (Who::Device(bass, way, ids[0]), ahead),
        (Who::Device(bass, way, ids[1]), Tap::OWN),
        (Who::Modulator(Owner::Track(2), way, follower), input),
        (Who::Device(bus, way, ids[0]), input),
    ];
    for (who, tap) in all {
        assert_eq!(s.ear(who), None, "{who:?}");
        s.listen(who, Some(tap))?;
        assert_eq!(s.ear(who), Some(tap), "{who:?}");
    }
    let now: Vec<_> = s.listeners().iter().map(|l| (l.who, l.tap)).collect();
    assert_eq!(now, all);
    assert_eq!(s.listener_name(all[2].0), "Bass: Comp+");
    assert_eq!(s.listener_name(all[0].0), "Bass: Key of the channel");

    // What cannot be: a channel is keyed as in older projects, and what is ahead
    // of the sound of its chain cannot take it.
    for (who, tap) in [
        (Who::Channel(bass), ahead),
        (Who::Channel(bass), input),
        (Who::Channel(bass), Tap::OWN),
        (Who::Module(1, way, node), Tap::OWN),
        (Who::Modulator(Owner::Track(2), way, follower), Tap::OWN),
        (Who::Modulator(Owner::Track(2), way, lfo), kick),
        (Who::Device(bass, way, ids[2]), kick),
        (Who::Device(bass, way, 999), kick),
        (Who::Channel(Owner::Track(9)), kick),
    ] {
        let was = s.ear(who);
        assert!(s.listen(who, Some(tap)).is_err(), "{who:?} {tap:?}");
        assert_eq!(s.ear(who), was);
    }
    // Without one of its own, a device goes by the key of its channel.
    s.listen(all[2].0, None)?;
    let shared: Vec<_> = s.listeners().into_iter().filter(|l| l.shared).collect();
    assert_eq!(shared.len(), 1);
    assert_eq!((shared[0].who, shared[0].tap), (all[2].0, kick));
    // What is off listens to nothing.
    s.tracks[1].lane.sound.modules[0].on = false;
    s.tracks[1].lane.modular.enabled = false;
    s.routing.buses[0].effects.enabled = false;
    let now: Vec<_> = s.listeners().iter().map(|l| l.who).collect();
    assert_eq!(now, [all[0].0, all[3].0, all[4].0]);
    for (who, _) in all {
        s.listen(who, None)?;
        assert_eq!(s.ear(who), None, "{who:?}");
    }
    Ok(())
}
