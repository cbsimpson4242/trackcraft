// SPDX-License-Identifier: GPL-3.0-or-later
//! One device in the place of another: what goes over, what is told as lost,
//! and that nothing is left that names what is gone.
use super::{
    super::rack::{Rack, Which},
    super::Site,
    Account,
};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        modulation::{self, Home, Kind as Mover, Modulator},
        sound::{Kind, Module},
    },
    session::{
        control::{Goal, Mapping, Signal, Source},
        notefx::{Device, Kind as Note},
        rig::Way,
        Session,
    },
};
use anyhow::{Context, Result};

fn song(kinds: &[Kind]) -> Result<Session> {
    let mut s = Session::demo()?;
    s.tracks.truncate(1);
    // One that plays notes comes first.
    let notes = vec![(0, 48, 100), (2, 55, 100)];
    s.tracks.insert(0, crate::session::synth(120, notes, crate::session::Voice::Saw, 0)?);
    let l = &mut s.tracks[0].lane;
    l.chain.clear();
    l.sound = Default::default();
    l.sound.enabled = true;
    for k in kinds {
        l.sound.insert(l.sound.len().checked_sub(1), Module::new(*k))?;
    }
    Ok(s)
}
fn with(kind: Kind) -> Rack {
    let mut r = Rack::default();
    r.sound.enabled = true;
    r.sound.insert(None, Module::new(kind)).unwrap();
    r
}
fn at(kind: Kind, module: u16, name: &str) -> Param {
    let i = kind.specs().iter().position(|s| s.name == name);
    let i = i.unwrap_or_else(|| panic!("{kind:?} has no {name}"));
    Param::Module { module, kind, param: i as u8 }
}
/// A curve, a route of a modulator that lives there, one from outside and a
/// controller.
fn name_it(s: &mut Session, p: &Param, home: Home) -> Result<()> {
    let track = Owner::Track(0);
    let points = [(0, 0.25), (90_000, 0.75)].map(|p| Point::new(p.0, p.1, Shape::Linear));
    auto::store(s, track, p, points.into())?;
    for home in [home, Home::Track] {
        let all = modulation::all_mut(s, track).context("no modulators")?;
        let id = all.add(Modulator::new(Mover::Lfo, home))?;
        modulation::assign(s, track, id, 0, p, 0.2)?;
    }
    let id = s.track_id(0)?;
    let from = Source { port: String::new(), channel: None, signal: Signal::Cc(20) };
    s.mappings.push(Mapping::new(from, Goal::Track(id, p.clone())));
    Ok(())
}
fn swap(s: &mut Session, old: Which, rack: &Rack, plain: bool) -> Result<Account> {
    let site: Site = (Owner::Track(0), Way::default()).into();
    let out = s.swap_device(site, old, rack, plain)?;
    s.check_whole()?;
    Ok(out)
}
/// Everything that names a setting finds it.
fn sound(s: &Session) {
    let l = &s.tracks[0].lane;
    let routes = l.modulation.list.iter().flat_map(|m| &m.routes).map(|r| &r.to);
    let mapped = s.mappings.iter().filter_map(|m| match &m.to {
        Goal::Track(_, p) => Some(p),
        _ => None,
    });
    for p in l.curves.iter().map(|c| &c.param).chain(routes).chain(mapped) {
        assert!(auto::info(s, Owner::Track(0), p).is_some(), "{p:?} names nothing");
    }
}

