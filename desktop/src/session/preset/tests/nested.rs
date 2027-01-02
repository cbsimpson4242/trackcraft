// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers of every sort in presets, with something in each of their
//! chains, and devices on their way into chains and out of them.
use super::*;
use crate::{
    audio::{
        automation,
        plugins::Tap,
        rig::tests::{nest, noted, stuffed},
        routing::Key,
        sound::nest::Spot as Berth,
    },
    session::{
        notefx::{self, Kind as Note},
        rig::{Kind as Box_, Rig, Way as Path},
    },
};

/// Numbers that come in the same order for the same seed.
fn dice(seed: u64) -> impl FnMut(usize) -> usize {
    let mut d = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    move |n| {
        d ^= d << 13;
        d ^= d >> 7;
        d ^= d << 17;
        (d >> 16) as usize % n
    }
}
fn gain() -> Module {
    let mut m = Module::new(Dev::Gain);
    m.params[0] = -3.;
    m
}
/// Every chain in it has an instrument, an effect on the notes, one on the
/// sound, a name and something that moves; one of them plays samples.
fn full(kind: Box_, seed: u64) -> Session {
    let mut t = nest(&mut dice(seed), false, Some(kind)).unwrap();
    t.bank = samples();
    let rig = t.lane.rig.as_mut().unwrap();
    rig.name = "All of it".into();
    let mut p = instruments::Patch::new(Inst::Sampler);
    p.zones = vec![zone(1, 14_000), zone(0, 20_000)];
    (p.zones[0].high, p.zones[1].low) = (60, 61);
    let first = &mut rig.cells[0].lane;
    if first.rigged().is_none() {
        first.sequence.as_mut().unwrap().play_with(p);
    }
    let mut n = 0;
    for c in &mut rig.cells {
        c.lane.lanes_mut(&mut |l| {
            n += 1;
            l.name = format!("Chain {n}");
            // One that is alone would silence the others.
            (l.mute, l.solo) = (false, false);
            // The notes go to its container, not to a voice of its own.
            let rigged = l.rigged().is_some();
            let q = l.sequence.as_mut().unwrap();
            if rigged {
                let fx = std::mem::take(&mut q.fx);
                (*q, q.fx) = (Sequence::new(120, 1), fx);
                l.voice = Default::default();
            }
            if q.fx.0.is_empty() {
                q.fx.0.push(notefx::Device::new(Note::Transpose));
            }
            let at = l.sound.len();
            let at = l.sound.put(Berth { home: None, at }, vec![gain()]);
            let id = l.sound.module(at.unwrap()).unwrap().id;
            let lfo = Modulator::new(modulation::Kind::Lfo, Home::Module(id));
            let lfo = l.modulation.add(lfo).unwrap();
            let to = Param::Module {
                module: id,
                kind: Dev::Gain,
                param: 0,
            };
            l.modulation.connect(lfo, 0, to, 0.2, "It".into()).unwrap();
        });
    }
    t.lane.routing.id = 1;
    let s = with(t);
    assert!(s.tracks[0].lane.rig.as_ref().unwrap().valid(), "{kind:?}");
    s
}
fn rig_of(s: &Session) -> &Rig {
    s.tracks[0].lane.rig.as_ref().expect("no container")
}
/// A track that plays the same notes with another instrument. Beside a
/// container that leaves it in place, it is the same one.
fn other(s: &Session) -> Session {
    let mut new = s.clone();
    let l = &mut new.tracks[0].lane;
    let beside = l.rig.take().unwrap().kind.beside();
    l.sound = Default::default();
    if !beside {
        l.sequence
            .as_mut()
            .unwrap()
            .play_with(instruments::Patch::new(Inst::ALL[2]));
    }
    new.tracks[0].bank.clear();
    new
}
/// The samples that its chains play, in the order of the chains.
fn played(s: &Session) -> Vec<Vec<f32>> {
    let mut out = vec![];
    s.tracks[0].lane.clone().lanes_mut(&mut |l| {
        let p = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
        for i in p.into_iter().flat_map(|p| p.samples()) {
            let m = &s.tracks[0].bank[i as usize];
            out.push(m.samples(0, m.frames).unwrap());
        }
    });
    out
}
/// A container without what a track calls its samples.
fn bare_rig(s: &Session) -> Rig {
    let mut r = rig_of(s).clone();
    for c in &mut r.cells {
        c.lane.lanes_mut(&mut |l| {
            automation::settle_notes(l);
            if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
                p.renumber(|_| 0);
            }
        });
    }
    r
}
#[track_caller]
fn same_rig(a: &Session, b: &Session, what: &str) {
    assert!(bare_rig(a) == bare_rig(b), "{what}: another container");
    assert!(played(a) == played(b), "{what}: other samples");
}

