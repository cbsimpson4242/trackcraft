// SPDX-License-Identifier: GPL-3.0-or-later
//! Calibration of an oscillator from the page of its device. The table goes
//! into the device, and by its name into the program's own settings, from where
//! any other device can take it.
use super::*;
use crate::audio::{
    io::calibrate::{Calibration, Found, Task},
    sound::{
        volts::{
            synth,
            tuning::{Scale, Tuning},
        },
        Kind,
    },
};

/// The device that a measurement is for.
type Seat = (Owner, Way, u16);
#[derive(Default)]
pub(in crate::studio) struct Tuner {
    job: Option<(Calibration, Seat)>,
}
/// Most tables that the program keeps.
const KEPT: usize = 200;

impl Studio {
    pub(in crate::studio) fn tuner_active(&self) -> bool {
        self.wires.tuner.job.is_some()
    }
    pub(in crate::studio) fn tuner_stop(&mut self) {
        self.wires.tuner.job = None;
    }
    /// How far the measurement for a device is, in percent.
    pub(super) fn tuner_at(&self, seat: Seat) -> Option<u32> {
        let (c, of) = self.wires.tuner.job.as_ref()?;
        (*of == seat).then(|| (c.progress() * 100.) as u32)
    }
    fn tuner_seat(&self) -> Result<(Seat, Module)> {
        let m = self.sound_at().1.filter(|m| m.kind == Kind::VoltSynth);
        let m = m.context("Only a voltage instrument is calibrated")?;
        Ok(((self.sound_owner(), self.sound_way(), m.id), m.clone()))
    }
    /// Begin, or end what has begun.
    pub(in crate::studio) fn tuner_press(&mut self) -> Result<()> {
        if self.wires.tuner.job.take().is_some() {
            self.status = say("Calibration stopped. Nothing was changed").into();
            return Ok(());
        }
        let (seat, m) = self.tuner_seat()?;
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(self.play.is_none(), "Stop playback before calibrating");
        let jack = |name: &str| {
            let at = m.kind.specs().iter().position(|s| s.name == name);
            at.and_then(|at| Jack::of_code(m.params[at]))
        };
        let pitch = jack("Pitch to").context("Choose the output for the pitch first")?;
        let back = jack("Return").context("Choose the input that the gear is heard on first")?;
        self.ask_channels(false);
        self.ask_channels(true);
        let claimed = self.claimed();
        for (i, c) in claimed.iter().enumerate() {
            let own = matches!(c.who, Who::Device { owner, way, module, .. }
                if (owner, way, module) == seat);
            if let Some(other) = claims::clash(&claimed, i).filter(|_| own) {
                let (channel, name) = (c.jack.label(), &other.name);
                bail!("Output {channel} is not free: {name}", channel, name);
            }
        }
        let task = Task {
            pitch,
            gate: jack("Gate to").map(|g| (g, synth::gate(&m.params))),
            back,
            full: synth::full(&m.params),
            // The table makes up for these, so they are measured with it.
            scale: Scale {
                cents: 0.,
                stretch: 1.,
                ..synth::scale(&m.params)
            },
        };
        let job = Calibration::start(&self.rig(), task)?;
        self.wires.tuner.job = Some((job, seat));
        self.status =
            say("Calibrating   •   The gear plays a row of tones, twice. Press again to stop").into();
        Ok(())
    }
    pub(in crate::studio) fn tuner_tick(&mut self) {
        let Some((job, seat)) = &mut self.wires.tuner.job else {
            return;
        };
        let seat = *seat;
        if self.play.is_some() {
            self.tuner_stop();
            self.status = say("Calibration stopped, as the song plays. Nothing was changed").into();
            return;
        }
        let Some(found) = job.poll() else { return };
        self.tuner_stop();
        let done = found.and_then(|f| self.tuner_done(seat, f));
        if let Err(e) = done {
            self.status = said!("Not calibrated: {e:#}", e);
        }
    }
    fn tuner_done(&mut self, (owner, way, id): Seat, found: Found) -> Result<()> {
        let s = &self.now.session;
        let place = audio::io::bay::name(s, owner).unwrap_or_default();
        let mut now = None;
        audio::io::bay::each(s, &mut |o, w, m| {
            if (o, w, m.id) == (owner, way, id) {
                now = m.tuning.as_ref().map(|t| t.name.clone());
            }
        });
        let name = now.filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| self.tuning_name(&place));
        let tuning = Tuning {
            name,
            points: found.points,
        };
        ensure!(tuning.valid(), "The gear does not rise with the voltage");
        self.tuning_keep(&tuning);
        let name = tuning.name.clone();
        self.arrange_mark("Calibration", move |s| {
            let m = wires::module_mut(s, (owner, way), id).context("This device is gone")?;
            m.tuning = Some(tuning);
            Ok(())
        })?;
        self.rebuild()?;
        self.status = said!(
            "{name}: in tune within {after:.1} cents, {before:.0} without   •   Ctrl+Z to undo",
            name,
            after = found.after,
            before = found.before
        );
        Ok(())
    }
    /// All tables that have a name.
    pub(in crate::studio) fn tunings(&self) -> &[Tuning] {
        &self.wires.book.tunings
    }
    /// A name that no table has yet.
    fn tuning_name(&self, place: &str) -> String {
        let all = &self.wires.book.tunings;
        let short: String = place.chars().take(Tuning::LONGEST - 4).collect();
        let names = (1..).map(|n| match n {
            1 => short.clone(),
            n => told!("{short} {n}", short, n),
        });
        let mut free = names.filter(|n| !n.is_empty() && all.iter().all(|t| t.name != *n));
        free.next().unwrap_or_default()
    }
    /// Remember a table by its name, in place of an older one.
    fn tuning_keep(&mut self, t: &Tuning) {
        let all = &mut self.wires.book.tunings;
        all.retain(|x| x.name != t.name);
        all.truncate(KEPT - 1);
        all.push(t.clone());
        all.sort_by(|a, b| a.name.cmp(&b.name));
    }
    /// Another table for the device on the page, or none.
    pub(in crate::studio) fn tuning_step(&mut self, m: &mut Module, d: i32) {
        let mut all: Vec<Option<Tuning>> = vec![None];
        all.extend(self.wires.book.tunings.iter().cloned().map(Some));
        if !all.contains(&m.tuning) {
            all.push(m.tuning.clone());
        }
        let at = all.iter().position(|t| *t == m.tuning).unwrap_or(0) as i32;
        m.tuning = all.swap_remove((at + d.signum()).rem_euclid(all.len() as i32) as usize);
    }
    pub(in crate::studio) fn tuning_ask(&mut self) -> Result<()> {
        let ((owner, way, id), m) = self.tuner_seat()?;
        let t = m
            .tuning
            .context("Calibrate the gear first, or choose a table")?;
        let what = entry::What::Tuning((owner, way), id);
        self.enter(
            what,
            "Name of the calibration",
            t.name,
            "Other devices find it by its name",
        );
        Ok(())
    }
    pub(in crate::studio) fn tuning_named(
        &mut self,
        (owner, way): (Owner, Way),
        id: u16,
        text: &str,
    ) -> Result<()> {
        let name: String = text.trim().chars().take(Tuning::LONGEST).collect();
        ensure!(!name.is_empty(), "A calibration needs a name");
        let mut now = None;
        self.arrange_mark("Name of a calibration", |s| {
            let m = wires::module_mut(s, (owner, way), id).context("This device is gone")?;
            let t = m
                .tuning
                .as_mut()
                .context("This device has no calibration")?;
            t.name = name.clone();
            now = Some(t.clone());
            Ok(())
        })?;
        if let Some(t) = now.filter(|t| !t.points.is_empty()) {
            self.tuning_keep(&t);
        }
        self.rebuild()?;
        self.status = said!("This calibration is {name}", name);
        Ok(())
    }
}

#[cfg(test)]
#[path = "tune_tests.rs"]
mod tests;