#[test]
fn what_is_called_the_same_goes_over_and_the_rest_is_told() -> Result<()> {
    // Both have a mix in percent; only one of them has a drive.
    let mut s = song(&[Kind::Drive, Kind::Gain])?;
    let id = s.tracks[0].lane.sound.modules[0].id;
    let shared: Vec<&str> = {
        let (a, b) = (Kind::Drive.specs(), Kind::Chorus.specs());
        let both = a.iter().filter(|x| b.iter().any(|y| y.name == x.name && y.unit == x.unit));
        both.map(|x| x.name).collect()
    };
    assert!(shared.contains(&"Mix"), "{shared:?}");
    let own = Kind::Drive.specs().iter().find(|s| !shared.contains(&s.name)).unwrap().name;
    let (mix, gone) = (at(Kind::Drive, id, "Mix"), at(Kind::Drive, id, own));
    name_it(&mut s, &mix, Home::Module(id))?;
    name_it(&mut s, &gone, Home::Module(id))?;
    let track = Owner::Track(0);
    s.tracks[0].lane.sound.modules[0].on = false;
    let before = auto::points(&s, track, &mix);
    let out = swap(&mut s, Which::Module(id), &with(Kind::Chorus), true)?;
    let l = &s.tracks[0].lane;
    let (new, next) = (&l.sound.modules[0], &l.sound.modules[1]);
    assert_eq!((new.kind, new.on, new.id, next.kind), (Kind::Chorus, false, id, Kind::Gain));
    let here = at(Kind::Chorus, id, "Mix");
    assert_eq!(auto::points(&s, track, &here), before, "the curve goes over");
    assert_eq!(out.kept.len(), 3, "{out:?}");
    assert_eq!(out.lost.len(), 3, "{out:?}");
    assert!(out.lost.contains(&format!("Automation curve of {own}")), "{out:?}");
    assert!(out.lost.contains(&format!("Modulation of {own}")), "{out:?}");
    assert!(out.lost.contains(&format!("Controller on {own}")), "{out:?}");
    let all = &s.tracks[0].lane.modulation.list;
    assert_eq!(all.iter().filter(|m| m.home == Home::Module(id)).count(), 2);
    assert_eq!(all.iter().flat_map(|m| &m.routes).count(), 2);
    assert_eq!((s.tracks[0].lane.curves.len(), s.mappings.len()), (1, 1));
    sound(&s);
    Ok(())
}
#[test]
fn values_go_over_in_their_own_unit_unless_a_preset_brings_its_own() -> Result<()> {
    // A pair of kinds with a setting of one name whose ends differ.
    let (mut found, kinds) = (None, Kind::ALL);
    for a in kinds {
        for b in kinds.into_iter().filter(|b| *b != a && !b.splits() && !a.splits()) {
            for x in a.specs() {
                let same = b.specs().iter().find(|y| {
                    y.name == x.name && y.unit == x.unit && (y.min, y.max) != (x.min, x.max)
                });
                let time = x.unit == crate::audio::sound::Unit::Ms && !x.fixed;
                if let Some(y) = same.filter(|y| time && !y.fixed) {
                    found.get_or_insert((a, b, x, y));
                }
            }
        }
    }
    let (a, b, x, y) = found.context("no such pair")?;
    for plain in [true, false] {
        let mut s = song(&[a])?;
        let id = s.tracks[0].lane.sound.modules[0].id;
        let (from, to) = (at(a, id, x.name), at(b, id, y.name));
        let track = Owner::Track(0);
        // In the middle of what both can do.
        let ms = (x.min.max(y.min) + x.max.min(y.max)) / 2.;
        auto::write(&mut s, track, &from, x.norm(ms))?;
        let points = vec![Point::new(0, x.norm(ms), Shape::Linear)];
        auto::store(&mut s, track, &from, points)?;
        let out = swap(&mut s, Which::Module(id), &with(b), plain)?;
        let now = s.tracks[0].lane.sound.modules[0].id;
        let to = match to {
            Param::Module { kind, param, .. } => Param::Module { module: now, kind, param },
            p => p,
        };
        let read = auto::read(&s, track, &to).context("no value")?;
        let value = y.land(read);
        let line = auto::points(&s, track, &to).context("the curve is lost")?;
        assert!((y.land(line[0].value) - ms).abs() <= ms * 0.01 + 0.5, "{a:?} {b:?} {}", x.name);
        if plain {
            assert!((value - ms).abs() <= ms * 0.01 + 0.5, "{a:?} {b:?} {}: {value}", x.name);
            assert!(out.values.contains(&y.name.to_string()), "{out:?}");
        } else {
            assert_eq!(out.values, Vec::<String>::new());
        }
        sound(&s);
    }
    Ok(())
}
#[test]
fn what_is_inside_goes_over_where_it_can_stand_and_is_told_where_not() -> Result<()> {
    let build = || -> Result<(Session, u16, u16)> {
        let mut s = song(&[Kind::Split])?;
        let sound = &mut s.tracks[0].lane.sound;
        sound.modules[0].chains[0].push(Module { id: 7, ..Module::new(Kind::Gain) });
        sound.modules[0].chains[1].push(Module { id: 8, ..Module::new(Kind::Drive) });
        let id = sound.modules[0].id;
        name_it(&mut s, &at(Kind::Gain, 7, "Gain"), Home::Module(7))?;
        s.check_whole()?;
        Ok((s, id, 7))
    };
    // Two chains for two.
    let (mut s, id, gain) = build()?;
    let out = swap(&mut s, Which::Module(id), &with(Kind::TwoWay), true)?;
    assert_eq!((out.inside.len(), out.lost.len()), (2, 0), "{out:?}");
    let m = &s.tracks[0].lane.sound.modules[0];
    assert_eq!((m.kind, m.chains[0][0].id, m.chains[1][0].id), (Kind::TwoWay, gain, 8));
    assert_eq!(s.tracks[0].lane.curves.len(), 1);
    sound(&s);
    // One chain for two: the second is told.
    let (mut s, id, _) = build()?;
    let out = swap(&mut s, Which::Module(id), &with(Kind::Chain), true)?;
    assert_eq!(out.inside, ["Gain"]);
    assert_eq!(out.lost, ["Drive, which is inside of it"]);
    sound(&s);
    // None at all: both, with what moved them.
    let (mut s, id, _) = build()?;
    let out = swap(&mut s, Which::Module(id), &with(Kind::Eq), true)?;
    assert!(out.inside.is_empty());
    for what in ["Automation curve of Gain", "Modulation of Gain", "Controller on Gain"] {
        assert!(out.lost.iter().any(|x| x == what), "{what}: {out:?}");
    }
    assert!(out.lost.iter().any(|x| x.starts_with("Modulator ")), "{out:?}");
    assert!(s.tracks[0].lane.curves.is_empty() && s.mappings.is_empty());
    assert!(s.tracks[0].lane.modulation.list.iter().all(|m| m.routes.is_empty()));
    sound(&s);
    Ok(())
}
#[test]
fn note_effects_and_instruments_are_exchanged_by_the_same_rule() -> Result<()> {
    let mut s = song(&[Kind::Gain])?;
    s.tracks[0].lane.sequence = Some(s.tracks[0].sequence()?);
    s.tracks[0].lane.notes.clear();
    let track = Owner::Track(0);
    let has = |k: Note, n: &str| k.specs().iter().position(|s| s.name == n);
    // Two kinds of note effect with a setting of one name.
    let pair = Note::ALL.into_iter().flat_map(|a| Note::ALL.map(|b| (a, b)));
    let pair = pair.filter(|(a, b)| a != b && ![*a, *b].contains(&Note::Layer) && !a.holds());
    let mut pair = pair.filter_map(|(a, b)| {
        let x = a.specs().iter().find(|x| {
            let y = has(b, x.name).map(|i| &b.specs()[i]);
            y.is_some_and(|y| y.manner() == x.manner() && (y.min, y.max) == (x.min, x.max))
        })?;
        let lone = a.specs().iter().find(|x| has(b, x.name).is_none())?;
        Some((a, b, x.name, lone.name))
    });
    let (a, b, shared, lone) = pair.next().context("no such pair")?;
    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    q.fx.0 = vec![Device::new(a)];
    auto::settle_notes(&mut s.tracks[0].lane);
    let effect = auto::note_ids(&s.tracks[0].lane)[0];
    let p = |kind: Note, n: &str| Param::Notes {
        effect,
        kind,
        param: has(kind, n).unwrap() as u16,
    };
    name_it(&mut s, &p(a, shared), Home::Notes(effect))?;
    name_it(&mut s, &p(a, lone), Home::Notes(effect))?;
    let count = s.tracks[0].lane.modulation.list.len();
    let mut rack = Rack::default();
    rack.notes.0.push(Device::new(b));
    let out = swap(&mut s, Which::Notes(0), &rack, true)?;
    assert_eq!((out.kept.len(), out.lost.len()), (3, 3), "{out:?}");
    assert_eq!(s.tracks[0].lane.modulation.list.len(), count);
    assert!(auto::points(&s, track, &p(b, shared)).is_some_and(|p| p.len() == 2));
    sound(&s);
    Ok(())
}

