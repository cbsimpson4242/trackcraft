// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound design tools for the selected track. The first card is constant and
//! its Page control chooses what the other three show.
use super::browser::slots::{self, Pull, Shelf};
use super::*;
use crate::{
    audio::{
        automation::{Owner, Param},
        routing::Place,
        sound::{
            Clock, Kind, Module, Patch, Route, Routing, Shape, Source, MAX_CHAINS, MAX_PRESET,
            PRESETS,
        },
    },
    bridge::Tool,
    session::rig::Way,
};

#[path = "device.rs"]
pub mod device;

const PAGES: [&str; 5] = ["Modules", "Modulation", "Sources", "Library", "Device"];
/// The page with a graph and every parameter of one module.
const DEVICE: usize = 4;
const CLOCKS: [(Clock, &str); 17] = [
    (Clock::Hz(0.05), "0.05 Hz"),
    (Clock::Hz(0.1), "0.1 Hz"),
    (Clock::Hz(0.2), "0.2 Hz"),
    (Clock::Hz(0.5), "0.5 Hz"),
    (Clock::Hz(1.), "1 Hz"),
    (Clock::Hz(2.), "2 Hz"),
    (Clock::Hz(5.), "5 Hz"),
    (Clock::Hz(10.), "10 Hz"),
    (Clock::Beats(32.), "8 bars"),
    (Clock::Beats(16.), "4 bars"),
    (Clock::Beats(8.), "2 bars"),
    (Clock::Beats(4.), "1 bar"),
    (Clock::Beats(2.), "2 beats"),
    (Clock::Beats(1.), "1 beat"),
    (Clock::Beats(0.5), "1/8"),
    (Clock::Beats(0.25), "1/16"),
    (Clock::Beats(0.125), "1/32"),
];
const SLOTS: usize = 32;
const PLUGIN: &str = "Remove the plug-in to have another device here";

/// What the page is looking at. Undo and track changes can shrink the patch,
/// so every index is clamped where it is used.
#[derive(Default)]
pub(super) struct Editor {
    pub(super) page: usize,
    module: usize,
    param: usize,
    chain: usize,
    route: usize,
    lfo: usize,
    pub(super) slot: usize,
    pub(super) copied: Option<Patch>,
    /// Band, tap or voice shown on the device page.
    set: usize,
    /// The bus whose sound the pages are for, instead of the track's.
    bus: Option<u16>,
}
/// The sound of a track or of a chain in its instrument container, or the
/// effects of a bus.
fn sound_of(s: &session::Session, place: Place, way: Way) -> Option<&Patch> {
    match place {
        Place::Track(i) => Some(&s.tracks.get(i)?.lane.within(way.path())?.sound),
        Place::Bus(i) => Some(&s.routing.buses.get(i)?.effects),
    }
}
pub(super) fn sound_mut(s: &mut session::Session, place: Place, way: Way) -> Option<&mut Patch> {
    match place {
        Place::Track(i) => {
            let l = s.tracks.get_mut(i)?.lane.within_mut(way.path())?;
            Some(&mut l.sound)
        }
        Place::Bus(i) => Some(&mut s.routing.buses.get_mut(i)?.effects),
    }
}

/// The lasting address of a parameter.
fn address(m: &Module, param: usize) -> Param {
    Param::Module {
        module: m.id,
        kind: m.kind,
        param: param as u8,
    }
}

/// An editor's position resolved against an actual patch.
struct Focus {
    module: Option<usize>,
    param: usize,
    chain: usize,
    route: Option<usize>,
}
impl Editor {
    /// It begins where devices are added and chosen.
    pub(super) fn first() -> Self {
        Self {
            page: DEVICE,
            ..Self::default()
        }
    }
    fn focus(&self, p: &Patch) -> Focus {
        let module = p.len().checked_sub(1).map(|n| self.module.min(n));
        let m = module.and_then(|i| p.module(i));
        let clamp = |i: usize, n: usize| i.min(n.saturating_sub(1));
        Focus {
            module,
            param: clamp(self.param, m.map_or(0, |m| m.params.len())),
            chain: clamp(self.chain, m.map_or(0, |m| m.chains.len())),
            route: p.routes.len().checked_sub(1).map(|n| self.route.min(n)),
        }
    }
}

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
fn clock_name(c: Clock) -> String {
    match CLOCKS.iter().find(|x| x.0 == c) {
        Some(x) => x.1.into(),
        None => match c {
            Clock::Hz(v) => format!("{v:.2} Hz"),
            Clock::Beats(v) => format!("{v:.2} beats"),
        },
    }
}
fn next_clock(c: Clock, d: i32) -> Result<Clock> {
    choices::turn(&CLOCKS.map(|x| x.0), &c, d, |c| clock_name(*c))
}
fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.)
}
/// Move in whole hundredths so repeated clicks land back where they began.
fn nudge(v: f32, d: i32, hundredths: i32, min: f32, max: f32) -> f32 {
    ((v * 100.).round() + (d * hundredths) as f32).clamp(min * 100., max * 100.) / 100.
}
/// Doubling steps suit times; values stay within the patch's range.
fn scale(v: f32, d: i32, min: f32, max: f32) -> f32 {
    (v * 2f32.xpowf(d as f32 / 2.)).clamp(min, max)
}
fn title(p: &Patch, i: usize) -> String {
    p.module(i)
        .map_or("None".into(), |m| format!("{} {}", i + 1, m.title()))
}

