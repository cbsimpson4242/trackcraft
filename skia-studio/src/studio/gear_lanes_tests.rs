// SPDX-License-Identifier: GPL-3.0-or-later
//! Every setting of what speaks to gear outside of the computer has a name and
//! a lane that is kept, or says why it cannot move.
use super::*;
use crate::audio::{
    automation::{self as auto, Owner, Param, Point, Shape},
    modular::{self, Kind as Node},
    modulation::{Home, Kind as Mover, Modulator},
    sound::{Kind, Module},
};

const DEVICES: [Kind; 9] = [
    Kind::HardwareFx,
    Kind::HardwareSynth,
    Kind::VoltClock,
    Kind::VoltSynth,
    Kind::VoltOut,
    Kind::MidiClock,
    Kind::MidiControl,
    Kind::MidiProgram,
    Kind::MidiSong,
];
const NODES: [Node; 6] = [
    Node::GearIn,
    Node::GearOut,
    Node::VoltsIn,
    Node::VoltsOut,
    Node::PitchVoltsIn,
    Node::PitchVoltsOut,
];

#[test]
fn every_setting_of_gear_has_a_lane_that_is_kept() -> Result<()> {
    let own = Owner::Track(0);
    let mut s = session::events::sample::busy()?;
    let l = &mut s.tracks[0].lane;
    l.sound = Default::default();
    l.sound.enabled = true;
    for kind in DEVICES {
        l.sound.insert(None, Module::new(kind))?;
    }
    l.modular = modular::Patch::default();
    for kind in NODES {
        l.modular.add(modular::Node::new(kind))?;
    }
    l.modulation.add(Modulator::new(Mover::VoltIn, Home::Track))?;
    s.use_phrases_everywhere()?;
    s.check_whole()?;
    let ours = |p: &Param| match p {
        Param::Module { kind, .. } => DEVICES.contains(kind),
        Param::Node { .. } => true,
        Param::Modulator { kind, .. } => *kind == Mover::VoltIn,
        _ => false,
    };
    let mut all = auto::list(&s, own);
    all.retain(ours);
    // Nothing is missing from the list.
    let l = &s.tracks[0].lane;
    for m in &l.sound.modules {
        let named = |p: &&Param| matches!(p, Param::Module { module, .. } if *module == m.id);
        assert_eq!(all.iter().filter(named).count(), m.kind.specs().len(), "{:?}", m.kind);
    }
    for n in &l.modular.nodes {
        let named = |p: &&Param| matches!(p, Param::Node { node, .. } if *node == n.id);
        assert_eq!(all.iter().filter(named).count(), n.kind.info().params.len(), "{:?}", n.kind);
    }
    let mut one = s.clone();
    let mut kept = vec![];
    for p in all {
        let info = auto::info(&s, own, &p).with_context(|| format!("{p:?}"))?;
        assert!(!info.label().trim().is_empty(), "{p:?}");
        if let Some(why) = auto::fixed(&s, own, &p) {
            assert!(why.contains("cannot move"), "{p:?}: {why}");
            continue;
        }
        auto::settle(&mut one, own, &p);
        let line = vec![Point::new(0, 0.25, Shape::Hold), Point::new(9_600, 0.75, Shape::Hold)];
        auto::store(&mut one, own, &p, line)?;
        assert!(one.with_shelf(own, |f| f.open(&p)).is_some(), "{p:?}");
        kept.push(p);
    }
    // What a program change, a controller, a gate and a clock are made of.
    for (kind, name) in [
        (Kind::MidiProgram, "Program"),
        (Kind::MidiControl, "Knob 1"),
        (Kind::MidiSong, "Song"),
        (Kind::VoltSynth, "Glide"),
        (Kind::VoltOut, "Value"),
    ] {
        let at = kind.specs().iter().position(|s| s.name == name);
        let at = at.with_context(|| format!("{kind:?} has no {name}"))?;
        let has = |p: &Param| matches!(p, Param::Module { kind: k, param, .. } if *k == kind && *param as usize == at);
        assert!(kept.iter().any(has), "{kind:?} {name}");
    }
    one.check_whole()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("gear.tcs");
    one.save(&path, true)?;
    let back = Session::open(&path)?;
    assert!(back.shelf(own) == one.shelf(own));
    for p in &kept {
        assert_eq!(auto::points(&back, own, p), auto::points(&one, own, p), "{p:?}");
    }
    Ok(())
}
