// SPDX-License-Identifier: GPL-3.0-or-later
//! Synths of chosen parts, stacks of voices and movement of single notes in
//! containers, held against a track that plays the same by itself.
use super::{beside::struck, *};
use crate::audio::{
    automation::Place,
    instruments::{room, unfold, Kind as I, Patch, Unfolded},
    modulation::{assign_in, Kind as Mover, Modulator},
};
use session::{
    control::{Goal, Mapping, Signal, Source as From},
    rig::Way,
};

const T: Owner = Owner::Track(0);
const LONG: usize = 60_000;
/// Every note begins with so many voices.
fn synth(stack: usize) -> Patch {
    Patch::new(I::Parts).with(&[
        ("wave.drift", 0.),
        ("voice.count", 64.),
        ("filter.cutoff", 1_500.),
        ("stack.voices", stack as f32),
    ])
}
fn part() -> Vec<(u8, u8)> {
    vec![(60, 100); 6]
}
/// A track that nothing else is on.
fn alone(p: &Patch, struck: bool) -> Result<Session> {
    let mut t = keys(&part(), Voice::Saw)?;
    let q = t.lane.sequence.as_mut().unwrap();
    q.play_with(p.clone());
    if struck {
        q.notes = [1, 3, 5].map(|i| note(i, 60, 100)).to_vec();
    }
    live(&mut t);
    Ok(of(vec![t]))
}
fn chain(p: &Patch) -> Lane {
    let mut l = layer("Synth", Voice::Saw);
    l.sequence.as_mut().unwrap().play_with(p.clone());
    l
}
/// The same in each chain of a container, and how many of them are heard.
fn within(kind: Kind, l: &Lane) -> Result<(Session, f32)> {
    let lanes = |n: usize| vec![l.clone(); n];
    let with = |n: usize| -> Result<Session> {
        Ok(of(vec![with(keys(&part(), Voice::Sine)?, kind, lanes(n))]))
    };
    Ok(match kind {
        Kind::Chain => (with(1)?, 1.),
        Kind::Layers => (with(2)?, 2.),
        Kind::Selector => (with(3)?, 1.),
        Kind::Corners => {
            let mut s = with(4)?;
            rig(&mut s).params[1..3].copy_from_slice(&[0., 1.]);
            (s, 1.)
        }
        Kind::Pads => {
            let list = vec![(39, 100); 6];
            let strip = [("pad04.gain", 0.), ("pad04.pan", 0.)];
            (beside::kit(&list, vec![(3, l.clone())], &strip)?, 1.)
        }
        Kind::Replacer => {
            let hits = [(6_000, 0.5), (18_000, 0.5), (30_000, 0.5)];
            (struck(&hits, lanes(1))?, 1.)
        }
    })
}
/// The way to each of its chains.
fn ways(s: &Session) -> Vec<Way> {
    let r = s.tracks[0].lane.rig.as_ref().unwrap();
    r.cells.iter().map(|c| Way::new(&[c.id])).collect()
}
/// `got` is so many times `want`.
#[track_caller]
fn times(got: &[f32], want: &[f32], by: f32, what: &str) {
    let n = 42_000 * 2;
    let (got, want) = (&got[..n], &want[..n]);
    let peak = loud(want) * by;
    assert!(peak > 0.02, "{what} is silent");
    let far = got.iter().zip(want).map(|(a, b)| (a - b * by).abs());
    let far = far.fold(0., f32::max);
    assert!(far < peak * 2e-4, "{what}: {far} of {peak}");
}

