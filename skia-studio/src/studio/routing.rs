// SPDX-License-Identifier: GPL-3.0-or-later
//! Buses, sends and sidechains for the selected track and the selected bus.
//! The first card is constant and its Page control chooses the other three.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Param},
        routing::{self, Bus, Dynamics, Key, Mode, Output, Routing, Send},
        sound::{Kind, Module, Patch, PRESETS},
    },
    bridge::Tool,
};

const PAGES: [&str; 6] = ["Track", "Bus", "Dynamics", "Effects", "Meters", "Listening"];
/// The page of who listens to whom.
pub(super) const LISTENERS: usize = 5;
const NAMES: [&str; 12] = [
    "Group", "Return", "Drums", "Bass", "Music", "Vocals", "Effects", "Reverb", "Delay",
    "Parallel", crate::lang::twice::KEYED_BY, "Bus",
];

/// What the page is looking at. Undo can shrink the routing, so every index
/// is clamped where it is used.
#[derive(Default)]
pub(super) struct Editor {
    page: usize,
    bus: usize,
    /// Dynamics page: edit the bus instead of the track.
    on_bus: bool,
    /// Destination of the selected bus's own send.
    target: usize,
    module: usize,
    param: usize,
}
impl Editor {
    pub(super) fn bus(&self, r: &Routing) -> Option<usize> {
        r.buses.len().checked_sub(1).map(|n| self.bus.min(n))
    }
    /// Whether the pages that know both are about the bus.
    pub fn about_bus(&self) -> bool {
        self.on_bus
    }
    pub fn about_other(&mut self, r: &Routing) -> Result<()> {
        ensure!(self.on_bus || !r.buses.is_empty(), "Add a bus first");
        self.on_bus = !self.on_bus;
        Ok(())
    }
    /// Show a page for a bus, or for the track.
    pub fn about(&mut self, bus: Option<usize>, page: usize) {
        (self.on_bus, self.page) = (bus.is_some(), page);
        self.bus = bus.unwrap_or(self.bus);
    }
    fn module(&self, p: &Patch) -> Option<(usize, usize)> {
        let at = p.len().checked_sub(1).map(|n| self.module.min(n))?;
        let n = p.module(at)?.params.len();
        Some((at, self.param.min(n.saturating_sub(1))))
    }
}

