// SPDX-License-Identifier: GPL-3.0-or-later
//! Who in a project listens to whom: the keys of channels, devices with a
//! source of their own, side inputs of plug-ins, modules of patches and
//! modulators, all in one list.
use crate::lang::say;
use super::{
    hosted::{Seat, Spot},
    rig::Way,
    *,
};
use crate::audio::{
    automation::Owner,
    modulation,
    plugins::Tap,
    routing::{self, Key},
    sound,
};

/// Something that can have a source, by its lasting address.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    /// The key of a channel, which every device on it goes by that has none of
    /// its own.
    Channel(Owner),
    /// A device among the effects.
    Device(Owner, Way, u16),
    /// A side input of a plug-in.
    Side(Seat, usize),
    /// A module of the patch of a track or chain.
    Module(usize, Way, u16),
    Modulator(Owner, Way, u16),
}
impl Who {
    pub fn owner(&self) -> Owner {
        match self {
            Self::Channel(o) | Self::Device(o, ..) | Self::Modulator(o, ..) => *o,
            Self::Side(seat, _) => seat.owner,
            Self::Module(track, ..) => Owner::Track(*track),
        }
    }
    /// The chain that it is in.
    pub fn way(&self) -> Way {
        match self {
            Self::Channel(_) => Way::default(),
            Self::Device(_, way, _) | Self::Modulator(_, way, _) | Self::Module(_, way, _) => *way,
            Self::Side(seat, _) => seat.way,
        }
    }
    /// It hears the block before the present one, so that nothing has to wait
    /// for it and no ring can come of it.
    pub fn aside(&self) -> bool {
        match self {
            Self::Channel(_) | Self::Device(..) => false,
            Self::Side(seat, _) => !matches!(seat.spot, Spot::Module(_)),
            Self::Module(..) | Self::Modulator(..) => true,
        }
    }
    /// It can take what comes into its own chain. The others have that anyway,
    /// or are ahead of it.
    pub fn takes_own(&self) -> bool {
        !self.aside() && !matches!(self, Self::Channel(_))
    }
    /// Inputs of the audio device, and tracks ahead of their devices. The key
    /// of a channel is as it was in older projects.
    pub fn takes_all(&self) -> bool {
        !matches!(self, Self::Channel(_))
    }
}
/// One of them with what it hears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub who: Who,
    pub tap: Tap,
    /// By the key of its channel.
    pub shared: bool,
}

fn device(m: &sound::Module) -> bool {
    m.kind == sound::Kind::Receiver || m.kind.takes_key()
}
fn rack(s: &Session, owner: Owner, way: Way) -> Option<&sound::Patch> {
    match owner.host() {
        Owner::Slot(..) => None,
        Owner::Bus(id) => Some(&s.routing.bus(id)?.effects),
        Owner::Track(i) | Owner::Clip(i, _) => Some(&s.tracks.get(i)?.lane.within(way.path())?.sound),
    }
}
fn module(s: &Session, owner: Owner, way: Way, id: u16) -> Option<&sound::Module> {
    let p = rack(s, owner, way)?;
    p.module(p.index_of(id)?)
}

fn module_mut(s: &mut Session, owner: Owner, way: Way, id: u16) -> Option<&mut sound::Module> {
    let p = match owner.host() {
        Owner::Slot(..) => return None,
        Owner::Bus(id) => {
            let at = s.routing.index(id)?;
            &mut s.routing.buses[at].effects
        }
        Owner::Track(i) | Owner::Clip(i, _) => {
            &mut s.tracks.get_mut(i)?.lane.within_mut(way.path())?.sound
        }
    };
    let at = p.index_of(id)?;
    p.module_mut(at)
}

