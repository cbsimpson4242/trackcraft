// SPDX-License-Identifier: GPL-3.0-or-later
//! The same control in the layers beside the one it is in, for the three
//! kinds of containers.
use super::*;
use crate::audio::{
    automation::{
        twins::{copy, twins},
        Owner,
    },
    modular,
    modulation::{self, Modulator},
    routing::Bus,
};

const TRACK: Owner = Owner::Track(0);
/// Name of each other layer, and the control there.
fn told(s: &Session, owner: Owner, p: &Param) -> Option<Vec<(String, Option<Param>)>> {
    let all = twins(s, owner, p)?.into_iter();
    Some(all.map(|t| (t.layer, t.param)).collect())
}
fn module(id: u16, kind: sound::Kind) -> Module {
    Module {
        id,
        ..Module::new(kind)
    }
}
fn holds(id: u16, kind: sound::Kind, inside: Vec<Module>) -> Module {
    let mut m = module(id, kind);
    m.chains[0] = inside;
    m
}
fn knob(module: u16, kind: sound::Kind, param: u8) -> Param {
    Param::Module {
        module,
        kind,
        param,
    }
}
fn inner(cell: u16, param: Param) -> Param {
    Param::Within {
        cell,
        param: Box::new(param),
    }
}

/// Layers with a low-pass in a chain behind another device, but the third has
/// something else there and the fourth nothing.
fn effects() -> sound::Patch {
    use sound::Kind::{Chain, Drive, Gain, Layer, Layers, Lowpass};
    let one = |id: u16, last: sound::Kind| {
        let inside = vec![
            module(id + 1, Gain),
            holds(id + 2, Chain, vec![module(id + 3, last)]),
        ];
        holds(id, Layer, inside)
    };
    let mut all = vec![
        one(10, Lowpass),
        one(20, Lowpass),
        one(30, Drive),
        holds(40, Layer, vec![]),
        one(50, Lowpass),
    ];
    all[1].name = "Wide".into();
    sound::Patch {
        enabled: true,
        modules: vec![module(1, Gain), holds(2, Layers, all)],
        ..sound::Patch::default()
    }
}
#[test]
fn devices_of_other_layers_are_found_by_their_place() -> Result<()> {
    use sound::Kind::{Gain, Layer, Layers, Lowpass};
    let mut s = of(vec![keys(SOME, Voice::Saw)?]);
    s.tracks[0].lane.sound = effects();
    let p = knob(13, Lowpass, 1);
    let want = |owner, make: &dyn Fn(Param) -> Param| {
        let found = |id| Some(make(knob(id, Lowpass, 1)));
        assert_eq!(
            told(&s, owner, &make(p.clone())),
            Some(vec![
                ("Wide".into(), found(23)),
                ("Layer 3".into(), None),
                ("Layer 4".into(), None),
                ("Layer 5".into(), found(53)),
            ])
        );
    };
    want(TRACK, &|p| p);
    // A control of a layer is in all of them, and one outside in none.
    let levels = told(&s, TRACK, &knob(20, Layer, 0)).context("no layers")?;
    let ids = [10, 30, 40, 50].map(|id| Some(knob(id, Layer, 0)));
    assert!(levels.iter().map(|l| &l.1).eq(&ids));
    assert_eq!(told(&s, TRACK, &knob(1, Gain, 0)), None);
    assert_eq!(told(&s, TRACK, &knob(2, Layers, 0)), None);
    assert_eq!(told(&s, TRACK, &Param::Volume), None);
    // The number itself is copied, not one that was rounded on the way.
    let v = 1234.567_f32;
    let at = s.tracks[0].lane.sound.index_of(13).context("no device")?;
    let m = s.tracks[0].lane.sound.module_mut(at);
    m.context("no device")?.params[1] = v;
    let mut next = s.clone();
    assert!(copy(&mut next, TRACK, &p, &knob(53, Lowpass, 1)));
    assert!(!copy(&mut next, TRACK, &p, &knob(53, Lowpass, 1)));
    let of = |s: &Session, id| {
        let p = &s.tracks[0].lane.sound;
        p.module(p.index_of(id).unwrap()).unwrap().params[1]
    };
    assert_eq!((of(&next, 53), of(&next, 23)), (v, of(&s, 23)));
    // Only this one setting is another.
    let at = next.tracks[0]
        .lane
        .sound
        .index_of(53)
        .context("no device")?;
    let usual = of(&s, 53);
    let m = next.tracks[0].lane.sound.module_mut(at);
    m.context("no device")?.params[1] = usual;
    assert_eq!(next.tracks[0].lane, s.tracks[0].lane);
    // The same on a bus.
    s.routing.buses.push(Bus {
        id: 7,
        name: "Space".into(),
        effects: effects(),
        ..Bus::default()
    });
    let found = told(&s, Owner::Bus(7), &p).context("no layers")?;
    assert_eq!(found.iter().filter(|f| f.1.is_some()).count(), 2);
    let to = knob(23, Lowpass, 1);
    copy(&mut s, Owner::Bus(7), &p, &to);
    assert_eq!(
        automation::read(&s, Owner::Bus(7), &p),
        automation::read(&s, Owner::Bus(7), &to)
    );
    Ok(())
}