fn library() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("HOME").context("Missing home directory")?)
            .join("Music/TrackCraft/Skia/Sounds"),
    )
}
pub(super) fn slot_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("Sound-{:02}.json", slot + 1))
}
/// What a slot of sounds is called in a list.
pub(super) fn slot_name(i: usize) -> String {
    format!("Slot {}", i + 1)
}
fn store(dir: &Path, slot: usize, p: &Patch) -> Result<()> {
    let data = p.to_json()?;
    let path = slot_path(dir, slot);
    ensure!(
        !path.exists(),
        "Slot {} is in use. Choose another",
        slot + 1
    );
    std::fs::create_dir_all(dir)?;
    session::atomic_file(&path, false, |f| {
        use std::io::Write;
        Ok(f.write_all(&data)?)
    })
}
pub(super) fn recall(dir: &Path, slot: usize) -> Result<Patch> {
    use std::io::Read;
    let path = slot_path(dir, slot);
    ensure!(path.is_file(), "Slot {} is empty", slot + 1);
    let mut data = vec![];
    // Bounded, as the file may have been replaced since it was saved.
    std::fs::File::open(path)?
        .take(MAX_PRESET as u64 + 1)
        .read_to_end(&mut data)?;
    Patch::from_json(&data)
}

impl Studio {
    /// Whose sound the pages show and change.
    fn sound_place(&self) -> Place {
        let bus = self.sound.bus.filter(|_| self.tab == Tab::Tools(6));
        let bus = bus.and_then(|id| self.now.session.routing.index(id));
        bus.map_or(Place::Track(self.now.track), Place::Bus)
    }
    /// The chain of the track that the pages are about.
    pub(super) fn sound_way(&self) -> Way {
        match self.sound_place() {
            Place::Track(_) => self.way(),
            Place::Bus(_) => Way::default(),
        }
    }
    pub(super) fn sound_patch(&self) -> Option<&Patch> {
        self.now.session.tracks.get(self.now.track)?;
        sound_of(&self.now.session, self.sound_place(), self.sound_way())
    }