/// The track or bus whose settings are being edited.
#[derive(Clone, Copy)]
enum Owner {
    Track(usize),
    Bus(usize),
}
impl Owner {
    fn parts(self, s: &mut Session) -> Result<(&mut Output, &mut Vec<Send>, &mut Dynamics)> {
        Ok(match self {
            Self::Track(i) => {
                let c = &mut s.tracks.get_mut(i).context("Choose a track")?.lane.routing;
                (&mut c.output, &mut c.sends, &mut c.dynamics)
            }
            Self::Bus(i) => {
                let b = s.routing.buses.get_mut(i).context("Add a bus first")?;
                (&mut b.output, &mut b.sends, &mut b.dynamics)
            }
        })
    }
}

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
fn percent(v: f32) -> String {
    told!("{number:.0}%", number = v * 100.)
}
/// Move in whole hundredths so repeated clicks land back where they began.
fn nudge(v: f32, d: i32, min: f32, max: f32) -> f32 {
    ((v * 100.).round() + (d * 5) as f32).clamp(min * 100., max * 100.) / 100.
}
/// Doubling every other step suits times and ratios.
fn scale(v: f32, d: i32, min: f32, max: f32) -> f32 {
    (v * 2f32.xpowf(d as f32 / 2.)).clamp(min, max)
}
fn decibels(v: f32) -> String {
    if v < 1e-3 {
        say("-inf dB").into()
    } else {
        told!("{level:.1} dB", level = 20. * v.log10())
    }
}
fn show_key(s: &Session, key: Key) -> String {
    match key {
        Key::None => say("None").into(),
        // Only what has a source of its own has these.
        Key::Input(jack) => told!("Input {jack}", jack = jack.label()),
        Key::Own => say("Own chain").into(),
        Key::Bus(id) => s
            .routing
            .bus(id)
            .map_or(say("Missing").into(), |b| b.name.clone()),
        Key::Track(id) => s
            .tracks
            .iter()
            .find(|t| t.lane.routing.id == id)
            .map_or(say("Missing").into(), |t| t.lane.name.clone()),
    }
}
/// Name a new bus after how many there are, without repeating a name.
fn fresh(r: &Routing, word: &str) -> String {
    (1..)
        .map(|n| told!("{word} {n}", word = known(word), n))
        .find(|name| r.buses.iter().all(|b| b.name != *name))
        .unwrap()
}
/// Step to the next choice that does not feed the routing back into itself.
fn choose<T: Copy + PartialEq>(
    s: &mut Session,
    all: &[T],
    now: T,
    d: i32,
    set: impl Fn(&mut Session, T) -> Result<()>,
) -> Result<()> {
    let at = all.iter().position(|v| *v == now).unwrap_or(0);
    for n in 1..all.len() as i32 {
        let mut draft = s.clone();
        set(&mut draft, all[cycle(at, d * n, all.len())])?;
        if routing::check(&draft).is_ok() {
            *s = draft;
            return Ok(());
        }
    }
    bail!("Nothing else can be chosen without feedback")
}
fn choose_output(s: &mut Session, owner: Owner, ports: &[Output], d: i32) -> Result<()> {
    let mut all = vec![Output::Master];
    all.extend(s.routing.buses.iter().map(|b| Output::Bus(b.id)));
    all.push(Output::Off);
    all.extend(ports);
    let now = *owner.parts(s)?.0;
    choose(s, &all, now, d, |s, v| {
        *owner.parts(s)?.0 = v;
        Ok(())
    })
}
/// Level, tap and removal of one send. A first left click creates it.
fn edit_send(s: &mut Session, owner: Owner, bus: u16, k: usize, d: i32) -> Result<()> {
    let sends = owner.parts(s)?.1;
    let at = sends.iter().position(|x| x.bus == bus);
    match (k, at) {
        (0, Some(i)) => sends[i].level = nudge(sends[i].level, d, 0., routing::MAX_GAIN),
        (0, None) => {
            ensure!(d > 0, "Left click to add this send");
            ensure!(
                sends.len() < routing::MAX_SENDS,
                "Up to {what} sends",
                what = routing::MAX_SENDS
            );
            sends.push(Send {
                bus,
                level: 0.5,
                pre: false,
            });
        }
        (1, Some(i)) => sends[i].pre = !sends[i].pre,
        (2, Some(i)) => {
            sends.remove(i);
        }
        _ => bail!("Add this send first"),
    }
    Ok(())
}
fn send_tools(group: &'static str, sends: &[Send], bus: Option<u16>) -> [Tool; 3] {
    let send = sends.iter().find(|s| Some(s.bus) == bus);
    [
        tool(
            group,
            "Level",
            send.map_or(say("Add").into(), |s| percent(s.level)),
            send.is_some_and(|s| s.level > 0.),
        ),
        tool(
            group,
            "Tap",
            send.map_or("None", |s| if s.pre { "Pre fader" } else { "Post fader" }),
            send.is_some_and(|s| s.pre),
        ),
        tool(group, "Remove send", "", false),
    ]
}

impl Studio {
    /// The parameter that control `k` sets, and whose it is.
    pub(super) fn routing_param(&self, k: usize) -> Option<(auto::Owner, Param)> {
        let (r, e) = (&self.now.session.routing, &self.routing);
        let track = auto::Owner::Track(self.now.track);
        let bus = e.bus(r).map(|i| &r.buses[i]);
        let owner = bus.map(|b| auto::Owner::Bus(b.id));
        Some(match (e.page % PAGES.len(), k) {
            (0, 9) => (track, Param::Send(bus?.id)),
            (0, 13) => (track, Param::Volume),
            (0, 14) => (track, Param::Mute),
            (1, 5) => (owner?, Param::Volume),
            (1, 6) => (owner?, Param::Balance),
            (1, 9) => {
                let to = r.buses.get(e.target % r.buses.len().max(1))?;
                (owner?, Param::Send(to.id))
            }
            (1, 12) => (owner?, Param::Mute),
            (2, 8 | 9 | 10 | 12 | 13) => {
                let which = match k {
                    8 => auto::Response::Threshold,
                    9 => auto::Response::Ratio,
                    10 => auto::Response::Range,
                    12 => auto::Response::Attack,
                    _ => auto::Response::Release,
                };
                let owner = if e.on_bus { owner? } else { track };
                (owner, Param::Sidechain(which))
            }
            (3, 8..=11) => {
                let p = &bus?.effects;
                let (at, param) = e.module(p)?;
                let m = p.module(at)?;
                let param = Param::Module {
                    module: m.id,
                    kind: m.kind,
                    param: param as u8,
                };
                (owner?, param)
            }
            _ => return None,
        })
    }

