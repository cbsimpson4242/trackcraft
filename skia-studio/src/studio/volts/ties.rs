// SPDX-License-Identifier: GPL-3.0-or-later
//! What else the page about connectors in use names: what plug-ins hear and
//! give besides the signal of their chain, and the MIDI ports that the clock of
//! the program is sent to or comes from. None of it is a connector of the audio
//! device, so nothing here can clash.
use super::*;
use anyhow::bail;
use crate::session::hosted::{Seat, Spot};

pub(super) const PLUGINS: &str = "Plug-ins";
pub(super) const PORTS: &str = "Ports of the clock";

/// Where a row leads.
enum To {
    /// The side input of a plug-in.
    Side(Seat),
    /// The track that a further output is heard on.
    Track(usize),
    /// A MIDI port, by its lasting name.
    Port(String),
}
pub(super) struct Tie {
    pub name: String,
    pub value: String,
    to: To,
}

impl Studio {
    /// Side inputs and further outputs of plug-ins that are in use.
    pub(super) fn plug_ties(&self) -> Vec<Tie> {
        let s = &self.now.session;
        let called = |owner, p: &audio::plugins::Plugin| {
            let own = bay::name(s, owner).unwrap_or_default();
            format!("{own}, {}", p.name())
        };
        let mut all = vec![];
        for (seat, on, p) in s.seats() {
            let Some(tap) = p.key.filter(|_| on && p.has().side) else {
                continue;
            };
            let when = match (tap.first, tap.pre) {
                (true, _) => "before its devices",
                (_, true) => "before its fader",
                _ => "after its fader",
            };
            all.push(Tie {
                name: format!("{}: side input", called(seat.owner, p)),
                value: format!("Hears {} {when}", self.key_name(tap.key)),
                to: To::Side(seat),
            });
        }
        for (i, t) in s.tracks.iter().enumerate().filter(|t| !t.1.lane.rest.track) {
            let Some((from, out)) = s.feeder(i) else {
                continue;
            };
            let Some(p) = s.tracks[from].lane.instrument() else {
                continue;
            };
            let name = match p.has().outs.get(out as usize).map(|o| o.name.trim()) {
                Some(name) if !name.is_empty() => name.to_string(),
                _ => format!("output {}", out + 2),
            };
            all.push(Tie {
                name: format!("{}: {name}", called(auto::Owner::Track(from), p)),
                value: format!("Heard on {}", t.lane.name),
                to: To::Track(i),
            });
        }
        all
    }
    /// The MIDI ports of the program's own clock.
    pub(super) fn port_ties(&self) -> Vec<Tie> {
        let ports = &self.control.ports;
        let mut all = vec![];
        for (id, name, ..) in ports.all() {
            let Some(roles) = ports.setups.get(&id).map(|s| s.roles) else {
                continue;
            };
            let way = self.sync.prefs.ports.get(&id).copied().unwrap_or_default();
            for (on, way, does) in [
                (roles.clock_in, way.from, "Followed"),
                (roles.clock_out, way.to, "Sent"),
            ] {
                if !on {
                    continue;
                }
                let words = [
                    (way.clock, "clock"),
                    (way.transport, "start and stop"),
                    (way.code, "time code"),
                ];
                let words: Vec<_> = words.iter().filter(|w| w.0).map(|w| w.1).collect();
                let words = match words.is_empty() {
                    true => "nothing chosen".into(),
                    false => words.join(", "),
                };
                all.push(Tie {
                    name: name.clone(),
                    value: format!("{does}: {words}"),
                    to: To::Port(id.clone()),
                });
            }
        }
        all
    }
    /// Go to what a row is about, or take the side input away.
    pub(super) fn tie_tool(&mut self, tie: Option<Tie>, d: i32) -> Result<()> {
        let Some(tie) = tie else {
            self.status = "Nothing in the project uses one".into();
            return Ok(());
        };
        match (&tie.to, d < 0) {
            (To::Side(seat), true) => {
                let seat = *seat;
                self.arrange_mark("Side input given up", |s| {
                    s.plugin_mut(seat).context("This plug-in is gone")?.key = None;
                    Ok(())
                })?;
                self.rebuild()?;
                self.status = format!("{} hears nothing now", tie.name);
                return Ok(());
            }
            (To::Track(_), true) => {
                bail!("This track is there for the output. Delete it to give the output up")
            }
            (To::Port(_), true) => bail!("The Sync page has the choices for this port. Click to go there"),
            (To::Side(seat), _) => match seat.spot {
                Spot::Module(id) => self.device_show(seat.owner, seat.way, id)?,
                _ => self.route_show(Route::Gear(Who::Modulator {
                    owner: seat.owner,
                    way: seat.way,
                    id: 0,
                }))?,
            },
            (To::Track(i), _) => self.show_track(*i)?,
            (To::Port(id), _) => self.sync_show_port(id)?,
        }
        self.status = format!("{}   •   {}", tie.name, tie.value);
        Ok(())
    }
}

#[cfg(test)]
#[path = "ties_tests.rs"]
mod tests;