    /// Have the sound pages show this bus, or the selected track.
    pub(super) fn sound_of_bus(&mut self, bus: Option<u16>) {
        self.sound.bus = bus;
    }
    pub(super) fn sound_bus(&self) -> Option<u16> {
        self.sound.bus.filter(|_| self.tab == Tab::Tools(6))
    }
    /// The chosen module of the selected track, and the one of the pages.
    pub(super) fn sound_at(&self) -> (usize, Option<&Module>) {
        let p = self.sound_patch();
        let at = p.and_then(|p| self.sound.focus(p).module);
        (at.unwrap_or(0), p.zip(at).and_then(|(p, at)| p.module(at)))
    }
    /// The part of the chosen split that new devices go into.
    pub(super) fn sound_chain(&self) -> usize {
        self.sound_patch().map_or(0, |p| self.sound.focus(p).chain)
    }
    /// Why the pages have no such control, for those that come and go.
    pub(super) fn sound_missing(&self, group: &str, label: &str) -> Option<&'static str> {
        let m = self.sound_at().1;
        let split = m.is_some_and(|m| m.kind == Kind::Split);
        let synth = m.is_some_and(|m| m.kind == Kind::HardwareSynth);
        let receives = m.is_some_and(|m| m.kind == Kind::Receiver);
        let curve = m.is_some_and(|m| m.kind == Kind::EqPlus);
        let volts = m.is_some_and(|m| m.kind == Kind::VoltSynth);
        let sends = m.is_some_and(|m| crate::audio::sound::midi_out::sends(m.kind));
        let bus = self.tab == Tab::Tools(6) && self.sound_place() != Place::Track(self.now.track);
        let keyed = |label| m.is_some_and(|m| device::keyed(m, label));
        let wrong = match (group, label) {
            ("Sound", "Track sound") => bus,
            ("Sound", "Bus sound") => !bus,
            ("Chain", "Takes from") => !receives,
            (_, "Taken") => !receives && !keyed(label),
            (_, "Key from" | sources::HEAR) => !keyed(label),
            ("Chain", "Edit chain" | "Add inside") if self.sound.page % PAGES.len() == DEVICE => {
                receives || volts || keyed("Key from")
            }
            ("Chain", "Tuned by" | "Calibrate") | ("Slots", "Name tuning") => !volts,
            ("Slots", "Split routing") => !split,
            ("Slots", "Notes to port") => !synth,
            ("Slots", "To port") => !sends,
            ("Slots", "Impulse file") => {
                let own = m.is_some_and(device::last_is_key);
                split || synth || curve || volts || sends || own
            }
            ("Slots", "Reference") => !curve,
            (device::GROUP, _) => {
                return match m {
                    None => Some("Add a device first"),
                    Some(m) => {
                        let has = device::has(m, self.sound.set, label);
                        (!has).then_some("The chosen device has no such setting")
                    }
                }
            }
            _ => false,
        };
        wrong.then_some(match label {
            "Bus sound" => "Choose a bus with Sound of on the Device page first",
            "Track sound" => "The sound pages show a bus now",
            "Split routing" => "Only a split has a routing",
            "Notes to port" => "Only a hardware instrument sends notes",
            "To port" => "Only a device that sends MIDI messages has a port for them",
            "Takes from" => "Only a receiver takes the sound of another channel",
            "Taken" | "Key from" | sources::HEAR => "The chosen device has no such control",
            "Edit chain" | "Add inside" if keyed("Key from") => "This device holds no devices",
            "Edit chain" | "Add inside" if volts => "A voltage instrument holds no devices",
            "Edit chain" | "Add inside" => "A receiver holds no devices",
            "Tuned by" | "Calibrate" | "Name tuning" => "Only a voltage instrument is calibrated",
            "Reference" => "Only the equalizer shows another track behind its curve",
            _ if sends => "A device that sends messages takes no impulse file",
            _ if synth || volts => "A hardware instrument takes no impulse file",
            _ if m.is_some_and(device::last_is_key) => "This device takes no impulse file",
            _ if curve => "An equalizer takes no impulse file",
            _ => "A split takes no impulse file",
        })
    }
    /// Whose curves move the sound on the pages.
    pub(super) fn sound_owner(&self) -> Owner {
        match self.sound_place() {
            Place::Track(i) => Owner::Track(i),
            Place::Bus(i) => Owner::Bus(self.now.session.routing.buses[i].id),
        }
    }
    /// Which of the two spectral curves the page is about.
    pub(super) fn sound_curve(&self) -> usize {
        use crate::audio::sound::contour::{EACH, POINTS};
        usize::from(self.sound.set >= POINTS / EACH)
    }
    /// The device that the pages are about, by its lasting address.
    pub(super) fn sound_here(&self) -> Option<u16> {
        let p = self.sound_patch()?;
        Some(p.module(self.sound.focus(p).module?)?.id)
    }
    /// The parameter that control `i` sets.
    pub(super) fn sound_param(&self, i: usize) -> Option<(Owner, Param)> {
        let p = self.sound_patch()?;
        let f = self.sound.focus(p);
        let m = f.module.and_then(|i| p.module(i));
        let param = match (self.sound.page % PAGES.len(), i) {
            (1, 12..=15) => {
                let knob = Param::Macro(i as u8 - 12).under(self.sound_way());
                return Some((self.sound_owner(), knob));
            }
            (DEVICE, _) => {
                let n = i.checked_sub(device::FIXED)?;
                device::param(m?, self.sound.set, n)?
            }
            (_, 3) | (0, 8..=10) => f.param,
            _ => return None,
        };
        let param = address(m?, param).under(self.sound_way());
        Some((self.sound_owner(), param))
    }

    pub(super) fn sound_tools(&self) -> Vec<Tool> {
        let Some(p) = self.sound_patch() else {
            return vec![];
        };
        let e = &self.sound;
        let page = e.page % PAGES.len();
        let f = e.focus(p);
        let module = f.module.and_then(|i| p.module(i));
        let spec = module.and_then(|m| m.kind.specs().get(f.param));
        let none = || "None".to_string();
        let mut out = vec![
            tool("Sound", "Page", PAGES[page], false),
            tool(
                "Sound",
                match self.sound_place() {
                    Place::Track(_) => "Track sound",
                    Place::Bus(_) => "Bus sound",
                },
                if p.enabled { "On" } else { "Off" },
                p.enabled,
            ),
            tool(
                "Sound",
                "Module",
                f.module.map_or_else(none, |i| title(p, i)),
                false,
            ),
            if page == DEVICE {
                // Its parameters are all there, so this chooses the channel.
                tool("Sound", "Sound of", self.sound_name(), false)
            } else {
                tool("Sound", "Parameter", spec.map_or("None", |s| s.name), false)
            },
        ];
        out.extend(match page {
            DEVICE => self.device_tools(p, &f),
            0 => {
                let value = module
                    .zip(spec)
                    .map_or_else(none, |(m, s)| s.show(m.params[f.param]));
                let split = module.filter(|m| m.kind.splits());
                let on = module.is_some_and(|m| m.on);
                let routed = module.is_some_and(|m| {
                    p.routes
                        .iter()
                        .any(|r| r.module == m.id && r.param as usize == f.param)
                });
                vec![
                    tool("Module", "Power", if on { "On" } else { "Off" }, on),
                    tool(
                        "Module",
                        "Type",
                        module.map_or("None".into(), |m| m.title()),
                        false,
                    ),
                    tool(
                        "Module",
                        "Move",
                        f.module
                            .map_or_else(none, |i| format!("{} of {}", i + 1, p.len())),
                        false,
                    ),
                    tool("Module", "Add or remove", p.len(), false),
                    tool("Value", "Coarse", &value, false),
                    tool("Value", "Fine", &value, false),
                    tool("Value", "Reset", "", false),
                    tool(
                        "Value",
                        "Modulate",
                        if routed { "Routed" } else { "Add" },
                        routed,
                    ),
                    tool(
                        "Split",
                        "Routing",
                        split.map_or("None", |m| m.routing.name()),
                        false,
                    ),
                    tool(
                        "Split",
                        "Chains",
                        split.map_or(0, |m| m.chains.len()),
                        false,
                    ),
                    tool(
                        "Split",
                        "Edit chain",
                        split.map_or_else(none, |_| (f.chain + 1).to_string()),
                        false,
                    ),
                    tool(
                        "Split",
                        "Add inside",
                        split
                            .and_then(|m| m.chains.get(f.chain))
                            .map_or_else(none, |c| c.len().to_string()),
                        false,
                    ),
                ]
            }
            1 => {
                let r = f.route.map(|i| p.routes[i]);
                let target = r.and_then(|r| p.index_of(r.module));
                let param = r
                    .zip(target.and_then(|i| p.module(i)))
                    .and_then(|(r, m)| m.kind.specs().get(r.param as usize));
                let depth = r.map_or_else(none, |r| percent(r.depth));
                let mut v = vec![
                    tool(
                        "Route",
                        "Route",
                        f.route
                            .map_or_else(none, |i| format!("{} of {}", i + 1, p.routes.len())),
                        false,
                    ),
                    tool(
                        "Route",
                        "Source",
                        r.map_or("None", |r| r.source.name()),
                        false,
                    ),
                    tool(
                        "Route",
                        "To module",
                        target.map_or_else(none, |i| title(p, i)),
                        false,
                    ),
                    tool(
                        "Route",
                        "To parameter",
                        param.map_or("None", |s| s.name),
                        false,
                    ),
                    tool("Amount", "Depth", &depth, false),
                    tool("Amount", "Fine depth", &depth, false),
                    tool("Amount", "Invert", "", r.is_some_and(|r| r.depth < 0.)),
                    tool("Amount", "Add or remove", p.routes.len(), false),
                ];
                for (i, m) in p.macros.iter().enumerate() {
                    v.push(tool(
                        "Macros",
                        &format!("Macro {}", i + 1),
                        percent(*m),
                        *m > 0.,
                    ));
                }
                v
            }
            2 => {
                let n = e.lfo % p.lfos.len();
                let l = &p.lfos[n];
                let shape = match l.shape {
                    Shape::Sine => "Sine",
                    Shape::Triangle => "Triangle",
                    Shape::Saw => "Saw",
                    Shape::Square => "Square",
                };
                vec![
                    tool("LFO", "LFO", n + 1, false),
                    tool("LFO", "Shape", shape, false),
                    tool("LFO", "Rate", clock_name(l.clock), false),
                    tool("LFO", "Phase", percent(l.phase), false),
                    tool(
                        "Follower",
                        "Attack",
                        format!("{:.1} ms", p.follower.attack_ms),
                        false,
                    ),
                    tool(
                        "Follower",
                        "Release",
                        format!("{:.0} ms", p.follower.release_ms),
                        false,
                    ),
                    tool(
                        "Follower",
                        "Gain",
                        format!("{:.0} dB", p.follower.gain_db),
                        false,
                    ),
                    tool("Follower", "Reset follower", "", false),
                    tool("Random", "Step", clock_name(p.random.clock), false),
                    tool("Random", "Glide", percent(p.random.smooth), false),
                    tool("Random", "Seed", p.random.seed, false),
                    tool("Random", "Reset random", "", false),
                ]
            }
            _ => {
                let used = self.sound_slot_used();
                let mut v: Vec<_> = PRESETS
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let on = *p == Patch::preset(i);
                        tool(
                            "Factory sounds",
                            name,
                            if on { "Loaded" } else { "Load" },
                            on,
                        )
                    })
                    .collect();
                v.extend([
                    tool("Your sounds", "Slot", e.slot % SLOTS + 1, false),
                    tool(
                        "Your sounds",
                        "Save",
                        if used { "In use" } else { "Empty" },
                        false,
                    ),
                    tool(
                        "Your sounds",
                        "Load",
                        if used { "Ready" } else { "Empty" },
                        false,
                    ),
                    tool("Your sounds", "Next empty slot", "", false),
                    tool("Track", "Copy sound", "", e.copied.is_some()),
                    tool(
                        "Track",
                        "Paste sound",
                        if e.copied.is_some() { "Ready" } else { "None" },
                        false,
                    ),
                    tool("Track", "Reset macros", "", false),
                    tool("Track", "Clear sound", "", false),
                ]);
                v
            }
        });
        out
    }

    /// Apply control `i`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn sound_tool(&mut self, i: usize, d: i32) -> Result<()> {
        // A drag in progress owns its own undo step.
        self.release()?;
        let mut p = self
            .sound_patch()
            .context("Select a track to design its sound")?
            .clone();
        let d = d.signum();
        let split = |f: Focus| p.module(f.module?).filter(|m| m.kind == Kind::Split);
        let plain = split(self.sound.focus(&p)).is_none();
        let compared = self.sound.focus(&p).module.and_then(|m| p.module(m));
        let compared = compared.is_some_and(|m| m.kind == Kind::EqPlus);
        if self.sound.page % PAGES.len() == DEVICE {
            if let Some(done) = self.tuner_tool(i) {
                return done;
            }
        }
        if self.sound.page % PAGES.len() == DEVICE {
            if let Some(done) = self.key_tool(i, d) {
                return done;
            }
        }
        if self.sound.page % PAGES.len() == DEVICE && i == 15 && compared {
            return self.reference_step(d);
        }
        if self.sound.page % PAGES.len() == DEVICE && i == 15 && d > 0 && plain {
            return self.impulse_browse();
        }
        if self.sound.page % PAGES.len() == DEVICE && self.outside(&mut p, i, d)? {
            self.sound_apply(p)?;
            self.wires_noted();
            return Ok(());
        }
        if let Some(pull) = self.sound_pull(i) {
            return self.sound_slot(pull, p);
        }
        if self.sound.page % PAGES.len() == DEVICE && self.receiver_tool(i) {
            return self.receiver_turn(i, d);
        }
        let fine = self.midi.roll.mods.ctrl;
        let e = &mut self.sound;
        e.page %= PAGES.len();
        if i == 0 {
            e.page = choices::pick(e.page, d, PAGES.len(), |i| PAGES[i])?;
            return Ok(());
        }
        let long;
        let note = match i {
            1 => {
                p.enabled = !p.enabled;
                if p.enabled && p.is_empty() {
                    "Sound on. Add a module to hear it"
                } else if p.enabled {
                    "Sound on"
                } else {
                    "Sound bypassed"
                }
            }
            2 => {
                let at = e.focus(&p).module.context("Add a module first")?;
                e.module = choices::settings::module(&p, at, d)?;
                (e.param, e.chain, e.set) = (0, 0, 0);
                return Ok(());
            }
            3 if e.page == DEVICE => {
                return self.sound_turn(d);
            }
            3 => {
                let f = e.focus(&p);
                let m = f.module.and_then(|i| p.module(i));
                let m = m.context("Add a module first")?;
                let specs = m.kind.specs();
                e.param = choices::pick(f.param, d, m.params.len(), |i| specs[i].name)?;
                return Ok(());
            }
            _ if e.page == DEVICE => {
                long = device::edit(e, &mut p, i - 4, d, fine, &library()?)?;
                &long
            }
            4..=15 => match e.page {
                0 => modules(e, &mut p, i - 4, d)?,
                1 => routes(e, &mut p, i - 4, d)?,
                2 => sources(e, &mut p, i - 4, d)?,
                _ => presets(e, &mut p, i - 4, d, &library()?)?,
            },
            _ => anyhow::bail!("Unknown sound control"),
        };
        let note = note.to_string();
        if matches!(self.sound.page, 0 | DEVICE) {
            self.fresh_modules(&mut p);
        }
        self.sound_apply(p)?;
        if !note.is_empty() {
            self.status = note;
        }
        Ok(())
    }

    fn sound_name(&self) -> String {
        match self.sound_place() {
            Place::Track(i) => match self.way().out() {
                Some(_) => self.way_name().chars().take(12).collect(),
                None => format!("Track {}", i + 1),
            },
            Place::Bus(i) => {
                let name = &self.now.session.routing.buses[i].name;
                name.chars().take(12).collect()
            }
        }
    }
    /// From the track through all buses and back.
    fn sound_turn(&mut self, d: i32) -> Result<()> {
        let buses = &self.now.session.routing.buses;
        let now = match self.sound_place() {
            Place::Track(_) => 0,
            Place::Bus(i) => i + 1,
        };
        let name = |i: usize| match i.checked_sub(1) {
            None => choices::Row::new("The track"),
            Some(i) => choices::Row::new(&buses[i].name).within("Buses").id(buses[i].id),
        };
        let next = choices::pick(now, d, buses.len() + 1, name)?;
        self.sound.bus = next.checked_sub(1).map(|i| buses[i].id);
        self.status = if buses.is_empty() {
            "Ctrl+F6 adds buses. Their sound can be designed here as well".into()
        } else {
            format!("Showing the sound of {}", self.sound_name())
        };
        let e = &mut self.sound;
        (e.module, e.param, e.chain, e.route, e.set) = (0, 0, 0, 0, 0);
        Ok(())
    }

    fn sound_slot_used(&self) -> bool {
        let slot = self.sound.slot % SLOTS;
        match self.slots_on() {
            true => self.slot_used(Shelf::Sound, slot),
            false => library().is_ok_and(|d| slot_path(&d, slot).exists()),
        }
    }
    /// The controls that save and load slots, when slots are presets.
    fn sound_pull(&self, i: usize) -> Option<Pull> {
        let on = self.slots_on();
        Some(match (self.sound.page % PAGES.len(), i) {
            (3, 9) | (DEVICE, 13) if on => Pull::Save,
            (3, 10) | (DEVICE, 14) if on => Pull::Load,
            (3, 11) if on => Pull::Next,
            _ => return None,
        })
    }
    fn sound_slot(&mut self, pull: Pull, mut p: Patch) -> Result<()> {
        let slot = self.sound.slot % SLOTS;
        let device = self.sound.page % PAGES.len() == DEVICE;
        let at = self.sound.focus(&p).module;
        match pull {
            Pull::Next => {
                self.sound.slot = self.slot_next(Shelf::Sound, slot)?;
                return Ok(());
            }
            Pull::Save if device => {
                let m = p.module(at.context("Add a device first")?);
                let m = m.context("Add a device first")?.clone();
                let name = m.title();
                return self.slot_save(
                    Shelf::Sound,
                    slot,
                    &name,
                    &slots::of_sound(device::lone(m), true),
                );
            }
            Pull::Save => {
                let name = format!("{} sound", self.owner_name(self.sound_owner()));
                return self.slot_save(Shelf::Sound, slot, &name, &slots::of_sound(p, false));
            }
            Pull::Load => {}
        }
        let new = self.slot_load(Shelf::Sound, slot)?.sound;
        let e = &mut self.sound;
        let note = if device {
            device::take(e, &mut p, at.context("Add a device first")?, new)?
        } else {
            p = new;
            (e.module, e.param, e.chain, e.route) = (0, 0, 0, 0);
            "Sound loaded"
        };
        self.sound_apply(p)?;
        self.status = note.into();
        Ok(())
    }
    pub(super) fn sound_apply(&mut self, p: Patch) -> Result<()> {
        ensure!(p.valid(), crate::audio::sound::nest::FULL);
        if self.sound_patch() == Some(&p) {
            return Ok(());
        }
        let base = self.now.clone();
        let (place, way) = (self.sound_place(), self.sound_way());
        *sound_mut(&mut self.now.session, place, way).context("This channel is gone")? = p;
        self.commit(base);
        self.rebuild()
    }
}

