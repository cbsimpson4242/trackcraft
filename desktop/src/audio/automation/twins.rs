// SPDX-License-Identifier: GPL-3.0-or-later
//! The same control in the layers beside the one that it is in. A device is
//! found again by its place: the way down to it from its layer, and its kind.
use super::*;
use crate::session::rig::Rig;

/// The control in another layer, or None if there is none like it.
pub struct Twin {
    pub layer: String,
    pub param: Option<Param>,
}

/// A device in a tree of them.
struct Spot {
    path: Vec<usize>,
    kind: String,
    id: u16,
    layer: Option<String>,
}
fn sounds(p: &sound::Patch) -> Vec<Spot> {
    fn walk(list: &[sound::Module], path: &[usize], out: &mut Vec<Spot>) {
        for (i, m) in list.iter().enumerate() {
            let path = [path, &[i]].concat();
            let host = m.hosted.as_ref().map_or("", |h| h.id());
            out.push(Spot {
                path: path.clone(),
                kind: format!("{:?} {host}", m.kind),
                id: m.id,
                layer: (m.kind == sound::Kind::Layer).then(|| m.name.clone()),
            });
            for (k, c) in m.chains.iter().enumerate() {
                walk(c, &[&path[..], &[k]].concat(), out);
            }
        }
    }
    let mut out = vec![];
    walk(&p.modules, &[], &mut out);
    out
}
fn notes(l: &Lane) -> Vec<Spot> {
    fn walk(list: &[notefx::Device], path: &[usize], out: &mut Vec<Spot>) {
        for (i, d) in list.iter().enumerate() {
            let path = [path, &[i]].concat();
            out.push(Spot {
                path: path.clone(),
                kind: format!("{:?}", d.kind),
                id: 0,
                layer: (d.kind == notefx::Kind::Layer).then(|| d.name.clone()),
            });
            walk(d.inside(), &path, out);
        }
    }
    let mut out = vec![];
    if let Some(s) = &l.sequence {
        walk(&s.fx.0, &[], &mut out);
    }
    // They are read in the order that identities are given in.
    for (spot, id) in out.iter_mut().zip(note_ids(l)) {
        spot.id = id;
    }
    out
}
fn title(name: &str, at: usize) -> String {
    match name {
        "" => told!("Layer {at}", at = at + 1),
        name => name.into(),
    }
}
/// The devices at the same place in the layers beside the nearest one around.
/// None if it is in no layer of this tree.
fn beside(all: &[Spot], id: u16) -> Option<Vec<(String, Option<&Spot>)>> {
    let mine = all.iter().find(|s| s.id == id)?;
    let around = all
        .iter()
        .filter(|s| s.layer.is_some() && mine.path.starts_with(&s.path));
    let (at, holder) = around.max_by_key(|s| s.path.len())?.path.split_last()?;
    let rest = &mine.path[holder.len() + 1..];
    let others = all.iter().filter_map(|s| {
        let name = s.layer.as_ref()?;
        let (i, up) = s.path.split_last()?;
        (up == holder && i != at).then(|| (*i, title(name, *i)))
    });
    let twin = |i: usize| {
        let there = [holder, &[i], rest].concat();
        all.iter().find(|s| s.path == there && s.kind == mine.kind)
    };
    Some(others.map(|(i, name)| (name, twin(i))).collect())
}
/// The device at the same place in another tree.
fn same(from: &[Spot], to: &[Spot], id: u16) -> Option<u16> {
    let mine = from.iter().find(|s| s.id == id)?;
    let there = to.iter().find(|s| s.path == mine.path)?;
    (there.kind == mine.kind).then_some(there.id)
}
/// Which node of another patch is at the place of this one.
fn node(from: &modular::Patch, to: &modular::Patch, id: u16) -> Option<u16> {
    let at = from.index_of(id)?;
    let n = to.nodes.get(at)?;
    (n.kind == from.nodes[at].kind).then_some(n.id)
}
/// The same control in the chain of another cell.
fn across(a: &Lane, b: &Lane, param: &Param) -> Option<Param> {
    Some(match param {
        Param::Insert { device: 0, .. } => param.clone(),
        Param::Insert {
            device: id,
            fx,
            knob,
        } => {
            let at = device(a, *id)?;
            b.chain.get(at).filter(|d| d.fx == *fx)?;
            Param::Insert {
                device: device_ids(b)[at],
                fx: *fx,
                knob: *knob,
            }
        }
        Param::Module {
            module,
            kind,
            param,
        } => Param::Module {
            module: same(&sounds(&a.sound), &sounds(&b.sound), *module)?,
            kind: *kind,
            param: *param,
        },
        Param::Hosted { module, id } => Param::Hosted {
            module: same(&sounds(&a.sound), &sounds(&b.sound), *module)?,
            id: *id,
        },
        Param::Notes {
            effect,
            kind,
            param,
        } => Param::Notes {
            effect: same(&notes(a), &notes(b), *effect)?,
            kind: *kind,
            param: *param,
        },
        Param::NoteNode {
            effect,
            node: id,
            kind,
            param,
        } => {
            let there = same(&notes(a), &notes(b), *effect)?;
            Param::NoteNode {
                effect: there,
                node: node(program(a, *effect)?, program(b, there)?, *id)?,
                kind: *kind,
                param: *param,
            }
        }
        Param::Node {
            node: id,
            kind,
            param,
        } => Param::Node {
            node: node(&a.modular, &b.modular, *id)?,
            kind: *kind,
            param: *param,
        },
        Param::Zone { zone: id, place } => zone_param(b, zone(a, *id)?, *place)?,
        Param::Player { at, id } => {
            let of = |l: &Lane| Some(l.players.get(*at as usize)?.plugin.id().to_string());
            (of(a)? == of(b)?).then_some(Param::Player { at: *at, id: *id })?
        }
        Param::Modulator {
            modulator,
            kind,
            param,
        } => {
            let at = a.modulation.index(*modulator)?;
            let there = b.modulation.list.get(at).filter(|m| m.kind == *kind)?;
            Param::Modulator {
                modulator: there.id,
                kind: *kind,
                param: *param,
            }
        }
        Param::Route { modulator, route } => {
            let at = a.modulation.index(*modulator)?;
            let (m, n) = (&a.modulation.list[at], b.modulation.list.get(at)?);
            let k = m.routes.iter().position(|r| r.id == *route)?;
            let (here, there) = (&m.routes[k], n.routes.get(k)?);
            let alike = m.kind == n.kind && here.output == there.output;
            let aimed = across(a, b, &here.to)?;
            (alike && aimed == there.to).then_some(Param::Route {
                modulator: n.id,
                route: there.id,
            })?
        }
        Param::Rig(_) => {
            let kind = |l: &Lane| l.rig.as_ref().map(|r| r.kind);
            (kind(a) == kind(b)).then(|| param.clone())?
        }
        // Neither has a control to copy.
        Param::Gain | Param::Pan | Param::Voice(_) => return None,
        Param::Edge { .. } | Param::Within { .. } => return None,
        param if param.project() => return None,
        param => param.clone(),
    })
}
fn program(l: &Lane, id: u16) -> Option<&modular::Patch> {
    Some(effects(l)[effect_at(l, id)?].patch.as_ref()?.patch())
}
/// The control in every other layer of the container nearest around it. None
/// if it is in no layer.
pub fn twins(s: &Session, owner: Owner, param: &Param) -> Option<Vec<Twin>> {
    let exists = |p: Option<Param>| p.filter(|p| info(s, owner, p).is_some());
    let named = |all: Vec<(String, Option<Param>)>| {
        let all = all.into_iter();
        let one = |(layer, param)| Twin {
            layer,
            param: exists(param),
        };
        Some(all.map(one).collect())
    };
    let near = |tree: &[Spot], id: u16, make: &dyn Fn(u16) -> Option<Param>| {
        let all = beside(tree, id)?.into_iter();
        Some(
            all.map(|(name, s)| (name, s.and_then(|s| make(s.id))))
                .collect(),
        )
    };
    let in_sound = |p: &sound::Patch, own: &Param| match *own {
        Param::Module {
            module,
            kind,
            param,
        } => near(&sounds(p), module, &|module| {
            Some(Param::Module {
                module,
                kind,
                param,
            })
        }),
        Param::Hosted { module, id } => near(&sounds(p), module, &|module| {
            Some(Param::Hosted { module, id })
        }),
        _ => None,
    };
    if let Owner::Bus(id) = owner.host() {
        return named(in_sound(&s.routing.bus(id)?.effects, param)?);
    }
    let Owner::Track(i) = owner.host() else {
        return None;
    };
    let top = &s.tracks.get(i).filter(|_| !param.project())?.lane;
    let (way, own) = param.split();
    let l = top.within(way.path())?;
    let found = in_sound(&l.sound, own).or_else(|| match *own {
        Param::Notes {
            effect,
            kind,
            param,
        } => near(&notes(l), effect, &|effect| {
            Some(Param::Notes {
                effect,
                kind,
                param,
            })
        }),
        Param::NoteNode {
            effect,
            node: id,
            kind,
            param,
        } => near(&notes(l), effect, &|there| {
            Some(Param::NoteNode {
                effect: there,
                node: node(program(l, effect)?, program(l, there)?, id)?,
                kind,
                param,
            })
        }),
        _ => None,
    });
    if let Some(all) = found {
        let all = all.into_iter();
        return named(all.map(|(n, p)| (n, p.map(|p| p.under(way)))).collect());
    }
    let cells = |r: &Rig, but: u16, f: &dyn Fn(&crate::session::rig::Cell) -> Option<Param>| {
        let all = r.cells.iter().enumerate().filter(|(_, c)| c.id != but);
        all.map(|(i, c)| (title(&c.lane.name, i), f(c))).collect()
    };
    if let Param::Edge { cell, edge } = *own {
        let make =
            |c: &crate::session::rig::Cell| Some(Param::Edge { cell: c.id, edge }.under(way));
        return named(cells(l.rig.as_deref()?, cell, &make));
    }
    let (out, mine) = way.out()?;
    let make = |c: &crate::session::rig::Cell| Some(across(l, &c.lane, own)?.under(out.then(c.id)));
    named(cells(top.within(out.path())?.rig.as_deref()?, mine, &make))
}
/// Give one control the exact setting that another one of its kind has.
/// Returns whether that changed it.
pub fn copy(s: &mut Session, owner: Owner, from: &Param, to: &Param) -> bool {
    let before = read(s, owner, to);
    settle(s, owner, from);
    settle(s, owner, to);
    match owner.host() {
        Owner::Slot(..) => return false,
        Owner::Track(i) | Owner::Clip(i, _) => {
            let Some(t) = s.tracks.get_mut(i) else {
                return false;
            };
            let mut old = t.lane.clone();
            if let (Some(a), Some(b)) = (lane_slot(&mut t.lane, to), lane_slot(&mut old, from)) {
                a.copy(b);
            }
        }
        Owner::Bus(id) => {
            let Some(at) = s.routing.index(id) else {
                return false;
            };
            let b = &mut s.routing.buses[at];
            let mut old = b.clone();
            if let (Some(a), Some(b)) = (bus_slot(b, to), bus_slot(&mut old, from)) {
                a.copy(b);
            }
        }
    }
    before != read(s, owner, to)
}
