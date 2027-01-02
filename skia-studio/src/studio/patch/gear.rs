// SPDX-License-Identifier: GPL-3.0-or-later
//! Connectors of the audio device for the modules of a patch, and the
//! calibrations that a pitch may leave with.
use super::*;
use crate::audio::io::claims::Who;

impl Studio {
    fn gear_node(&self, id: u16) -> Result<&Node> {
        self.patch_now()?.node(id).context("This module is gone")
    }
    /// What a module can be connected to. A connector that it cannot have says
    /// why at its side.
    pub(super) fn connectors(&mut self, id: u16) -> Vec<Row> {
        let mut rows = vec![Row {
            label: say("Not connected").into(),
            side: String::new(),
            pick: Pick::Nothing,
        }];
        let Some(kind) = self.gear_node(id).ok().map(|n| n.kind) else {
            return rows;
        };
        let input = kind.hears_gear();
        self.ask_channels(input);
        let volts = kind.sends_volts();
        let sound = matches!(kind, Kind::GearIn | Kind::GearOut);
        let mut all: Vec<Jack> = vec![];
        if sound {
            all.extend(self.port_choice(input));
        }
        let single = self.port_singles(input).into_iter();
        all.extend(single.filter(|j| !all.contains(j)).collect::<Vec<_>>());
        for jack in all {
            let no = match input {
                true => None,
                false => self.refused(self.gear_who(id), jack, volts),
            };
            rows.push(Row {
                label: self.jack_name(input, jack),
                side: match (no, sound || !self.port_dc(input, jack)) {
                    (Some(_), _) => say("In use").into(),
                    (None, false) => say("DC-coupled").into(),
                    _ => String::new(),
                },
                pick: Pick::Port(jack),
            });
        }
        rows
    }
    fn gear_who(&self, id: u16) -> Who {
        Who::Node {
            owner: Owner::Track(self.now.track),
            way: self.way(),
            id,
        }
    }
    /// The track's own patch with this module in the middle of things.
    pub(in crate::studio) fn patch_module(&mut self, id: u16) -> Result<()> {
        self.action(Action::Tab(PAGE))?;
        self.patch_show(Home::Track);
        self.patch.focus = Some(id);
        self.patch.chosen = vec![id];
        if let Ok(p) = self.patch_now().cloned() {
            self.patch.reveal(&p, id);
        }
        Ok(())
    }
    pub(super) fn patch_connect(&mut self, id: u16, jack: Option<Jack>) -> Result<()> {
        ensure!(
            self.patch_home() == Home::Track,
            "Only the track's own patch reaches the audio device"
        );
        let kind = self.gear_node(id)?.kind;
        let input = kind.hears_gear();
        if let Some(jack) = jack.filter(|_| !input) {
            let no = self.refused(self.gear_who(id), jack, kind.sends_volts());
            ensure!(no.is_none(), no.unwrap_or_default());
        }
        let mut next = self.patch_now()?.clone();
        put(&mut next, id, 0, Jack::code(jack));
        if next == *self.patch_now()? {
            return Ok(());
        }
        self.patch_do(edit("Connected to the audio device", next))?;
        let Some(jack) = jack else { return Ok(()) };
        let name = self.jack_name(input, jack);
        self.status = match (input, kind) {
            (_, Kind::GearOut) => said!("Plays to {name}, beside the mix • Ctrl+Z to undo", name),
            (_, Kind::GearIn) => {
                said!("Hears {name}, a sixth of a second later • Ctrl+Z to undo", name)
            }
            _ if self.port_dc(input, jack) => {
                let word = if input { "Reads" } else { "A voltage to" };
                said!("{word} {name}, which is DC-coupled • Ctrl+Z to undo", word, name)
            }
            (true, _) => {
                said!("Reads {name}. A voltage needs an input that is DC-coupled", name)
            }
            _ => said!("A voltage to {name}. It needs an output that is DC-coupled", name),
        };
        Ok(())
    }
    /// Calibrations that this computer knows by name.
    pub(super) fn calibrations(&self) -> Vec<Row> {
        let mut rows = vec![Row {
            label: say("No calibration").into(),
            side: say("The voltage as it should be").into(),
            pick: Pick::Nothing,
        }];
        let all = self.tunings().iter().enumerate();
        rows.extend(all.map(|(i, t)| Row {
            label: t.name.clone(),
            side: told!("{points} steps", points = t.points.len()),
            pick: Pick::Table(i),
        }));
        rows
    }
    pub(super) fn patch_tune(&mut self, id: u16, pick: Pick) -> Result<()> {
        let tuning = match pick {
            Pick::Table(i) => {
                let all = self.tunings();
                Some(all.get(i).context("The list changed")?.clone())
            }
            _ => None,
        };
        let mut next = self.patch_now()?.clone();
        let n = next.node_mut(id).context("This module is gone")?;
        if n.tuning == tuning {
            return Ok(());
        }
        n.tuning = tuning;
        self.patch_do(edit("Calibration chosen", next))
    }
}

#[cfg(test)]
#[path = "gear_tests.rs"]
mod tests;