// Each page edits a copy of the patch. An error or an invalid result leaves
// the session alone; an unchanged patch makes no undo step.

fn modules(e: &mut Editor, p: &mut Patch, i: usize, d: i32) -> Result<&'static str> {
    let f = e.focus(p);
    if i == 3 && d > 0 {
        if p.is_empty() {
            p.enabled = true;
        }
        e.module = p.insert(f.module, Module::new(Kind::Gain))?;
        (e.param, e.chain) = (0, 0);
        return Ok("Module added. Choose its type");
    }
    let at = f.module.context("Add a module first")?;
    let m = p.module_mut(at).unwrap();
    let spec = &m.kind.specs()[f.param];
    let value = &mut m.params[f.param];
    match i {
        0 => m.on = !m.on,
        1 => {
            ensure!(
                m.chains.iter().all(Vec::is_empty),
                "Remove the modules inside this split first"
            );
            ensure!(m.hosted.is_none(), PLUGIN);
            let (id, on) = (m.id, m.on);
            *m = Module {
                id,
                on,
                ..Module::new(choices::settings::device(m.kind, d)?)
            };
            // Old parameter numbers mean something else now.
            p.routes.retain(|r| r.module != id);
            (e.param, e.chain) = (0, 0);
        }
        2 => {
            e.module = p.shift(at, d).unwrap();
        }
        3 => {
            p.remove(at);
            e.module = at.saturating_sub(1);
            (e.param, e.chain) = (0, 0);
            return Ok("Module removed");
        }
        4 | 5 => *value = choices::settings::setting(spec, *value, d, i == 5)?,
        6 => *value = spec.default,
        7 => {
            let id = m.id;
            if d < 0 {
                p.routes
                    .retain(|r| r.module != id || r.param as usize != f.param);
                return Ok("Parameter modulation removed");
            }
            add_route(e, p, id, f.param)?;
            e.page = 1;
            return Ok("Choose a source and depth");
        }
        _ => {
            ensure!(m.kind.splits(), "Select a split module");
            ensure!(
                m.kind == Kind::Split || i > 9,
                "The parts of this split are fixed"
            );
            match i {
                8 => {
                    let next = choices::turn(&Routing::ALL, &m.routing, d, |r| r.name())?;
                    if next != Routing::Parallel {
                        ensure!(
                            m.chains.iter().skip(2).all(Vec::is_empty),
                            "This routing uses two chains. Empty the others first"
                        );
                        m.chains.resize(2, vec![]);
                    }
                    m.routing = next;
                }
                9 => {
                    ensure!(
                        m.routing == Routing::Parallel,
                        "Only parallel routing changes its chain count"
                    );
                    if d > 0 {
                        ensure!(m.chains.len() < MAX_CHAINS, "A split has up to 4 chains");
                        m.chains.push(vec![]);
                    } else {
                        ensure!(m.chains.len() > 1, "Keep at least one chain");
                        ensure!(
                            m.chains.last().is_some_and(Vec::is_empty),
                            "Remove the modules in the last chain first"
                        );
                        m.chains.pop();
                    }
                }
                10 => {
                    let name = |i: usize| (i + 1).to_string();
                    e.chain = choices::pick(f.chain, d, m.chains.len(), name)?;
                }
                _ => {
                    ensure!(d > 0, "Select a nested module to remove it");
                    e.module = p.nest(at, f.chain, Module::new(Kind::Gain))?;
                    (e.param, e.chain) = (0, 0);
                    return Ok("Module added inside the split");
                }
            }
        }
    }
    Ok("")
}

