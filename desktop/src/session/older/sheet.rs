// SPDX-License-Identifier: GPL-3.0-or-later
//! The sheet that every sound had for itself: two LFOs, a follower, a random
//! series and four macros, with routes to the settings of its devices.
//! Modulators of the same kinds move the same settings by the same amounts, on
//! gentle routes, which is how the sheet did it.
use super::*;
use crate::audio::{
    automation,
    modulation::{self, eased, Home, Kind, Modulator, Modulators, Route, MAX_MODULATORS},
    sound::{self, Clock, Patch, Shape, Source},
};
use rig::Way;

const SOURCES: [Source; 8] = [
    Source::Lfo1,
    Source::Lfo2,
    Source::Follower,
    Source::Random,
    Source::Macro1,
    Source::Macro2,
    Source::Macro3,
    Source::Macro4,
];

/// One of the parts of a sheet. The macros have a number.
fn macro_of(source: Source) -> Option<usize> {
    SOURCES[4..].iter().position(|s| *s == source)
}
/// Whether a part has been set in any way.
fn is_set(p: &Patch, source: Source) -> bool {
    match source {
        Source::Lfo1 => p.lfos[0] != sound::Lfo::default(),
        Source::Lfo2 => p.lfos[1] != sound::Lfo::default(),
        Source::Follower => p.follower != sound::Follower::default(),
        Source::Random => p.random != sound::Random::default(),
        _ => macro_of(source).is_some_and(|n| p.macros[n] != 0.),
    }
}
fn has_sheet(p: &Patch) -> bool {
    !p.routes.is_empty() || SOURCES.into_iter().any(|s| is_set(p, s))
}

/// Every chain of a track, with the way to it.
fn ways(l: &Lane) -> Vec<Way> {
    fn walk(l: &Lane, way: Way, out: &mut Vec<Way>) {
        out.push(way);
        for c in l.rig.iter().flat_map(|r| &r.cells) {
            walk(&c.lane, way.then(c.id), out);
        }
    }
    let mut out = vec![];
    walk(l, Way::default(), &mut out);
    out
}
fn sound_of(s: &Session, owner: Owner, way: Way) -> Option<&Patch> {
    match owner {
        Owner::Bus(id) => Some(&s.routing.bus(id)?.effects),
        Owner::Track(i) => Some(&s.tracks.get(i)?.lane.within(way.path())?.sound),
        _ => None,
    }
}
fn is_macro(p: &Param) -> bool {
    matches!(p.split().1, Param::Macro(_))
}

/// Every address that something of a track or bus is named by.
fn addresses(s: &Session, owner: Owner) -> Vec<&Param> {
    let mut out: Vec<&Param> = vec![];
    let id = match owner {
        Owner::Track(i) => {
            let Some(l) = s.tracks.get(i).map(|t| &t.lane) else {
                return out;
            };
            let slots = l.slots.iter().flatten().flatten();
            let clips = l.clips.iter().chain(slots).flat_map(|c| &c.curves);
            let swept = launcher::sweeps::curves(&l.sweeps);
            out.extend(l.curves.iter().chain(clips).chain(swept).map(|c| &c.param));
            out.extend(l.strands.params().chain(l.strands.slots()));
            out.extend(l.carried());
            let routes = l.lanes().into_iter().flat_map(|l| &l.modulation.list);
            out.extend(routes.flat_map(|m| &m.routes).map(|r| &r.to));
            l.routing.id
        }
        Owner::Bus(id) => {
            let Some(b) = s.routing.bus(id) else { return out };
            let swept = launcher::sweeps::curves(&b.sweeps);
            out.extend(b.curves.iter().chain(swept).map(|c| &c.param));
            out.extend(b.modulation.list.iter().flat_map(|m| &m.routes).map(|r| &r.to));
            for (_, own) in s.strands.buses.iter().filter(|x| x.0 == id) {
                out.extend(own.params().chain(own.slots()));
            }
            id
        }
        _ => return out,
    };
    out.extend(s.mappings.iter().filter_map(|m| match (&m.to, owner) {
        (Goal::Track(t, p), Owner::Track(_)) if *t == id && id != 0 => Some(p),
        (Goal::Bus(b, p), Owner::Bus(_)) if *b == id => Some(p),
        _ => None,
    }));
    out
}

