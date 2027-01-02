// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the key of dynamics, as the program shows them: what the page of a
//! device says about them, and the way from the strip of a channel to the ones
//! that its key goes through. See `audio/sound/keyed.rs`.
use super::{commands, Studio, Tab};
use crate::{
    audio::{
        automation::Owner,
        routing::Key,
        sound::{Kind, Module, Patch},
    },
    session::Rate,
};
use anyhow::{Context, Result};

pub const NO_KEY: &str = "Choose a key under Sidechain first";

/// For the page of a device that goes by a key. `own` tells that the patch is
/// the one of the channel itself, and not of a layer.
pub fn note(p: &Patch, m: &Module, rate: Rate, own: bool) -> Option<(String, bool)> {
    if m.kind == Kind::ChannelKey && m.on && p.enabled {
        let first = p.strip_key().filter(|_| own).and_then(|i| p.module(i));
        if first.is_none_or(|f| f.id != m.id) {
            return Some(("Does nothing here: the first one in the chain of a channel counts".into(), true));
        }
    }
    let (ms, lined) = m.key_late(rate)?;
    if ms < 0.05 {
        return None;
    }
    let text = match lined {
        true => format!("The sound waits {ms:.1} ms for its key"),
        false => format!("Its key is {ms:.1} ms late, as the devices in it need that"),
    };
    Some((text, false))
}
impl Studio {
    /// The channel that is meant: the one of the page of buses, the bus whose
    /// devices are shown, or the selected track.
    fn keyed_channel(&self) -> Option<Owner> {
        let bus = (self.tab == Tab::Tools(5) && self.routes).then(|| self.routing_owner()).flatten();
        let bus = bus.or_else(|| self.sound_bus().map(Owner::Bus));
        let track = self.now.track;
        bus.or_else(|| self.now.session.tracks.get(track).map(|_| Owner::Track(track)))
    }
    fn keyed_sound(&self, owner: Owner) -> Option<(&Patch, Key)> {
        let s = &self.now.session;
        match owner {
            Owner::Track(i) => {
                let l = &s.tracks.get(i)?.lane;
                Some((&l.sound, l.routing.dynamics.key))
            }
            Owner::Bus(id) => {
                let b = s.routing.bus(id)?;
                Some((&b.effects, b.dynamics.key))
            }
            _ => None,
        }
    }
    pub(super) fn key_devices_refusal(&self) -> Option<&'static str> {
        let Some(owner) = self.keyed_channel() else {
            return Some(commands::NO_TRACKS);
        };
        let (p, key) = self.keyed_sound(owner)?;
        let there = p.strip_key().is_some();
        (!there && key == Key::None).then_some(NO_KEY)
    }
    /// Open the device that the key of this channel goes through. One is made at
    /// the end of the chain if there is none.
    pub(super) fn open_key_devices(&mut self) -> Result<()> {
        if let Some(why) = self.key_devices_refusal() {
            anyhow::bail!(why);
        }
        let owner = self.keyed_channel().context(commands::NO_TRACKS)?;
        let at = self.keyed_sound(owner).and_then(|s| s.0.strip_key());
        let at = match at {
            Some(at) => at,
            None => {
                let mut at = 0;
                self.saying = Some("Add Channel key".into());
                let done = self.change(|s, _, _| {
                    let p = match owner {
                        Owner::Bus(id) => {
                            let i = s.routing.index(id).context("This bus is gone")?;
                            &mut s.routing.buses[i].effects
                        }
                        Owner::Track(i) => &mut s.tracks[i].lane.sound,
                        _ => anyhow::bail!(commands::NO_TRACKS),
                    };
                    p.enabled |= p.is_empty();
                    let end = crate::audio::sound::nest::Spot {
                        home: None,
                        at: p.modules.len(),
                    };
                    at = p.put(end, vec![Module::new(Kind::ChannelKey)])?;
                    Ok(())
                });
                self.saying = None;
                done?;
                at
            }
        };
        match owner {
            Owner::Bus(id) => self.open_bus_device(id, at)?,
            _ => self.open_device(at)?,
        }
        self.status = "What is in Key works on the key of this channel alone".into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{control::net::host::allowed, tools::tests::bytes},
        *,
    };
    use crate::audio::{routing, sound::nest::Spot};

    fn go(a: &mut Studio) -> Result<()> {
        a.perform(commands::index("go.key-devices"))
    }
    fn held(p: &Patch) -> usize {
        p.modules.iter().filter(|m| m.kind == Kind::ChannelKey).count()
    }

    /// The command makes a place for devices in the key of a track or bus once,
    /// as one step, and opens it again after that.
    #[test]
    fn the_key_of_a_channel_gets_a_place_for_devices() -> Result<()> {
        let mut a = Studio::new(None)?;
        let key = routing::track_key(&mut a.now.session, 1)?;
        assert_eq!(a.key_devices_refusal(), Some(NO_KEY));
        assert!(go(&mut a).is_err() || a.status == NO_KEY);
        a.now.session.tracks[0].lane.routing.dynamics.key = key;
        let before = bytes(&a.now.session)?;
        go(&mut a)?;
        assert_eq!(a.tab, Tab::Tools(6));
        let p = a.sound_patch().unwrap();
        let at = p.strip_key().unwrap();
        assert_eq!(a.sound.module, at);
        assert_eq!(held(p), 1);
        go(&mut a)?;
        assert_eq!(held(a.sound_patch().unwrap()), 1);
        a.action(super::super::Action::Undo)?;
        assert!(bytes(&a.now.session)? == before);
        // On the page of buses it goes by the one that is shown there.
        let mut s = a.now.session.clone();
        let bus = s.routing.add("Pressed")?;
        s.routing.buses[0].dynamics.key = key;
        a.now.session = s;
        a.open_routing()?;
        a.routing.about(Some(0), 2);
        go(&mut a)?;
        assert_eq!(a.sound_bus(), Some(bus));
        assert_eq!(held(&a.now.session.routing.buses[0].effects), 1);
        assert_eq!(held(&a.now.session.tracks[0].lane.sound), 0);
        // It adds a device and no more, which the network may do as well.
        assert!(allowed("go.key-devices"));
        Ok(())
    }

    /// The page says how late a key is, and where the device does nothing.
    #[test]
    fn a_late_key_is_told() {
        let rate = Rate::FILE;
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        let slow = Module::new(Kind::TruePeak);
        let late = slow.latency_at(rate) as f64 / 48.;
        for kind in [Kind::CompPlus, Kind::ChannelKey] {
            p.modules.clear();
            let at = p.insert(None, Module::new(kind)).unwrap();
            assert_eq!(note(&p, p.module(at).unwrap(), rate, true), None);
            p.modules[0].chains = vec![vec![slow.clone()]];
            let m = p.module(at).unwrap();
            let text = format!("Its key is {late:.1} ms late, as the devices in it need that");
            assert_eq!(note(&p, m, rate, true), Some((text, false)));
            let line_up = kind.specs().iter().position(|s| s.name == "Line up");
            p.modules[0].params[line_up.unwrap()] = 1.;
            let text = format!("The sound waits {late:.1} ms for its key");
            assert_eq!(note(&p, p.module(at).unwrap(), rate, true), Some((text, false)));
        }
        let warned = |p: &Patch, i: usize, own: bool| {
            note(p, p.module(i).unwrap(), rate, own).is_some_and(|n| n.1)
        };
        assert!(!warned(&p, 0, true) && warned(&p, 0, false));
        let end = Spot { home: None, at: 1 };
        let second = p.put(end, vec![Module::new(Kind::ChannelKey)]).unwrap();
        assert!(warned(&p, second, true));
    }
}