#[test]
fn a_synth_of_parts_and_its_stack_play_in_every_container() -> Result<()> {
    for kind in Kind::ALL {
        let one = mix(&alone(&synth(1), kind == Kind::Replacer)?, LONG)?;
        for stack in [1, 4] {
            let p = synth(stack);
            assert_eq!(room(&p), (64 / stack, stack));
            let (s, heard) = within(kind, &chain(&p))?;
            let what = format!("{kind:?} {stack}");
            times(&mix(&s, LONG)?, &one, heard * stack as f32, &what);
        }
    }
    Ok(())
}
/// Each voice of a stack has its own place in a container, whether what tells
/// them apart is in the chain or around the container.
#[test]
fn stack_positions_reach_into_every_container() -> Result<()> {
    let places = [-1., 0.6, -0.3, 1.];
    let to = [
        (Param::Voice(Place::Tune), 0.01),
        (Param::Voice(Place::Pan), 0.5),
        (
            Param::Patch {
                kind: I::Parts,
                id: "filter.cutoff".into(),
            },
            0.2,
        ),
    ];
    let put = |s: &mut Session, owner: Way, home: Home, cells: &[Way]| -> Result<()> {
        let mut m = Modulator::new(Mover::Stack, home).with(&[("Spread", 2.)]);
        let head = Mover::Stack.rows().context("no rows")?.head;
        m.params[head..][..places.len()].copy_from_slice(&places);
        let all = modulation::all_mut_in(s, T, owner).context("no modulators")?;
        let id = all.add(m)?;
        for way in cells {
            for (p, by) in &to {
                assign_in(s, T, owner, id, 0, &p.clone().under(*way), *by)?;
            }
        }
        Ok(())
    };
    let own = Way::default();
    for kind in Kind::ALL {
        let mut one = alone(&synth(4), kind == Kind::Replacer)?;
        let still = mix(&one, LONG)?;
        put(&mut one, own, Home::Instrument, &[own])?;
        let one = mix(&one, LONG)?;
        assert!(one != still, "nothing is told apart");
        let (s, heard) = within(kind, &chain(&synth(4)))?;
        let mut inside = s.clone();
        for way in ways(&s) {
            put(&mut inside, way, Home::Instrument, &[own])?;
        }
        times(&mix(&inside, LONG)?, &one, heard, &format!("in {kind:?}"));
        let mut around = s.clone();
        put(&mut around, own, Home::Rig, &ways(&s))?;
        times(&mix(&around, LONG)?, &one, heard, &format!("on {kind:?}"));
    }
    Ok(())
}
/// A plug-in in a container gets its amounts for single notes as on a track,
/// also when it starts several voices for each.
#[test]
fn notes_of_a_plugin_in_a_container_move_by_themselves() -> Result<()> {
    let _dir = setup();
    let mut choir = studio("choir");
    choir.stack = 3;
    let on = |l: &mut Lane| l.plugin = Some(choir.clone());
    let own = Way::default();
    let put = |s: &mut Session, owner: Way, home: Home, cells: &[Way]| -> Result<()> {
        for (mover, by) in [(Mover::Velocity, 0.3), (Mover::Stack, 0.1)] {
            let all = modulation::all_mut_in(s, T, owner).context("no modulators")?;
            let id = all.add(Modulator::new(mover, home))?;
            for way in cells {
                let there = way.path();
                let to = automation::list(s, T).into_iter().find(|p| {
                    let way = if there.is_empty() { owner } else { *way };
                    matches!(p.past(way).as_deref(), Some(Param::Plugin { id: 1000, .. }))
                });
                let to = to.context("no parameter")?;
                let to = to.past(owner).context("not in this chain")?.into_owned();
                assert!(modulation::per_note(s, T, &to.clone().under(owner)));
                assign_in(s, T, owner, id, 0, &to, by)?;
            }
        }
        Ok(())
    };
    for kind in [Kind::Chain, Kind::Layers, Kind::Selector, Kind::Corners] {
        let mut one = alone(&synth(1), false)?;
        on(&mut one.tracks[0].lane);
        one.settle_plugins();
        let still = mix(&one, LONG)?;
        put(&mut one, own, Home::Plugin, &[own])?;
        let one = mix(&one, LONG)?;
        assert!(one != still, "nothing moves");
        let mut l = chain(&synth(1));
        on(&mut l);
        let (mut s, heard) = within(kind, &l)?;
        s.settle_plugins();
        let mut inside = s.clone();
        for way in ways(&s) {
            put(&mut inside, way, Home::Plugin, &[own])?;
        }
        times(&mix(&inside, LONG)?, &one, heard, &format!("in {kind:?}"));
        let mut around = s.clone();
        put(&mut around, own, Home::Rig, &ways(&s))?;
        times(&mix(&around, LONG)?, &one, heard, &format!("on {kind:?}"));
    }
    Ok(())
}