fn sheets(s: &Session, owner: Owner) -> Vec<Way> {
    let all = match owner {
        Owner::Track(i) => s.tracks.get(i).map_or(vec![], |t| ways(&t.lane)),
        _ => vec![Way::default()],
    };
    let named = addresses(s, owner);
    let named = |way: Way| named.iter().any(|p| is_macro(p) && p.split().0 == way);
    let has = |way: &Way| sound_of(s, owner, *way).is_some_and(has_sheet) || named(*way);
    all.into_iter().filter(has).collect()
}
pub(in crate::session) fn uses(s: &Session, owner: Owner) -> bool {
    !sheets(s, owner).is_empty()
}
/// The same for one chain. Asked for every picture, so it looks at no more.
pub(super) fn at(s: &Session, owner: Owner, way: Way) -> bool {
    sound_of(s, owner, way).is_some_and(has_sheet)
}
/// Everything about the sheets of a track or bus, with the modulators beside
/// them: whoever changes those has to see what else moves the sound.
pub(super) fn print(s: &Session, owner: Owner) -> impl PartialEq + '_ {
    let own = |way: Way| {
        let p = sound_of(s, owner, way)?;
        let beside = modulation::all_in(s, owner, way).map(|all| &all.list);
        Some((way, &p.routes, p.macros, p.lfos, p.follower, p.random, beside))
    };
    let curves = |list: Vec<&'_ Curve>| {
        let mine = list.into_iter().filter(|c| is_macro(&c.param));
        mine.map(|c| (c.param.clone(), c.points.clone())).collect::<Vec<_>>()
    };
    let curves = match owner {
        Owner::Track(i) => {
            let l = &s.tracks[i].lane;
            let slots = l.slots.iter().flatten().flatten();
            let clips = l.clips.iter().chain(slots).flat_map(|c| &c.curves);
            curves(l.curves.iter().chain(clips).chain(launcher::sweeps::curves(&l.sweeps)).collect())
        }
        Owner::Bus(id) => s.routing.bus(id).map_or(vec![], |b| {
            curves(b.curves.iter().chain(launcher::sweeps::curves(&b.sweeps)).collect())
        }),
        _ => vec![],
    };
    (sheets(s, owner).into_iter().filter_map(own).collect::<Vec<_>>(), curves)
}