    fn route_name(&self, o: Output) -> String {
        match o {
            Output::Off => say("Off").into(),
            o => self.output_name(o),
        }
    }
    /// The bus that the page is about, if it is about one.
    pub(super) fn routing_owner(&self) -> Option<auto::Owner> {
        let (r, e) = (&self.now.session.routing, &self.routing);
        let bus = match e.page % PAGES.len() {
            1 | 3 => true,
            2 => e.on_bus,
            _ => false,
        };
        let at = e.bus(r).filter(|_| bus)?;
        Some(auto::Owner::Bus(r.buses[at].id))
    }
    pub(super) fn routing_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let Some(track) = s.tracks.get(self.now.track) else {
            return vec![];
        };
        let (l, c, r, e) = (&track.lane, &track.lane.routing, &s.routing, &self.routing);
        let page = e.page % PAGES.len();
        let at = e.bus(r);
        let bus = at.map(|i| &r.buses[i]);
        let name = |b: Option<&Bus>| b.map_or(say("None").to_string(), |b| b.name.clone());
        let none = || say("None").to_string();
        let meters = self.handplay.sounding(&self.play).map(|p| p.routing());
        let level = |i: usize| {
            meters.map_or("—".to_string(), |m| {
                let [l, r, _] = m.bus(i);
                decibels(l.max(r))
            })
        };
        let mut out = vec![
            tool("Routing", "Page", PAGES[page], false),
            tool("Routing", "Bus", name(bus), false),
            tool("Routing", "Bus level", at.map_or_else(none, level), false),
            tool("Routing", "Add or remove", r.buses.len(), false),
        ];
        match page {
            0 => {
                out.extend([
                    tool(
                        "Track output",
                        "Output",
                        self.route_name(c.output),
                        c.output != Output::Master,
                    ),
                    tool("Track output", "New group", "Route here", false),
                    tool("Track output", "New return", "Send here", false),
                    tool("Track output", "Reset routing", "", false),
                    tool("Track send", "Send to", name(bus), false),
                ]);
                out.extend(send_tools("Track send", &c.sends, bus.map(|b| b.id)));
                out.extend([
                    tool("Track", "Track", &l.name, false),
                    tool("Track", "Volume", percent(l.volume as f32), false),
                    tool("Track", "Mute", if l.mute { "On" } else { "Off" }, l.mute),
                    tool("Track", "Solo", if l.solo { "On" } else { "Off" }, l.solo),
                ]);
            }
            1 => {
                let on = |v: Option<bool>| match v {
                    None => "None",
                    Some(true) => "On",
                    Some(false) => "Off",
                };
                let (mute, solo) = (bus.map(|b| b.mute), bus.map(|b| b.solo));
                let target = r.buses.get(e.target % r.buses.len().max(1));
                out.extend([
                    tool(
                        "Bus",
                        "Output",
                        bus.map_or_else(none, |b| self.route_name(b.output)),
                        bus.is_some_and(|b| b.output != Output::Master),
                    ),
                    tool(
                        "Bus",
                        "Gain",
                        bus.map_or_else(none, |b| percent(b.gain)),
                        false,
                    ),
                    tool(
                        "Bus",
                        "Pan",
                        bus.map_or_else(none, |b| told!("{pan:+.0}", pan = b.pan * 100.)),
                        false,
                    ),
                    tool("Bus", "Name", name(bus), false),
                    tool("Bus send", "Send to", name(target), false),
                ]);
                out.extend(send_tools(
                    "Bus send",
                    bus.map_or(&[], |b| &b.sends),
                    target.map(|b| b.id),
                ));
                out.extend([
                    tool("Bus state", "Mute", on(mute), mute == Some(true)),
                    tool("Bus state", "Solo", on(solo), solo == Some(true)),
                    tool(
                        "Bus state",
                        "Move",
                        at.map_or_else(none, |i| told!("{number} of {buses}", number = i + 1, buses = r.buses.len())),
                        false,
                    ),
                    tool("Bus state", "Reset mix", "", false),
                ]);
            }
            2 => {
                let d = if e.on_bus {
                    bus.map(|b| b.dynamics)
                } else {
                    Some(c.dynamics)
                };
                let show = |f: &dyn Fn(Dynamics) -> String| d.map_or_else(none, f);
                let reduction = meters.map(|m| match (e.on_bus, at) {
                    (true, Some(i)) => m.bus(i)[2],
                    (true, None) => 0.,
                    _ => m.track(self.now.track),
                });
                out.extend([
                    tool(
                        "Sidechain",
                        "Apply to",
                        if e.on_bus { name(bus) } else { l.name.clone() },
                        e.on_bus,
                    ),
                    tool(
                        "Sidechain",
                        crate::lang::twice::arm::KEYED_BY,
                        show(&|d| show_key(s, d.key)),
                        d.is_some_and(|d| d.key != Key::None),
                    ),
                    tool(
                        "Sidechain",
                        "Key tap",
                        show(&|d| say(if d.pre { "Pre fader" } else { "Post fader" }).into()),
                        d.is_some_and(|d| d.pre),
                    ),
                    tool(
                        "Sidechain",
                        "Mode",
                        show(&|d| {
                            say(match d.mode {
                                Mode::Compress => "Compress",
                                Mode::Gate => "Gate",
                                Mode::Duck => "Duck",
                            })
                            .into()
                        }),
                        false,
                    ),
                    tool(
                        "Response",
                        "Threshold",
                        show(&|d| match d.mode {
                            Mode::Duck => say("None").into(),
                            _ => told!("{threshold_db:.0} dB", threshold_db = d.threshold_db),
                        }),
                        false,
                    ),
                    tool(
                        "Response",
                        "Ratio",
                        show(&|d| told!("{ratio:.1}:1", ratio = d.ratio)),
                        false,
                    ),
                    tool(
                        "Response",
                        "Range",
                        show(&|d| told!("{range_db:.0} dB", range_db = d.range_db)),
                        false,
                    ),
                    tool("Response", "Reset response", "", false),
                    tool(
                        "Timing",
                        "Attack",
                        show(&|d| told!("{attack_ms:.1} ms", attack_ms = d.attack_ms)),
                        false,
                    ),
                    tool(
                        "Timing",
                        "Release",
                        show(&|d| told!("{release_ms:.0} ms", release_ms = d.release_ms)),
                        false,
                    ),
                    tool(
                        "Timing",
                        "Reduction",
                        reduction.map_or("—".into(), |v| told!("{v:.1} dB", v)),
                        reduction.is_some_and(|v| v > 0.1),
                    ),
                    tool("Timing", "Remove key", "", false),
                ]);
            }
            3 => {
                let p = bus.map(|b| &b.effects);
                let focus = p.and_then(|p| e.module(p));
                let module = p
                    .zip(focus)
                    .and_then(|(p, (i, k))| Some((i, k, p.module(i)?)));
                let spec = module.map(|(_, k, m)| &m.kind.specs()[k]);
                let value = module
                    .zip(spec)
                    .map_or_else(none, |((_, k, m), s)| s.show(m.params[k]));
                let count = p.map_or(0, Patch::len);
                let on = p.is_some_and(|p| p.enabled);
                let preset = p.and_then(|p| (0..PRESETS.len()).find(|&i| *p == Patch::preset(i)));
                out.extend([
                    tool("Bus effects", "Effects", if on { "On" } else { "Off" }, on),
                    tool(
                        "Bus effects",
                        "Module",
                        module.map_or_else(none, |(i, _, m)| told!("{number} {what}", number = i + 1, what = m.title())),
                        false,
                    ),
                    tool(
                        "Bus effects",
                        "Type",
                        module.map_or(say("None").into(), |(.., m)| m.title()),
                        false,
                    ),
                    tool("Bus effects", "Add or remove module", count, false),
                    tool(
                        "Module",
                        "Parameter",
                        spec.map_or("None", |s| s.name),
                        false,
                    ),
                    tool("Module", "Coarse", &value, false),
                    tool("Module", "Fine", &value, false),
                    tool("Module", "Reset value", "", false),
                    tool(
                        "Chain",
                        "Power",
                        module.map_or("None", |(.., m)| if m.on { "On" } else { "Off" }),
                        module.is_some_and(|(.., m)| m.on),
                    ),
                    tool(
                        "Chain",
                        "Move module",
                        module.map_or_else(none, |(i, ..)| told!("{number} of {count}", number = i + 1, count)),
                        false,
                    ),
                    tool(
                        "Chain",
                        "Factory sound",
                        preset.map_or("Custom", |i| PRESETS[i]),
                        false,
                    ),
                    tool("Chain", "Copy track sound", "", false),
                ]);
            }
            LISTENERS => out.extend(self.listeners_page()),
            _ => {
                for i in 0..12 {
                    let b = r.buses.get(self.first_meter() + i);
                    let mut t = tool(
                        ["Levels", "More levels", "Other levels"][i / 4],
                        name(b),
                        b.map_or(String::new(), |_| level(self.first_meter() + i)),
                        b.is_some() && at == Some(self.first_meter() + i),
                    );
                    if b.is_none() {
                        t.label = "—".into();
                    }
                    out.push(t);
                }
            }
        }
        out
    }
    /// Meters show twelve buses at a time, following the selected one.
    fn first_meter(&self) -> usize {
        let at = self.routing.bus(&self.now.session.routing);
        at.unwrap_or(0) / 12 * 12
    }

    /// Let the page of buses be about this one.
    pub(super) fn bus_show(&mut self, at: usize) {
        (self.routing.bus, self.routing.module, self.routing.param) = (at, 0, 0);
    }
    /// Apply control `k`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn routing_tool(&mut self, k: usize, d: i32) -> Result<()> {
        // A drag in progress owns its own undo step.
        self.release()?;
        ensure!(k < 16, "Unknown routing control");
        let d = d.signum();
        let i = self.now.track;
        let s = &self.now.session;
        ensure!(i < s.tracks.len(), "Choose a track");
        let buses = s.routing.buses.len();
        let at = self.routing.bus(&s.routing);
        let mut ports = vec![];
        if k == 4 && self.routing.page % PAGES.len() < 2 {
            let now = match (self.routing.page % PAGES.len(), at) {
                (1, Some(at)) => s.routing.buses[at].output,
                _ => s.tracks[i].lane.routing.output,
            };
            self.ask_channels(false);
            ports = self.output_ports(now);
        }
        let ends = self.solo_ends();
        let s = &self.now.session;
        let e = &mut self.routing;
        e.page %= PAGES.len();
        let page = e.page;
        let bus = at.context("Add a bus first");
        match (page, k) {
            (_, 0) => e.page = cycle(page, d, PAGES.len()),
            (_, 1) | (0, 8) => (e.bus, e.module, e.param) = (cycle(bus?, d, buses), 0, 0),
            (_, 2) => e.page = 4,
            (_, 3) => {
                if d > 0 {
                    self.new_track(session::catalog::usual::Kind::Bus, false)?;
                } else {
                    let at = bus?;
                    self.change(|s, _, _| {
                        let id = s.routing.buses[at].id;
                        routing::remove_bus(s, id)
                    })?;
                    self.routing.bus = at.saturating_sub(1);
                }
                (self.routing.module, self.routing.param) = (0, 0);
            }
            (0, 5 | 6) => {
                self.change(|s, i, _| {
                    let group = k == 5;
                    let name = fresh(&s.routing, if group { "Group" } else { "Return" });
                    let id = s.routing.add(&name)?;
                    if group {
                        // Nest the new group where the track already went.
                        let c = &mut s.tracks[i].lane.routing;
                        let old = std::mem::replace(&mut c.output, Output::Bus(id));
                        let known = match old {
                            Output::Bus(id) => s.routing.index(id).is_some(),
                            _ => true,
                        };
                        if known {
                            s.routing.buses.last_mut().unwrap().output = old;
                        }
                        Ok(())
                    } else {
                        edit_send(s, Owner::Track(i), id, 0, 1)
                    }
                })?;
                self.routing.bus = buses;
                (self.routing.module, self.routing.param) = (0, 0);
            }
            (0, 12) => {
                let next = cycle(i, d, s.tracks.len());
                return self.action(Select(next));
            }
            (0, _) => self.change(|s, i, _| {
                let l = &mut s.tracks[i].lane;
                match k {
                    4 => choose_output(s, Owner::Track(i), &ports, d)?,
                    7 => {
                        // Keep the identity: another channel may be keyed by it.
                        l.routing = routing::Channel {
                            id: l.routing.id,
                            ..Default::default()
                        }
                    }
                    9..=11 => {
                        let id = s.routing.buses[bus?].id;
                        edit_send(s, Owner::Track(i), id, k - 9, d)?;
                    }
                    13 => l.volume = nudge(l.volume as f32, d, 0., 2.) as f64,
                    14 => l.mute = !l.mute,
                    _ if ends => drop(solos::only(s, &[i], None)),
                    _ => l.solo = !l.solo,
                }
                Ok(())
            })?,
            (1, 8) => e.target = cycle(e.target % buses.max(1), d, buses),
            (1, _) => {
                let at = bus?;
                let target = e.target % buses;
                let mut selected = at;
                self.change(|s, _, _| {
                    if k == 13 && ends {
                        let id = s.routing.buses[at].id;
                        solos::only(s, &[], Some(id));
                        return Ok(());
                    }
                    let b = &mut s.routing.buses[at];
                    match k {
                        4 => choose_output(s, Owner::Bus(at), &ports, d)?,
                        5 => b.gain = nudge(b.gain, d, 0., routing::MAX_GAIN),
                        6 => b.pan = nudge(b.pan, d, -1., 1.),
                        7 => {
                            // "Drums 2" continues from "Drums".
                            let word = b
                                .name
                                .trim_end_matches(|c: char| c == ' ' || c.is_numeric());
                            let now = NAMES.iter().position(|n| *n == word);
                            let word = NAMES[now.map_or(0, |n| cycle(n, d, NAMES.len()))];
                            let name = fresh(&s.routing, word);
                            s.routing.buses[at].name = name;
                        }
                        9..=11 => {
                            let id = s.routing.buses[target].id;
                            edit_send(s, Owner::Bus(at), id, k - 9, d)?;
                            routing::check(s)?;
                        }
                        12 => b.mute = !b.mute,
                        13 => b.solo = !b.solo,
                        14 => {
                            selected = cycle(at, d, buses);
                            s.routing.buses.swap(at, selected);
                        }
                        _ => {
                            (b.gain, b.pan, b.mute, b.solo) = (1., 0., false, false);
                        }
                    }
                    Ok(())
                })?;
                self.routing.bus = selected;
            }
            (2, 4) => {
                ensure!(e.on_bus || buses > 0, "Add a bus first");
                e.on_bus = !e.on_bus;
            }
            (2, 5) => {
                let owner = match (e.on_bus, at) {
                    (true, at) => auto::Owner::Bus(s.routing.buses[at.context("Add a bus first")?].id),
                    _ => auto::Owner::Track(i),
                };
                return self.source_tool(session::listening::Who::Channel(owner), d);
            }
            (2, 14) => self.status = say("Reduction shows while playing").into(),
            (2, _) => {
                let owner = if e.on_bus {
                    Owner::Bus(bus?)
                } else {
                    Owner::Track(i)
                };
                self.change(|s, _, _| {
                    let v = owner.parts(s)?.2;
                    let db = |x: f32, min: f32, max: f32| (x + d as f32 * 3.).clamp(min, max);
                    match k {
                        6 => v.pre = !v.pre,
                        7 => {
                            v.mode = match v.mode {
                                Mode::Compress if d > 0 => Mode::Gate,
                                Mode::Gate if d > 0 => Mode::Duck,
                                Mode::Duck if d > 0 => Mode::Compress,
                                Mode::Compress => Mode::Duck,
                                Mode::Duck => Mode::Gate,
                                Mode::Gate => Mode::Compress,
                            }
                        }
                        8 => v.threshold_db = db(v.threshold_db, -60., 0.),
                        9 => v.ratio = scale(v.ratio, d, 1., 20.),
                        10 => v.range_db = db(v.range_db, 0., 60.),
                        11 => {
                            *v = Dynamics {
                                key: v.key,
                                pre: v.pre,
                                mode: v.mode,
                                ..Dynamics::default()
                            }
                        }
                        12 => v.attack_ms = scale(v.attack_ms, d, 0.1, 200.),
                        13 => v.release_ms = scale(v.release_ms, d, 1., 2000.),
                        _ => v.key = Key::None,
                    }
                    Ok(())
                })?;
            }
            (3, _) => return self.bus_effects(bus?, k, d),
            (LISTENERS, _) => return self.listeners_tool(k - 4, d),
            _ => {
                let to = self.first_meter() + k - 4;
                ensure!(to < buses, "No bus here");
                (self.routing.bus, self.routing.page) = (to, 1);
            }
        }
        Ok(())
    }

    fn bus_effects(&mut self, at: usize, k: usize, d: i32) -> Result<()> {
        let patch = &self.now.session.routing.buses[at].effects;
        let e = &mut self.routing;
        let focus = e.module(patch);
        let need = "Add a module first";
        match k {
            5 => {
                (e.module, e.param) = (cycle(focus.context(need)?.0, d, patch.len()), 0);
                return Ok(());
            }
            8 => {
                let (i, param) = focus.context(need)?;
                e.param = cycle(param, d, patch.module(i).unwrap().params.len());
                return Ok(());
            }
            _ => {}
        }
        let (mut module, mut param) = focus.unwrap_or_default();
        self.change(|s, i, _| {
            let sound = s.tracks[i].lane.sound.clone();
            let p = &mut s.routing.buses[at].effects;
            match k {
                4 => p.enabled = !p.enabled,
                7 if d > 0 => {
                    p.enabled |= p.is_empty();
                    module = p.insert(focus.map(|f| f.0), Module::new(Kind::Compressor))?;
                    param = 0;
                }
                14 => {
                    let now = (0..PRESETS.len()).find(|&i| *p == Patch::preset(i));
                    let n = now.map_or(0, |n| cycle(n, d, PRESETS.len()));
                    *p = Patch::preset(n);
                    (module, param) = (0, 0);
                }
                15 => {
                    ensure!(!sound.is_empty(), "Design a sound on this track first");
                    *p = sound;
                    (module, param) = (0, 0);
                }
                _ => {
                    let (i, n) = focus.context(need)?;
                    let m = p.module_mut(i).unwrap();
                    let spec = &m.kind.specs()[n];
                    match k {
                        6 => {
                            ensure!(
                                m.chains.iter().all(Vec::is_empty),
                                "Remove the modules inside this split first"
                            );
                            ensure!(
                                m.hosted.is_none(),
                                "Remove the plug-in to have another device here"
                            );
                            let kind = Kind::ALL.iter().position(|x| *x == m.kind).unwrap();
                            let (id, on) = (m.id, m.on);
                            *m = Module {
                                id,
                                on,
                                ..Module::new(Kind::ALL[cycle(kind, d, Kind::ALL.len())])
                            };
                            // Old parameter numbers mean something else now.
                            p.routes.retain(|r| r.module != id);
                            param = 0;
                        }
                        7 => {
                            p.remove(i);
                            (module, param) = (i.saturating_sub(1), 0);
                        }
                        9 | 10 => {
                            m.params[n] = spec.step(m.params[n], d, k == 10);
                        }
                        11 => m.params[n] = spec.default,
                        12 => m.on = !m.on,
                        _ => module = p.shift(i, d).unwrap(),
                    }
                }
            }
            ensure!(p.valid(), "Limit reached: 32 devices and 4 nested levels");
            Ok(())
        })?;
        (self.routing.module, self.routing.param) = (module, param);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(a: &mut Studio, n: usize) {
        a.routing.page = n;
    }
    fn check(a: &Studio) {
        let tools = a.routing_tools();
        assert_eq!(tools.len(), 16);
        assert!(tools.iter().all(|t| !t.label.is_empty()));
        let mut groups: Vec<_> = tools.iter().map(|t| t.group).collect();
        groups.dedup();
        assert_eq!(groups.len(), 4);
        let s = &a.now.session;
        assert!(s.routing.valid() && s.tracks.iter().all(|t| t.lane.routing.valid()));
        routing::check(s).unwrap();
    }

    #[test]
    fn build_nested_groups_sends_and_a_sidechain_then_undo() -> Result<()> {
        let mut a = Studio::new(None)?;
        check(&a);
        a.routing_tool(5, 1)?;
        a.routing_tool(5, 1)?;
        a.routing_tool(6, 1)?;
        check(&a);
        let r = &a.now.session.routing;
        let names: Vec<_> = r.buses.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["Group 1", "Group 2", "Return 1"]);
        // The second group went between the track and the first.
        assert_eq!(r.buses[1].output, Output::Bus(r.buses[0].id));
        let c = &a.now.session.tracks[0].lane.routing;
        assert_eq!(c.output, Output::Bus(r.buses[1].id));
        assert_eq!((c.sends[0].bus, c.sends[0].level), (r.buses[2].id, 0.5));
        a.routing_tool(10, 1)?;
        a.routing_tool(9, 1)?;
        assert!(a.now.session.tracks[0].lane.routing.sends[0].pre);
        // Group 1 cannot be sent back into its own child.
        page(&mut a, 1);
        a.routing.bus = 0;
        for _ in 0..4 {
            a.routing_tool(4, 1)?;
            check(&a);
        }
        a.routing.target = 1;
        let steps = a.undo.len();
        assert!(a.routing_tool(9, 1).is_err());
        assert_eq!(a.undo.len(), steps);
        // The key comes from a list, where the first track gains an identity.
        page(&mut a, 2);
        a.routing_tool(4, 1)?;
        a.routing_tool(5, 1)?;
        let name = a.now.session.tracks[0].lane.name.clone();
        a.type_text(&name)?;
        a.key(keymap::Chord::parse("Enter").unwrap(), false)?;
        check(&a);
        let key = a.now.session.routing.buses[0].dynamics.key;
        assert_eq!(key, Key::Track(a.now.session.tracks[0].lane.routing.id));
        assert_ne!(key, Key::Track(0));
        page(&mut a, 3);
        a.routing_tool(7, 1)?;
        a.routing_tool(8, 1)?;
        a.routing_tool(9, -1)?;
        assert!(a.now.session.routing.buses[0].effects.enabled);
        check(&a);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("routing.tcs");
        a.now.session.save(&path, false)?;
        let b = Session::open(&path)?;
        assert_eq!(b.routing, a.now.session.routing);
        assert_eq!(
            b.tracks[0].lane.routing,
            a.now.session.tracks[0].lane.routing
        );
        while !a.undo.is_empty() {
            a.action(Undo)?;
            check(&a);
        }
        assert!(a.now.session.routing.is_default());
        Ok(())
    }

    #[test]
    fn every_control_keeps_a_playable_session() -> Result<()> {
        let mut a = Studio::new(None)?;
        for full in [false, true] {
            if full {
                a.now.session.tracks[0].lane.sound = Patch::preset(1);
                while a.now.session.routing.buses.len() < routing::MAX_BUSES {
                    a.now.session.routing.add("Bus")?;
                }
                for i in 0..5 {
                    a.now.session.routing.buses[i].output = Output::Bus((i + 2) as u16);
                    a.now.session.routing.buses[i].effects = Patch::preset(i);
                }
            }
            let start = a.now.session.clone();
            for p in 0..PAGES.len() {
                for k in 0..16 {
                    for d in [1, -1] {
                        a.now.session = start.clone();
                        a.now.track = 0;
                        a.routing = Editor {
                            page: p,
                            bus: 99,
                            on_bus: full,
                            target: 99,
                            module: 99,
                            param: 99,
                        };
                        check(&a);
                        for _ in 0..4 {
                            let _ = a.routing_tool(k, d);
                            check(&a);
                        }
                    }
                }
            }
        }
        assert!(a.routing_tool(16, 1).is_err());
        a.now.track = 99;
        assert!(a.routing_tools().is_empty() && a.routing_tool(4, 1).is_err());
        a.now.track = 0;
        a.now.session.tracks.clear();
        assert!(a.routing_tools().is_empty() && a.routing_tool(4, 1).is_err());
        Ok(())
    }
}