#[test]
fn note_effects_and_instruments_of_layers_are_found_too() -> Result<()> {
    use notefx::Kind as Note;
    let device = |kind| notefx::Device::new(kind);
    let mut layers = device(Note::Layers);
    layers.chains = vec![notefx::Chain(vec![
        notefx::Device::layer(vec![device(Note::Transpose)]),
        notefx::Device::layer(vec![device(Note::Transpose), device(Note::Chord)]),
        notefx::Device::layer(vec![device(Note::Chord)]),
    ])];
    let mut s = of(vec![keys(SOME, Voice::Saw)?]);
    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    q.fx = notefx::Chain(vec![device(Note::Scale), layers.clone()]);
    // Scale, layers, layer, transpose, layer, transpose, chord, layer, chord.
    let at = |s: &Session, i| automation::note_param(&s.tracks[0].lane, i, 0);
    let from = at(&s, 5).context("no setting")?;
    let found = told(&s, TRACK, &from).context("no layers")?;
    assert_eq!(found[0], ("Layer 1".into(), at(&s, 3)));
    assert_eq!((found.len(), &found[1].1), (2, &None));
    automation::write(&mut s, TRACK, &from, 0.75)?;
    let to = at(&s, 3).context("no setting")?;
    assert!(copy(&mut s, TRACK, &from, &to));
    let fx = &s.tracks[0].lane.sequence.as_ref().context("no notes")?.fx;
    let value = |i| fx.get(i).unwrap().get(0);
    assert_eq!(value(3), value(5));
    assert_ne!(value(3), device(Note::Transpose).get(0));

    // Three instruments, each with a filter behind it, the last a synth of
    // another kind.
    let synth = |kind| -> Result<Lane> {
        let mut l = layer("", Voice::Saw);
        let q = l.sequence.as_mut().context("no notes")?;
        q.play_with(instruments::Patch::new(kind));
        l.sound.enabled = true;
        l.sound.insert(None, Module::new(sound::Kind::Lowpass))?;
        l.modular.nodes.clear();
        Ok(l)
    };
    use instruments::Kind as I;
    let lanes = vec![synth(I::Polysynth)?, synth(I::Polysynth)?, synth(I::Drum)?];
    let mut s = of(vec![with(keys(SOME, Voice::Saw)?, Kind::Layers, lanes)]);
    let ids: Vec<u16> = rig(&mut s).cells.iter().map(|c| c.id).collect();
    let cutoff = Param::Patch {
        kind: I::Polysynth,
        id: "filter.cutoff".into(),
    };
    let from = inner(ids[1], cutoff.clone());
    let both = |a, b| Some(vec![("Layer 1".into(), a), ("Layer 3".into(), b)]);
    let first = inner(ids[0], cutoff);
    assert_eq!(told(&s, TRACK, &from), both(Some(first.clone()), None));
    automation::write(&mut s, TRACK, &from, 0.3)?;
    assert!(copy(&mut s, TRACK, &from, &first));
    let read = |s: &Session, p| automation::read(s, TRACK, p);
    assert_eq!(read(&s, &from), read(&s, &first));
    // The strip and the limits of a layer.
    let volume = |i: usize| inner(ids[i], Param::Volume);
    assert_eq!(
        told(&s, TRACK, &volume(1)),
        both(Some(volume(0)), Some(volume(2)))
    );
    let edge = |i: usize| Param::Edge {
        cell: ids[i],
        edge: 1,
    };
    assert_eq!(
        told(&s, TRACK, &edge(1)),
        both(Some(edge(0)), Some(edge(2)))
    );
    rig(&mut s).cells[1].bounds[1] = 71;
    assert!(copy(&mut s, TRACK, &edge(1), &edge(2)));
    assert_eq!(rig(&mut s).cells[2].bounds, [0, 71, 1, 127]);
    // Devices behind them have identities of their own.
    let sound = |s: &mut Session, i: usize| {
        let id = rig(s).cells[i].lane.sound.modules[0].id;
        inner(ids[i], knob(id, sound::Kind::Lowpass, 1))
    };
    let all = [0, 1, 2].map(|i| sound(&mut s, i));
    assert_eq!(
        told(&s, TRACK, &all[1]),
        both(Some(all[0].clone()), Some(all[2].clone()))
    );
    // A modulator, and a patch, at the same place in the list.
    for i in 0..2 {
        let l = &mut rig(&mut s).cells[i].lane;
        l.modulation.add(Modulator::new(
            modulation::Kind::Lfo,
            modulation::Home::Track,
        ))?;
        l.modular = modular::Patch::default();
    }
    let speed = |s: &mut Session, i: usize| {
        let id = rig(s).cells[i].lane.modulation.list[0].id;
        inner(
            ids[i],
            Param::Modulator {
                modulator: id,
                kind: modulation::Kind::Lfo,
                param: 1,
            },
        )
    };
    let (a, b) = (speed(&mut s, 0), speed(&mut s, 1));
    assert_eq!(told(&s, TRACK, &b), both(Some(a), None));

    // Layers of effects in a layer of instruments: the nearest ones count.
    rig(&mut s).cells[0].lane.sound = effects();
    let deep = inner(ids[0], knob(13, sound::Kind::Lowpass, 1));
    let near = told(&s, TRACK, &deep).context("no layers")?;
    assert_eq!(near.len(), 4);
    let way = |p: &Option<Param>| p.as_ref().map(|p| p.split().0);
    assert_eq!(way(&near[0].1), Some(deep.split().0));
    // One that is before them is in the outer ones.
    let outer = inner(ids[0], knob(1, sound::Kind::Gain, 0));
    assert_eq!(
        told(&s, TRACK, &outer),
        Some(vec![("Layer 2".into(), None), ("Layer 3".into(), None)])
    );
    Ok(())
}