/// The modulator that does what a part of the sheet did, still without routes.
fn part(p: &Patch, source: Source) -> Modulator {
    let kind = match source {
        Source::Lfo1 | Source::Lfo2 => Kind::Lfo,
        Source::Follower => Kind::Follower,
        Source::Random => Kind::Random,
        _ => Kind::Macro,
    };
    let mut m = Modulator::new(kind, Home::Track);
    let specs = kind.specs();
    let mut set = |name: &str, v: f32| {
        if let Some(k) = specs.iter().position(|x| x.name == name) {
            m.params[k] = v;
        }
    };
    let time = |set: &mut dyn FnMut(&str, f32), clock: Clock| match clock {
        Clock::Hz(v) => {
            set("Clock", 0.);
            set("Rate", v);
        }
        Clock::Beats(v) => {
            set("Clock", 1.);
            match super::sine::length(v) {
                Some(at) => set("Length", at),
                None => set("Own length", v),
            }
        }
    };
    match source {
        Source::Lfo1 | Source::Lfo2 => {
            let l = &p.lfos[usize::from(source == Source::Lfo2)];
            time(&mut set, l.clock);
            set("Phase", l.phase);
            let shape = match l.shape {
                Shape::Sine => 0.,
                Shape::Triangle => 1.,
                Shape::Saw => 2.,
                Shape::Square => 4.,
            };
            set("Shape", shape);
        }
        Source::Follower => {
            set("Listen to", 1.);
            set("Attack", p.follower.attack_ms);
            set("Release", p.follower.release_ms);
            set("Gain", p.follower.gain_db);
            m.listen_to(Some(crate::audio::plugins::Tap::OWN));
        }
        Source::Random => {
            time(&mut set, p.random.clock);
            set("Smooth", p.random.smooth);
            // Counted from one, as nothing stands for numbers of its own.
            set(specs[eased::FIXED].name, p.random.seed as f32 + 1.);
        }
        _ => set("Value", p.macros[macro_of(source).unwrap_or(0)]),
    }
    m.name = name(source);
    m
}
/// What a project calls it, which is found again by that in every language.
/// Where it is shown, `Modulators::title` translates it.
fn name(source: Source) -> String {
    let at = SOURCES.iter().position(|s| *s == source).unwrap_or(0);
    eased::NAMES[at].into()
}
/// The parts that are in use, in the order in which their routes come.
fn parts(p: &Patch, named: [bool; 4]) -> Vec<Source> {
    let used = |s: &Source| {
        let routed = p.routes.iter().any(|r| r.source == *s);
        routed || is_set(p, *s) || macro_of(*s).is_some_and(|n| named[n])
    };
    let mut out: Vec<Source> = SOURCES.into_iter().filter(used).collect();
    let first = |s: &Source| p.routes.iter().position(|r| r.source == *s);
    out.sort_by_key(|s| first(s).unwrap_or(usize::MAX));
    out
}
fn refusal(p: &Patch, all: &Modulators, parts: &[Source]) -> Option<&'static str> {
    if all.list.len() + parts.len() > MAX_MODULATORS {
        return Some("the track has as many modulators as fit");
    }
    let series = p.random.seed as f32 + 1. > eased::MOST_SERIES;
    (series && parts.contains(&Source::Random)).then_some("its random series has a number that is too high")
}
/// Turn the sheet of a sound into modulators and leave none behind. Returns
/// which of them stands for each macro.
fn turn(p: &mut Patch, all: &mut Modulators, named: [bool; 4]) -> Result<[Option<u16>; 4], &'static str> {
    let parts = parts(p, named);
    if let Some(why) = refusal(p, all, &parts) {
        return Err(why);
    }
    let mut ids = [None; 4];
    for source in parts {
        let mut m = part(p, source);
        for (k, r) in p.routes.iter().filter(|r| r.source == source).enumerate() {
            let at = p.index_of(r.module).and_then(|i| p.module(i));
            m.routes.push(Route {
                id: k as u16 + 1,
                to: Param::Module {
                    module: r.module,
                    kind: at.map_or(sound::Kind::Gain, |m| m.kind),
                    param: r.param,
                },
                amount: r.depth,
                on: true,
                output: 0,
                label: String::new(),
                around: false,
                down: false,
                eased: true,
            });
        }
        let id = all.add(m).map_err(|_| "the track has as many modulators as fit")?;
        if let Some(n) = macro_of(source) {
            ids[n] = Some(id);
        }
    }
    let bare = Patch::default();
    p.routes.clear();
    (p.macros, p.lfos, p.follower, p.random) = (bare.macros, bare.lfos, bare.follower, bare.random);
    Ok(ids)
}
fn value(id: u16) -> Param {
    Param::Modulator {
        modulator: id,
        kind: Kind::Macro,
        param: 0,
    }
}
/// The address of a macro in what is on its chain, given another name there.
fn renamed(p: &Param, way: Way, ids: &[Option<u16>; 4]) -> Param {
    fn new(p: &Param, way: Way, ids: &[Option<u16>; 4]) -> Param {
        match p.past(way).as_deref() {
            Some(Param::Macro(n)) => {
                let id = ids.get(*n as usize).copied().flatten();
                id.map_or_else(|| p.clone(), |id| value(id).under(way))
            }
            _ => p.clone(),
        }
    }
    p.through(|p: &Param| Some(new(p, way, ids))).unwrap_or_else(|| p.clone())
}
fn book(b: &mut control::Book, turn: &dyn Fn(&Param) -> Param) {
    let slots = b.0.iter_mut().flat_map(|p| p.slots.iter_mut().flatten());
    slots.for_each(|slot| slot.param = turn(&slot.param));
}

