// SPDX-License-Identifier: GPL-3.0-or-later
//! What devices listen to, on their way to another project. In a project a
//! track or bus has a number. That says nothing in another one, so whatever
//! leaves a project takes the names along, and looks for them where it arrives.
//! A source that is not there is left out, and the program says so.
use crate::lang::own;
use super::*;
use crate::audio::{
    io::{Jack, Side},
    modular, modulation,
    plugins::Tap,
    routing::{self, Bus, Key},
    sound,
};

/// The names of everything that some devices listen to, by the numbers that
/// they use for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Names {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<(u16, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<(u16, String)>,
    /// What the user calls inputs. A device that listens to one has its place
    /// in this list in place of a channel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
}
/// Their numbers in the project that they came to.
#[derive(Clone, Debug, Default)]
pub struct Found {
    tracks: Vec<(u16, u16)>,
    buses: Vec<(u16, u16)>,
}
fn of<T: Clone>(all: &[(u16, T)], id: u16) -> Option<T> {
    all.iter().find(|x| x.0 == id).map(|x| x.1.clone())
}
impl Found {
    pub fn track(&self, id: u16) -> Option<u16> {
        of(&self.tracks, id)
    }
    pub fn key(&self, key: Key) -> Option<Key> {
        match key {
            Key::Track(id) => self.track(id).map(Key::Track),
            Key::Bus(id) => of(&self.buses, id).map(Key::Bus),
            Key::None => None,
            key => Some(key),
        }
    }
}
impl Names {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    fn knows(&self, key: Key) -> bool {
        match key {
            Key::Track(id) => of(&self.tracks, id).is_some(),
            Key::Bus(id) => of(&self.buses, id).is_some(),
            Key::Input(jack) => matches!(jack, Jack::Mono(n) if usize::from(n) < self.inputs.len()),
            Key::None | Key::Own => true,
        }
    }
    /// Those of the tracks and buses that something in a project listens to.
    pub fn of(s: &Session, what: &mut dyn Listens) -> Self {
        let mut out = Self::default();
        what.keys_mut(&mut |key| {
            match key {
                Key::Track(id) if of(&out.tracks, id).is_none() => {
                    let mut all = s.tracks.iter().map(|t| &t.lane);
                    let own = all.find(|l| id != 0 && l.routing.id == id);
                    out.tracks.extend(own.map(|l| (id, l.name.clone())));
                }
                Key::Bus(id) if of(&out.buses, id).is_none() => {
                    let own = s.routing.bus(id);
                    out.buses.extend(own.map(|b| (id, b.name.clone())));
                }
                _ => {}
            }
            Some(key)
        });
        out
    }
    /// Take the names that the user gave to inputs, in place of their channels.
    /// One without a name says nothing on another machine.
    pub fn name_inputs(&mut self, what: &mut dyn Listens, inputs: &Side) {
        let all = &mut self.inputs;
        all.clear();
        what.keys_mut(&mut |key| {
            let Key::Input(jack) = key else {
                return Some(key);
            };
            let name = inputs.named(jack).filter(|n| !n.is_empty())?;
            let at = all.iter().position(|n| *n == name).unwrap_or(all.len());
            if at == all.len() {
                all.push(name);
            }
            let at = u8::try_from(at).ok()?;
            Some(Key::Input(Jack::Mono(at)))
        });
    }
    /// The inputs with those names here. Returns the names that nothing has.
    pub fn find_inputs(&mut self, what: &mut dyn Listens, inputs: &Side) -> Vec<String> {
        let names = std::mem::take(&mut self.inputs);
        let mut lost = vec![];
        what.keys_mut(&mut |key| {
            let Key::Input(jack) = key else {
                return Some(key);
            };
            let Jack::Mono(at) = jack else { return None };
            let name = names.get(usize::from(at))?;
            let found = super::preset::ports::node_jack(inputs, name, f32::MAX);
            if found.is_none() && !lost.contains(name) {
                lost.push(name.clone());
            }
            found.map(Key::Input)
        });
        lost
    }
    /// Nothing stays that has no name.
    pub fn uproot(&self, what: &mut dyn Listens) {
        what.keys_mut(&mut |key| Some(key).filter(|key| self.knows(*key)));
    }
    /// The channels with those names in a project. The one with the number that
    /// it had goes first, in case several are called the same. A track gets a
    /// number if it has none.
    pub fn find(&self, s: &mut Session, lost: &mut Vec<String>) -> Result<Found> {
        let mut out = Found::default();
        let mut miss = |name: &str| {
            let text = told!("the source {name}", name = own(name));
            if !lost.contains(&text) {
                lost.push(text);
            }
        };
        for (id, name) in &self.tracks {
            let same = |t: &&Track| t.lane.name.eq_ignore_ascii_case(name);
            let own = s.tracks.iter().filter(same);
            let own = own.clone().any(|t| t.lane.routing.id == *id);
            let at = s.tracks.iter().position(|t| {
                t.lane.name.eq_ignore_ascii_case(name) && (!own || t.lane.routing.id == *id)
            });
            match at {
                Some(at) => {
                    if let Key::Track(new) = routing::track_key(s, at)? {
                        out.tracks.push((*id, new));
                    }
                }
                None => miss(name),
            }
        }
        for (id, name) in &self.buses {
            let all = || s.routing.buses.iter();
            let mut same = all().filter(|b| b.name.eq_ignore_ascii_case(name));
            let own = same.clone().find(|b| b.id == *id);
            match own.or_else(|| same.next()) {
                Some(b) => out.buses.push((*id, b.id)),
                None => miss(name),
            }
        }
        Ok(out)
    }
}

