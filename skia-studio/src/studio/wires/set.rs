// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the audio page about several devices that are used as one: which
//! they are, what each of them gives, who has the clock, and how they run.
use super::*;
use audio::io::joint::{self, Part, Told};

const LIST: &str = "Devices of the set";
const ONE: &str = "Chosen device";
const RUNS: &str = "How it runs";
/// Millionths of a second in one step of the delay that is added.
const STEP: i64 = 100;
/// The name of whatever the system plays on by itself.
const DEFAULT: &str = "default";

fn millis(ms: f64) -> String {
    told!("{ms:.1} ms", ms)
}
fn title(device: &str) -> lang::Name<'_> {
    match device {
        DEFAULT => lang::Name::Word("Default"),
        name => lang::Name::Own(name),
    }
}

impl Studio {
    /// Several devices are used as one.
    pub(in crate::studio) fn set_used(&self) -> bool {
        self.panel.io.system == Kind::Joint
    }
    /// What the device is called where there is room for one name.
    pub(in crate::studio) fn device_title(&self, input: bool) -> lang::Name<'_> {
        let io = &self.panel.io;
        let name = if input { &io.input } else { &io.output };
        match io.system {
            Kind::Joint => lang::Name::Word("Several devices"),
            _ => lang::Name::or(name.as_deref().unwrap_or_default(), "Default"),
        }
    }
    fn set_at(&self) -> usize {
        let last = self.panel.io.parts.len().saturating_sub(1);
        self.wires.card.min(last)
    }
    /// How a device of the set is doing, while the set is in use.
    fn set_told(&self, device: &str) -> Option<&Told> {
        let all = self.wires.report.parts.iter();
        let mut all = all.filter(|_| self.set_used());
        all.find(|t| t.device == device)
    }
    fn set_state(&self, p: &Part) -> String {
        let runs = match self.set_told(&p.device) {
            None => "",
            Some(Told { lost: Some(_), .. }) => "Not there",
            Some(t) if t.leads => "Gives the clock",
            Some(t) if t.out.or(t.inn).is_some() => "Follows",
            Some(_) => "Closed",
        };
        let way = match (p.outs, p.ins) {
            (o, 0) => told!("{o} out", o),
            (0, i) => told!("{i} in", i),
            (o, i) => told!("{o} out, {i} in", o, i),
        };
        match runs {
            "" => way,
            runs => told!("{runs} • {way}", runs, way),
        }
    }
    /// Why a control is not on the page, for the command palette.
    pub(in crate::studio) fn set_missing(&self, group: &str, label: &str) -> Option<&'static str> {
        let empty = self.panel.io.parts.is_empty() && [ONE, RUNS].contains(&group);
        let alone = label == "Use for its device" && !self.set_used();
        empty
            .then_some("The set has no devices yet. Add one first")
            .or(alone.then_some("Only a set of devices has this. Use one first"))
    }
    pub(super) fn set_rows(&self, all: &mut Vec<Tool>) {
        let (io, at) = (&self.panel.io, self.set_at());
        let g = "The set";
        let used = self.set_used();
        all.push(tool(g, "Use it", on(used), used));
        let count = told!("{parts} of {what}", parts = io.parts.len(), what = joint::MOST);
        all.push(tool(g, "Add a device", count, false));
        if io.parts.is_empty() {
            all.push(tool(LIST, "None", "–", false));
        }
        for (i, p) in io.parts.iter().enumerate() {
            let state = self.set_state(p);
            all.push(tool(LIST, title(&p.device), state, i == at));
        }
        let Some(p) = io.parts.get(at) else { return };
        let g = ONE;
        all.push(tool(g, "Which one", title(&p.device), false));
        all.push(tool(g, "Gives the clock", on(p.clock), p.clock));
        all.push(tool(g, "Its outputs", p.outs, false));
        all.push(tool(g, "Its inputs", p.ins, false));
        let extra = millis(p.extra as f64 * 1e-3);
        all.push(tool(g, "Added delay", extra, p.extra != 0));
        all.push(tool(g, "Take it out", "Remove", false));
        let g = RUNS;
        let told = self.set_told(&p.device);
        let state = match told {
            None => "Not in use",
            Some(Told { lost: Some(_), .. }) => "Not there",
            Some(t) if t.leads => "Gives the clock",
            Some(_) => "Follows",
        };
        let lost = told.is_some_and(|t| t.lost.is_some());
        all.push(tool(g, "Its state", state, lost));
        let none = || "–".to_string();
        let (out, inn) = (told.and_then(|t| t.out), told.and_then(|t| t.inn));
        let late = |w: Option<joint::Way>| w.map_or_else(none, |w| millis(w.late));
        all.push(tool(g, "Latency out", late(out), false));
        all.push(tool(g, "Latency in", late(inn), false));
        let ways = || out.into_iter().chain(inn);
        let drift = out.or(inn).map(|w| told!("{drift:+.0} ppm", drift = w.drift));
        all.push(tool(g, "Its clock", drift.unwrap_or_else(none), false));
        let follows = told.filter(|t| !t.leads && t.lost.is_none());
        let off = follows.filter(|_| ways().next().is_some()).map(|_| {
            let most = |f: fn(&joint::Way) -> f64| ways().map(|w| f(&w).abs()).fold(0., f64::max);
            told!(
                "{most:.2} ms • most {most2:.2}",
                most = most(|w| w.off),
                most2 = most(|w| w.worst)
            )
        });
        all.push(tool(g, "Off the clock", off.unwrap_or_else(none), false));
        let gaps: u32 = ways().map(|w| w.dry + w.moved).sum();
        let text = told.map_or_else(none, |_| gaps.to_string());
        all.push(tool(g, "Its gaps", text, gaps > 0));
    }

    /// Change the set. What does not fit is put right or refused.
    fn set_change(&mut self, change: impl FnOnce(&mut Vec<Part>) -> Result<()>) -> Result<()> {
        self.idle()?;
        let mut parts = self.panel.io.parts.clone();
        change(&mut parts)?;
        let count = parts.len();
        joint::sane(&mut parts);
        ensure!(
            parts.len() == count,
            "A set has at most {what} channels each way, and a device needs at least one",
            what = audio::io::ports::MOST
        );
        self.panel.io.parts = parts;
        if self.set_used() {
            self.device_changed();
        }
        Ok(())
    }
    /// A device as it is put into a set, with a pair each way if it has them.
    fn set_part(&self, device: &str) -> Part {
        let side = |input: bool| {
            let count = self.wires.shelf.channels(device, input).unwrap_or(0);
            count.min(2) as u16
        };
        let (outs, ins) = (side(false), side(true));
        Part {
            device: device.into(),
            // One that does not say may be in use just now.
            outs: if outs + ins == 0 { 2 } else { outs },
            ins,
            ..Default::default()
        }
    }
    /// Every device there is, those that play first.
    fn set_shelf(&self) -> Result<Vec<String>> {
        let mut all = vec![DEFAULT.to_string()];
        let (outs, ins) = (self.wires.shelf.names(false), self.wires.shelf.names(true));
        if let (Err(e), Err(_)) = (&outs, &ins) {
            bail!("The devices cannot be listed: {e:#}", e);
        }
        for name in outs.into_iter().chain(ins).flatten() {
            if !all.contains(&name) {
                all.push(name);
            }
        }
        Ok(all)
    }
    /// The first set is what was in use until now.
    fn set_begin(&mut self) -> Result<()> {
        if !self.panel.io.parts.is_empty() {
            return Ok(());
        }
        let name = |n: &Option<String>| n.clone().unwrap_or(DEFAULT.into());
        let (out, inn) = (name(&self.panel.io.output), name(&self.panel.io.input));
        let mut parts = vec![self.set_part(&out)];
        if inn != out {
            parts[0].ins = 0;
            parts.push(Part {
                outs: 0,
                ins: self.set_part(&inn).ins.max(1),
                device: inn,
                ..Default::default()
            });
        }
        parts[0].outs = parts[0].outs.max(1);
        self.set_change(|all| {
            *all = parts;
            Ok(())
        })
    }
    pub(super) fn set_ready(&mut self) -> Result<()> {
        self.idle()?;
        self.set_begin()
    }
    pub(super) fn set_said(&self) -> String {
        let names: Vec<&str> = self.panel.io.parts.iter().map(|p| title(&p.device).text()).collect();
        told!("Used as one device: {names}", names = names.join(", "))
    }
    pub(super) fn set_tool(&mut self, group: &str, label: &str, d: i32) -> Result<()> {
        let at = self.set_at();
        let name = self.panel.io.parts.get(at).map(|p| p.device.clone());
        let name = name.unwrap_or_default();
        match (group, label) {
            (LIST, _) => {
                let now = self.panel.tools.iter().filter(|t| t.group == LIST);
                let k = now.clone().position(|t| t.label == label);
                let k = k.context("Control changed")?;
                ensure!(k < self.panel.io.parts.len(), "The set has no devices yet");
                if d < 0 {
                    self.wires.card = k;
                    return self.set_out();
                }
                self.wires.card = k;
                self.status = said!("{label} chosen   •   What it does is on the right", label = known(label));
            }
            (_, "Use it") => {
                self.idle()?;
                if self.set_used() {
                    self.panel.io.system = Kind::Direct;
                    self.device_changed();
                    self.status = say("One device again   •   The set is kept").into();
                } else {
                    self.set_begin()?;
                    self.panel.io.system = Kind::Joint;
                    self.device_changed();
                    self.status = self.set_said().into();
                }
            }
            (_, "Add a device") => {
                let have = &self.panel.io.parts;
                ensure!(
                    have.len() < joint::MOST,
                    "A set has at most {what} devices",
                    what = joint::MOST
                );
                let mut all = self.set_shelf()?;
                all.retain(|n| !have.iter().any(|p| p.device == *n));
                // The default is most likely one of those that are in it.
                let next = all.iter().find(|n| *n != DEFAULT).or(all.first());
                let next = next.context("Every device is in the set already")?;
                let part = self.set_part(next);
                let said = told!("{what} added   •   Which one chooses another", what = title(next));
                self.set_change(|all| {
                    all.push(part);
                    Ok(())
                })?;
                self.wires.card = self.panel.io.parts.len() - 1;
                self.status = said.into();
            }
            (_, "Which one") => {
                let mut all = self.set_shelf()?;
                let have = &self.panel.io.parts;
                all.retain(|n| *n == name || !have.iter().any(|p| p.device == *n));
                if !all.contains(&name) {
                    all.push(name.clone());
                }
                let next = turn(&all.iter().map(|n| n.as_str()).collect::<Vec<_>>(), &name, d);
                let part = self.set_part(next);
                self.set_change(|all| {
                    let p = all.get_mut(at).context("The set has no devices yet")?;
                    *p = Part {
                        clock: p.clock,
                        ..part
                    };
                    Ok(())
                })?;
                let p = &self.panel.io.parts[at];
                self.status = said!("{what}   •   {set_state}", what = title(&p.device), set_state = self.set_state(p));
            }
            (_, "Gives the clock") => {
                let p = self.panel.io.parts.get(at);
                let p = p.context("The set has no devices yet")?;
                ensure!(p.outs > 0, "Only a device with outputs in use can do that");
                self.set_change(|all| {
                    all.iter_mut().enumerate().for_each(|(i, p)| p.clock = i == at);
                    Ok(())
                })?;
                self.status = said!(
                    "{what} gives the clock, and the others follow it",
                    what = title(&name)
                );
            }
            (_, "Its outputs" | "Its inputs") => {
                let input = label == "Its inputs";
                let most = self.wires.shelf.channels(&name, input);
                let most = most.unwrap_or(audio::io::ports::MOST) as i32;
                self.set_change(|all| {
                    let p = all.get_mut(at).context("The set has no devices yet")?;
                    let slot = if input { &mut p.ins } else { &mut p.outs };
                    let now = i32::from(*slot);
                    // Never fewer than there are for somebody who only looks.
                    *slot = (now + d).clamp(0, most.max(now)) as u16;
                    Ok(())
                })?;
                let p = &self.panel.io.parts[at];
                let n = if input { p.ins } else { p.outs };
                self.status = said!("{what}   •   {label}: {n} of {most}", what = title(&name), label = known(label), n, most);
            }
            (_, "Added delay") => {
                self.set_change(|all| {
                    let p = all.get_mut(at).context("The set has no devices yet")?;
                    let next = (p.extra.div_euclid(STEP) + i64::from(d)) * STEP;
                    p.extra = next.clamp(-joint::EXTRA, joint::EXTRA);
                    Ok(())
                })?;
                let extra = self.panel.io.parts[at].extra;
                self.status = said!(
                    "{what}   •   Its inputs are taken {millis} earlier",
                    what = title(&name),
                    millis = millis(extra as f64 * 1e-3)
                );
            }
            (_, "Take it out") => return self.set_out(),
            (_, "Its state") => {
                let told = self.set_told(&name);
                self.status = match told.map(|t| (&t.lost, t.leads)) {
                    None => say("Switch the set on to see how it runs").into(),
                    Some((Some(why), _)) => {
                        said!("{what} is not there: {why}. It is looked for", what = title(&name), why)
                    }
                    Some((None, true)) => said!("{what} gives the clock", what = title(&name)),
                    Some((None, false)) => said!("{what} follows the clock", what = title(&name)),
                };
            }
            _ => {
                let mut all = self.panel.tools.iter();
                let t = all.find(|t| t.group == group && t.label == label);
                self.status = t.map_or(String::new(), |t| told!("{label}   •   {value}", label = t.label, value = t.value)).into();
            }
        }
        Ok(())
    }
    fn set_out(&mut self) -> Result<()> {
        let at = self.set_at();
        let p = self.panel.io.parts.get(at);
        let name = title(&p.context("The set has no devices yet")?.device).to_string();
        self.set_change(|all| {
            all.remove(at);
            Ok(())
        })?;
        self.wires.card = at.min(self.panel.io.parts.len().saturating_sub(1));
        self.status = said!("{name} is in the set no longer", name);
        Ok(())
    }
    /// The device whose input the test signal came back on makes up for what it
    /// did not tell.
    pub(super) fn found_to_card(&mut self) -> Result<()> {
        let found = self.found()?;
        ensure!(
            self.set_used(),
            "Only for several cards. Use as offset does it for one"
        );
        let input = self.wires.test.1.first();
        let (n, _) = joint::find(&self.panel.io.parts, true, input)
            .context("No device of the set has this input")?;
        let more = found.offset() as f64 * 1e6 / f64::from(RATE);
        self.set_change(|all| {
            let p = &mut all[n];
            p.extra = (p.extra + more.round() as i64).clamp(-joint::EXTRA, joint::EXTRA);
            Ok(())
        })?;
        let p = &self.panel.io.parts[n];
        self.status = said!(
            "{what}: {millis} are made up for from now on",
            what = title(&p.device),
            millis = millis(p.extra as f64 * 1e-3)
        );
        Ok(())
    }
    #[cfg(test)]
    pub(in crate::studio) fn shelf_use(&mut self, shelf: Arc<dyn Shelf>) {
        self.wires.shelf = shelf;
    }
    /// What is asked about the rates of the output, for a set as well.
    pub(in crate::studio) fn clock_io(&self) -> AudioConfig {
        let io = AudioConfig {
            near: self.now.session.chosen,
            ..self.panel.io.clone()
        };
        if !self.set_used() {
            return io;
        }
        let lead = io.parts.iter().find(|p| p.clock).map(|p| p.device.clone());
        AudioConfig {
            output: lead.filter(|n| n != DEFAULT),
            outs: 0,
            ..io
        }
    }
}

#[cfg(test)]
#[path = "set_tests.rs"]
mod tests;