#[test]
fn every_container_of_instruments_comes_back_with_all_that_is_in_it() {
    for (n, kind) in Box_::ALL.into_iter().enumerate() {
        for seed in 1..4 {
            let name = format!("{} {seed}", kind.name());
            let mut s = full(kind, seed * 31 + n as u64);
            let whole = s.clone();
            // The container alone.
            s.tracks[0].lane.sound = Default::default();
            let rack = s.rack(T, Which::Rig).unwrap();
            let sort = kind_of(&rack, Which::Rig);
            assert_eq!(sort == Kind::Instrument, !kind.beside());
            assert_eq!(rack.names()[0], kind.name());
            let rack = rack_of(through(&Content::Rack(sort, Box::new(rack))));
            let mut new = other(&s);
            let done = new.put_rack(T, &rack, Put::After(None)).unwrap();
            assert_eq!(done.at, Some(Which::Rig), "{name}");
            assert_eq!(done.lost, Vec::<String>::new(), "{name}");
            same_rig(&s, &new, &name);
            same_settings(&s, &new, &name);
            if often(n + seed as usize) || seed == 1 && kind == Box_::Layers {
                same_sound(&s, &new, &name);
            }
            // With everything else on the track.
            let mut plain = silent_like(&other(&whole));
            // The strip belongs to the track, not to its devices.
            let (l, own) = (&mut plain.tracks[0].lane, &whole.tracks[0].lane);
            (l.volume, l.pan) = (own.volume, own.pan);
            let new = moved(&whole, Which::All, plain, &name);
            same_rig(&whole, &new, &name);
            same_settings(&whole, &new, &name);
            // As a track of its own.
            let t = Content::Track(Box::new(TrackSound::of(&whole, 0).unwrap()));
            let Content::Track(t) = through(&t) else {
                panic!("no track");
            };
            assert!(t.lane.rig.is_none(), "a container is there once");
            let mut new = Session::default();
            let top = folders::Place {
                folder: 0,
                index: 0,
            };
            new.put_track(&t, top).unwrap();
            same_rig(&whole, &new, &name);
        }
    }
}
#[test]
fn one_container_takes_the_place_of_another_and_goes_again() {
    let s = full(Box_::Layers, 5);
    let rack = s.rack(T, Which::Voice).unwrap();
    for kind in Box_::ALL {
        let mut new = full(kind, 9);
        let old = match kind.beside() {
            true => Which::Voice,
            false => Which::Rig,
        };
        let put = Put::Instead { old, keep: false };
        if kind == Box_::Replacer {
            // It plays beside whatever is there, so it has to go first.
            assert!(new.put_rack(T, &rack, put).is_err() || rig_of(&new).kind == Box_::Layers);
            continue;
        }
        new.put_rack(T, &rack, put).unwrap();
        same_rig(&s, &new, kind.name());
        // A plain instrument in its place is alone again.
        let one = plays(instruments::Patch::new(Inst::ALL[1]), vec![]);
        let voice = one.rack(T, Which::Voice).unwrap();
        let put = Put::Instead {
            old: Which::Rig,
            keep: true,
        };
        new.put_rack(T, &voice, put).unwrap();
        let l = &new.tracks[0].lane;
        assert!(l.rig.is_none() && new.tracks[0].bank.is_empty());
        let deep = |p: &Param| matches!(p, Param::Within { .. } | Param::Rig(_));
        assert!(!l.curves.iter().any(|c| deep(&c.param)));
        let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
        assert!(!routes.clone().any(|r| deep(&r.to)));
        assert!(heard(&new).iter().any(|x| x.abs() > 1e-4));
    }
}