/// What the sheet of an older sound moves goes over as a modulator, or is told.
#[test]
fn an_older_sheet_becomes_modulators_before_its_device_goes() -> Result<()> {
    use crate::audio::sound::{Route, Source as Part};
    let mut s = song(&[Kind::Drive])?;
    let l = &mut s.tracks[0].lane;
    let id = l.sound.modules[0].id;
    let specs = Kind::Drive.specs();
    let mix = specs.iter().position(|s| s.name == "Mix").unwrap();
    let lone = specs.iter().position(|s| Kind::Chorus.specs().iter().all(|x| x.name != s.name));
    for param in [mix, lone.unwrap()] {
        let param = param as u8;
        l.sound.routes.push(Route { source: Part::Lfo1, module: id, param, depth: 0.3 });
    }
    let out = swap(&mut s, Which::Module(id), &with(Kind::Chorus), true)?;
    let l = &s.tracks[0].lane;
    assert!(l.sound.routes.is_empty());
    let to: Vec<_> = l.modulation.list.iter().flat_map(|m| &m.routes).map(|r| &r.to).collect();
    assert_eq!(to, [&at(Kind::Chorus, id, "Mix")]);
    assert_eq!((out.kept, out.lost.len()), (vec!["Modulation of Mix".to_string()], 1));
    sound(&s);
    Ok(())
}
