// SPDX-License-Identifier: GPL-3.0-or-later
//! Who uses which channel of the device, across a whole project.
//!
//! Sounds may share a channel: they are heard together, and an input can be
//! heard by many. A voltage needs its output for itself. Where it does not have
//! it, the choice is refused with what stands in its way, and in a project that
//! comes with such a choice the voltage is silent.
use super::{
    bay,
    ports::Jack,
    volts::{self, meet},
    *,
};
use automation::Owner;
use session::{rig::Way, takes::Input};
use sound::{Kind, Unit};

/// What has a channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    /// The mix or the cue, on speakers or headphones.
    Monitor,
    Track(usize),
    Bus(u16),
    /// A setting of a device in a chain.
    Device {
        owner: Owner,
        way: Way,
        module: u16,
        param: usize,
    },
    /// A modulator that reads a voltage.
    Modulator {
        owner: Owner,
        way: Way,
        id: u16,
    },
    /// A module of a patch.
    Node {
        owner: Owner,
        way: Way,
        id: u16,
    },
    /// Devices of a chain that have the input as their key.
    Key {
        owner: Owner,
        way: Way,
        jack: Jack,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub jack: Jack,
    pub who: Who,
    /// In words, for a list.
    pub name: String,
    pub volts: bool,
}
/// What a device is called in a list, with the track or bus it is on.
pub fn called(s: &Session, owner: Owner, m: &sound::Module) -> String {
    let title = m.title();
    match bay::name(s, owner) {
        Some(name) => format!("{name}, {title}"),
        None => title,
    }
}
/// Settings of a kind that are connectors: position, and whether it is an input.
pub fn sockets(kind: Kind) -> impl Iterator<Item = (usize, bool)> {
    let all = kind.specs().iter().enumerate();
    let all = all.filter(|(_, s)| s.unit == Unit::Jack);
    all.map(|(i, s)| (i, s.name == "Return"))
}
fn devices(s: &Session, input: bool, all: &mut Vec<Claim>) {
    bay::each(s, &mut |owner, way, m| {
        for (param, back) in sockets(m.kind) {
            let jack = Jack::of_code(m.params[param]);
            all.extend(jack.filter(|_| back == input).map(|jack| Claim {
                jack,
                who: Who::Device {
                    owner,
                    way,
                    module: m.id,
                    param,
                },
                name: called(s, owner, m),
                volts: volts::sends(m.kind) && !back,
            }));
        }
    });
    for spot in bay::spots(s).into_iter().filter(|_| input) {
        let key = spot.seat == bay::Seat::Key;
        let Some(jack) = spot.from else { continue };
        let who = match spot.seat {
            bay::Seat::Device | bay::Seat::Node => continue,
            bay::Seat::Key => Who::Key {
                owner: spot.owner,
                way: spot.way,
                jack,
            },
            bay::Seat::Modulator => Who::Modulator {
                owner: spot.owner,
                way: spot.way,
                id: spot.module,
            },
        };
        let name = bay::name(s, spot.owner).unwrap_or_default();
        all.push(Claim {
            jack,
            who,
            name: match key {
                true => told!("{name}, key input", name),
                false => told!("{name}, voltage in", name),
            },
            volts: !key,
        });
    }
    bay::nodes(s, &mut |owner, way, n, jack| {
        if n.kind.hears_gear() != input {
            return;
        }
        let name = bay::name(s, owner).unwrap_or_default();
        all.push(Claim {
            jack,
            who: Who::Node {
                owner,
                way,
                id: n.id,
            },
            name: format!("{name}, {}", n.title().text()),
            volts: !matches!(n.kind, modular::Kind::GearIn | modular::Kind::GearOut),
        });
    });
}
/// Only what has gear behind it.
pub fn gear(s: &Session, input: bool) -> Vec<Claim> {
    let mut all = vec![];
    devices(s, input, &mut all);
    all
}
/// Everything that plays to an output, in the order in which it has the right
/// to one.
pub fn outputs(s: &Session, section: &Section, channels: usize) -> Vec<Claim> {
    let mut all = vec![];
    let mut heard = |jack, name: &str| {
        all.push(Claim {
            jack,
            who: Who::Monitor,
            name: name.into(),
            volts: false,
        })
    };
    let main = match channels {
        0 => section.main.jack,
        n => section.master(n),
    };
    heard(main, Place::Main.name());
    for place in [Place::Second, Place::Phones] {
        let m = section.at(place);
        if m.on {
            heard(m.jack, place.name());
        }
    }
    if let Some(jack) = section.cue {
        heard(jack, "The cue");
    }
    let port = |o| match o {
        routing::Output::Port(jack) => Some(jack),
        _ => None,
    };
    for (i, t) in s.tracks.iter().enumerate().filter(|t| !t.1.lane.rest.track) {
        all.extend(port(t.lane.routing.output).map(|jack| Claim {
            jack,
            who: Who::Track(i),
            name: t.lane.name.clone(),
            volts: false,
        }));
    }
    for b in s.routing.buses.iter().filter(|b| !b.off) {
        all.extend(port(b.output).map(|jack| Claim {
            jack,
            who: Who::Bus(b.id),
            name: b.name.clone(),
            volts: false,
        }));
    }
    devices(s, false, &mut all);
    all
}
/// Everything that listens to an input.
pub fn inputs(s: &Session) -> Vec<Claim> {
    let mut all = vec![];
    for (i, t) in s.tracks.iter().enumerate().filter(|t| !t.1.lane.rest.track) {
        let jack = match t.lane.record.input {
            Input::Mono(n) => Jack::Mono(n),
            Input::Pair(n) => Jack::Pair(n),
            _ => continue,
        };
        // The first pair is only what a new track starts with.
        if t.lane.records(session::mixed::Kind::Audio) && t.lane.record.input != Input::default() {
            all.push(Claim {
                jack,
                who: Who::Track(i),
                name: t.lane.name.clone(),
                volts: false,
            });
        }
    }
    devices(s, true, &mut all);
    all
}
/// What keeps a claim from working: anything heard on the channel of a voltage,
/// or a voltage that has it already.
pub fn clash(all: &[Claim], i: usize) -> Option<&Claim> {
    let own = all.get(i).filter(|c| c.volts)?;
    let mut others = all.iter().enumerate().filter(|(n, _)| *n != i);
    others
        .find(|(n, c)| meet(c.jack, own.jack) && (!c.volts || *n < i))
        .map(|(_, c)| c)
}
/// Why `who` cannot have an output, for a voltage or for a sound.
pub fn refusal(all: &[Claim], who: Who, jack: Jack, volts: bool) -> Option<String> {
    let mut others = all.iter().filter(|c| c.who != who && meet(c.jack, jack));
    let found = others.find(|c| volts || c.volts)?;
    let (channel, name) = (jack.label(), &found.name);
    Some(match (volts, found.volts) {
        (true, false) => {
            told!("Output {channel} is heard: {name}. A voltage needs one for itself", channel, name)
        }
        (true, true) => told!("Output {channel} has a voltage already: {name}", channel, name),
        _ => told!("Output {channel} carries a voltage: {name}. Sound cannot go there", channel, name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sound::Module;
    use Jack::{Mono, Pair};

    fn clock(id: u16, to: Jack) -> Module {
        let mut m = Module::new(Kind::VoltClock);
        m.id = id;
        m.params[volts::place(Kind::VoltClock, 0).unwrap()] = Jack::code(Some(to));
        m
    }
    fn song(all: Vec<Module>) -> Session {
        let mut t = session::sequence_track(
            "Gear".into(),
            session::Sequence::new(120, 1),
            session::Voice::Sine,
            0,
            &[],
        )
        .unwrap();
        t.lane.sound = sound::Patch {
            enabled: true,
            modules: all,
            ..Default::default()
        };
        Session {
            tracks: vec![t],
            ..Session::default()
        }
    }

    #[test]
    fn an_output_claimed_twice_is_a_conflict_for_the_voltage() {
        let mut s = song(vec![
            clock(1, Mono(4)),
            clock(2, Mono(4)),
            clock(3, Mono(1)),
        ]);
        let section = Section::default();
        let all = outputs(&s, &section, 8);
        let clashes = |all: &[Claim]| -> Vec<Option<String>> {
            (0..all.len())
                .map(|i| clash(all, i).map(|c| c.name.clone()))
                .collect()
        };
        assert_eq!(all.len(), 4);
        let gear = Some("Gear, CV clock".to_string());
        assert_eq!(
            clashes(&all),
            [None, None, gear.clone(), Some("Main speakers".into())]
        );
        let who = |n: usize| all[n].who;
        let no = refusal(&all, who(2), Mono(1), true).unwrap();
        assert!(no.contains("Output 2 is heard: Main speakers"), "{no}");
        assert!(refusal(&all, who(2), Mono(4), true)
            .unwrap()
            .contains("already"));
        assert_eq!(refusal(&all, who(2), Mono(5), true), None);
        assert_eq!(refusal(&all, who(1), Mono(6), true), None);
        // Nor can a track go where a voltage is.
        let no = refusal(&all, Who::Track(0), Pair(4), false).unwrap();
        assert!(no.contains("carries a voltage"), "{no}");
        assert_eq!(refusal(&all, Who::Track(0), Pair(6), false), None);
        s.tracks[0].lane.routing.output = routing::Output::Port(Pair(4));
        let all = outputs(&s, &section, 8);
        assert_eq!(clash(&all, 2).map(|c| c.name.as_str()), Some("Gear"));
        // What is switched off claims nothing.
        s.tracks[0].lane.routing.output = routing::Output::Master;
        s.tracks[0].lane.sound.modules[0].on = false;
        let all = outputs(&s, &section, 8);
        assert_eq!(clash(&all, 1), None);
    }
}