/// A track with nothing but this device.
fn alone(m: Module) -> Session {
    let mut s = with(tone(0.25));
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, m).unwrap();
    s
}
fn sound(s: &Session) -> &audio::sound::Patch {
    &s.tracks[0].lane.sound
}
/// What it is, whatever its devices are called here.
fn nameless(p: &audio::sound::Patch) -> Vec<Module> {
    fn clear(list: &mut [Module]) {
        for m in list {
            m.id = 0;
            m.chains.iter_mut().for_each(|c| clear(c));
        }
    }
    let mut all = p.modules.clone();
    clear(&mut all);
    all
}
#[test]
fn every_container_of_effects_comes_back_with_all_that_is_in_it() {
    let holds = |k: &Dev| Module::new(*k).contains() && *k != Dev::Layer;
    let all: Vec<Dev> = Dev::ALL.into_iter().filter(holds).collect();
    assert!(all.len() >= 16, "{all:?}");
    for (n, kind) in all.into_iter().enumerate() {
        for seed in 1..4 {
            let mut m = stuffed(&mut dice(seed * 17 + n as u64), kind, 0);
            m.name = "Named".into();
            assert!(!m.chains.is_empty() && m.chains.iter().all(|c| !c.is_empty()));
            let s = alone(m);
            let id = sound(&s).modules[0].id;
            let name = format!("{} {seed}", kind.name());
            let rack = s.rack(T, Which::Module(id)).unwrap();
            assert_eq!(rack.names()[0], kind.name(), "not what the user calls it");
            let new = moved(&s, Which::Module(id), with(tone(0.25)), &name);
            assert_eq!(nameless(sound(&s)), nameless(sound(&new)), "{name}");
            if often(n + seed as usize) {
                same_sound(&s, &new, &name);
            }
        }
    }
}
fn effects(s: &Session) -> &notefx::Chain {
    &s.tracks[0].lane.sequence.as_ref().unwrap().fx
}
#[test]
fn every_container_of_note_effects_comes_back_with_all_that_is_in_it() {
    let mut seen = vec![];
    for seed in 1..40 {
        let d = noted(&mut dice(seed));
        if seen.iter().filter(|k| **k == d.kind).count() == 3 {
            continue;
        }
        let name = format!("{} {seed}", d.kind.name());
        seen.push(d.kind);
        let mut s = with(keys());
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.fx.0 = vec![notefx::Device::new(Note::Transpose), d];
        automation::settle_notes(&mut s.tracks[0].lane);
        s.tracks[0].lane.sequence.as_mut().unwrap().fx.0.remove(0);
        let bare = with(keys());
        let new = moved(&s, Which::Notes(0), bare, &name);
        let plain = |s: &Session| {
            let mut c = effects(s).clone();
            c.each_mut(&mut |d| d.id = 0);
            c
        };
        assert_eq!(plain(&s), plain(&new), "{name}");
        same_settings(&s, &new, &name);
        same_sound(&s, &new, &name);
        // One of those that are inside, by itself.
        let last = effects(&s).all().len() - 1;
        let one = s.rack(T, Which::Notes(last)).unwrap();
        assert_eq!(one.notes.0[0].kind, effects(&s).get(last).unwrap().kind);
    }
    for kind in [Note::Group, Note::Layers, Note::Selector] {
        assert!(seen.contains(&kind), "{kind:?}");
    }
}

