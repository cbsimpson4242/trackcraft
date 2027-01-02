// SPDX-License-Identifier: GPL-3.0-or-later
//! Voltages in the editor: which channel one may have, and why it has none.
//! What the rules are is in `io::claims`, for the engine and the editor alike.
use super::*;
use crate::{
    audio::{
        automation::Owner,
        io::{
            claims::{self, Claim, Who},
            volts, Jack,
        },
        sound::{Module, Unit},
    },
    session::rig::Way,
};

#[path = "volts/tune.rs"]
mod tune;
pub(super) use tune::Tuner;

impl Studio {
    /// Everything that plays to an output of the device, with its rights to it.
    pub(super) fn claimed(&self) -> Vec<Claim> {
        let channels = self.channels(false).unwrap_or(0);
        claims::outputs(&self.now.session, &self.section(), channels)
    }
    /// Why something cannot play to an output.
    pub(super) fn refused(&self, who: Who, jack: Jack, volts: bool) -> Option<String> {
        claims::refusal(&self.claimed(), who, jack, volts)
    }
    /// The next of some connectors that `who` may have, and what stood in the
    /// way of those that were passed over.
    pub(super) fn step_free(
        &self,
        all: &[Option<Jack>],
        now: Option<Jack>,
        d: i32,
        (who, volts): (Who, bool),
    ) -> Result<(Option<Jack>, Option<String>)> {
        let claimed = self.claimed();
        let no = |jack| claims::refusal(&claimed, who, jack, volts);
        if choices::listing() {
            let row = |i: usize| match all[i] {
                None => choices::Row::new("None"),
                Some(jack) => {
                    let row = choices::Row::new(self.jack_name(false, jack));
                    row.refused(no(jack).filter(|_| all[i] != now))
                }
            };
            let at = all.iter().position(|j| *j == now);
            let to = choices::choose(at, all.len(), row, || Ok(at.unwrap_or(0)))?;
            return Ok((all[to], None));
        }
        let count = all.len() as i32;
        let at = all.iter().position(|j| *j == now).unwrap_or(0) as i32;
        let mut why = None;
        for k in 1..count {
            let next = all[(at + k * d.signum()).rem_euclid(count) as usize];
            match next.and_then(no) {
                Some(no) => why = why.or(Some(no)),
                None => return Ok((next, why)),
            }
        }
        Ok((now, why))
    }
    /// The setting of a device on the sound pages that is a connector.
    fn socket(&self, m: &Module, param: usize) -> Who {
        Who::Device {
            owner: self.sound_owner(),
            way: self.sound_way(),
            module: m.id,
            param,
        }
    }
    /// The next output for such a setting. A voltage goes to one channel only.
    pub(super) fn output_step(&mut self, m: &Module, param: usize, d: i32) -> Result<Option<Jack>> {
        self.ask_channels(false);
        let volts = volts::sends(m.kind);
        let mut all = vec![None];
        match volts {
            true => all.extend(self.port_singles(false).into_iter().map(Some)),
            false => all.extend(self.port_choice(false).into_iter().map(Some)),
        }
        let now = Jack::of_code(m.params[param]);
        if now.is_some() && !all.contains(&now) {
            all.push(now);
        }
        let (next, why) = self.step_free(&all, now, d, (self.socket(m, param), volts))?;
        self.wires_note(why);
        Ok(next)
    }
    /// What the user has to know about the connectors of a device, and whether
    /// something is wrong with them.
    pub(super) fn volts_note(&self, owner: Owner, way: Way, m: &Module) -> Option<(String, bool)> {
        if !volts::sends(m.kind) {
            return None;
        }
        if let Some(n) = self.tuner_at((owner, way, m.id)) {
            let text = format!("Calibrating, {n}%. The gear plays a row of tones, twice");
            return Some((text, false));
        }
        let claimed = self.claimed();
        let (mut open, mut marked) = (true, true);
        for (i, c) in claimed.iter().enumerate() {
            let Who::Device {
                owner: o,
                way: w,
                module,
                param,
            } = c.who
            else {
                continue;
            };
            if (o, w, module) != (owner, way, m.id) {
                continue;
            }
            open = false;
            marked &= self.port_dc(false, c.jack);
            let name = m.kind.specs()[param].name;
            if let Some(other) = claims::clash(&claimed, i) {
                let channel = c.jack.label();
                let text = format!("{name}: silent, output {channel} has {}", other.name);
                return Some((text, true));
            }
            if !self.jack_there(false, c.jack) {
                let text = format!("{name}: {}", self.jack_name(false, c.jack));
                return Some((text, true));
            }
        }
        if let Some(t) = m.tuning.as_ref().filter(|t| t.points.is_empty()) {
            let text = format!("The calibration {} is not on this computer", t.name);
            return Some((text, true));
        }
        let text = match (open, marked) {
            (true, _) => "Choose a DC-coupled output, never a loudspeaker",
            (_, true) => {
                "A voltage, to outputs that you marked as DC-coupled. Sent while the song plays"
            }
            _ => "A voltage. It needs DC-coupled outputs, and is only sent while the song plays",
        };
        Some((text.into(), false))
    }
    /// The input that a modulator reads, by the user's name for it.
    pub(super) fn gauge_text(&self, code: f32) -> String {
        match Jack::of_code(code) {
            Some(jack) => self.jack_name(true, jack),
            None => "None".into(),
        }
    }
    /// The next one. A voltage comes from one channel.
    pub(super) fn gauge_step(&mut self, code: f32, d: i32) -> Result<f32> {
        self.ask_channels(true);
        let mut all = vec![None];
        all.extend(self.port_singles(true).into_iter().map(Some));
        // Where it stands on a larger device, or on a port that is hidden.
        let now = Jack::of_code(code);
        if !all.contains(&now) {
            all.push(now);
        }
        let next = Jack::code(self.jack_turned(true, &all, now, d)?);
        let marked = Jack::of_code(next).is_some_and(|jack| self.port_dc(true, jack));
        let note = match marked {
            true => "This input is DC-coupled. It moves things a sixth of a second later",
            false => {
                "A voltage needs an input that is DC-coupled. It moves things a sixth of a second later"
            }
        };
        self.wires_note(Some(note.into()));
        Ok(next)
    }
    /// Whether a setting is a connector of the device that plays, not listens.
    pub(super) fn is_output(m: &Module, param: usize) -> bool {
        let spec = &m.kind.specs()[param];
        spec.unit == Unit::Jack && spec.name != "Return"
    }
}

#[cfg(test)]
#[path = "volts_tests.rs"]
pub(super) mod tests;