pub(super) fn renew(s: &mut Session, owner: Owner, out: &mut Report) {
    for way in sheets(s, owner) {
        let title = match owner {
            Owner::Track(i) => {
                let l = &s.tracks[i].lane;
                l.within(way.path()).map_or(String::new(), |own| match way.path() {
                    [] => l.name.clone(),
                    _ => told!("{name} in {track}", name = own.name, track = l.name),
                })
            }
            Owner::Bus(id) => s.routing.bus(id).map_or(String::new(), |b| b.name.clone()),
            _ => continue,
        };
        let what = told!("Modulation of the sound of {title}", title);
        let mut named = [false; 4];
        for p in addresses(s, owner) {
            if let (at, Param::Macro(n)) = p.split() {
                if let Some(x) = named.get_mut(*n as usize).filter(|_| at == way) {
                    *x = true;
                }
            }
        }
        let done = match owner {
            Owner::Track(i) => s.tracks[i].lane.within_mut(way.path()).map(|l| turn(&mut l.sound, &mut l.modulation, named)),
            Owner::Bus(id) => s.routing.index(id).map(|at| {
                let b = &mut s.routing.buses[at];
                turn(&mut b.effects, &mut b.modulation, named)
            }),
            _ => None,
        };
        match done {
            None => {}
            Some(Err(why)) => out.keep(what, why),
            Some(Ok(ids)) => {
                rename(s, owner, way, &ids);
                title_routes(s, owner, way);
                out.done.push(match owner {
                    Owner::Bus(_) => told!("{what}: modulators of the bus", what),
                    _ => told!("{what}: modulators of the track", what),
                });
            }
        }
    }
}
/// Routes remember what they lead to, for when it is gone.
fn title_routes(s: &mut Session, owner: Owner, way: Way) {
    let Some(all) = modulation::all_in(s, owner, way) else {
        return;
    };
    let bare = |m: &Modulator| m.routes.iter().any(|r| r.label.is_empty());
    let bare: Vec<_> = all.list.iter().filter(|m| bare(m)).cloned().collect();
    for mut m in bare {
        for r in m.routes.iter_mut().filter(|r| r.label.is_empty()) {
            let whole = r.to.clone().under(way);
            r.label = automation::info(s, owner, &whole).map_or(String::new(), |i| i.label());
        }
        let all = modulation::all_mut_in(s, owner, way);
        if let Some(own) = all.and_then(|all| all.get_mut(m.id)) {
            own.routes = m.routes;
        }
    }
}
/// Everything that named a macro names the modulator now.
fn rename(s: &mut Session, owner: Owner, way: Way, ids: &[Option<u16>; 4]) {
    let turn = |p: &Param| Some(renamed(p, way, ids));
    let id = match owner {
        Owner::Track(i) => {
            let path = way.path().to_vec();
            for deep in 0..=path.len() {
                // Chains on the way there call it by the rest of the way.
                let rest = Way::new(&path[deep..]);
                let turn = |p: &Param| renamed(p, rest, ids);
                if let Some(l) = s.tracks[i].lane.within_mut(&path[..deep]) {
                    l.curve_lists().flatten().filter(|c| is_macro(&c.param)).for_each(|c| c.label.clear());
                    l.readdress(&|p| Some(turn(p)));
                    book(&mut l.sound.remotes, &turn);
                    book(&mut l.modulation.remotes, &turn);
                }
            }
            s.tracks[i].lane.routing.id
        }
        Owner::Bus(id) => {
            let turn = |p: &Param| renamed(p, way, ids);
            if let Some(at) = s.routing.index(id) {
                let b = &mut s.routing.buses[at];
                let sweeps = launcher::sweeps::lists(&mut b.sweeps);
                for c in sweeps.chain([&mut b.curves]).flatten().filter(|c| is_macro(&c.param)) {
                    c.param = turn(&c.param);
                    c.label.clear();
                }
                b.modulation.list.iter_mut().flat_map(|m| &mut m.routes).for_each(|r| r.to = turn(&r.to));
                book(&mut b.effects.remotes, &turn);
                book(&mut b.modulation.remotes, &turn);
            }
            for (_, own) in s.strands.buses.iter_mut().filter(|x| x.0 == id) {
                own.rename(|p| {
                    *p = turn(p);
                    true
                });
            }
            id
        }
        _ => return,
    };
    for map in &mut s.mappings {
        let to = match (&mut map.to, owner) {
            (Goal::Track(t, p), Owner::Track(_)) if *t == id && id != 0 => p,
            (Goal::Bus(b, p), Owner::Bus(_)) if *b == id => p,
            _ => continue,
        };
        if is_macro(to) {
            *to = renamed(to, way, ids);
            map.label.clear();
        }
    }
    s.repage(owner, &turn);
}