#[test]
fn what_a_receiver_listens_to_stays_in_the_project() {
    let mut s = full(Box_::Layers, 3);
    s.tracks.push(tone(0.2));
    s.tracks[1].lane.routing.id = 2;
    // Nobody is called so where it goes.
    s.tracks[1].lane.name = "Far away".into();
    let ear = || {
        let mut m = Module::new(Dev::Receiver);
        m.tap = Some(Tap {
            key: Key::Track(2),
            pre: false,
            first: false,
        });
        m
    };
    let note = || {
        let mut d = notefx::Device::new(Note::Receiver);
        let at = notefx::listens_at(&d).unwrap();
        d.put(at as u16, 2);
        d
    };
    let l = &mut s.tracks[0].lane;
    l.sound.insert(None, ear()).unwrap();
    l.sequence.as_mut().unwrap().fx.0.push(note());
    let cell = &mut l.rig.as_mut().unwrap().cells[0].lane;
    let mut split = Module::new(Dev::TwoWay);
    split.chains[1].push(ear());
    cell.sound.insert(None, split).unwrap();
    cell.sequence.as_mut().unwrap().fx.0.push(note());
    let content = s.rack(T, Which::All).unwrap();
    let rack = rack_of(through(&Content::Rack(Kind::Chain, Box::new(content))));
    let mut new = other(&s);
    new.tracks.iter_mut().skip(1).for_each(|t| t.lane.name = "Near".into());
    let done = new
        .put_rack(
            T,
            &rack,
            Put::Instead {
                old: Which::All,
                keep: false,
            },
        )
        .unwrap();
    assert!(done.lost.contains(&"the source Far away".to_string()));
    let (mut ears, mut notes) = (0, 0);
    new.tracks[0].lane.lanes_mut(&mut |l| {
        for m in (0..l.sound.len()).filter_map(|i| l.sound.module(i)) {
            ears += usize::from(m.kind == Dev::Receiver);
            assert_eq!(m.tap, None);
        }
        let q = l.sequence.as_ref().unwrap();
        for d in q.fx.all() {
            notes += usize::from(d.kind == Note::Receiver);
            assert_eq!(notefx::source(d), None);
        }
    });
    assert!(ears >= 2 && notes >= 2, "{ears} {notes}");
}

