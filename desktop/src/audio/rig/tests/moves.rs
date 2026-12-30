// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that go from one chain to another, and copies of them.
use super::*;
use crate::audio::sound::{nest::Spot, Kind as Fx};
use session::rig::{Berth, Parcel, Way};

const HEAD: Spot = Spot { home: None, at: 0 };

fn hold(param: Param, v: f32) -> Curve {
    Curve {
        param,
        label: String::new(),
        points: vec![Point::new(0, v, Shape::Hold)],
    }
}
/// Two layers, the first with a filter that has a curve, a cycle of its own and
/// one from the track, and all of that once more on a note effect.
fn busy() -> Result<(Session, Way, Way, u16, u16)> {
    let mut s = of(vec![with(
        keys(SOME, Voice::Sine)?,
        Kind::Layers,
        vec![layer("A", Voice::Saw), layer("B", Voice::Sine)],
    )]);
    let ids: Vec<u16> = rig(&mut s).cells.iter().map(|c| c.id).collect();
    let (a, b) = (way(&ids[..1]), way(&ids[1..]));
    let l = &mut rig(&mut s).cells[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Fx::Lowpass))?;
    let module = l.sound.modules[0].id;
    let q = l.sequence.as_mut().unwrap();
    q.fx.0.push(notefx::Device::new(notefx::Kind::Chord));
    automation::settle_notes(l);
    let effect = l.sequence.as_ref().unwrap().fx.0[0].id;
    let owner = Owner::Track(0);
    let all = automation::list(&s, owner);
    let first = |f: &dyn Fn(&Param) -> bool| {
        all.iter()
            .find(|p| p.past(a).as_deref().is_some_and(f))
            .unwrap()
            .clone()
    };
    let cutoff = first(&|p| matches!(p, Param::Module { module: m, param: 1, .. } if *m == module));
    let notes = first(&|p| matches!(p, Param::Notes { effect: e, .. } if *e == effect));
    for param in [cutoff, notes] {
        s.tracks[0].lane.curves.push(hold(param.clone(), 0.4));
        // One around the container and one that lives on the device itself.
        let own = param.past(a).unwrap().into_owned();
        let home = match own {
            Param::Module { module, .. } => Home::Module(module),
            _ => Home::Notes(effect),
        };
        for (way, home, to, amount) in [
            (Way::default(), Home::Track, param, 0.2),
            (a, home, own, 0.1),
        ] {
            let m = modulation::Modulator::new(modulation::Kind::Lfo, home);
            let id = modulation::all_mut_in(&mut s, owner, way).unwrap().add(m)?;
            modulation::assign_in(&mut s, owner, way, id, 0, &to, amount)?;
        }
    }
    Ok((s, a, b, module, effect))
}
/// Every curve and every route on this track leads to a setting it has.
fn whole(s: &Session) {
    let owner = Owner::Track(0);
    let mut all: Vec<Param> = vec![];
    all.extend(s.tracks[0].lane.curves.iter().map(|c| c.param.clone()));
    let mut lanes = vec![(Way::default(), &s.tracks[0].lane)];
    lanes.extend(s.tracks[0].lane.walk().into_iter().map(|(w, _, l)| (w, l)));
    for (way, l) in lanes {
        let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
        all.extend(routes.map(|r| r.to.clone().under(way)));
        for m in &l.modulation.list {
            if let Home::Module(id) = m.home {
                assert!(l.sound.index_of(id).is_some());
            }
        }
    }
    for p in all {
        assert!(automation::info(s, owner, &p).is_some(), "{p:?}");
    }
}
/// Curves and routes of a track.
fn count(t: &session::Track) -> (usize, usize) {
    let mut routes = 0;
    let mut own = t.clone();
    own.lane.lanes_mut(&mut |l| {
        routes += l
            .modulation
            .list
            .iter()
            .map(|m| m.routes.len())
            .sum::<usize>();
    });
    (t.lane.curves.len(), routes)
}
fn homes(l: &Lane) -> Vec<Home> {
    l.modulation.list.iter().map(|m| m.home).collect()
}

