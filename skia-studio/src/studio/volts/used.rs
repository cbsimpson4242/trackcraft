// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the audio page that says who uses which connector, where a
//! voltage is silent because something else has its output, and how far the
//! clocks of the project are moved.
use super::*;

#[path = "ties.rs"]
mod ties;
use ties::{PLUGINS, PORTS};

/// Rows of each list.
const ROWS: usize = 6;
const OUTPUTS: &str = "Outputs in use";
const INPUTS: &str = "Inputs in use";
const CLOCKS: &str = "Clock offsets";

/// One user of a connector.
struct Used {
    jack: Jack,
    name: String,
    volts: bool,
    /// The way to it. None are the speakers and the cue.
    from: Option<Route>,
    /// Who has the output instead.
    clash: Option<String>,
}
/// A device that sends a clock.
struct Beat {
    seat: (auto::Owner, Way),
    module: u16,
    param: usize,
    name: String,
    port: String,
    ms: f32,
}

impl Studio {
    /// Who uses the connectors of one side. What is silent comes first, then it
    /// goes by channels.
    fn used(&self, input: bool) -> Vec<Used> {
        let all = match input {
            true => claims::inputs(&self.now.session),
            false => self.claimed(),
        };
        let twice = |c: &claims::Claim| all.iter().filter(|o| o.name == c.name).count() > 1;
        let mut used: Vec<Used> = all
            .iter()
            .enumerate()
            .map(|(i, c)| Used {
                jack: c.jack,
                name: match self.used_socket(c.who).filter(|_| twice(c)) {
                    Some(socket) => told!("{name}: {socket}", name = c.name, socket),
                    None => c.name.clone(),
                },
                volts: c.volts,
                from: match c.who {
                    Who::Monitor => None,
                    Who::Track(i) if input => Some(Route::Input(i)),
                    Who::Track(i) => Some(Route::Track(i)),
                    Who::Bus(id) => Some(Route::Bus(id)),
                    who => Some(Route::Gear(who)),
                },
                clash: claims::clash(&all, i)
                    .filter(|_| !input)
                    .map(|o| o.name.clone()),
            })
            .collect();
        used.sort_by_key(|u| (u.clash.is_none(), u.jack.first()));
        used
    }
    /// The connector of a device that has several of them.
    fn used_socket(&self, who: Who) -> Option<&'static str> {
        let Who::Device {
            owner,
            way,
            module,
            param,
        } = who
        else {
            return None;
        };
        let mut name = None;
        bay::each(&self.now.session, &mut |o, w, m| {
            if (o, w, m.id) == (owner, way, module) {
                name = m.kind.specs().get(param).map(|s| s.name);
            }
        });
        name
    }
    /// The clocks of the project that have an offset of their own.
    fn beats(&self) -> Vec<Beat> {
        use audio::sound::Kind as Fx;
        let s = &self.now.session;
        let mut all = vec![];
        bay::each(s, &mut |owner, way, m| {
            if !matches!(m.kind, Fx::VoltClock | Fx::MidiClock) {
                return;
            }
            let Some(param) = m.kind.specs().iter().position(|s| s.name == "Offset") else {
                return;
            };
            let jack = claims::sockets(m.kind).find_map(|(i, _)| Jack::of_code(m.params[i]));
            let port = match (m.kind, jack) {
                (Fx::VoltClock, Some(jack)) => self.jack_name(false, jack),
                (Fx::MidiClock, _) => m.port.clone().unwrap_or(say("No port").into()),
                _ => say("No output").into(),
            };
            all.push(Beat {
                seat: (owner, way),
                module: m.id,
                param,
                name: claims::called(s, owner, m),
                port,
                ms: m.params[param],
            });
        });
        all
    }
    /// The page of the lists, and how many there are.
    fn used_leaf(&self, counts: [usize; 5]) -> (usize, usize) {
        let most = counts.into_iter().max().unwrap_or(0);
        let pages = most.div_ceil(ROWS).max(1);
        (self.wires.leaf.min(pages - 1), pages)
    }
    pub(super) fn used_rows(&self, all: &mut Vec<Tool>) {
        let (outs, ins, beats) = (self.used(false), self.used(true), self.beats());
        let ties = [(PLUGINS, self.plug_ties()), (PORTS, self.port_ties())];
        let counts = [outs.len(), ins.len(), beats.len(), ties[0].1.len(), ties[1].1.len()];
        let (leaf, pages) = self.used_leaf(counts);
        let clashes = outs.iter().filter(|u| u.clash.is_some()).count();
        all.push(tool("Audio", "Clashes", clashes, clashes > 0));
        let turn = told!("{leaf} of {pages}", leaf = leaf + 1, pages);
        all.push(tool("Audio", "More in use", turn, false));
        for (group, input, list) in [(OUTPUTS, false, &outs), (INPUTS, true, &ins)] {
            if list.is_empty() {
                all.push(tool(group, "Nothing", "–", false));
            }
            for u in list.iter().skip(leaf * ROWS).take(ROWS) {
                let jack = self.jack_name(input, u.jack);
                let value = match (&u.clash, u.volts) {
                    (Some(other), _) => told!("{jack} • taken by {other}", jack, other),
                    (None, true) => told!("{jack} • voltage", jack),
                    _ => jack,
                };
                all.push(tool(group, u.name.clone(), value, u.clash.is_some()));
            }
        }
        if beats.is_empty() {
            all.push(tool(CLOCKS, "No clock device", "–", false));
        }
        for b in beats.iter().skip(leaf * ROWS).take(ROWS) {
            let value = told!("{ms:+.1} ms • {port}", ms = b.ms, port = b.port);
            all.push(tool(CLOCKS, b.name.clone(), value, b.ms != 0.));
        }
        // Either one is only there with something in it. The others need the room.
        for (group, list) in ties {
            let shown = list.into_iter().skip(leaf * ROWS).take(ROWS);
            all.extend(shown.map(|t| tool(group, t.name, t.value, false)));
        }
    }
    pub(super) fn used_tool(&mut self, group: &str, label: &str, k: usize, d: i32) -> Result<()> {
        let (outs, ins, beats) = (self.used(false), self.used(true), self.beats());
        let (plugs, ports) = (self.plug_ties(), self.port_ties());
        let counts = [outs.len(), ins.len(), beats.len(), plugs.len(), ports.len()];
        let (leaf, pages) = self.used_leaf(counts);
        match label {
            "Clashes" => {
                self.status = match outs.iter().find_map(|u| Some((u, u.clash.as_ref()?))) {
                    Some((u, other)) => said!(
                        "{name} is silent: {other} has {jack_name}",
                        name = u.name,
                        other,
                        jack_name = self.jack_name(false, u.jack)
                    ),
                    None => say("Every voltage has its output for itself").into(),
                };
                return Ok(());
            }
            "More in use" => {
                self.wires.leaf = (leaf as i32 + d.signum()).rem_euclid(pages as i32) as usize;
                return Ok(());
            }
            _ => {}
        }
        let before = self.panel.tools.iter().take(k);
        let at = leaf * ROWS + before.filter(|t| t.group == group).count();
        if group == CLOCKS {
            let Some(b) = beats.get(at) else {
                self.status = say("Add a device that sends a clock to a track first").into();
                return Ok(());
            };
            return self.beat_move(b, d, k);
        }
        if let Some(list) = match group {
            PLUGINS => Some(plugs),
            PORTS => Some(ports),
            _ => None,
        } {
            return self.tie_tool(list.into_iter().nth(at), d);
        }
        let (list, input) = match group == INPUTS {
            true => (&ins, true),
            false => (&outs, false),
        };
        let Some(u) = list.get(at) else {
            self.status = say("Nothing in the project uses one").into();
            return Ok(());
        };
        let jack = self.jack_name(input, u.jack);
        let Some(from) = u.from else {
            ensure!(
                d > 0,
                "The page Monitors has other outputs for speakers and previews"
            );
            self.wires.face = Face::Monitors;
            self.status = said!("{name} on {jack}", name = u.name, jack);
            return Ok(());
        };
        if d < 0 {
            let g = Gone {
                name: told!("{name} on", name = u.name),
                wants: jack,
                from,
            };
            return self.route_end(&g, "Connector given up");
        }
        self.route_show(from)?;
        self.status = match &u.clash {
            Some(other) => said!("{name} is silent: {other} has {jack}", name = u.name, other, jack),
            None => said!("{name} uses {jack}", name = u.name, jack),
        };
        Ok(())
    }
    fn beat_move(&mut self, b: &Beat, d: i32, k: usize) -> Result<()> {
        self.arrange_mark("Offset of a clock", |s| {
            let m = module_mut(s, b.seat, b.module).context("This device is gone")?;
            let spec = &m.kind.specs()[b.param];
            m.params[b.param] = (b.ms + d as f32).clamp(spec.min, spec.max);
            Ok(())
        })?;
        self.rebuild()?;
        self.wires_say(k);
        Ok(())
    }
}

#[cfg(test)]
#[path = "used_tests.rs"]
mod tests;