/// Two devices in a row, one of which has a modulator.
fn pair() -> Rack {
    let mut s = with(keys());
    let l = &mut s.tracks[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, gain()).unwrap();
    let last = l.sound.insert(None, Module::new(Dev::Echo)).unwrap();
    let id = l.sound.module(last).unwrap().id;
    let m = Modulator::new(modulation::Kind::Lfo, Home::Module(id));
    let m = l.modulation.add(m).unwrap();
    let to = Param::Module {
        module: id,
        kind: Dev::Echo,
        param: 1,
    };
    l.modulation.connect(m, 0, to, 0.4, "It".into()).unwrap();
    let rack = s.rack(T, Which::All).unwrap();
    let mut rack = rack_of(through(&Content::Rack(Kind::Chain, Box::new(rack))));
    // Only what works on sound.
    rack.voice = None;
    rack
}
fn kinds(list: &[Module]) -> Vec<Dev> {
    list.iter().map(|m| m.kind).collect()
}
#[test]
fn a_chain_goes_into_every_sort_of_chain() {
    let rack = pair();
    // Of every sound device that holds others, and of a layer.
    for kind in Dev::ALL.into_iter().filter(|k| Module::new(*k).contains()) {
        if kind == Dev::Layer {
            continue;
        }
        let mut s = alone(Module::new(kind));
        let id = sound(&s).modules[0].id;
        let chains = sound(&s).modules[0].chain_names().len().max(1);
        for n in 0..chains {
            let done = s.put_rack(T, &rack, Put::Inside(Which::Module(id), n));
            let done = done.unwrap_or_else(|e| panic!("{kind:?} {n}: {e:#}"));
            let m = &sound(&s).modules[0];
            let inside = match kind.layered() {
                true => {
                    let layer = m.chains[0].last().unwrap();
                    assert_eq!(layer.kind, Dev::Layer);
                    assert_eq!(done.at, Some(Which::Module(layer.id)));
                    &layer.chains[0]
                }
                false => &m.chains[n],
            };
            assert_eq!(kinds(inside), [Dev::Gain, Dev::Echo], "{kind:?} {n}");
            // What moves the echo came along, and is about this one.
            let echo = inside[1].id;
            let list = &s.tracks[0].lane.modulation.list;
            assert_eq!(list.last().unwrap().home, Home::Module(echo));
            let to = &list.last().unwrap().routes[0].to;
            assert!(matches!(to, Param::Module { module, .. } if *module == echo));
        }
        assert_eq!(s.tracks[0].lane.modulation.list.len(), chains);
        assert!(sound(&s).valid());
    }
    // Behind a device in a chain, and in place of one.
    let mut split = Module::new(Dev::TwoWay);
    split.chains[1].push(gain());
    let mut s = alone(split);
    let id = sound(&s).modules[0].chains[1][0].id;
    s.put_rack(T, &rack, Put::After(Some(Which::Module(id))))
        .unwrap();
    let there = |s: &Session| kinds(&sound(s).modules[0].chains[1]);
    assert_eq!(there(&s), [Dev::Gain, Dev::Gain, Dev::Echo]);
    let put = Put::Instead {
        old: Which::Module(id),
        keep: false,
    };
    s.put_rack(T, &rack, put).unwrap();
    assert_eq!(there(&s), [Dev::Gain, Dev::Echo, Dev::Gain, Dev::Echo]);
    assert_eq!(
        sound(&s).modules[0].chains[1][0].id,
        id,
        "it keeps its place"
    );
    // Note effects among note effects.
    let mut s = with(keys());
    let fx = &mut s.tracks[0].lane.sequence.as_mut().unwrap().fx;
    fx.0 = vec![
        notefx::Device::new(Note::Layers),
        notefx::Device::new(Note::Group),
    ];
    let mut notes = Rack::default();
    notes.notes.0 = vec![
        notefx::Device::new(Note::Chord),
        notefx::Device::new(Note::Echo),
    ];
    for i in [0, 4] {
        s.put_rack(T, &notes, Put::Inside(Which::Notes(i), 0))
            .unwrap();
    }
    let all: Vec<Note> = effects(&s).all().iter().map(|d| d.kind).collect();
    let row = [Note::Chord, Note::Echo];
    let want = [Note::Layers, Note::Layer, row[0], row[1], Note::Group];
    assert_eq!(all[..5], want);
    assert_eq!(all[5..], row);
    // Nothing goes where it cannot work, and then all is as before.
    let before = effects(&s).clone();
    let mut bad = s.clone();
    assert!(bad
        .put_rack(T, &rack, Put::Inside(Which::Notes(0), 0))
        .is_err());
    assert_eq!(before, *effects(&s));
}
#[test]
fn devices_go_into_the_chains_of_instrument_containers() {
    let rack = pair();
    for kind in Box_::ALL {
        let mut s = full(kind, 6);
        let mut ways = vec![];
        fn walk(r: &Rig, at: Path, out: &mut Vec<Path>) {
            for c in &r.cells {
                out.push(at.then(c.id));
                let inner = c.lane.rig.iter();
                inner.for_each(|r| walk(r, at.then(c.id), out));
            }
        }
        walk(rig_of(&s), Path::default(), &mut ways);
        // Those further in first, as the others take them away.
        for (n, way) in ways.into_iter().rev().enumerate() {
            if !often(n) {
                continue;
            }
            let count = |s: &Session| {
                let l = s.tracks[0].lane.within(way.path()).unwrap();
                (l.sound.modules.len(), l.modulation.list.len())
            };
            let before = count(&s);
            s.put_rack((T, way), &rack, Put::After(None)).unwrap();
            assert_eq!(count(&s), (before.0 + 2, before.1 + 1), "{kind:?}");
            // An instrument with its samples.
            let mut p = instruments::Patch::new(Inst::Sampler);
            p.zones = vec![zone(0, 20_000)];
            let one = plays(p, samples());
            let voice = one.rack(T, Which::Voice).unwrap();
            s.put_rack((T, way), &voice, Put::After(None)).unwrap();
            let l = s.tracks[0].lane.within(way.path()).unwrap();
            let q = l.sequence.as_ref().unwrap();
            assert_eq!(q.patch.as_ref().unwrap().kind, Inst::Sampler);
            assert!(l.rigged().is_none());
            // The chain by itself comes back as it was.
            let own = s.rack((T, way), Which::All).unwrap();
            let own = rack_of(through(&Content::Rack(Kind::Chain, Box::new(own))));
            let old = s.clone();
            let put = Put::Instead {
                old: Which::All,
                keep: false,
            };
            s.put_rack((T, way), &own, put).unwrap();
            let strip = |s: &Session| {
                let l = s.tracks[0].lane.within(way.path()).unwrap();
                (nameless(&l.sound), l.name.clone(), l.volume, l.pan)
            };
            assert_eq!(strip(&old), strip(&s), "{kind:?}");
            assert_eq!(old.tracks[0].bank.len(), s.tracks[0].bank.len());
        }
        assert!(rig_of(&s).valid());
        assert!(heard(&s).iter().all(|x| x.is_finite()));
    }
}
#[test]
fn what_leads_into_a_chain_follows_its_devices() {
    let mut s = full(Box_::Selector, 4);
    let cell = rig_of(&s).cells[0].id;
    let way = Path::new(&[cell]);
    let l = &mut s.tracks[0].lane.rig.as_mut().unwrap().cells[0].lane;
    let last = l.sound.insert(None, Module::new(Dev::Lowpass)).unwrap();
    let last = l.sound.module(last).unwrap().id;
    let cutoff = |kind, param| Param::Module {
        module: last,
        kind,
        param,
    };
    let to = cutoff(Dev::Lowpass, 1).under(way);
    // A curve, a controller and a modulator of the track all move it.
    let l = &mut s.tracks[0].lane;
    l.curves.push(Curve {
        param: to.clone(),
        label: String::new(),
        points: vec![Point::new(0, 0.5, Shape::Hold)],
    });
    let lfo = Modulator::new(modulation::Kind::Lfo, Home::Track);
    let lfo = l.modulation.add(lfo).unwrap();
    l.modulation
        .connect(lfo, 0, to.clone(), 0.3, "It".into())
        .unwrap();
    let from = control::Source {
        port: String::new(),
        channel: None,
        signal: control::Signal::Cc(20),
    };
    let own = control::Goal::Track(1, to.clone());
    s.mappings
        .push(control::Mapping::new(from.clone(), control::Goal::Master));
    s.mappings.push(control::Mapping::new(from, own.clone()));
    let mut rack = Rack::default();
    rack.sound.insert(None, Module::new(Dev::Highpass)).unwrap();
    let same = named::alike(&named::sound(Dev::Lowpass), 1, &named::sound(Dev::Highpass));
    let same = same.expect("both have a cutoff");
    for keep in [true, false] {
        let mut new = s.clone();
        let put = Put::Instead {
            old: Which::Module(last),
            keep,
        };
        new.put_rack((T, way), &rack, put).unwrap();
        let l = &new.tracks[0].lane;
        let want = cutoff(Dev::Highpass, same as u8).under(way);
        let want = Some(want).filter(|_| keep);
        let curve = l.curves.first().map(|c| c.param.clone());
        let route = &l.modulation.get(lfo).unwrap().routes;
        let route = route.first().map(|r| r.to.clone());
        let mapped = new.mappings.iter().find_map(|m| match &m.to {
            control::Goal::Track(1, p) => Some(p.clone()),
            _ => None,
        });
        assert_eq!((curve, route, mapped), (want.clone(), want.clone(), want));
        assert_eq!(new.mappings[0].to, control::Goal::Master);
        assert!(l
            .curves
            .iter()
            .all(|c| c.points.iter().all(|p| p.at < 1 << 40)));
    }
}