fn add_route(e: &mut Editor, p: &mut Patch, module: u16, param: usize) -> Result<()> {
    ensure!(
        p.routes.len() < crate::audio::sound::MAX_ROUTES,
        "A sound has up to 32 routes"
    );
    p.routes.push(Route {
        source: Source::Lfo1,
        module,
        param: param as u8,
        depth: 0.2,
    });
    e.route = p.routes.len() - 1;
    Ok(())
}

fn routes(e: &mut Editor, p: &mut Patch, i: usize, d: i32) -> Result<&'static str> {
    let f = e.focus(p);
    if let Some(m) = i.checked_sub(8) {
        p.macros[m] = nudge(p.macros[m], d, 5, 0., 1.);
        return Ok("");
    }
    if i == 7 && d > 0 {
        let m = f.module.and_then(|i| p.module(i));
        let id = m.context("Add a module first")?.id;
        add_route(e, p, id, f.param)?;
        return Ok("Route added to the selected parameter");
    }
    let at = f.route.context("Add a route first")?;
    let target = p.index_of(p.routes[at].module).context("Missing module")?;
    match i {
        0 => {
            let name = |i: usize| {
                let r = &p.routes[i];
                let to = p.index_of(r.module);
                let m = to.and_then(|i| p.module(i));
                let spec = m.and_then(|m| m.kind.specs().get(r.param as usize));
                let what = spec.map_or("None", |s| s.name);
                let to = to.map_or("None".into(), |i| title(p, i));
                format!("{}: {} to {to}, {what}", i + 1, r.source.name())
            };
            e.route = choices::pick(at, d, p.routes.len(), name)?;
        }
        2 => {
            let id = p.module(choices::settings::module(p, target, d)?).unwrap().id;
            let r = &mut p.routes[at];
            if r.module != id {
                (r.module, r.param) = (id, 0);
            }
        }
        3 => {
            let m = p.module(target).unwrap();
            let (n, specs) = (m.params.len(), m.kind.specs());
            let r = &mut p.routes[at];
            r.param = choices::pick(r.param.into(), d, n, |i| specs[i].name)? as u8;
        }
        7 => {
            p.routes.remove(at);
            e.route = at.saturating_sub(1);
            return Ok("Route removed");
        }
        _ => {
            let r = &mut p.routes[at];
            match i {
                1 => r.source = choices::turn(&Source::ALL, &r.source, d, |s| s.name())?,
                4 => r.depth = nudge(r.depth, d, 5, -1., 1.),
                5 => r.depth = nudge(r.depth, d, 1, -1., 1.),
                _ => r.depth = -r.depth,
            }
        }
    }
    Ok("")
}

