// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages behind F4 for everything that is connected: ports, mappings,
//! remote controls, and where the notes of a track come from and go to.
use super::*;
use crate::{
    audio::{Listened, Listening},
    bridge::Tool,
    session::{
        control::{Input as In, Output, Signal},
        mpe::{Zone, Zones},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ports,
    Mappings,
    Remote,
    Track,
    /// Devices that a script drives.
    Controllers,
    Network,
}
pub const KINDS: [Kind; 6] = [
    Kind::Ports,
    Kind::Mappings,
    Kind::Remote,
    Kind::Track,
    Kind::Controllers,
    Kind::Network,
];
impl Kind {
    /// The first heading of the page, which names it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Ports => "MIDI ports",
            Self::Mappings => "Mappings",
            Self::Remote => "Remote controls",
            Self::Track => "Track MIDI",
            Self::Controllers => station_pages::TITLE,
            Self::Network => station_pages::NETWORK,
        }
    }
}
/// What is shown, and which port, mapping and target were chosen last.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub open: Option<Kind>,
    port: usize,
    mapping: usize,
    target: usize,
    /// Position among the controllers of an outside instrument.
    cc: usize,
    pub station: station_pages::Chosen,
    /// The list of remote pages shows only those with this tag.
    pub(super) tag: Option<String>,
}
/// What a track leaves to others.
const PART: &str = "Keys it takes";
/// An instrument outside that is listened to, beside the mix.
#[allow(dead_code)] // They only have to live as long as it is heard.
pub struct Return {
    heard: Listening,
    line: audio::takes::Line,
    play: Playback,
}
/// Mappings listed at once.
const ROWS: usize = 8;

/// What a new control can be bound to without a page that shows it.
const TARGETS: [(&str, &str); 24] = [
    ("Remote control 1", ""),
    ("Remote control 2", ""),
    ("Remote control 3", ""),
    ("Remote control 4", ""),
    ("Remote control 5", ""),
    ("Remote control 6", ""),
    ("Remote control 7", ""),
    ("Remote control 8", ""),
    ("Master volume", ""),
    ("Play or pause", "transport.play"),
    ("Stop and rewind", "transport.stop"),
    ("Record audio", "transport.record"),
    ("Loop", "transport.loop"),
    ("Metronome", "transport.click"),
    ("Undo", "edit.undo"),
    ("Redo", "edit.redo"),
    ("Next track", "track.next"),
    ("Previous track", "track.previous"),
    ("Mute track", "track.mute"),
    ("Solo track", "track.solo"),
    ("Next remote page", "remote.next-page"),
    ("Previous remote page", "remote.previous-page"),
    ("Next device", "remote.next-device"),
    ("All notes off", "midi.panic"),
];

fn yes(on: bool) -> &'static str {
    if on {
        "On"
    } else {
        "Off"
    }
}
pub(in crate::studio) fn around(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
/// Another channel out of all sixteen, or none, which has a name.
fn channel(now: Option<u8>, d: i32, none: &str) -> Result<Option<u8>> {
    let all: Vec<u8> = (0..16).collect();
    choices::maybe(&all, &now, d, none, |c| format!("Channel {}", c + 1))
}
/// What a track takes its notes from: every port, one of them, or nothing.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::studio) enum From {
    All,
    Port(String),
    Nothing,
}
fn step(x: u8, d: i32, low: i32, high: i32) -> u8 {
    (x as i32 + d).clamp(low, high) as u8
}