/// Something with devices in it that listen to others.
pub trait Listens {
    /// Go through every source, and change it. None takes it away.
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>);
}
fn tap(t: &mut Option<Tap>, f: &mut dyn FnMut(Key) -> Option<Key>) {
    if let Some(own) = t {
        match f(own.key) {
            Some(key) => own.key = key,
            None => *t = None,
        }
    }
}
/// A number of a track, as older parts have it. Zero is none.
fn number(id: u16, f: &mut dyn FnMut(Key) -> Option<Key>) -> u16 {
    match f(Key::Track(id)) {
        Some(Key::Track(new)) => new,
        _ => 0,
    }
}
impl Listens for sound::Patch {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        hosted::taps_mut(self, &mut |t| tap(t, f));
    }
}
impl Listens for modular::Patch {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        for n in &mut self.nodes {
            let own = n.tap.is_some();
            tap(&mut n.tap, f);
            if own && n.tap.is_none() {
                // Without one it would go by another module.
                n.tap = Some(Tap::NOTHING);
            }
        }
        let f = std::cell::RefCell::new(f);
        self.relisten(|id| number(id, &mut *f.borrow_mut()));
    }
}
impl Listens for modulation::Modulators {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        for m in &mut self.list {
            tap(&mut m.tap, f);
            if m.key != 0 {
                m.key = number(m.key, f);
            }
        }
    }
}
impl Listens for notefx::Chain {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        let f = std::cell::RefCell::new(f);
        self.relisten(|id| match id {
            0 => 0,
            id => number(id, &mut *f.borrow_mut()),
        });
    }
}
impl Listens for crate::audio::plugins::Plugin {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        self.taps_mut(&mut |t| tap(t, f));
    }
}
/// With all of its chains, and with the key of its channel.
impl Listens for Lane {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        let key = &mut self.routing.dynamics.key;
        if *key != Key::None {
            *key = f(*key).unwrap_or(Key::None);
        }
        self.lanes_mut(&mut |l| {
            l.players.iter_mut().for_each(|p| p.plugin.keys_mut(f));
            l.plugin.iter_mut().for_each(|p| p.keys_mut(f));
            l.sound.keys_mut(f);
            l.modular.keys_mut(f);
            l.modulation.keys_mut(f);
            if let Some(q) = &mut l.sequence {
                q.fx.keys_mut(f);
            }
        });
    }
}
impl Listens for Bus {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        let key = &mut self.dynamics.key;
        if *key != Key::None {
            *key = f(*key).unwrap_or(Key::None);
        }
        self.effects.keys_mut(f);
        self.modulation.keys_mut(f);
    }
}
/// Everything in a project, always in the same order.
impl Listens for Session {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        self.tracks.iter_mut().for_each(|t| t.lane.keys_mut(f));
        let r = &mut self.routing;
        r.buses.iter_mut().for_each(|b| b.keys_mut(f));
        r.master.modulation.keys_mut(f);
    }
}
impl Listens for preset::Rack {
    fn keys_mut(&mut self, f: &mut dyn FnMut(Key) -> Option<Key>) {
        self.notes.keys_mut(f);
        self.players.iter_mut().for_each(|p| p.plugin.keys_mut(f));
        if let Some((p, _)) = &mut self.plugin {
            p.keys_mut(f);
        }
        self.sound.keys_mut(f);
        self.modular.keys_mut(f);
        self.modulation.keys_mut(f);
        let cells = self.rig.iter_mut().flat_map(|r| &mut r.0.cells);
        cells.for_each(|c| c.lane.keys_mut(f));
    }
}
impl Session {
    /// Take sources of devices on this channel away that would lead back into
    /// it. Returns the names of those sources.
    pub fn unring(&mut self, owner: crate::audio::automation::Owner) -> Vec<String> {
        use crate::audio::automation::Owner;
        let owner = owner.host();
        let tracks = self.tracks.len();
        let node = match owner {
            Owner::Slot(..) => None,
            Owner::Track(i) | Owner::Clip(i, _) => Some(i).filter(|i| *i < tracks),
            Owner::Bus(id) => self.routing.index(id).map(|i| tracks + i),
        };
        let Some(node) = node else { return vec![] };
        // Only what is ahead of a device has to wait for its source.
        let sounds = |s: &mut Session, f: &mut dyn FnMut(&mut Option<Tap>)| match owner {
            Owner::Slot(..) => {}
            Owner::Bus(id) => {
                let b = s.routing.buses.iter_mut().find(|b| b.id == id);
                b.into_iter().for_each(|b| hosted::taps_mut(&mut b.effects, f));
            }
            Owner::Track(i) | Owner::Clip(i, _) => {
                let l = &mut s.tracks[i].lane;
                l.lanes_mut(&mut |l| hosted::taps_mut(&mut l.sound, f));
            }
        };
        let mut all = vec![];
        sounds(self, &mut |t| all.push(*t));
        let other = |t: &&Tap| matches!(t.key, Key::Track(_) | Key::Bus(_));
        let taps: Vec<Tap> = all.iter().flatten().filter(other).copied().collect();
        if taps.is_empty() {
            return vec![];
        }
        // Who hears this channel is asked while it hears nobody. That is a
        // copy, since a plug-in forgets an input that has no source.
        let mut deaf = self.clone();
        sounds(&mut deaf, &mut |t| *t = None);
        let closing = routing::ring::closing(&deaf, node);
        let place = |s: &Session, t: &Tap| match s.source_owner(*t)? {
            Owner::Slot(..) => None,
            Owner::Track(i) | Owner::Clip(i, _) => Some(i),
            Owner::Bus(id) => s.routing.index(id).map(|i| tracks + i),
        };
        let mut bad: Vec<Key> = vec![];
        let mut names = vec![];
        for t in taps {
            let Some(at) = place(self, &t) else { continue };
            if (at == node || closing.get(at) == Some(&true)) && !bad.contains(&t.key) {
                bad.push(t.key);
                names.push(match at.checked_sub(tracks) {
                    Some(b) => self.routing.buses[b].name.clone(),
                    None => self.tracks[at].lane.name.clone(),
                });
            }
        }
        if bad.is_empty() {
            return vec![];
        }
        sounds(self, &mut |t| {
            *t = t.filter(|t| !bad.contains(&t.key));
        });
        names
    }
}

#[cfg(test)]
#[path = "heard/tests.rs"]
pub(super) mod tests;
