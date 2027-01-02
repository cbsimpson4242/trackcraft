// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the Sync page that is about MIDI ports: which one leads, how it
//! goes, time code, and what each port is sent.
use super::{
    super::{
        code::Stamp,
        code::Rate,
        follow::{Follow, DROPOUTS},
        send::FAR,
    },
    *,
};
use crate::studio::entry::What;

const LEAD: &str = "Follow";
const CODE: &str = "Time code";
const PORT: &str = "Port";
pub(super) const DEVICES: &str = "Clocks of devices";
/// Rows for those at once.
pub(in crate::studio) const ROWS: usize = 4;

impl Studio {
    pub(super) fn sync_words(&self) -> &'static str {
        match (self.following(), self.sync.enabled()) {
            (true, _) => "Follows",
            (_, true) => "Sends",
            _ if self.clock_devices() => "From devices",
            _ => "Off",
        }
    }
    /// The port that the page is about, by its lasting name and for people.
    fn sync_port(&self) -> Option<(String, String)> {
        let all = self.control.ports.all();
        let at = self.sync.port.min(all.len().saturating_sub(1));
        all.into_iter().nth(at).map(|p| (p.0, p.1))
    }
    /// The page with this port chosen, as it is used.
    pub(in crate::studio) fn sync_show_port(&mut self, id: &str) -> Result<()> {
        self.open_sync_midi()?;
        let ports = &self.control.ports;
        let at = ports.all().iter().position(|p| p.0 == id);
        self.sync.port = at.context("This port is not connected")?;
        let setup = ports.setups.get(id);
        self.sync.from = setup.is_some_and(|s| s.roles.clock_in && !s.roles.clock_out);
        Ok(())
    }
    fn sync_way(&self, id: &str) -> Way {
        let ways = self.sync.prefs.ports.get(id).copied().unwrap_or_default();
        if self.sync.from {
            ways.from
        } else {
            ways.to
        }
    }
    /// The port that leads, or would.
    fn sync_leads(&self) -> Option<String> {
        let ports = &self.control.ports;
        let lead = ports.with_role(|r| r.clock_in).into_iter().next()?;
        ports.all().into_iter().find(|p| p.0 == lead).map(|p| p.1)
    }
    pub(super) fn sync_midi_tools(&self) -> Vec<Tool> {
        let p = &self.sync.prefs;
        let none = || "–".to_string();
        let f = self.sync.follower.as_ref();
        let state = self.followed();
        let locked = state.as_ref().is_some_and(|s| s.locked);
        let from = match (&state, f) {
            (Some(s), Some(f)) if s.code => format!("Time code {}", f.chase.rate.name()),
            (Some(_), Some(f)) if f.bpm().is_some() => "MIDI clock".into(),
            (Some(_), _) => "Nothing yet".into(),
            _ => none(),
        };
        let tempo = f.filter(|f| !f.by_code()).and_then(|f| f.bpm());
        let jitter = f.and_then(|f| f.jitter());
        let port = self.sync_port();
        let id = port.as_ref().map(|p| p.0.as_str());
        let way = id.map(|id| self.sync_way(id)).unwrap_or_default();
        let setup = id.and_then(|id| self.control.ports.setups.get(id));
        let used = setup.is_some_and(|s| match self.sync.from {
            true => s.roles.clock_in,
            false => s.roles.clock_out,
        });
        let (given, device) = id.map_or_else(|| (none(), false), |id| self.beat_words(id));
        let port = port.map_or("No port found".into(), |p| p.1);
        let mut all = vec![
            tool(
                LEAD,
                "Follow a port",
                match self.following() {
                    true => self.sync_leads().unwrap_or("MIDI input".into()),
                    false => "Off".into(),
                },
                self.following(),
            ),
            tool(LEAD, "Takes", p.follow.name(), p.follow != Follow::Both),
            tool(LEAD, "Locked to", from, locked),
            tool(
                LEAD,
                "State",
                state.as_ref().map_or_else(none, |s| s.state.clone()),
                false,
            ),
            tool(
                LEAD,
                "Incoming tempo",
                tempo.map_or_else(none, |b| format!("{b:.2} BPM")),
                false,
            ),
            tool(
                LEAD,
                "Incoming code",
                f.filter(|f| f.by_code())
                    .and_then(|f| f.stamp(self.moment()))
                    .unwrap_or_else(none),
                false,
            ),
            tool(
                LEAD,
                "Incoming jitter",
                jitter.map_or_else(none, |s| ms(s * 1e6)),
                false,
            ),
            tool(
                LEAD,
                "Off by",
                f.and_then(|f| f.off).map_or_else(none, super::page::apart),
                false,
            ),
            tool(CODE, "Rate", p.rate.name(), false),
            tool(
                CODE,
                "Song begins at",
                p.stamp().text(p.rate),
                p.start != [0; 4],
            ),
            tool(CODE, "Dropout", format!("{} frames", p.dropout), false),
            tool(PORT, "For port", port, false),
            tool(
                PORT,
                "Direction",
                if self.sync.from {
                    "Following"
                } else {
                    "Sending"
                },
                false,
            ),
            tool(PORT, "In use", on(used), used),
            tool(PORT, "Given by", given, device),
            tool(PORT, "Clock", on(way.clock), way.clock),
            tool(PORT, "Transport", on(way.transport), way.transport),
            tool(PORT, "Time code", on(way.code), way.code),
            tool(
                PORT,
                "Clock offset",
                match way.offset {
                    0. => "0 ms".into(),
                    ms => format!("{ms:+.0} ms"),
                },
                way.offset != 0.,
            ),
            tool(
                PORT,
                "While stopped",
                match (self.sync.from, way.keep) {
                    (true, _) => "Not used",
                    (_, true) => "Clock goes on",
                    _ => "Clock stops",
                },
                way.keep && !self.sync.from,
            ),
            tool(PAGE, "Back to Sync", self.key_text("go.sync"), false),
        ];
        let rows = self.clock_rows();
        let (leaf, leaves) = self.sync_leaf(rows.len());
        let turn = format!("{} of {leaves}", leaf + 1);
        all.push(tool(PAGE, "More clocks", turn, false));
        if rows.is_empty() {
            all.push(tool(DEVICES, "No clock device", "–", false));
        }
        let rows = rows.into_iter().skip(leaf * ROWS).take(ROWS);
        all.extend(rows.map(|r| tool(DEVICES, &r.name, r.words, r.silent)));
        all
    }
    /// The part of the list of devices on show, and how many there are.
    fn sync_leaf(&self, rows: usize) -> (usize, usize) {
        let leaves = rows.div_ceil(ROWS).max(1);
        (self.sync.leaf.min(leaves - 1), leaves)
    }
    /// Go to a device that sends a clock, and say how it does. `k` is its row.
    pub(in crate::studio) fn sync_device(&mut self, k: usize) -> Result<()> {
        let rows = self.clock_rows();
        let before = self.panel.tools.iter().take(k);
        let at = before.filter(|t| t.group == DEVICES).count();
        let at = at + self.sync_leaf(rows.len()).0 * ROWS;
        let Some(r) = rows.into_iter().nth(at) else {
            self.status = "No device of this song sends a clock".into();
            return Ok(());
        };
        self.device_show(r.seat.owner, r.seat.way, r.seat.module)?;
        self.status = format!("{}   •   {}", r.name, r.words);
        Ok(())
    }
    pub(super) fn sync_midi_tool(&mut self, what: &str, d: i32) -> Result<()> {
        match what {
            "Back to Sync" => return self.open_sync(),
            "Follow a port" => return self.follow_step(d),
            "Takes" => {
                let now = self.sync.prefs.follow;
                let now = choices::turn(&Follow::ALL, &now, d.signum(), |f| f.name())?;
                self.sync.prefs.follow = now;
                self.status = match now {
                    Follow::Both => "Tempo, start, stop and position come from the other device",
                    Follow::Tempo => "Only the tempo comes from the other device. Start and stop here",
                    Follow::Position => {
                        "Start, stop and position come from the other device. The tempo is that of the song"
                    }
                }
                .into();
            }
            "Rate" => {
                let p = &mut self.sync.prefs;
                p.rate = choices::turn(&Rate::ALL, &p.rate, d.signum(), |r| r.name())?;
                self.status = format!("Time code of {} frames a second", p.rate.name());
            }
            "Song begins at" => {
                let p = &self.sync.prefs;
                let now = p.stamp().text(p.rate);
                let note = "Hours, minutes, seconds and frames, such as 01:00:00:00";
                self.enter(What::CodeStart, "Time code of the first bar", now, note);
                return Ok(());
            }
            "Dropout" => {
                let now = self.sync.prefs.dropout as i32 + d.signum() * 5;
                let now = now.clamp(*DROPOUTS.start() as i32, *DROPOUTS.end() as i32) as u32;
                self.sync.prefs.dropout = now;
                self.status = format!("Goes on without time code for {now} frames");
            }
            "For port" => {
                let all = self.control.ports.all();
                let n = all.len();
                ensure!(n > 0, "No MIDI port found");
                let row = |i: usize| choices::Row::new(&all[i].1).id(i as u64);
                let now = self.sync.port.min(n - 1);
                self.sync.port = choices::pick(now, d.signum(), n, row)?;
                self.status = self.sync_port().map(|p| p.1).unwrap_or_default();
                return Ok(());
            }
            "Direction" => {
                let names = ["To the port", "From the port"];
                let now = usize::from(self.sync.from);
                self.sync.from = choices::pick(now, d, 2, |i| names[i])? == 1;
                self.status = match self.sync.from {
                    true => "How this port is followed",
                    false => "What this port is sent",
                }
                .into();
                return Ok(());
            }
            "In use" => return self.sync_use(),
            "Given by" => {
                let (id, name) = self.sync_port().context("No MIDI port found")?;
                self.status = format!("Clock and start of {name}: {}", self.beat_words(&id).0);
                return Ok(());
            }
            "More clocks" => {
                let (leaf, leaves) = self.sync_leaf(self.clock_rows().len());
                self.sync.leaf = choices::pick(leaf, d.signum(), leaves, choices::leaf)?;
                return Ok(());
            }
            "Locked to" | "State" | "Incoming tempo" | "Incoming code" | "Incoming jitter"
            | "Off by" => {
                self.status = match (self.followed(), what) {
                    (None, _) => "No port is followed".into(),
                    (_, "Incoming jitter") => {
                        "How much single messages miss their place. The more, the more calmly they are followed".into()
                    }
                    (_, "Off by") => "How far this song is ahead of the other device".into(),
                    (Some(s), _) => format!("{}: {}", self.follow_text(), s.state),
                };
                return Ok(());
            }
            _ => {
                let (id, name) = self.sync_port().context("No MIDI port found")?;
                let from = self.sync.from;
                let ways = self.sync.prefs.ports.entry(id).or_default();
                let way = if from { &mut ways.from } else { &mut ways.to };
                match what {
                    "Clock" => way.clock ^= true,
                    "Transport" => way.transport ^= true,
                    "Time code" => way.code ^= true,
                    "While stopped" => {
                        ensure!(!from, "This is for ports that the clock is sent to");
                        way.keep ^= true;
                    }
                    _ => {
                        let by = if way.offset.abs() < 20. { 1. } else { 5. };
                        way.offset = (way.offset + d.signum() as f32 * by).clamp(-FAR, FAR);
                    }
                }
                let way = *way;
                self.status = match what {
                    "Clock offset" if from => {
                        format!("This song is {:+.0} ms after {name}", way.offset)
                    }
                    "Clock offset" => {
                        format!(
                            "{name} is {:+.0} ms after the beat at the speakers",
                            way.offset
                        )
                    }
                    _ => format!("{name}   •   {what} changed"),
                };
            }
        }
        self.sync_chosen();
        Ok(())
    }
    /// Choices for MIDI have changed. Nothing that plays is interrupted.
    fn sync_chosen(&mut self) {
        self.clocks_share(self.sync_ways(), self.sync.prefs.tape());
        self.follow_choose();
        self.sync_store();
    }
    pub(in crate::studio) fn code_start_typed(&mut self, text: &str) -> Result<()> {
        let rate = self.sync.prefs.rate;
        let stamp = Stamp::parse(text).filter(|s| s.near(rate) == *s);
        let s = stamp.context("Type a time code such as 01:00:00:00, that this rate has")?;
        self.sync.prefs.start = [s.hour, s.minute, s.second, s.frame];
        self.status = format!("The first bar lies at {}", s.text(rate));
        self.sync_chosen();
        Ok(())
    }
    /// The next port that can lead, or none.
    fn follow_step(&mut self, d: i32) -> Result<()> {
        self.control.ports.refresh();
        // A port that is not plugged in cannot lead.
        let all = self.control.ports.all().into_iter().filter(|p| p.2);
        let (all, names): (Vec<String>, Vec<String>) = all.map(|p| (p.0, p.1)).unzip();
        let lead = |id: &String| {
            let s = self.control.ports.setups.get(id);
            s.is_some_and(|s| s.roles.clock_in)
        };
        let now = all.iter().position(lead).filter(|_| self.following());
        let name = |i: usize| match i.checked_sub(1) {
            None => "None".to_string(),
            Some(i) => names[i].clone(),
        };
        let from = now.map_or(0, |k| k + 1);
        let at = choices::pick(from, d.signum(), all.len() + 1, name)?;
        if at == 0 {
            return match self.following() {
                true => self.follow_toggle(),
                false => Err(anyhow::anyhow!("No MIDI port found")),
            };
        }
        self.sync_lead(&all[at - 1], true)
    }
    /// Send to the chosen port, or follow it, or stop that.
    fn sync_use(&mut self) -> Result<()> {
        let (id, name) = self.sync_port().context("No MIDI port found")?;
        let setup = self.control.ports.setups.get(&id);
        let roles = setup.map(|s| s.roles).unwrap_or_default();
        if self.sync.from {
            return self.sync_lead(&id, !roles.clock_in);
        }
        ensure!(
            roles.clock_out || !self.following(),
            "Stop following a port first, or two clocks chase each other"
        );
        self.control.ports.setup_mut(&id).roles.clock_out = !roles.clock_out;
        self.control_store();
        self.control_connect()?;
        self.status = match roles.clock_out {
            true => format!("{name} is not sent anything any more"),
            false => format!("{name} is sent what is chosen here"),
        };
        Ok(())
    }
    fn sync_lead(&mut self, id: &str, on: bool) -> Result<()> {
        ensure!(
            !on || !self.sync.enabled(),
            "Stop sending first, or two clocks chase each other"
        );
        let all = self.control.ports.all();
        let port = all.into_iter().find(|p| p.0 == id);
        let (_, name, here) = port.context("No MIDI port found")?;
        ensure!(!on || here, "{name} is not connected");
        if !on {
            return match self.following() {
                true => self.follow_toggle(),
                false => Ok(()),
            };
        }
        self.control.ports.setup_mut(id).roles.clock_in = true;
        self.control_connect()?;
        self.clock_role(id, true)?;
        // Whatever another port said is of no use.
        self.midi_beats();
        self.follow_begin();
        self.control_store();
        self.control_connect()?;
        self.status = format!("{name} leads the transport, as chosen on the Sync page");
        Ok(())
    }
}