/// A container, a chain or a device that is deactivated is so in a preset too,
/// at any depth, and what is written says it by name.
#[test]
fn what_is_deactivated_in_a_container_stays_so() {
    for (n, kind) in Box_::ALL.into_iter().enumerate() {
        let mut s = full(kind, 40 + n as u64);
        let rig = s.tracks[0].lane.rig.as_mut().unwrap();
        rig.off = n % 2 == 0;
        rig.cells[0].off = true;
        let own = &mut rig.cells.last_mut().unwrap().lane;
        own.sound.modules.last_mut().unwrap().off = true;
        own.sequence.as_mut().unwrap().fx.0[0].off = true;
        own.rest.instrument = own.rig.is_none();
        let rack = s.rack(T, Which::All).unwrap();
        let content = Content::Rack(kind_of(&rack, Which::All), Box::new(rack));
        let mut freight = Freight::default();
        let text = Value::Object(content.tree(&mut freight).unwrap()).to_string();
        assert!(text.matches("\"off\":true").count() >= 3, "{kind:?}");
        let mut plain = silent_like(&other(&s));
        // The strip belongs to the track, not to its devices.
        let (l, own) = (&mut plain.tracks[0].lane, &s.tracks[0].lane);
        (l.volume, l.pan) = (own.volume, own.pan);
        let new = moved(&s, Which::All, plain, kind.name());
        same_rig(&s, &new, kind.name());
        same_settings(&s, &new, kind.name());
        let r = rig_of(&new);
        assert_eq!((r.off, r.cells[0].off), (n % 2 == 0, true), "{kind:?}");
    }
    // The same in a band of a split among the devices, and in note layers.
    let mut split = Module::new(Dev::BandSplit);
    let mut layers = Module::new(Dev::Layers);
    let [mut one, two] = [(); 2].map(|_| Module::layer(vec![gain()]));
    one.off = true;
    layers.chains = vec![vec![one, two]];
    split.chains[1] = vec![layers];
    split.chains[2] = vec![gain()];
    split.chains[2][0].off = true;
    let s = alone(split);
    let id = sound(&s).modules[0].id;
    let new = moved(&s, Which::Module(id), with(tone(0.25)), "bands");
    assert_eq!(nameless(sound(&s)), nameless(sound(&new)));
    assert!(sound(&new).modules[0].chains[1][0].chains[0][0].off);
    let mut d = notefx::Device::new(Note::Layers);
    let mut rests = notefx::Device::layer(vec![notefx::Device::new(Note::Transpose)]);
    rests.off = true;
    d.chains = vec![notefx::Chain(vec![rests, notefx::Device::layer(vec![])])];
    let mut s = with(keys());
    s.tracks[0].lane.sequence.as_mut().unwrap().fx.0 = vec![d];
    let new = moved(&s, Which::Notes(0), with(keys()), "note layers");
    assert!(effects(&new).0[0].chains[0].0[0].off);
}