/// The synth in a chain becomes a patch in that chain. All that is around it
/// stays and moves the modules.
#[test]
fn a_synth_in_a_container_becomes_a_patch_where_it_is() -> Result<()> {
    let p = synth(1).with(&[("voice.count", 16.), ("sub.level", 40.)]);
    for kind in Kind::ALL {
        let (mut s, _) = within(kind, &chain(&p))?;
        // One level further in, too.
        let mut inner = Rig::new(Kind::Layers);
        inner.cells.clear();
        inner.add(layer("Other", Voice::Sine));
        let id = inner.add(chain(&p));
        let mut group = layer("Group", Voice::Sine);
        group.rig = Some(Box::new(inner));
        let r = rig(&mut s);
        let deep = Way::new(&[r.cells[0].id, id]);
        r.cells[0].lane = group;
        assert!(r.valid());
        follow(&mut s, deep)?;
        let before = mix(&s, LONG)?;
        let was = s.clone();
        let told = unfold(&mut s, 0, deep)?;
        assert_eq!(told, Unfolded::default(), "{kind:?}");
        let l = s.tracks[0].lane.within(deep.path()).unwrap();
        assert!(l.modular.active() && rig(&mut s.clone()).valid());
        // Nothing else in the container is another one.
        let mut back = s.clone();
        let own = back.tracks[0].lane.within_mut(deep.path()).unwrap();
        own.modular = Default::default();
        assert!(back.tracks[0].lane.rig == was.tracks[0].lane.rig);
        // What moved the synth moves the modules, from wherever it is.
        let node = |p: &Param| matches!(p.past(deep).as_deref(), Some(Param::Node { .. }));
        let l = &s.tracks[0].lane;
        assert!(node(&l.curves[0].param), "{:?}", l.curves[0].param);
        assert!(node(&l.modulation.list[0].routes[0].to));
        assert!(matches!(&s.mappings[0].to, Goal::Track(7, p) if node(p)));
        assert!(automation::info(&s, T, &l.curves[0].param).is_some());
        let after = mix(&s, LONG)?;
        let far = before.iter().zip(&after).map(|(a, b)| (a - b).abs());
        let far = far.fold(0., f32::max);
        println!("{kind:?}: {far} of {}", loud(&before));
        // A replacer looks ahead by 128 frames, by which an instrument in it
        // follows curves sooner than a patch does.
        let room = if kind == Kind::Replacer { 0.03 } else { 0.005 };
        assert!(far < loud(&before) * room, "{kind:?}: {far}");
        // A second time there is a patch in the way, and nothing changes.
        let now = s.clone();
        assert!(unfold(&mut s, 0, deep).is_err());
        assert!(unfold(&mut s, 0, Way::new(&[99])).is_err());
        assert!(unfold(&mut s, 0, Way::default()).is_err());
        assert!(s.tracks[0].lane == now.tracks[0].lane);
    }
    Ok(())
}
/// A curve, a cycle and a controller of the track lead into the chain.
fn follow(s: &mut Session, way: Way) -> Result<()> {
    let to = |id: &str| {
        let id = id.into();
        let own = Param::Patch { kind: I::Parts, id };
        own.under(way)
    };
    let line = [(0, 0.4), (50_000, 0.8)];
    let points = line.map(|(at, v)| Point::new(at, v, Shape::Linear));
    let l = &mut s.tracks[0].lane;
    l.routing.id = 7;
    l.curves.push(Curve {
        param: to("filter.cutoff"),
        label: String::new(),
        points: points.to_vec(),
    });
    let m = Modulator::new(Mover::Lfo, Home::Rig);
    let id = l.modulation.add(m)?;
    modulation::assign(s, T, id, 0, &to("filter.resonance"), 0.3)?;
    let from = From {
        port: String::new(),
        channel: None,
        signal: Signal::Cc(20),
    };
    let goal = Goal::Track(7, to("filter.track"));
    s.mappings.push(Mapping::new(from, goal));
    Ok(())
}
/// With stacks, tables, plug-ins and all that moves them in every container:
/// the same on any number of threads.
#[test]
fn stacks_in_containers_are_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        let mut l = chain(&synth(4).with(&[("wave.drift", 30.), ("unison.voices", 2.)]));
        let m = Modulator::new(Mover::Stack, Home::Instrument).with(&[("Random", 1.)]);
        l.modulation.add(m)?;
        let (mut s, _) = within(kind, &l)?;
        for way in ways(&s) {
            for (place, by) in [(Place::Tune, 0.02), (Place::Pan, 0.8)] {
                assign_in(&mut s, T, way, 1, 0, &Param::Voice(place), by)?;
            }
        }
        if n % 2 == 0 && kind != Kind::Replacer {
            let mut choir = layer("Choir", Voice::Saw);
            let mut p = studio("choir");
            p.stack = 2;
            choir.plugin = Some(p);
            rig(&mut s).cells[0].lane = choir;
        }
        s.settle_plugins();
        assert!(crate::audio::graph_tests::assert_same(
            &s, n as u64, 24_000, 1
        )?);
    }
    Ok(())
}