#[allow(dead_code)] // Classic plays with sources but does not choose them.
impl Session {
    pub fn channel_key(&self, owner: Owner) -> Option<Tap> {
        let d = match owner.host() {
            Owner::Slot(..) => return None,
            Owner::Bus(id) => &self.routing.bus(id)?.dynamics,
            Owner::Track(i) | Owner::Clip(i, _) => &self.tracks.get(i)?.lane.routing.dynamics,
        };
        Tap::at(d.key).map(|t| Tap { pre: d.pre, ..t })
    }
    /// The source that something has on its own, whether it listens now or not.
    pub fn ear(&self, who: Who) -> Option<Tap> {
        match who {
            Who::Channel(owner) => self.channel_key(owner),
            Who::Device(owner, way, id) => module(self, owner, way, id)?.tap,
            Who::Side(seat, at) => self.plugin(seat)?.tap(at),
            Who::Module(track, way, id) => {
                let l = self.tracks.get(track)?.lane.within(way.path())?;
                l.modular.hears(l.modular.node(id)?)
            }
            Who::Modulator(owner, way, id) => {
                let m = modulation::all_in(self, owner, way)?.get(id)?;
                m.tap.or(Tap::track(m.key))
            }
        }
    }
    /// Give it another one, or none. A device then listens to it, and goes back
    /// to the key of its channel without one.
    pub fn listen(&mut self, who: Who, tap: Option<Tap>) -> Result<()> {
        const GONE: &str = "This is no longer there";
        if let Some(t) = &tap {
            let own = t.key == Key::Own;
            let far = matches!(t.key, Key::Input(_)) || t.first;
            ensure!(
                t.valid() && (!own || who.takes_own()) && (!far || who.takes_all()),
                "This cannot be heard there"
            );
        }
        match who {
            Who::Channel(owner) => {
                let d = match owner.host() {
                    Owner::Slot(..) => bail!(GONE),
                    Owner::Bus(id) => {
                        let at = self.routing.index(id).context(GONE)?;
                        &mut self.routing.buses[at].dynamics
                    }
                    Owner::Track(i) | Owner::Clip(i, _) => {
                        &mut self.tracks.get_mut(i).context(GONE)?.lane.routing.dynamics
                    }
                };
                d.key = tap.map_or(Key::None, |t| t.key);
                if let Some(t) = tap {
                    d.pre = t.pre;
                }
            }
            Who::Device(owner, way, id) => {
                let m = module_mut(self, owner, way, id).context(GONE)?;
                ensure!(device(m), "This device listens to nothing else");
                m.tap = tap;
                if let Some((at, on)) = m.kind.key_setting() {
                    m.params[at] = on;
                }
            }
            Who::Side(seat, at) => {
                self.plugin_mut(seat).context(GONE)?.listen_to(at, tap);
            }
            Who::Module(track, way, id) => {
                let l = &mut self.tracks.get_mut(track).context(GONE)?.lane;
                let l = l.within_mut(way.path()).context(GONE)?;
                l.modular.listen_to(id, tap);
            }
            Who::Modulator(owner, way, id) => {
                let all = modulation::all_mut_in(self, owner, way).context(GONE)?;
                let m = all.get_mut(id).context(GONE)?;
                ensure!(m.kind.hears_sound(), "This modulator listens to nothing");
                m.listen_to(tap);
                m.params[0] = f32::from(tap.is_some());
            }
        }
        Ok(())
    }
    /// Let a device go by the signal that it works on.
    pub fn unkey(&mut self, who: Who) -> Result<()> {
        const GONE: &str = "This is no longer there";
        let Who::Device(owner, way, id) = who else {
            bail!("Only a device can go by its own signal");
        };
        let m = module_mut(self, owner, way, id).context(GONE)?;
        let (at, on) = m.kind.key_setting().context(GONE)?;
        m.tap = None;
        let plain = m.kind.specs()[at].default;
        m.params[at] = if plain == on { 0. } else { plain };
        Ok(())
    }
    /// Everything that listens to something, channel by channel in the order of
    /// the signal. What is switched off is not among it.
    pub fn listeners(&self) -> Vec<Listener> {
        let mut out = vec![];
        for (i, t) in self.tracks.iter().enumerate() {
            let owner = Owner::Track(i);
            let key = self.channel_key(owner);
            channel(owner, key, &mut out);
            for (way, on, l) in t.lane.walk() {
                if !on {
                    continue;
                }
                let nodes = l.modular.nodes.iter();
                let nodes = nodes.filter(|n| l.modular.enabled && n.on);
                out.extend(nodes.filter_map(|n| {
                    let who = Who::Module(i, way, n.id);
                    let tap = l.modular.hears(n)?;
                    Some(Listener {
                        who,
                        tap,
                        shared: false,
                    })
                }));
                let seats = l.hosted().into_iter();
                let seats = seats.filter(|x| x.1 && !matches!(x.0, Spot::Module(_)));
                for (spot, _, p) in seats {
                    sides(Seat { owner, way, spot }, p, &mut out);
                }
                chain(owner, way, key, &l.sound, &mut out);
                modulators(owner, way, &l.modulation, &mut out);
            }
        }
        for b in &self.routing.buses {
            let owner = Owner::Bus(b.id);
            let key = self.channel_key(owner);
            channel(owner, key, &mut out);
            chain(owner, Way::default(), key, &b.effects, &mut out);
            modulators(owner, Way::default(), &b.modulation, &mut out);
        }
        let master = &self.routing.master.modulation;
        modulators(Owner::PROJECT, Way::default(), master, &mut out);
        out
    }
    /// What somebody calls a listener: its channel, and what it is there.
    pub fn listener_name(&self, who: Who) -> String {
        let on = match who.owner().host() {
            Owner::PROJECT => say("Master").to_string(),
            Owner::Slot(..) => String::new(),
            Owner::Bus(id) => self.routing.bus(id).map_or(String::new(), |b| b.name.clone()),
            Owner::Track(i) | Owner::Clip(i, _) => {
                (self.tracks.get(i)).map_or(String::new(), |t| t.lane.name.clone())
            }
        };
        told!("{on}: {title}", on, title = self.listener_title(who))
    }
    pub fn listener_title(&self, who: Who) -> String {
        let title = match who {
            Who::Channel(_) => Some(say("Key of the channel").to_string()),
            Who::Device(owner, way, id) => module(self, owner, way, id).map(|m| m.title()),
            Who::Side(seat, at) => self
                .plugin(seat)
                .map(|p| format!("{}, {}", p.name(), p.side_name(at))),
            Who::Module(track, way, id) => (self.tracks.get(track))
                .and_then(|t| t.lane.within(way.path()))
                .and_then(|l| Some(told!("Patch: {modular}", modular = l.modular.node(id)?.title()))),
            Who::Modulator(owner, way, id) => {
                modulation::all_in(self, owner, way).map(|m| m.title(id))
            }
        };
        title.unwrap_or_default()
    }
    /// The channel that a source is, if it is one that is there.
    pub fn source_owner(&self, tap: Tap) -> Option<Owner> {
        match tap.key {
            Key::Track(id) if id != 0 => {
                let mut all = self.tracks.iter();
                let at = all.position(|t| t.lane.routing.id == id)?;
                Some(Owner::Track(at))
            }
            Key::Bus(id) => self.routing.bus(id).map(|b| Owner::Bus(b.id)),
            _ => None,
        }
    }
    /// A channel as something to listen to. A track gets its number with that,
    /// which only one that is listened to needs.
    pub fn source_of(&mut self, owner: Owner) -> Result<Tap> {
        let key = match owner.host() {
            Owner::Slot(..) => Key::None,
            Owner::Bus(id) => Key::Bus(id),
            Owner::Track(i) | Owner::Clip(i, _) => routing::track_key(self, i)?,
        };
        Tap::at(key).context("This cannot be listened to")
    }
}
fn channel(owner: Owner, key: Option<Tap>, out: &mut Vec<Listener>) {
    out.extend(key.map(|tap| Listener {
        who: Who::Channel(owner),
        tap,
        shared: false,
    }));
}
fn sides(seat: Seat, p: &crate::audio::plugins::Plugin, out: &mut Vec<Listener>) {
    out.extend(p.ears().map(|(at, tap)| Listener {
        who: Who::Side(seat, at),
        tap,
        shared: false,
    }));
}
fn chain(owner: Owner, way: Way, key: Option<Tap>, p: &sound::Patch, out: &mut Vec<Listener>) {
    if !p.enabled {
        return;
    }
    fn walk(list: &[sound::Module], f: &mut dyn FnMut(&sound::Module)) {
        for m in list.iter().filter(|m| m.on) {
            f(m);
            m.chains.iter().for_each(|c| walk(c, f));
        }
    }
    walk(&p.modules, &mut |m| {
        let shared = m.tap.is_none() && m.asks();
        let tap = if shared { key } else { m.ear() };
        out.extend(tap.map(|tap| Listener {
            who: Who::Device(owner, way, m.id),
            tap,
            shared,
        }));
        if let Some(p) = &m.hosted {
            let spot = Spot::Module(m.id);
            sides(Seat { owner, way, spot }, p, out);
        }
    });
}
fn modulators(owner: Owner, way: Way, all: &modulation::Modulators, out: &mut Vec<Listener>) {
    let on = all.list.iter().filter(|m| m.on);
    out.extend(on.filter_map(|m| {
        Some(Listener {
            who: Who::Modulator(owner, way, m.id),
            tap: m.ear()?,
            shared: false,
        })
    }));
}

#[cfg(test)]
#[path = "listening/tests.rs"]
mod tests;