fn sources(e: &mut Editor, p: &mut Patch, i: usize, d: i32) -> Result<&'static str> {
    let n = e.lfo % p.lfos.len();
    let (l, f, r) = (&mut p.lfos[n], &mut p.follower, &mut p.random);
    match i {
        0 => e.lfo = choices::pick(n, d, 2, |i| (i + 1).to_string())?,
        1 => l.shape = choices::turn(&Shape::ALL, &l.shape, d, |s| format!("{s:?}"))?,
        2 => l.clock = next_clock(l.clock, d)?,
        3 => l.phase = cycle((l.phase * 20.).round() as usize, d, 20) as f32 / 20.,
        4 => f.attack_ms = scale(f.attack_ms, d, 0.1, 1000.),
        5 => f.release_ms = scale(f.release_ms, d, 1., 5000.),
        6 => f.gain_db = (f.gain_db + 3. * d as f32).clamp(-24., 48.),
        7 => *f = Default::default(),
        8 => r.clock = next_clock(r.clock, d)?,
        9 => r.smooth = nudge(r.smooth, d, 10, 0., 1.),
        10 => r.seed = cycle(r.seed as usize, d, 10000) as u32,
        _ => *r = Default::default(),
    }
    Ok("")
}

fn presets(e: &mut Editor, p: &mut Patch, i: usize, d: i32, dir: &Path) -> Result<&'static str> {
    e.slot %= SLOTS;
    let note = match i {
        0..=3 => {
            *p = Patch::preset(i);
            "Factory sound loaded"
        }
        4 => {
            e.slot = choices::pick(e.slot, d, SLOTS, slot_name)?;
            return Ok("");
        }
        5 => {
            store(dir, e.slot, p)?;
            return Ok("Sound saved in ~/Music/TrackCraft/Skia/Sounds");
        }
        6 => {
            *p = recall(dir, e.slot)?;
            "Sound loaded"
        }
        7 => {
            e.slot = (0..SLOTS)
                .map(|n| cycle(e.slot + n, 0, SLOTS))
                .find(|&s| !slot_path(dir, s).exists())
                .context("Every slot is in use")?;
            return Ok("");
        }
        8 => {
            e.copied = Some(p.clone());
            return Ok("Sound copied. Select another track to paste it");
        }
        9 => {
            *p = e.copied.clone().context("Copy a sound first")?;
            "Sound pasted"
        }
        10 => {
            p.macros = [0.; 4];
            return Ok("Macros reset");
        }
        _ => {
            *p = Patch::default();
            "Sound cleared"
        }
    };
    (e.module, e.param, e.chain, e.route) = (0, 0, 0, 0);
    Ok(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(a: &Studio) -> &Patch {
        a.sound_patch().unwrap()
    }
    fn page(a: &mut Studio, page: usize) {
        while a.sound.page != page {
            a.sound_tool(0, 1).unwrap();
        }
    }
    /// Sixteen controls in four cards, all within the panel's text limits.
    fn check(a: &Studio) {
        let tools = a.sound_tools();
        if a.sound.page == DEVICE {
            assert!(tools.len() >= device::FIXED);
        } else {
            assert_eq!(tools.len(), 16);
        }
        for card in tools[..16].chunks(4) {
            assert!(card.iter().all(|t| t.group == card[0].group));
        }
        for t in &tools {
            assert!(t.label.chars().count() <= 16, "{}", t.label);
            // Factory settings have longer names, which a narrow key shortens.
            let most = if t.label == "Preset" { 20 } else { 12 };
            assert!(t.value.chars().count() <= most, "{}: {}", t.label, t.value);
        }
    }

    #[test]
    fn every_control_is_safe_in_every_state() -> Result<()> {
        let mut a = Studio::new(None)?;
        let factory = |i| Patch::preset(i);
        // 32 modules with the longest names and values.
        let mut full = Patch::default();
        while full.len() < 32 {
            full.insert(None, Module::new(Kind::Bandpass))?;
        }
        for start in [
            factory(9),
            factory(0),
            factory(1),
            factory(2),
            factory(3),
            full,
        ] {
            for p in 0..PAGES.len() {
                for i in 0..16 {
                    // Library file controls are tested against a private folder.
                    if p == 3 && (8..12).contains(&i) || p == DEVICE && (13..15).contains(&i) {
                        continue;
                    }
                    for d in [1, -1] {
                        a.now.session.tracks[0].lane.sound = start.clone();
                        a.sound = Editor {
                            page: p,
                            module: 99,
                            param: 99,
                            chain: 99,
                            route: 99,
                            lfo: 99,
                            slot: 99,
                            copied: None,
                            set: 99,
                            bus: None,
                        };
                        check(&a);
                        for _ in 0..3 {
                            let _ = a.sound_tool(i, d);
                            assert!(patch(&a).valid());
                            check(&a);
                        }
                    }
                }
            }
        }
        a.sound.page = 0;
        assert!(a.sound_tool(16, 1).is_err());
        // Selection can outlive its track.
        a.now.track = 99;
        assert!(a.sound_tools().is_empty() && a.sound_tool(4, 1).is_err());
        a.now.session.tracks.clear();
        a.now.track = 0;
        assert!(a.sound_tools().is_empty() && a.sound_tool(1, 1).is_err());
        Ok(())
    }

    #[test]
    fn build_a_nested_modulated_sound_and_undo_it() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 0);
        a.sound_tool(7, 1)?;
        assert!(patch(&a).enabled && a.dirty());
        // Gain back one step is Split; fill its second chain.
        a.sound_tool(5, -1)?;
        assert_eq!(patch(&a).modules[0].kind, Kind::Split);
        a.sound_tool(12, 1)?;
        a.sound_tool(14, 1)?;
        a.sound_tool(15, 1)?;
        a.sound_tool(5, 1)?;
        let inner = &patch(&a).modules[0].chains[1][0];
        assert_eq!(inner.kind, Kind::Lowpass);
        a.sound_tool(3, 1)?;
        a.sound_tool(8, -1)?;
        let cutoff = patch(&a).modules[0].chains[1][0].params[1];
        assert!((600. ..800.).contains(&cutoff), "{cutoff}");
        a.sound_tool(11, 1)?;
        assert_eq!((a.sound.page, patch(&a).routes.len()), (1, 1));
        a.sound_tool(5, -1)?;
        a.sound_tool(8, 1)?;
        a.sound_tool(12, 1)?;
        let r = patch(&a).routes[0];
        assert_eq!((r.source, r.param, r.depth), (Source::Macro4, 1, 0.25));
        assert_eq!(patch(&a).macros[0], 0.05);
        // The split cannot be retyped while it holds something.
        page(&mut a, 0);
        a.sound_tool(2, 1)?;
        assert!(a.sound_tool(5, 1).is_err());
        let steps = a.undo.len();
        a.sound_tool(2, 1)?;
        a.sound_tool(14, 1).unwrap_err();
        assert_eq!(a.undo.len(), steps);
        for _ in 0..steps {
            a.action(Undo)?;
        }
        assert_eq!(patch(&a), &Patch::default());
        assert!(!a.dirty());
        check(&a);
        Ok(())
    }

    #[test]
    fn copy_between_tracks_and_change_selection() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 3);
        a.sound_tool(6, 1)?;
        a.sound_tool(12, 1)?;
        page(&mut a, 0);
        a.sound_tool(2, -1)?;
        assert_eq!(a.sound.module, 3);
        a.action(Select(1))?;
        check(&a);
        assert_eq!(patch(&a), &Patch::default());
        page(&mut a, 3);
        a.sound_tool(13, 1)?;
        assert_eq!(patch(&a), &Patch::preset(2));
        a.sound_tool(15, 1)?;
        assert_eq!(patch(&a), &Patch::default());
        assert_eq!(a.now.session.tracks[0].lane.sound, Patch::preset(2));
        Ok(())
    }

    #[test]
    fn user_sounds_stay_in_their_folder_and_are_never_overwritten() -> Result<()> {
        let home = tempfile::tempdir()?;
        let dir = home.path().join("Sounds");
        let mut e = Editor::default();
        let mut p = Patch::preset(1);
        presets(&mut e, &mut p, 5, 1, &dir)?;
        let mut other = Patch::default();
        assert!(presets(&mut e, &mut other, 5, 1, &dir).is_err());
        presets(&mut e, &mut other, 6, 1, &dir)?;
        assert_eq!(p, other);
        presets(&mut e, &mut other, 7, 1, &dir)?;
        assert_eq!(e.slot, 1);
        assert!(presets(&mut e, &mut other, 6, 1, &dir).is_err());
        std::fs::write(slot_path(&dir, 1), r#"{"macros":[5,0,0,0]}"#)?;
        assert!(presets(&mut e, &mut other, 6, 1, &dir).is_err());
        assert_eq!(p, other);
        Ok(())
    }

    #[test]
    fn sound_survives_the_project_file() -> Result<()> {
        let mut a = Studio::new(None)?;
        page(&mut a, 3);
        a.sound_tool(7, 1)?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sound.tcs");
        a.now.session.save(&path, false)?;
        let b = Studio::new(Some(&path))?;
        assert_eq!(patch(&b), &Patch::preset(3));
        Ok(())
    }
}