/// Presets from before the loops of delays kept their time say nothing of it,
/// and go on as they did. All others come back as they were.
#[test]
fn the_loop_of_a_delay_keeps_its_way() {
    let all = Dev::ALL.into_iter().filter(|k| audio::sound::rounds::loops(*k));
    let all: Vec<Dev> = all.collect();
    assert_eq!(all.len(), 5);
    for kind in all {
        let last = kind.specs().len() - 1;
        for (full, way) in [(true, 1.), (true, 0.), (false, 1.)] {
            let mut m = Module::new(kind);
            if full {
                m.room(0).unwrap().push(gain());
            }
            m.params[last] = way;
            let s = alone(m);
            let id = sound(&s).modules[0].id;
            let what = Which::Module(id);
            let new = moved(&s, what, with(tone(0.25)), kind.name());
            assert_eq!(nameless(sound(&s)), nameless(sound(&new)), "{kind:?}");
            // As it was written before.
            let rack = s.rack(T, what).unwrap();
            let content = Content::Rack(kind_of(&rack, what), Box::new(rack));
            let mut freight = Freight::default();
            let mut map = content.tree(&mut freight).unwrap();
            let device = map.get_mut("devices").unwrap();
            let settings = device[0]["settings"].as_object_mut().unwrap();
            assert!(settings.remove("In time").is_some());
            let mut unknown = vec![];
            let (kind_of, now) = (content.kind(), &mut unknown);
            let old = Content::read(kind_of, map, &freight, now).unwrap();
            let old = &rack_of(old).sound.modules[0];
            assert_eq!(old.params[last], if full { 0. } else { 1. }, "{kind:?}");
        }
    }
}

/// The place in the loop of a reverb came later. A preset that has nothing in it
/// is written as before, and one of that time gets the place with its first use.
#[test]
fn the_loop_of_a_reverb_is_told_only_when_it_is_used() {
    use audio::sound::rounds;
    let all: Vec<Dev> = Dev::ALL.into_iter().filter(|k| rounds::roams(*k)).collect();
    assert_eq!(all.len(), 2);
    for kind in all {
        let place = rounds::place(kind).unwrap();
        for (wet, back, told) in [(true, false, 1), (true, true, 2), (false, true, 2)] {
            let mut m = Module::new(kind);
            if back {
                m.room(place).unwrap().push(gain());
            }
            if wet {
                m.room(0).unwrap().push(gain());
            }
            let s = alone(m);
            let what = Which::Module(sound(&s).modules[0].id);
            let new = moved(&s, what, with(tone(0.25)), kind.name());
            assert_eq!(nameless(sound(&s)), nameless(sound(&new)), "{kind:?}");
            let rack = s.rack(T, what).unwrap();
            let content = Content::Rack(kind_of(&rack, what), Box::new(rack));
            let map = content.tree(&mut Freight::default()).unwrap();
            let inside = map["devices"][0]["inside"].as_array().unwrap();
            assert_eq!(inside.len(), told, "{kind:?}");
        }
    }
}
