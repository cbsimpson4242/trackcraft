// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies over the setting of a device when another device takes its place:
//! relative curves, automation clips, lanes and event curves.
use super::*;
use crate::{
    audio::automation::{Layer, Owner},
    session::carried::{Change, Trace},
};

/// All of it goes along to the setting of the same name, or goes with the
/// device. Nothing is left that names a device which is not there.
#[test]
fn everything_over_a_setting_goes_the_way_of_its_curve() {
    let owner = Owner::Track(0);
    let line = |a: f32| vec![Point::new(0, a, Shape::Linear), Point::new(9_000, 0.8, Shape::Linear)];
    let mut done = 0;
    for old in Dev::ALL {
        let mut s = with(keys());
        let l = &mut s.tracks[0].lane;
        l.sound.enabled = true;
        l.sound.insert(None, Module::new(old)).unwrap();
        let id = l.sound.modules[0].id;
        let of = |kind: Dev, param: u8| Param::Module { module: id, kind, param };
        let taken = |p: u8| audio::modulation::carried::refusal(&s, owner, &of(old, p)).is_none();
        let names = named::sound(old);
        let found = (0..names.len()).filter(|p| taken(*p as u8)).find_map(|p| {
            let mut others = Dev::ALL.into_iter().filter(|k| *k != old);
            others.find_map(|k| Some((p as u8, k, named::alike(&names, p, &named::sound(k))? as u8)))
        });
        let Some((from, new, to)) = found else { continue };
        let (from, to) = (of(old, from), of(new, to));
        let add = from.kind(Some(Layer::Add));
        auto::store(&mut s, owner, &from, line(0.2)).unwrap();
        s.make_block(owner, &from, (0, 6_000)).unwrap();
        auto::store(&mut s, owner, &add, line(0.5)).unwrap();
        let bend = vec![Point::new(0, 0.5, Shape::Linear), Point::new(120, 0.8, Shape::Linear)];
        let trace = Trace { amount: 0.3, points: bend, ..Trace::new(from.clone(), String::new()) };
        let carry = Change::Put(trace).on(Default::default()).unwrap();
        s.tracks[0].lane.sequence.as_mut().unwrap().notes[0].expression.carry = carry;
        s.check_whole().unwrap();
        let mut other = with(tone(0.2));
        let l = &mut other.tracks[0].lane;
        l.sound.enabled = true;
        l.sound.insert(None, Module::new(new)).unwrap();
        let there = l.sound.modules[0].id;
        let rack = other.rack(T, Which::Module(there)).unwrap();
        for keep in [true, false] {
            let mut t = s.clone();
            t.put_rack(T, &rack, Put::Instead { old: Which::Module(id), keep }).unwrap();
            let what = format!("{old:?} {new:?} {keep}");
            t.check_whole().expect(&what);
            let l = &t.tracks[0].lane;
            let count = usize::from(keep);
            let curve = |p: &Param| l.curves.iter().filter(|c| c.param == *p).count();
            assert_eq!(curve(&to), count, "{what}");
            assert_eq!(curve(&to.kind(Some(Layer::Add))), count, "{what}");
            assert_eq!(t.blocks(owner, &to).len(), count, "{what}");
            assert_eq!(l.carried(), vec![&to; count], "{what}");
            assert!(l.strands.params().all(|p| *p.base() != from), "{what}");
            assert!(l.curves.iter().all(|c| *c.param.base() != from), "{what}");
            heard(&t);
        }
        done += 1;
    }
    assert!(done > 5, "{done}");
}