/// The value of the macro that stands in for one of a sheet.
pub(super) fn successor(s: &Session, owner: Owner, param: &Param) -> Option<Param> {
    let (way, Param::Macro(n)) = param.split() else {
        return None;
    };
    let all = match owner {
        Owner::Track(i) => &s.tracks.get(i)?.lane.within(way.path())?.modulation,
        Owner::Bus(id) => &s.routing.bus(id)?.modulation,
        _ => return None,
    };
    if sheets(s, owner).contains(&way) {
        return None;
    }
    let title = *eased::NAMES.get(4 + *n as usize)?;
    let m = all.list.iter().find(|m| m.kind == Kind::Macro && m.home == Home::Track && m.name == title)?;
    Some(value(m.id).under(way))
}

/// The addresses of macros that a modulator stands in for.
pub(super) fn macros(s: &Session, owner: Owner) -> Vec<Param> {
    let ways = match owner {
        Owner::Track(i) => s.tracks.get(i).map_or(vec![], |t| ways(&t.lane)),
        _ => vec![Way::default()],
    };
    let all = ways.into_iter().flat_map(|w| (0..4).map(move |n| Param::Macro(n).under(w)));
    all.filter(|p| successor(s, owner, p).is_some()).collect()
}

/// The same for devices on their way to a track. Pages and routes that come
/// with them follow.
pub(in crate::session) fn settle(p: &mut Patch, all: &mut Modulators) -> [Option<u16>; 4] {
    if !has_sheet(p) {
        return [None; 4];
    }
    let mut named = [false; 4];
    {
        let slots = |b: &control::Book| {
            let slots = b.0.iter().flat_map(|p| p.slots.iter().flatten());
            slots.map(|s| s.param.clone()).collect::<Vec<_>>()
        };
        let routes = all.list.iter().flat_map(|m| &m.routes).map(|r| r.to.clone());
        for to in slots(&p.remotes).into_iter().chain(slots(&all.remotes)).chain(routes) {
            if let Param::Macro(n @ 0..=3) = to {
                named[n as usize] = true;
            }
        }
    }
    let Ok(ids) = turn(p, all, named) else {
        return [None; 4];
    };
    let new = |to: &Param| renamed(to, Way::default(), &ids);
    book(&mut p.remotes, &new);
    book(&mut all.remotes, &new);
    all.list.iter_mut().flat_map(|m| &mut m.routes).for_each(|r| r.to = new(&r.to));
    ids
}
/// Turn what has just come to a track or bus that had no sheet before.
pub(in crate::session) fn arrived(s: &mut Session, owner: Owner) {
    renew(s, owner, &mut Report::default());
}

#[allow(dead_code)] // Presets are taken in by the default editor.
/// A sound from a preset or a file with what its sheet turns into. None if it
/// has no sheet, or one that has to stay.
pub fn split(p: &Patch) -> Option<(Patch, Modulators)> {
    if !has_sheet(p) {
        return None;
    }
    let (mut sound, mut all) = (p.clone(), Modulators::default());
    turn(&mut sound, &mut all, [false; 4]).ok()?;
    Some((sound, all))
}