#[test]
fn a_device_goes_to_another_chain_with_all_that_moves_it() -> Result<()> {
    let (s, a, b, module, effect) = busy()?;
    whole(&s);
    assert_eq!(count(&s.tracks[0]), (2, 4));
    let want = mix(&s, 40_000)?;
    // To the sibling, and back again.
    let mut there = s.clone();
    let t = &mut there.tracks[0];
    let (id, lost) = t.carry_module(a, module, b, HEAD)?;
    assert_eq!(lost, 0);
    let (note, lost) = t.carry_note(a, effect, b, Berth::default())?;
    assert_eq!(lost, 0);
    whole(&there);
    assert_eq!(count(&there.tracks[0]), (2, 4));
    let lane = |s: &Session, w: Way| s.tracks[0].lane.within(w.path()).unwrap().clone();
    assert!(lane(&there, a).sound.is_empty());
    assert_eq!(homes(&lane(&there, a)), []);
    assert_eq!(
        homes(&lane(&there, b)),
        [Home::Module(id), Home::Notes(note)]
    );
    assert!(there.tracks[0]
        .lane
        .curves
        .iter()
        .all(|c| c.param.past(b).is_some()));
    assert_ne!(mix(&there, 40_000)?, want);
    let t = &mut there.tracks[0];
    t.carry_module(b, id, a, HEAD)?;
    t.carry_note(b, note, a, Berth::default())?;
    whole(&there);
    assert_eq!(mix(&there, 40_000)?, want);
    // Out to the track: the modulators that live on it move it from there. The
    // track cannot be reached from in the chain any more.
    let mut out = s.clone();
    let top = Way::default();
    let (id, lost) = out.tracks[0].carry_module(a, module, top, HEAD)?;
    assert_eq!(lost, 0);
    whole(&out);
    assert_eq!(count(&out.tracks[0]), (2, 4));
    let homes = homes(&out.tracks[0].lane);
    assert!(homes.contains(&Home::Module(id)), "{homes:?}");
    // One that lives in the layer, not on the device, stays and loses it.
    let mut s = s;
    let l = s.tracks[0].lane.within_mut(a.path()).unwrap();
    l.modulation
        .list
        .iter_mut()
        .for_each(|m| m.home = Home::Track);
    let (_, lost) = s.tracks[0].carry_module(a, module, b, HEAD)?;
    assert_eq!(lost, 1);
    whole(&s);
    assert_eq!(count(&s.tracks[0]), (2, 3));
    // A place that is not there changes nothing.
    let before = s.tracks[0].lane.clone();
    let t = &mut s.tracks[0];
    assert!(t.carry_module(a, 999, b, HEAD).is_err());
    assert!(t.carry_module(b, 1, way(&[77]), HEAD).is_err());
    assert!(t
        .carry_note(a, effect, way(&[77]), Berth::default())
        .is_err());
    assert!(t.lane == before);
    Ok(())
}
#[test]
fn copies_of_devices_bring_what_moves_them() -> Result<()> {
    let (mut s, a, b, module, effect) = busy()?;
    let l = s.tracks[0].lane.within(a.path()).unwrap();
    let modules = Parcel::of_modules(&l.sound, &l.modulation, &[module])?;
    let notes = Parcel::of_notes(l, &[effect])?;
    assert_eq!((modules.count(), notes.count()), (1, 1));
    assert!(Parcel::of_notes(l, &[99]).is_err());
    // Twice into the other chain: each has a cycle that moves it alone.
    for n in 1..3 {
        let to = s.tracks[0].lane.within_mut(b.path()).unwrap();
        let (mut sound, mut moves) = (to.sound.clone(), to.modulation.clone());
        let (id, lost) = modules.put_sound(&mut sound, &mut moves, HEAD)?;
        assert_eq!(lost, 0);
        (to.sound, to.modulation) = (sound, moves);
        let note = s.tracks[0].put_notes(b, Berth::default(), &notes)?;
        let to = s.tracks[0].lane.within(b.path()).unwrap();
        assert_eq!(to.sound.modules.len(), n);
        assert_eq!(to.sequence.as_ref().unwrap().fx.0.len(), n);
        assert_eq!(to.modulation.list.len(), n * 2);
        for home in [Home::Module(id), Home::Notes(note)] {
            let m = to.modulation.list.iter().find(|m| m.home == home).unwrap();
            assert_eq!(m.routes.len(), 1);
        }
        whole(&s);
    }
    // Into a container of layers they go in a layer of their own.
    let mut sound = sound::Patch::default();
    sound.insert(None, Module::new(Fx::Layers))?;
    let spot = Spot {
        home: Some((sound.modules[0].id, 0)),
        at: 0,
    };
    let (id, _) = modules.put_sound(&mut sound, &mut Default::default(), spot)?;
    let layer = &sound.modules[0].chains[0][0];
    assert_eq!((layer.kind, layer.chains[0][0].id), (Fx::Layer, id));
    assert!(sound.valid());
    Ok(())
}
#[test]
fn copies_of_chains_and_instruments_bring_their_sounds() -> Result<()> {
    let (mut s, a, b, ..) = busy()?;
    // A sampler with a sound of its own.
    let kind = instruments::Kind::ALL[1];
    let patch = instruments::factory(kind).swap_remove(0);
    let l = s.tracks[0].lane.within_mut(b.path()).unwrap();
    l.sequence.as_mut().unwrap().play_with(patch.clone());
    let ids: Vec<u16> = rig(&mut s).cells.iter().map(|c| c.id).collect();
    let both = Parcel::of_cells(&s.tracks[0], Way::default(), &ids)?;
    let mut twice = s.clone();
    let first = twice.tracks[0].put_cells(Way::default(), ids.last().copied(), &both)?;
    let r = rig(&mut twice);
    assert!(r.valid() && r.cells.len() == 4);
    assert_eq!(r.index(first), Some(2));
    assert_eq!(r.cells[2].lane, r.cells[0].lane);
    assert_eq!(r.cells[3].lane, r.cells[1].lane);
    whole(&twice);
    // On a track that has no container yet, an instrument takes over.
    let one = Parcel::of_instrument(&s.tracks[0], b)?;
    let mut plain = of(vec![keys(SOME, Voice::Saw)?]);
    plain.tracks[0].replace_instrument(Way::default(), &one)?;
    let l = &plain.tracks[0].lane;
    assert!(l.rig.is_none());
    assert_eq!(
        *l.sequence.as_ref().unwrap().patch.as_deref().unwrap(),
        patch
    );
    // A whole container is an instrument, too, as is what is in a layer.
    let all = Parcel::of_instrument(&s.tracks[0], Way::default())?;
    let mut deep = s.clone();
    deep.tracks[0].replace_instrument(a, &all)?;
    let inner = deep.tracks[0].lane.within(a.path()).unwrap();
    assert_eq!(inner.rig.as_ref().unwrap().cells.len(), 2);
    assert_eq!(inner.sound.modules.len(), 1);
    whole(&deep);
    assert!(rig(&mut deep).valid());
    // Never deeper than there is room for.
    let mut to = a;
    for _ in 2..=notefx::nest::DEEP {
        deep.tracks[0].replace_instrument(to, &all)?;
        let r = deep.tracks[0].lane.within(to.path()).unwrap().rig.as_ref();
        to = to.then(r.unwrap().cells[0].id);
    }
    assert!(rig(&mut deep).valid());
    assert_eq!(rig(&mut deep).depth(), notefx::nest::DEEP);
    let before = deep.tracks[0].lane.clone();
    assert!(deep.tracks[0].replace_instrument(to, &all).is_err());
    assert!(deep.tracks[0].lane == before);
    Ok(())
}
#[test]
fn a_container_changes_its_kind_and_goes_again() -> Result<()> {
    let (mut s, a, ..) = busy()?;
    let t = &mut s.tracks[0];
    let top = Way::default();
    t.lane.curves.push(hold(Param::Rig(0), 0.5));
    let was = count(t);
    t.retype_rig(top, Kind::Selector)?;
    assert!(t.lane.rig.as_ref().unwrap().valid());
    let id = t.add_cell(top, a.path().first().copied(), Lane::cell("C".into()))?;
    assert_eq!(t.lane.rig.as_ref().unwrap().index(id), Some(1));
    // Four corners take three chains and one more; a plain chain takes one.
    let before = t.lane.clone();
    assert!(t.retype_rig(top, Kind::Chain).is_err());
    assert!(t.lane.rig.as_ref().unwrap().valid());
    t.lane = before;
    t.retype_rig(top, Kind::Corners)?;
    let r = t.lane.rig.as_ref().unwrap();
    assert!(r.valid() && r.cells.len() == 4);
    assert!(t.add_cell(top, None, Lane::cell("D".into())).is_err());
    assert!(t.retype_rig(top, Kind::Pads).is_err());
    assert_eq!(count(t).1, was.1);
    whole(&s);
    let t = &mut s.tracks[0];
    t.remove_rig(top)?;
    assert!(t.lane.rig.is_none());
    assert_eq!(count(t), (0, 0));
    assert!(t.remove_rig(top).is_err());
    assert!(t.retype_rig(top, Kind::Layers).is_err());
    whole(&s);
    Ok(())
}
/// Note effects are put into a container and taken out of it.
#[test]
fn note_effects_are_wrapped_where_they_are() -> Result<()> {
    use notefx::{Chain, Device, Kind as Note};
    let kinds = [Note::Chord, Note::Transpose, Note::Arpeggiator];
    let mut c = Chain(kinds.map(Device::new).to_vec());
    for (n, d) in c.0.iter_mut().enumerate() {
        d.id = n as u16 + 1;
    }
    let plain = c.clone();
    for kind in [Note::Group, Note::Layers, Note::Selector] {
        let mut c = plain.clone();
        assert_eq!(c.wrap(1, 2, kind)?, 1);
        assert_eq!(c.0.len(), 2);
        assert!(c.valid());
        c.unwrap(1)?;
        assert_eq!(c, plain);
    }
    c.wrap(0, 3, Note::Layers)?;
    // One more lands in a layer of its own, and then they stay.
    c.0[0].id = 9;
    let at = c.put(
        Berth {
            home: Some(9),
            at: 1,
        },
        Device {
            id: 7,
            ..Device::new(Note::Chord)
        },
    )?;
    assert_eq!(c.get(at).unwrap().id, 7);
    assert_eq!(c.0[0].inside().len(), 2);
    let before = c.clone();
    assert!(c.unwrap(0).is_err());
    assert_eq!(c, before);
    assert!(c.wrap(0, 1, Note::Chord).is_err());
    Ok(())
}