impl Studio {
    pub(in crate::studio) fn open_control(&mut self, kind: Kind) -> Result<()> {
        ensure!(!self.midi_recording(), commands::TAKING);
        self.action(Action::Tab(Tab::Tools(3)))?;
        self.control.page.open = Some(kind);
        self.control.page.station.back = 0;
        if matches!(kind, Kind::Ports | Kind::Controllers) {
            self.control.ports.refresh();
        }
        self.status = match kind {
            Kind::Ports => "Choose a port, then what it is for   •   It is kept for next time",
            Kind::Mappings => "Every control that has been learned   •   Learn binds a new one",
            Kind::Remote => "Eight knobs for the device in focus   •   Alt+click automates one",
            Kind::Track => "Where the notes of the selected track come from and go to",
            Kind::Controllers => "Devices with a script, and what they send and are told",
            Kind::Network => "Other programs and tablets can move this one, if you let them",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn control_page(&self) -> Option<Kind> {
        self.control.page.open
    }
    fn chosen_port(&self) -> Option<(String, String, bool)> {
        let all = self.control.ports.all();
        let at = self.control.page.port.min(all.len().checked_sub(1)?);
        all.into_iter().nth(at)
    }
    /// Every mapping there is: the project's, everywhere's, and those of
    /// profiles.
    pub(super) fn mapping_spots(&self) -> Vec<Spot> {
        let of = |scope, profile: &str, n: usize| {
            let profile = profile.to_string();
            (0..n).map(move |at| Spot {
                scope,
                profile: profile.clone(),
                at,
            })
        };
        let own = of(Scope::Project, "", self.now.session.mappings.len());
        let global = of(Scope::Global, "", self.control.global.len());
        let profiles = self.control.profiles.iter();
        let profiles = profiles.flat_map(|p| of(Scope::Profile, &p.name, p.mappings.len()));
        own.chain(global).chain(profiles).collect()
    }
    fn chosen_mapping(&self) -> Option<(Spot, usize, usize)> {
        let mut all = self.mapping_spots();
        let n = all.len();
        let at = self.control.page.mapping.min(n.checked_sub(1)?);
        Some((all.swap_remove(at), at, n))
    }

    pub(in crate::studio) fn control_tools(&self) -> Option<Vec<Tool>> {
        let kind = self.control.page.open?;
        let mut all = vec![tool(kind.title(), "Show", self.page_name(kind), false)];
        match kind {
            Kind::Ports => self.port_tools(&mut all),
            Kind::Mappings => self.mapping_tools(&mut all),
            Kind::Remote => self.remote_tools(&mut all),
            Kind::Track => self.track_tools(&mut all),
            Kind::Controllers => self.station_tools(&mut all),
            Kind::Network => self.network_tools(&mut all),
        }
        Some(all)
    }
    fn page_name(&self, kind: Kind) -> &'static str {
        match kind {
            Kind::Ports => "Ports",
            Kind::Mappings => "Mappings",
            Kind::Remote => "Remotes",
            Kind::Track => "Track",
            Kind::Controllers => "Controllers",
            Kind::Network => "Network",
        }
    }
    fn port_tools(&self, all: &mut Vec<Tool>) {
        let g = "MIDI ports";
        let list = self.control.ports.all();
        let chosen = self.chosen_port();
        let (id, name, here) = chosen.clone().unwrap_or_default();
        let at = self.control.page.port.min(list.len().saturating_sub(1)) + 1;
        let trouble = self.control.ports.trouble(&id).is_some();
        let state = match (chosen.is_some(), here, trouble) {
            (false, ..) => "None found".into(),
            (_, false, _) => "Not here".into(),
            (_, _, true) => "Busy".into(),
            _ => format!("{at}/{}", list.len()),
        };
        let name = if name.is_empty() { "-" } else { &name };
        all.push(tool(g, "Port", name, here));
        all.push(tool(g, "State", state, here && !trouble));
        all.push(tool(g, "All notes off", self.key_text("midi.panic"), false));
        let setup = self.control.ports.setups.get(&id).cloned();
        let setup = setup.unwrap_or_default();
        let r = setup.roles;
        for (label, on) in [
            ("Notes", r.notes),
            ("Control surface", r.surface),
            ("Clock input", r.clock_in),
            ("Clock output", r.clock_out),
            ("Instrument out", r.instrument),
        ] {
            all.push(tool("Use it for", label, yes(on), on));
        }
        let z = self.control.ports.zones(&id);
        all.push(tool("Channels", "Zones", zone_name(&z), !z.plain()));
        let each = |f: fn(&Zone) -> u8| match (z.lower, z.upper) {
            (Some(a), Some(b)) => format!("{} / {}", f(&a), f(&b)),
            (Some(a), None) | (None, Some(a)) => f(&a).to_string(),
            _ => "-".into(),
        };
        all.push(tool(
            "Channels",
            "Member channels",
            each(|z| z.members),
            false,
        ));
        let bend = match z.each {
            0 => each(|z| z.bend),
            n => n.to_string(),
        };
        all.push(tool("Channels", "Note bend", bend, false));
        all.push(tool("Channels", "Master bend", each(|z| z.master), false));
        let profile = setup.profile.as_deref().unwrap_or("None");
        all.push(tool("Device", "Profile", profile, setup.profile.is_some()));
        let left =
            self.control.trouble.len() + self.profile_of(&id).map_or(0, |p| p.left_out.len());
        let left = match left {
            0 => "Read again".into(),
            n => format!("{n} left out"),
        };
        all.push(tool("Device", "Reload profiles", left, false));
        let late = format!("{:+.0} ms", setup.latency);
        all.push(tool("Device", "Late by", late, setup.latency != 0.));
        all.push(tool("Device", "Forget port", "Remove", false));
        let files = READINGS[self.midi.reading % 3];
        all.push(tool(
            "MIDI files",
            "Read as MPE",
            files,
            self.midi.reading > 0,
        ));
    }
    /// The switch "Notes" of a port, by its place among all. The page shows that
    /// port afterwards.
    pub(in crate::studio) fn port_notes(&mut self, at: usize) -> Result<()> {
        self.control.page.port = at;
        self.port_tool(4, 1)
    }
    fn port_tool(&mut self, k: usize, d: i32) -> Result<()> {
        if k == 3 {
            return self.panic();
        }
        if k == 14 {
            self.control_profiles();
            let mut left = self.control.trouble.clone();
            let own = self.chosen_port().and_then(|p| self.profile_of(&p.0));
            left.extend(own.iter().flat_map(|p| p.left_out.clone()));
            self.status = match left.first() {
                None => format!("{} controller profiles", self.control.profiles.len()),
                Some(first) => first.clone(),
            };
            return Ok(());
        }
        if k == 17 {
            self.midi.reading = choices::pick(self.midi.reading, d, 3, |i| READINGS[i])?;
            self.status = "How the channels of the next MIDI file are read".into();
            return Ok(());
        }
        if k == 1 || k == 2 {
            self.control.ports.refresh();
            let all = self.control.ports.all();
            let n = all.len();
            ensure!(n > 0, "No MIDI port found in /dev/snd");
            let at = self.control.page.port.min(n - 1);
            let row = |i: usize| choices::Row::new(&all[i].1).id(i as u64);
            self.control.page.port = match k {
                1 => choices::pick(at, d, n, row)?,
                _ => at,
            };
            let (id, name, here) = self.chosen_port().context("No MIDI port found")?;
            self.status = match self.control.ports.trouble(&id) {
                Some(why) => format!("{name}   •   {why}"),
                None if here => name,
                None => format!("{name} is not connected"),
            };
            return Ok(());
        }
        let (id, name, _) = self.chosen_port().context("No MIDI port found")?;
        match k {
            4..=8 => {
                let r = &mut self.control.ports.setup_mut(&id).roles;
                let role = match k {
                    4 => &mut r.notes,
                    5 => &mut r.surface,
                    6 => &mut r.clock_in,
                    7 => &mut r.clock_out,
                    _ => &mut r.instrument,
                };
                *role ^= true;
                let on = *role;
                if k == 6 {
                    self.clock_role(&id, on)?;
                }
                if k == 5 && on {
                    self.suggest_profile(&id, &name);
                }
            }
            9 => {
                let now = self.control.ports.zones(&id);
                let zones = choices::pick(zone_kind(&now), d, ZONES.len(), |i| ZONES[i])?;
                self.control.ports.set_zones(&id, zones_of(zones));
            }
            10..=12 => {
                let mut z = self.control.ports.zones(&id);
                ensure!(!z.plain(), "Choose a kind of zone first");
                if z.each > 0 {
                    ensure!(k == 11, "Every channel is one note here");
                    z.each = step(z.each, d, 1, 96);
                } else if k == 10 {
                    // The lower zone grows and the upper one makes room.
                    let upper = z.lower.is_none();
                    let zone = if upper { z.upper } else { z.lower };
                    let n = step(zone.unwrap_or_default().members, d, 1, 15);
                    z.resize(upper, n);
                } else {
                    for zone in [&mut z.lower, &mut z.upper].into_iter().flatten() {
                        if k == 11 {
                            zone.bend = step(zone.bend, d, 1, 96);
                        } else {
                            zone.master = step(zone.master, d, 0, 96);
                        }
                    }
                }
                self.control.ports.set_zones(&id, z);
            }
            13 => {
                let names = self.control.profiles.iter().map(|p| p.name.clone());
                let names: Vec<_> = names.collect();
                let s = self.control.ports.setup_mut(&id);
                s.profile = choices::maybe(&names, &s.profile, d, "No profile", |n| n.clone())?;
                if s.profile.is_some() {
                    s.roles.surface = true;
                }
                let profile = s.profile.clone().unwrap_or_else(|| "No profile".into());
                self.status = format!("{name}   •   {profile}");
            }
            15 => {
                let s = self.control.ports.setup_mut(&id);
                s.latency = (s.latency + d as f32).clamp(-ports::LATENCY, ports::LATENCY);
                self.status = "Notes are sent this much earlier to an instrument there".into();
            }
            16 => {
                self.control.ports.setups.remove(&id);
                self.status = format!("{name} is no longer used");
            }
            _ => {}
        }
        self.control_store();
        self.control_connect()
    }
    /// Only one port leads the transport, and only while it is asked to.
    pub(in crate::studio) fn clock_role(&mut self, id: &str, on: bool) -> Result<()> {
        if on {
            for (other, s) in &mut self.control.ports.setups {
                if other != id {
                    s.roles.clock_in = false;
                }
            }
        }
        if on != self.following() {
            if let Err(e) = self.follow_toggle() {
                self.control.ports.setup_mut(id).roles.clock_in = false;
                return Err(e);
            }
        }
        Ok(())
    }
    fn suggest_profile(&mut self, id: &str, name: &str) {
        let mut all = self.control.profiles.iter();
        let fits = all.find(|p| p.fits(name)).map(|p| p.name.clone());
        let s = self.control.ports.setup_mut(id);
        if let (None, Some(p)) = (&s.profile, fits) {
            self.status = format!("{name}   •   {p}");
            s.profile = Some(p);
        }
    }

    fn mapping_tools(&self, all: &mut Vec<Tool>) {
        let g = "Mappings";
        let chosen = self.chosen_mapping();
        let m = chosen.as_ref().and_then(|c| self.mapping(&c.0)).cloned();
        let count = chosen
            .as_ref()
            .map_or("None yet".into(), |c| format!("{}/{}", c.1 + 1, c.2));
        all.push(tool(g, "Mapping", count, false));
        let place = chosen.as_ref().map_or("-", |c| c.0.scope.name());
        all.push(tool(g, "Kept in", place, false));
        all.push(tool(g, "Delete", "Remove", false));
        let or = |s: Option<String>| s.unwrap_or_else(|| "-".into());
        let control = m.as_ref().map(|m| m.from.signal.name());
        all.push(tool("Control", "Message", or(control), false));
        let port = m.as_ref().map(|m| match m.from.port.as_str() {
            "" => "Any".into(),
            id => self.port_name(id),
        });
        all.push(tool("Control", "Port", or(port), false));
        let channel = m
            .as_ref()
            .map(|m| m.from.channel.map_or("Any".into(), |c| (c + 1).to_string()));
        all.push(tool("Control", "Channel", or(channel), false));
        let reading = m.as_ref().map(|m| m.reading.name().to_string());
        all.push(tool("Control", "Kind", or(reading), false));
        let goal = m.as_ref().map(|m| self.goal_name(m));
        all.push(tool("Moves", "Parameter", or(goal), false));
        let follows = m.as_ref().map(|m| {
            match &m.to {
                Goal::Selected(_) => "Selected track",
                Goal::Track(..) => "One track",
                Goal::Bus(..) => "One bus",
                _ => "-",
            }
            .to_string()
        });
        all.push(tool("Moves", "On", or(follows), false));
        let end = |f: fn(&Mapping) -> f32| or(m.as_ref().map(|m| self.goal_text(m, f(m))));
        all.push(tool("Moves", "Lowest", end(|m| m.low), false));
        all.push(tool("Moves", "Highest", end(|m| m.high), false));
        let turned = m.as_ref().is_some_and(|m| m.invert);
        all.push(tool("Moves", "Invert", yes(turned), turned));
        let takeover = m.as_ref().map(|m| m.takeover.name().to_string());
        all.push(tool("Moves", "Takeover", or(takeover), false));
        let target = TARGETS[self.control.page.target % TARGETS.len()].0;
        all.push(tool("New mapping", "Target", target, false));
        let learning = self.control_learning().is_some();
        let text = if learning { "Move a knob" } else { "Start" };
        all.push(tool("New mapping", "Learn", text, learning));
        let scope = self.control.scope.name();
        all.push(tool("New mapping", "Keep in", scope, false));
        let spots = self.mapping_spots();
        let at = chosen.map_or(0, |c| c.1);
        let first = at / ROWS * ROWS;
        for (i, spot) in spots.iter().enumerate().skip(first).take(ROWS) {
            if let Some(m) = self.mapping(spot) {
                let label = format!("{} {}", i + 1, m.from.signal.name());
                all.push(tool("All mappings", &label, self.goal_name(m), i == at));
            }
        }
    }
    /// A value of whatever a mapping moves, in its own unit.
    fn goal_text(&self, m: &Mapping, v: f32) -> String {
        let info = |owner, p: &Param| auto::info(&self.now.session, owner, p);
        let info = match &m.to {
            Goal::Selected(p) => info(Owner::Track(self.now.track), p),
            Goal::Track(id, p) => {
                let mut all = self.now.session.tracks.iter();
                let i = all.position(|t| t.lane.routing.id == *id);
                i.and_then(|i| info(Owner::Track(i), p))
            }
            Goal::Bus(id, p) => info(Owner::Bus(*id), p),
            _ => None,
        };
        info.map_or_else(|| format!("{:.0}%", v * 100.), |i| i.scale.show(v))
    }
    fn mapping_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            14 => {
                let now = self.control.page.target % TARGETS.len();
                self.control.page.target = choices::pick(now, d, TARGETS.len(), |i| TARGETS[i].0)?;
                return Ok(());
            }
            15 if self.control_learning().is_some() => {
                self.control_cancel_learn();
                self.status = "Controller learning cancelled".into();
                return Ok(());
            }
            15 => {
                let i = self.control.page.target % TARGETS.len();
                let (name, command) = TARGETS[i];
                let goal = match i {
                    0..=7 => Goal::Remote(i as u8),
                    8 => Goal::Master,
                    _ => Goal::Command(command.into()),
                };
                return self.control_learn_goal(goal, name.into());
            }
            16 => {
                self.control.scope =
                    choices::turn(&Scope::ALL, &self.control.scope, d, |s| s.name())?;
                self.status = match self.control.scope {
                    Scope::Project => "New mappings are saved with this project",
                    Scope::Global => "New mappings work in every project",
                    Scope::Profile => "New mappings belong to the profile of their port",
                }
                .into();
                return Ok(());
            }
            17.. => {
                let first = self.control.page.mapping / ROWS * ROWS;
                self.control.page.mapping = first + k - 17;
                return Ok(());
            }
            _ => {}
        }
        let (spot, at, n) = self.chosen_mapping().context("Learn a control first")?;
        let m = self.mapping(&spot).cloned().context("It is gone")?;
        match k {
            1 => {
                let all = self.mapping_spots();
                let name = |i: usize| {
                    let m = all.get(i).and_then(|s| self.mapping(s));
                    let text = m.map_or("It is gone".into(), |m| {
                        format!("{}: {}", m.from.signal.name(), self.goal_name(m))
                    });
                    choices::Row::new(format!("{} {text}", i + 1)).id(i as u64)
                };
                self.control.page.mapping = choices::pick(at, d, n, name)?;
            }
            2 => {
                // To another place, as one that has just been learned there.
                let to = choices::turn(&Scope::ALL, &spot.scope, d, |s| s.name())?;
                let before = std::mem::replace(&mut self.control.scope, to);
                let moved = self.mapping_add(m);
                self.control.scope = before;
                let moved = moved?;
                self.mapping_remove(&spot)?;
                let all = self.mapping_spots();
                let same = |s: &Spot| (s.scope, &s.profile) == (moved.scope, &moved.profile);
                self.control.page.mapping = all.iter().rposition(same).unwrap_or(0);
                self.status = format!("Kept in: {}", to.name());
            }
            3 => {
                self.mapping_remove(&spot)?;
                self.status = "Mapping removed   •   Ctrl+Z brings back a project's".into();
            }
            4 => {
                let name = self.goal_name(&m);
                self.control_learn_goal(m.to.clone(), name)?;
            }
            5 => {
                let ports: Vec<_> = self.control.ports.all().into_iter().map(|p| p.0).collect();
                let now = Some(m.from.port.clone()).filter(|p| !p.is_empty());
                let port = choices::maybe(&ports, &now, d, "Any", |p| self.port_name(p))?;
                let port = port.unwrap_or_default();
                self.mapping_change(&spot, |m| m.from.port = port);
            }
            6 => {
                let next = channel(m.from.channel, d, "Any")?;
                self.mapping_change(&spot, |m| m.from.channel = next);
            }
            7 => {
                let relative = matches!(m.from.signal, Signal::Cc(_));
                let at = Reading::ALL.iter().position(|r| *r == m.reading);
                let fits = |i: usize| relative || Reading::ALL[i].steps(1).is_none();
                let row = |i: usize| {
                    let why = (!fits(i)).then_some("Only a controller can send steps up and down");
                    choices::Row::new(Reading::ALL[i].name()).refused(why)
                };
                let (now, n) = (at.unwrap_or(0), Reading::ALL.len());
                let step = || Ok(choices::pass(now, d, n, fits).unwrap_or(now));
                let reading = Reading::ALL[choices::choose(at, n, row, step)?];
                self.mapping_change(&spot, |m| m.reading = reading);
            }
            8 => {
                let name = self.goal_name(&m);
                self.status = format!("{} moves {name}", m.from.signal.name());
            }
            9 => {
                let track = self.now.track;
                let goal = match &m.to {
                    Goal::Selected(p) => {
                        let id = self.track_identity(track)?;
                        Goal::Track(id, p.clone())
                    }
                    Goal::Track(_, p) => Goal::Selected(p.clone()),
                    _ => anyhow::bail!("Only parameters of a track can follow the selection"),
                };
                self.mapping_change(&spot, |m| m.to = goal);
            }
            10 | 11 => self.mapping_change(&spot, |m| {
                let end = if k == 10 { &mut m.low } else { &mut m.high };
                *end = ((*end * 20.).round() / 20. + d as f32 * 0.05).clamp(0., 1.);
            }),
            12 => self.mapping_change(&spot, |m| m.invert ^= true),
            13 => {
                let to = choices::turn(&Takeover::ALL, &m.takeover, d, |t| t.name())?;
                self.mapping_change(&spot, |m| m.takeover = to);
                self.status = match to {
                    Takeover::Jump => "The parameter jumps to the control",
                    Takeover::Pickup => "The control has to reach the value before it moves it",
                    Takeover::Scale => "Both move until they meet at an end",
                }
                .into();
            }
            _ => {}
        }
        Ok(())
    }
    /// The identity that a track keeps wherever it is moved.
    fn track_identity(&mut self, track: usize) -> Result<u16> {
        let t = self
            .now
            .session
            .tracks
            .get(track)
            .context("Select a track")?;
        if t.lane.routing.id == 0 {
            let base = self.now.clone();
            audio::routing::track_key(&mut self.now.session, track)?;
            self.commit(base);
        }
        Ok(self.now.session.tracks[track].lane.routing.id)
    }

    fn track_tools(&self, all: &mut Vec<Tool>) {
        let none = session::control::Midi::default();
        let t = self.now.session.tracks.get(self.now.track);
        let m = t.map_or(&none, |t| &t.lane.midi);
        let g = "Track MIDI";
        let port = |id: &str| self.port_name(id);
        let from = match (&m.input.port, m.input.off) {
            (_, true) => "Nothing".into(),
            (None, _) => "All inputs".into(),
            (Some(id), _) => port(id),
        };
        all.push(tool(g, "Notes from", from, m.input != none.input));
        let channel = m
            .input
            .channel
            .map_or("All".into(), |c| (c + 1).to_string());
        all.push(tool(g, "From channel", channel, m.input.channel.is_some()));
        all.push(tool(g, "All notes off", self.key_text("midi.panic"), false));
        let o = m.output.as_ref();
        let or = |s: Option<String>| s.unwrap_or_else(|| "-".into());
        let s = "Send notes to";
        let to = o.map_or("Built-in".into(), |o| port(&o.port));
        all.push(tool(s, "Port", to, o.is_some()));
        all.push(tool(
            s,
            "Channel",
            or(o.map(|o| (o.channel + 1).to_string())),
            false,
        ));
        let spread = o.map(|o| match o.members {
            0 => "One channel".into(),
            n => format!("MPE {n}"),
        });
        all.push(tool(
            s,
            "Expression",
            or(spread),
            o.is_some_and(|o| o.members > 0),
        ));
        all.push(tool(
            s,
            "Bend range",
            or(o.map(|o| o.bend.to_string())),
            false,
        ));
        let program = o.map(|o| o.program.map_or("Off".into(), |p| (p + 1).to_string()));
        let s = "Its sound";
        all.push(tool(
            s,
            "Program",
            or(program),
            o.is_some_and(|o| o.program.is_some()),
        ));
        let bank = o.map(|o| o.bank.map_or("Off".into(), |b| b.to_string()));
        all.push(tool(
            s,
            "Bank",
            or(bank),
            o.is_some_and(|o| o.bank.is_some()),
        ));
        let cc = o.and_then(|o| {
            o.controls
                .get(self.control.page.cc.min(o.controls.len().max(1) - 1))
        });
        let number = o.map(|_| cc.map_or("None".into(), |c| format!("CC {}", c.0)));
        all.push(tool(s, "Controller", or(number), cc.is_some()));
        all.push(tool(s, "Its value", or(cc.map(|c| c.1.to_string())), false));
        all.push(tool(s, "Add or remove", "Controller", false));
        let s = "Audio return";
        let input = o.map(|o| match o.audio {
            None => "Off".into(),
            Some(n) => return_name(n),
        });
        let on = o.is_some_and(|o| o.audio.is_some());
        all.push(tool(s, "Input", or(input), on));
        let heard = self.control.listen.is_some();
        all.push(tool(s, "Listen", yes(heard), heard));
        let take = self.recording();
        all.push(tool(
            s,
            "Record return",
            if take { "Stop" } else { "Start" },
            take,
        ));
        let late = o.map(|o| {
            let setup = self.control.ports.setups.get(&o.port);
            format!("{:+.0} ms", setup.map_or(0., |s| s.latency))
        });
        all.push(tool(s, "Late by", or(late), false));
        let [low, high] = m.input.keys.unwrap_or(In::KEYS);
        let [soft, loud] = m.input.force.unwrap_or(In::FORCE);
        let s = PART;
        let key = piano::name;
        all.push(tool(s, "Lowest key", key(low), low > In::KEYS[0]));
        all.push(tool(s, "Highest key", key(high), high < In::KEYS[1]));
        all.push(tool(s, "Softest", soft, soft > In::FORCE[0]));
        all.push(tool(s, "Loudest", loud, loud < In::FORCE[1]));
    }
    fn track_change(
        &mut self,
        status: &str,
        edit: impl FnOnce(&mut session::control::Midi) -> Result<()>,
    ) -> Result<()> {
        let track = self.now.track;
        ensure!(
            track < self.now.session.tracks.len(),
            "Select a track first"
        );
        let base = self.now.clone();
        let bpm = base.session.pace();
        let t = &mut self.now.session.tracks[track];
        // What sends notes needs a place for them, also beside audio.
        let done = edit(&mut t.lane.midi).and_then(|_| {
            if t.lane.midi.output.is_some() && !t.takes_notes() {
                t.make_room(session::mixed::Kind::Notes, bpm)?;
                t.lane.rest.instrument = false;
            }
            Ok(())
        });
        if let Err(e) = done {
            self.now = base;
            return Err(e);
        }
        let same = base.session.tracks[track].lane.midi == self.now.session.tracks[track].lane.midi;
        if !same {
            self.commit(base);
            self.rebuild()?;
            self.control_connect()?;
        }
        if !status.is_empty() {
            self.status = status.into();
        }
        Ok(())
    }
    /// What the notes of a track can come from, and what they come from now.
    pub(in crate::studio) fn note_ports(
        &self,
        input: &In,
    ) -> (Vec<(From, choices::Row)>, Option<usize>) {
        let mut all = vec![(From::All, choices::Row::new("All ports"))];
        all.extend(self.control.ports.all().into_iter().map(|(id, name, _)| {
            (From::Port(id), choices::Row::new(name).within("Ports"))
        }));
        all.push((From::Nothing, choices::Row::new("No notes").within("Nothing")));
        let now = match (&input.port, input.off) {
            (_, true) => From::Nothing,
            (None, _) => From::All,
            (Some(id), _) => From::Port(id.clone()),
        };
        let at = all.iter().position(|x| x.0 == now);
        (all, at)
    }
    /// Take the notes of a track from there.
    pub(in crate::studio) fn note_port_put(&mut self, track: usize, from: From) -> Result<()> {
        let was = std::mem::replace(&mut self.now.track, track);
        let done = self.track_change("", |m| {
            m.input.off = from == From::Nothing;
            m.input.port = match from {
                From::Port(id) => Some(id),
                _ => None,
            };
            Ok(())
        });
        self.now.track = was;
        done
    }
    fn output_change(
        &mut self,
        status: &str,
        edit: impl FnOnce(&mut Output) -> Result<()>,
    ) -> Result<()> {
        self.track_change(status, |m| {
            edit(
                m.output
                    .as_mut()
                    .context("Choose a port for the notes first")?,
            )
        })
    }
    pub(in crate::studio) fn track_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let ports: Vec<_> = self.control.ports.all().into_iter().map(|p| p.0).collect();
        match k {
            1 => {
                let track = self.now.track;
                let t = self.now.session.tracks.get(track);
                let input = t.context("Select a track first")?.lane.midi.input.clone();
                let (all, now) = self.note_ports(&input);
                let step = || Ok(around(now.unwrap_or(0), d, all.len()));
                let at = choices::choose(now, all.len(), |i| all[i].1.clone(), step)?;
                self.note_port_put(track, all[at].0.clone())
            }
            2 => self.track_change("", |m| {
                m.input.channel = channel(m.input.channel, d, "All channels")?;
                Ok(())
            }),
            3 => self.panic(),
            4 => {
                let t = self.now.session.tracks.get(self.now.track);
                let t = t.context("Select a track first")?;
                ensure!(!ports.is_empty(), "No MIDI port found in /dev/snd");
                let now = t.lane.midi.output.as_ref().map(|o| o.port.clone());
                let name = |p: &String| self.port_name(p);
                let port = choices::maybe(&ports, &now, d, "None", name)?;
                if let Some(p) = &port {
                    self.instrument_port(p);
                }
                let status = match &port {
                    Some(p) => format!("Notes go to {}", self.port_name(p)),
                    None => "The track plays its own instrument again".into(),
                };
                let old = now.filter(|old| port.as_ref() != Some(old));
                self.track_change(&status, |m| {
                    m.output = port.map(|port| Output {
                        port,
                        ..m.output.take().unwrap_or_default()
                    });
                    Ok(())
                })?;
                // A port that was only passed by is not kept open.
                let used = |old: &String| {
                    let mut tracks = self.now.session.tracks.iter();
                    tracks.any(|t| t.lane.midi.output.as_ref().is_some_and(|o| o.port == *old))
                };
                if let Some(old) = old.filter(|o| !used(o)) {
                    self.control.ports.setup_mut(&old).roles.instrument = false;
                    self.control_store();
                }
                Ok(())
            }
            5 => self.output_change("", |o| {
                let name = |i: usize| format!("Channel {}", i + 1);
                o.channel = choices::pick(o.channel.into(), d, 16, name)? as u8;
                Ok(())
            }),
            6 => self.output_change("", |o| {
                let was = o.members;
                let name = |i: usize| match i {
                    0 => "Off".to_string(),
                    n => n.to_string(),
                };
                o.members = choices::pick(o.members.into(), d, 16, name)? as u8;
                // The usual ranges of both ways.
                if (was == 0) != (o.members == 0) {
                    o.bend = if o.members == 0 { 2 } else { 48 };
                }
                Ok(())
            }),
            7 => self.output_change("", |o| {
                o.bend = step(o.bend, d, 1, 96);
                Ok(())
            }),
            8 => self.output_change("", |o| {
                let all: Vec<u8> = (0..128).collect();
                let name = |p: &u8| (p + 1).to_string();
                o.program = choices::maybe(&all, &o.program, d, "Off", name)?;
                Ok(())
            }),
            9 => self.output_change("", |o| {
                let at = o.bank.map_or(0, |b| b as i32 + 1) + d;
                o.bank = (at.clamp(0, 16384) as u16).checked_sub(1);
                Ok(())
            }),
            10 => {
                let o = self.output()?;
                ensure!(!o.controls.is_empty(), "Add a controller first");
                let name = |i: usize| auto::control_name(o.controls[i].0);
                let now = self.control.page.cc;
                self.control.page.cc = choices::pick(now, d, o.controls.len(), name)?;
                Ok(())
            }
            11 => {
                let at = self.control.page.cc;
                let cc = self
                    .output()?
                    .controls
                    .get(at)
                    .context("Add a controller first")?
                    .0;
                let owner = Owner::Track(self.now.track);
                let now = self.param_now(owner, &Param::Control(cc)).unwrap_or(0.);
                let v = (now + d as f32 / 127.).clamp(0., 1.);
                self.control_set(Aim::Param(owner, Param::Control(cc)), v, Duration::ZERO);
                Ok(())
            }
            12 => {
                let at = self.control.page.cc;
                let mut place = at;
                self.output_change("", |o| {
                    if d < 0 {
                        ensure!(at < o.controls.len(), "There is no controller to remove");
                        o.controls.remove(at);
                        place = at.saturating_sub(1);
                        return Ok(());
                    }
                    // The ones most instruments have come first.
                    let usual = [1u8, 7, 10, 11, 74, 71, 73, 72, 75, 5, 91, 93];
                    let free = |c: &u8| o.controls.iter().all(|x| x.0 != *c);
                    let cc = usual.into_iter().chain(12..120).find(free);
                    o.controls
                        .push((cc.context("All controllers are here")?, 64));
                    place = o.controls.len() - 1;
                    Ok(())
                })?;
                self.control.page.cc = place;
                self.status = "Controllers can be automated and learned like any parameter".into();
                Ok(())
            }
            13 => self.output_change("", |o| {
                let all: Vec<u8> = (0..17).collect();
                o.audio = choices::maybe(&all, &o.audio, d, "Off", |a| return_name(*a))?;
                Ok(())
            }),
            14 => self.listen_return(),
            15 => self.record_return(),
            16 => {
                let port = self.output()?.port.clone();
                let s = self.control.ports.setup_mut(&port);
                s.latency = (s.latency + d as f32).clamp(-ports::LATENCY, ports::LATENCY);
                self.control_store();
                self.control_connect()
            }
            17..=20 => self.track_change("", |m| {
                let (range, all) = match k {
                    17 | 18 => (&mut m.input.keys, In::KEYS),
                    _ => (&mut m.input.force, In::FORCE),
                };
                let [low, high] = range.unwrap_or(all);
                let next = match k % 2 {
                    1 => [step(low, d, all[0].into(), high.into()), high],
                    _ => [low, step(high, d, low.into(), all[1].into())],
                };
                *range = Some(next).filter(|r| *r != all);
                Ok(())
            }),
            _ => Ok(()),
        }
    }
    fn output(&self) -> Result<&Output> {
        let t = self.now.session.tracks.get(self.now.track);
        let o = t.and_then(|t| t.lane.midi.output.as_ref());
        o.context("Choose a port for the notes first")
    }
    /// Which inputs a track's instrument comes back on, as the recorder
    /// counts them: a pair, or one of several.
    fn return_config(&self) -> Result<(audio::AudioConfig, Option<usize>)> {
        let input = self.output()?.audio;
        let input = input.context("Choose the input its sound comes back on")?;
        let config = audio::AudioConfig {
            channels: input as u16,
            ..self.panel.io.clone()
        };
        Ok((config, (input as usize).checked_sub(1)))
    }
    /// Hear the instrument, without recording it.
    fn listen_return(&mut self) -> Result<()> {
        if self.control.listen.take().is_some() {
            self.status = "No longer listening to the input".into();
            return Ok(());
        }
        ensure!(!self.recording(), commands::TAKING);
        let (_, only) = self.return_config()?;
        let picks = only.map_or(vec![0, 1], |c| vec![c]);
        let rig = self.rig();
        let mut line = audio::takes::Line::through(&rig, picks[picks.len() - 1] + 1)?;
        let mut plain = crate::session::import_rest()?;
        plain.lane.volume = 1.;
        let s = Session {
            tracks: vec![plain],
            master: 1.,
            chosen: self.now.session.chosen,
            ..Session::default()
        };
        let roll = audio::takes::Roll {
            live: vec![0],
            stand: true,
            ..Default::default()
        };
        let play = Playback::on(&rig, &s.still(0), 0, false, None, roll)?;
        let voice = Listened {
            track: audio::track_number(&s, 0),
            picks,
        };
        let heard = Listening::open(&mut line, play.keys(), s.chosen, vec![voice])?;
        heard.gate(0, true);
        self.control.listen = Some(Return { heard, line, play });
        self.status = "Listening to the input   •   It plays beside the mix".into();
        Ok(())
    }
    /// Record the instrument while the song plays, on a track of its own.
    fn record_return(&mut self) -> Result<()> {
        if self.recording() {
            return self.toggle_record();
        }
        let (_, only) = self.return_config()?;
        let name = &self.now.session.tracks[self.now.track].lane.name;
        let name = format!("{name} audio").chars().take(80).collect();
        self.control.listen = None;
        self.record_new(
            name,
            match only {
                Some(n) => session::takes::Input::Mono(n as u8),
                None => session::takes::Input::Pair(0),
            },
        )?;
        self.status = "Recording the instrument   •   R or Space to finish".into();
        Ok(())
    }

    pub(in crate::studio) fn control_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let kind = self.control.page.open.context("Open its page first")?;
        if k == 0 {
            let to = choices::turn(&KINDS, &kind, d, |k| k.title())?;
            self.open_control(to)?;
            self.panel.focus = Some(0);
            return Ok(());
        }
        match kind {
            Kind::Ports => self.port_tool(k, d),
            Kind::Mappings => self.mapping_tool(k, d),
            Kind::Remote => self.remote_tool(k, d),
            Kind::Track => self.track_tool(k, d),
            Kind::Controllers => self.station_tool(k, d),
            Kind::Network => self.network_tool(k, d),
        }
    }
    /// The parameter behind a control of these pages.
    pub(in crate::studio) fn control_param(&self, k: usize) -> Option<(Owner, Param)> {
        let param = match self.control.page.open? {
            Kind::Track if k == 11 => {
                let cc = self.output().ok()?.controls.get(self.control.page.cc)?;
                Param::Control(cc.0)
            }
            Kind::Remote => return self.remote_param(k),
            _ => return None,
        };
        Some((Owner::Track(self.now.track), param))
    }
}

/// How the channels of a file are read.
const READINGS: [&str; 3] = ["As they say", "Always", "Never"];
/// The input of the device that a hardware instrument comes back on: a pair
/// at first, and one channel alone after that.
fn return_name(input: u8) -> String {
    match input {
        0 => "Stereo".into(),
        n => format!("Input {n}"),
    }
}
const ZONES: [&str; 5] = ["Off", "MPE lower", "MPE upper", "MPE both", "One per note"];
fn zone_kind(z: &Zones) -> usize {
    match (z.lower.is_some(), z.upper.is_some(), z.each) {
        (true, false, _) => 1,
        (false, true, _) => 2,
        (true, true, _) => 3,
        (_, _, 1..) => 4,
        _ => 0,
    }
}
fn zone_name(z: &Zones) -> &'static str {
    ZONES[zone_kind(z)]
}
fn zones_of(kind: usize) -> Zones {
    let half = Some(Zone {
        members: 7,
        ..Zone::default()
    });
    let whole = Some(Zone::default());
    let mut z = Zones::default();
    match kind {
        1 => z.lower = whole,
        2 => z.upper = whole,
        3 => (z.lower, z.upper) = (half, half),
        4 => z.each = 48,
        _ => {}
    }
    z
}
