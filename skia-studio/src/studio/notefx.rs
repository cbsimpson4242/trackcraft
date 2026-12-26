// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effect, operator and groove pages of the MIDI tools. The first control
//! of every page chooses the next one.
use super::*;
use crate::{
    bridge::Tool,
    session::notefx::{
        arp, Chain, Device, Groove, Kind, Occurrence, Operators, Play, Step, MAX_DEVICES, STEPS,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Devices,
    Pattern,
    Operators,
    Groove,
    Library,
}
impl Page {
    const ALL: [Self; 5] = [
        Self::Devices,
        Self::Pattern,
        Self::Operators,
        Self::Groove,
        Self::Library,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Devices => "Effects",
            Self::Pattern => "Arp pattern",
            Self::Operators => "Operators",
            Self::Groove => "Groove",
            Self::Library => "Library",
        }
    }
}
const SLOTS: usize = 32;
/// Settings of one device in view at a time.
const BANK: usize = 8;

/// What the pages are looking at. Undo and track changes can shorten a chain,
/// so every index is clamped where it is used.
#[derive(Default)]
pub(super) struct Editor {
    pub page: Option<Page>,
    device: usize,
    bank: usize,
    /// Velocity, gate or pitch of the arpeggiator steps.
    lane: usize,
    slot: usize,
    copied: Option<Chain>,
}

fn library() -> Result<PathBuf> {
    Ok(home()?.join("Music/TrackCraft/Skia/NoteEffects"))
}
fn slot_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("Notes-{:02}.json", slot + 1))
}
fn store(dir: &Path, slot: usize, chain: &Chain) -> Result<()> {
    ensure!(!chain.is_empty(), "Add a note effect first");
    let data = chain.to_json()?;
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
fn recall(dir: &Path, slot: usize) -> Result<Chain> {
    use std::io::Read;
    let path = slot_path(dir, slot);
    ensure!(path.is_file(), "Slot {} is empty", slot + 1);
    let mut data = vec![];
    // Bounded, as the file may have been replaced since it was saved.
    std::fs::File::open(path)?
        .take((1 << 20) + 1)
        .read_to_end(&mut data)?;
    Chain::from_json(&data)
}
fn next_of(all: &[(u32, &str)], now: u32, d: i32) -> u32 {
    let i = all.iter().position(|x| x.0 == now).unwrap_or(0);
    all[(i as i32 + d.signum()).clamp(0, all.len() as i32 - 1) as usize].0
}
fn name_of(all: &[(u32, &'static str)], now: u32) -> &'static str {
    all.iter().find(|x| x.0 == now).map_or("-", |x| x.1)
}
fn step_by(value: u8, d: i32, step: i32, low: i32, high: i32) -> u8 {
    (value as i32 + d.signum() * step).clamp(low, high) as u8
}
fn signed_text(value: i8) -> String {
    match value {
        0 => "0".into(),
        v => format!("{v:+}"),
    }
}
fn signed(value: i8, d: i32) -> i8 {
    (value as i32 + d.signum() * 10).clamp(-100, 100) as i8
}

/// A bit for each of the first `n` loops.
fn loops(n: u8) -> u8 {
    ((1u16 << n) - 1) as u8
}

/// Changes to the operators of one note. Shared by the page and the roll keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Mute,
    Chance(i8),
    When(i8),
    Loop(i8),
    /// Turn one loop of the recurrence on or off.
    Turn(u8),
    Repeats(i8),
    Timing(i8),
    Loudness(i8),
    Clear,
}
impl Change {
    pub fn apply(self, o: &mut Operators) -> Result<()> {
        match self {
            Self::Mute => o.mute = !o.mute,
            Self::Chance(d) => o.chance = step_by(o.chance, d as i32, 10, 0, 100),
            Self::When(d) => {
                let all = Occurrence::ALL;
                let i = all.iter().position(|x| *x == o.occurrence).unwrap_or(0);
                o.occurrence = all[cycle(i, all.len(), d as i32)];
            }
            Self::Loop(d) => {
                o.cycles = step_by(o.cycles, d as i32, 1, 1, 8);
                // Loops past the end of the count play again once it grows.
                o.mask |= !loops(o.cycles);
                if o.mask & loops(o.cycles) == 0 {
                    o.mask = u8::MAX;
                }
            }
            Self::Turn(i) => {
                ensure!(
                    i < o.cycles && o.cycles > 1,
                    "Raise Loop length to {} first",
                    i.max(1) + 1
                );
                let mask = o.mask ^ 1 << i;
                ensure!(
                    mask & loops(o.cycles) != 0,
                    "Keep one loop, or mute the note"
                );
                o.mask = mask;
            }
            Self::Repeats(d) => {
                o.repeats = step_by(o.repeats, d as i32, 1, 1, Operators::MAX_REPEATS as i32)
            }
            Self::Timing(d) => o.curve = signed(o.curve, d as i32),
            Self::Loudness(d) => o.ramp = signed(o.ramp, d as i32),
            Self::Clear => *o = Operators::default(),
        }
        Ok(())
    }
}

impl Studio {
    /// Ctrl+F4, and the button beside the piano roll.
    pub fn open_note_effects(&mut self) -> Result<()> {
        self.open_notefx(Page::Devices)
    }
    pub(in crate::studio) fn open_notefx(&mut self, page: Page) -> Result<()> {
        ensure!(!self.midi_recording(), "Stop MIDI recording first");
        self.action(Action::Tab(Tab::Tools(3)))?;
        self.midi.expression = false;
        self.midi.fx.page = Some(page);
        self.status = format!("{}   •   Page changes section   •   F4 closes", page.name());
        Ok(())
    }
    /// Notes effects now apply to, or nothing on tracks without notes.
    fn fx_chain(&self) -> Option<Chain> {
        let t = self.now.session.tracks.get(self.now.track)?;
        t.sequence().ok().map(|s| s.fx)
    }
    /// A seed no track uses yet.
    pub(super) fn fresh_seed(&self) -> u32 {
        let tracks = self.now.session.tracks.iter();
        let used = tracks.filter_map(|t| t.lane.sequence.as_ref().map(|s| s.seed));
        used.max().unwrap_or(0) % 999_999 + 1
    }
    fn fx_apply(&mut self, status: &str, chain: Chain) -> Result<()> {
        ensure!(chain.valid(), "A track holds up to {MAX_DEVICES} effects");
        let seed = self.fresh_seed();
        self.midi_edit(status, |s| {
            if s.seed == 0 {
                s.seed = seed;
            }
            s.fx = chain;
            Ok(())
        })
    }

    /// Change the note effects of the selected track.
    pub(in crate::studio) fn midi_fx(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Chain),
    ) -> Result<()> {
        let mut chain = self.fx_notes()?;
        change(&mut chain);
        self.fx_apply(status, chain)
    }

    pub(super) fn fx_tools(&self, page: Page) -> Vec<Tool> {
        let e = &self.midi.fx;
        let chain = self.fx_chain();
        let shown = chain.is_some();
        let chain = chain.unwrap_or_default();
        let turn = tool("Note effects", "Page", page.name(), false);
        match page {
            Page::Devices => {
                let at = e.device.min(chain.0.len().saturating_sub(1));
                let device = chain.0.get(at);
                let specs = device.map_or(&[][..], |d| d.kind.specs());
                let banks = specs.len().div_ceil(BANK).max(1);
                let bank = e.bank.min(banks - 1);
                let count = chain.0.len();
                let mut out = vec![
                    turn,
                    tool(
                        "Note effects",
                        "Device",
                        device.map_or("None".into(), |_| format!("{} of {count}", at + 1)),
                        false,
                    ),
                    tool(
                        "Note effects",
                        "Type",
                        device.map_or("None", |d| d.kind.name()),
                        false,
                    ),
                    tool(
                        "Note effects",
                        "Power",
                        if device.is_some_and(|d| d.on) {
                            "On"
                        } else {
                            "Off"
                        },
                        device.is_some_and(|d| d.on),
                    ),
                    tool(
                        "Chain",
                        "Add or remove",
                        if shown {
                            count.to_string()
                        } else {
                            "No notes".into()
                        },
                        false,
                    ),
                    tool(
                        "Chain",
                        "Move",
                        device.map_or("-", |_| "Earlier / later"),
                        false,
                    ),
                    tool(
                        "Chain",
                        "Settings",
                        format!("{} of {banks}", bank + 1),
                        false,
                    ),
                    tool("Chain", "Reset device", "", false),
                ];
                for i in 0..BANK {
                    let k = bank * BANK + i;
                    let group = if i < 4 { "Settings" } else { "More settings" };
                    let canvas = device.is_some_and(|d| d.patch.is_some()) && i == 0;
                    out.push(match (device, specs.get(k)) {
                        _ if canvas => tool(group, "Open patch", "Canvas", false),
                        (Some(d), Some(s)) => {
                            tool(group, s.name, s.show(d.get(k)), d.get(k) != s.default)
                        }
                        _ => tool(group, "-", "", false),
                    });
                }
                out
            }
            Page::Pattern => {
                let device = self.fx_arp(&chain).map(|i| &chain.0[i]);
                let length = device.map_or(0, |d| d.get(arp::LENGTH) as usize);
                let mut out = vec![
                    turn,
                    tool(
                        "Note effects",
                        "Show",
                        ["Velocity", "Gate", "Pitch"][e.lane % 3],
                        false,
                    ),
                    tool(
                        "Note effects",
                        "Steps",
                        device.map_or("No arp".into(), |_| length.to_string()),
                        false,
                    ),
                    tool("Note effects", "Reset steps", "", false),
                ];
                let groups = ["Steps 1-4", "Steps 5-8", "Steps 9-12", "Steps 13-16"];
                for i in 0..STEPS {
                    let s = device.map_or(Step::default(), |d| d.step(i));
                    let value = match e.lane % 3 {
                        _ if i >= length => "-".into(),
                        0 if s.velocity == 0 => "Rest".into(),
                        0 => format!("{}%", s.velocity),
                        1 => format!("{}%", s.gate),
                        _ => signed_text(s.pitch),
                    };
                    let on = i < length && s != Step::default();
                    out.push(tool(groups[i / 4], &format!("Step {}", i + 1), value, on));
                }
                out
            }
            Page::Operators => {
                let roll = &self.midi.roll;
                let picked = roll.first().filter(|_| roll.ready());
                let o = picked.map_or(Operators::default(), |i| roll.notes()[i].ops);
                let count = roll.count();
                let mut out = vec![
                    turn,
                    tool(
                        "Note effects",
                        "Selected",
                        if picked.is_none() {
                            "No notes".into()
                        } else {
                            roll::plural(count)
                        },
                        false,
                    ),
                    tool(
                        "Note effects",
                        "Mute",
                        if o.mute { "Muted" } else { "Off" },
                        o.mute,
                    ),
                    tool("Note effects", "Clear all", "", false),
                    tool(
                        "Play when",
                        "Chance",
                        format!("{}%", o.chance),
                        o.chance < 100,
                    ),
                    tool(
                        "Play when",
                        "Condition",
                        o.occurrence.name(),
                        o.occurrence != Occurrence::Always,
                    ),
                    tool("Play when", "Loop length", o.cycles, o.cycles > 1),
                    tool("Play when", "New track seed", self.fx_seed(), false),
                    tool("Repeats", "Count", o.repeats, o.repeats > 1),
                    tool("Repeats", "Speed up", signed_text(o.curve), o.curve != 0),
                    tool("Repeats", "Louder", signed_text(o.ramp), o.ramp != 0),
                    tool("Repeats", "Notes view", "3", false),
                ];
                for i in 0..8 {
                    let value = match (i < o.cycles, o.mask >> i & 1 != 0) {
                        _ if o.cycles == 1 && i == 0 => "Plays",
                        (false, _) => "-",
                        (true, true) => "Plays",
                        (true, false) => "Rests",
                    };
                    out.push(tool(
                        if i < 4 {
                            "In loops 1-4"
                        } else {
                            "In loops 5-8"
                        },
                        &format!("Loop {}", i + 1),
                        value,
                        value == "Plays" && o.cycles > 1,
                    ));
                }
                out
            }
            Page::Groove => {
                let s = &self.now.session;
                let g = s.play.groove;
                let on = |x| if x { "On" } else { "Off" };
                let track = s.tracks.get(self.now.track);
                let sequence = track.and_then(|t| t.sequence().ok());
                let lane = sequence.is_some_and(|s| !s.straight);
                let clip = track
                    .and_then(|t| t.lane.clips.get(self.now.clip))
                    .is_some_and(|c| !c.straight);
                let fill = Play::FILLS.iter().find(|f| f.0 == s.play.fill);
                vec![
                    turn,
                    tool("Note effects", "Groove", on(g.on), g.on),
                    tool(
                        "Note effects",
                        "This track",
                        if shown { on(lane) } else { "No notes" },
                        lane && g.on,
                    ),
                    tool("Note effects", "This clip", on(clip), clip && lane && g.on),
                    tool("Shuffle", "Amount", format!("{}%", g.shuffle), false),
                    tool("Shuffle", "Step", name_of(&Groove::STEPS, g.rate), false),
                    tool("Shuffle", "Triplet feel", "33%", g.shuffle == 33),
                    tool("Shuffle", "Reset groove", "", false),
                    tool("Accent", "Amount", format!("{}%", g.accent), g.accent > 0),
                    tool(
                        "Accent",
                        "Every",
                        name_of(&Groove::ACCENTS, g.accent_rate),
                        false,
                    ),
                    tool("Accent", "Phase", format!("{}%", g.phase), g.phase > 0),
                    tool(
                        "Accent",
                        "Fills",
                        fill.map_or("Off", |f| f.1),
                        s.play.fill > 0,
                    ),
                    tool("Random choices", "Project seed", s.play.seed, false),
                    tool("Random choices", "New track seed", self.fx_seed(), false),
                ]
            }
            Page::Library => {
                let slot = e.slot % SLOTS;
                let used = library().is_ok_and(|d| slot_path(&d, slot).exists());
                let mut out = vec![
                    turn,
                    tool("Note effects", "Copy effects", "", e.copied.is_some()),
                    tool(
                        "Note effects",
                        "Paste effects",
                        if e.copied.is_some() { "Ready" } else { "None" },
                        false,
                    ),
                    tool(
                        "Note effects",
                        "Clear effects",
                        chain.0.len().to_string(),
                        false,
                    ),
                ];
                for (i, name) in Chain::FACTORY.iter().enumerate() {
                    let on = chain == Chain::factory(i);
                    out.push(tool(
                        if i < 4 {
                            "Factory chains"
                        } else {
                            "More factory chains"
                        },
                        name,
                        if on { "Loaded" } else { "Load" },
                        on,
                    ));
                }
                out.extend([
                    tool("Your chains", "Slot", slot + 1, false),
                    tool(
                        "Your chains",
                        "Save",
                        if used { "In use" } else { "Empty" },
                        false,
                    ),
                    tool(
                        "Your chains",
                        "Load",
                        if used { "Ready" } else { "Empty" },
                        false,
                    ),
                    tool("Your chains", "Next empty slot", "", false),
                ]);
                out
            }
        }
    }
    fn fx_seed(&self) -> u32 {
        let t = self.now.session.tracks.get(self.now.track);
        t.and_then(|t| t.lane.sequence.as_ref())
            .map_or(0, |s| s.seed)
    }
    /// The chosen arpeggiator, or the first one.
    fn fx_arp(&self, chain: &Chain) -> Option<usize> {
        let arp = |i: &usize| chain.0[*i].kind == Kind::Arpeggiator;
        let chosen = self.midi.fx.device.min(chain.0.len().saturating_sub(1));
        let first = || (0..chain.0.len()).find(arp);
        (!chain.is_empty())
            .then_some(chosen)
            .filter(arp)
            .or_else(first)
    }

    /// Apply control `i`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn fx_tool(&mut self, page: Page, i: usize, d: i32) -> Result<()> {
        if i == 0 {
            let all = Page::ALL;
            let at = all.iter().position(|p| *p == page).unwrap_or(0);
            self.midi.fx.page = Some(all[cycle(at, all.len(), d)]);
            return Ok(());
        }
        ensure!(i < self.fx_tools(page).len(), "Unknown note control");
        match page {
            Page::Devices => self.fx_device(i, d),
            Page::Pattern => self.fx_pattern(i, d),
            Page::Operators => self.fx_operator(i, d),
            Page::Groove => self.fx_groove(i, d),
            Page::Library => self.fx_library(i, d, &library()?),
        }
    }
    fn fx_notes(&self) -> Result<Chain> {
        self.fx_chain()
            .context("Select a synth, drum or sampler track")
    }
    fn fx_device(&mut self, i: usize, d: i32) -> Result<()> {
        let mut chain = self.fx_notes()?;
        let e = &mut self.midi.fx;
        let at = e.device.min(chain.0.len().saturating_sub(1));
        if i == 4 && d > 0 {
            let at = if chain.is_empty() { 0 } else { at + 1 };
            ensure!(
                chain.0.len() < MAX_DEVICES,
                "A track holds up to {MAX_DEVICES} effects"
            );
            chain.0.insert(at, Device::new(Kind::Arpeggiator));
            (e.device, e.bank) = (at, 0);
            return self.fx_apply("Effect added after this one. Choose its type", chain);
        }
        let count = chain.0.len();
        let device = chain.0.get_mut(at).context("Add an effect first")?;
        let specs = device.kind.specs();
        let status = match i {
            1 => {
                (e.device, e.bank) = (cycle(at, count, d), 0);
                return Ok(());
            }
            2 => {
                let all = Kind::ALL;
                let k = all.iter().position(|k| *k == device.kind).unwrap_or(0);
                *device = Device {
                    on: device.on,
                    ..Device::new(all[cycle(k, all.len(), d)])
                };
                e.bank = 0;
                device.kind.name().to_string()
            }
            3 => {
                device.on = !device.on;
                let state = if device.on { "on" } else { "bypassed" };
                format!("{} {state}", device.kind.name())
            }
            4 => {
                let gone = chain.0.remove(at);
                e.device = at.saturating_sub(1);
                e.bank = 0;
                format!("{} removed", gone.kind.name())
            }
            5 => {
                let to = at as i32 + d;
                ensure!(
                    (0..count as i32).contains(&to),
                    "This effect is already {}",
                    if d > 0 { "last" } else { "first" }
                );
                chain.0.swap(at, to as usize);
                e.device = to as usize;
                format!("Moved to place {} of {count}", to + 1)
            }
            6 => {
                e.bank = cycle(e.bank, specs.len().div_ceil(BANK).max(1), d);
                return Ok(());
            }
            8 if device.patch.is_some() => {
                // Its settings are on the canvas.
                self.action(Action::Tab(Tab::Tools(11)))?;
                self.patch_show(patch::Home::Notes(at));
                self.status = "Y goes back to the track's own patch".into();
                return Ok(());
            }
            7 => {
                *device = Device {
                    on: device.on,
                    ..Device::new(device.kind)
                };
                "Device reset".into()
            }
            _ => {
                let k = e.bank.min(specs.len().div_ceil(BANK).max(1) - 1) * BANK + i - 8;
                let Some(spec) = specs.get(k) else {
                    return Ok(());
                };
                let value = spec.turn(device.get(k), d);
                device
                    .values
                    .extend(specs.iter().skip(device.values.len()).map(|s| s.default));
                device.values[k] = value;
                format!("{}   •   {}", spec.name, spec.show(value))
            }
        };
        self.fx_apply(&status, chain)
    }
    fn fx_pattern(&mut self, i: usize, d: i32) -> Result<()> {
        if i == 1 {
            self.midi.fx.lane = cycle(self.midi.fx.lane, 3, d);
            return Ok(());
        }
        let mut chain = self.fx_notes()?;
        let at = self
            .fx_arp(&chain)
            .context("Add an arpeggiator on the Effects page first")?;
        self.midi.fx.device = at;
        let device = &mut chain.0[at];
        let status = match i {
            2 => {
                let spec = device.kind.specs()[arp::LENGTH];
                let length = spec.turn(device.get(arp::LENGTH), d);
                device.values.resize(device.kind.specs().len(), 0);
                device.values[arp::LENGTH] = length;
                format!("{length} pattern steps")
            }
            3 => {
                device.steps.clear();
                "Every step is plain again".into()
            }
            _ => {
                let k = i - 4;
                let length = device.get(arp::LENGTH) as usize;
                ensure!(k < length, "Raise Steps to use step {}", k + 1);
                let s = &mut device.pattern()[k];
                match self.midi.fx.lane % 3 {
                    0 => s.velocity = step_by(s.velocity, d, 10, 0, 200),
                    1 => s.gate = step_by(s.gate, d, 10, 10, 200),
                    _ => s.pitch = (s.pitch as i32 + d).clamp(-24, 24) as i8,
                }
                format!("Step {}", k + 1)
            }
        };
        self.fx_apply(&status, chain)
    }
    fn fx_operator(&mut self, i: usize, d: i32) -> Result<()> {
        let d = d as i8;
        let change = match i {
            1 => return self.roll_command(Key::Pick(d)),
            2 => Change::Mute,
            3 => Change::Clear,
            4 => Change::Chance(d),
            5 => Change::When(d),
            6 => Change::Loop(d),
            7 => return self.fx_reseed(d as i32),
            8 => Change::Repeats(d),
            9 => Change::Timing(d),
            10 => Change::Loudness(d),
            11 => return self.action(Action::Tab(Tab::Notes)),
            _ => Change::Turn(i as u8 - 12),
        };
        self.roll_command(Key::Operate(change))
    }
    /// Other random choices for this track, or the ones before.
    fn fx_reseed(&mut self, d: i32) -> Result<()> {
        self.fx_notes()?;
        let fresh = self.fresh_seed();
        self.midi_edit("New random choices for this track", |s| {
            s.seed = if d > 0 {
                fresh
            } else {
                s.seed.saturating_sub(1).max(1)
            };
            Ok(())
        })
    }
    fn fx_groove(&mut self, i: usize, d: i32) -> Result<()> {
        match i {
            2 => {
                self.fx_notes()?;
                return self.midi_edit("Groove for this track changed", |s| {
                    s.straight = !s.straight;
                    Ok(())
                });
            }
            13 => return self.fx_reseed(d),
            _ => {}
        }
        self.change(|s, track, clip| {
            let p = &mut s.play;
            let g = &mut p.groove;
            match i {
                1 => g.on = !g.on,
                3 => {
                    let t = s.tracks.get_mut(track).context("Select a clip")?;
                    let c = t.lane.clips.get_mut(clip).context("Select a clip")?;
                    c.straight = !c.straight;
                }
                4 => g.shuffle = step_by(g.shuffle, d, 3, 0, Groove::MAX_SHUFFLE as i32),
                5 => g.rate = next_of(&Groove::STEPS, g.rate, d),
                6 => (g.shuffle, g.on) = (33, true),
                7 => *g = Groove::default(),
                8 => g.accent = step_by(g.accent, d, 5, 0, 100),
                9 => g.accent_rate = next_of(&Groove::ACCENTS, g.accent_rate, d),
                10 => g.phase = (g.phase as i32 + 5 * d).rem_euclid(100) as u8,
                11 => {
                    let all = Play::FILLS;
                    let i = all.iter().position(|f| f.0 == p.fill).unwrap_or(0);
                    p.fill = all[cycle(i, all.len(), d)].0;
                }
                _ => p.seed = (p.seed as i64 + d as i64).clamp(0, 999_999) as u32,
            }
            Ok(())
        })?;
        let p = self.now.session.play;
        self.status = match i {
            1 if p.groove.on => "Groove on   •   Notes shows where steps land".into(),
            12 => format!("Random choices follow project seed {}", p.seed),
            11 => "Notes marked On fill play then, and No fill notes rest".into(),
            4..=10 if !p.groove.on => "Turn Groove on to hear this".into(),
            _ => "Updated • Ctrl+Z to undo".into(),
        };
        Ok(())
    }
    fn fx_library(&mut self, i: usize, d: i32, dir: &Path) -> Result<()> {
        let e = &mut self.midi.fx;
        e.slot %= SLOTS;
        let (status, chain) = match i {
            12 => {
                e.slot = cycle(e.slot, SLOTS, d);
                return Ok(());
            }
            15 => {
                e.slot = (0..SLOTS)
                    .map(|n| (e.slot + n) % SLOTS)
                    .find(|&s| !slot_path(dir, s).exists())
                    .context("Every slot is in use")?;
                return Ok(());
            }
            1 | 13 => {
                let chain = self.fx_notes()?;
                if i == 1 {
                    ensure!(!chain.is_empty(), "Add a note effect first");
                    self.midi.fx.copied = Some(chain);
                    self.status = "Copied. Select another track to paste".into();
                } else {
                    store(dir, self.midi.fx.slot, &chain)?;
                    self.status = "Saved in ~/Music/TrackCraft/Skia/NoteEffects".into();
                }
                return Ok(());
            }
            2 => {
                let chain = e.copied.clone().context("Copy effects first")?;
                ("Effects pasted".into(), chain)
            }
            3 => ("Effects cleared".into(), Chain::default()),
            14 => ("Effects loaded".into(), recall(dir, e.slot)?),
            _ => (
                format!("{} loaded", Chain::FACTORY[i - 4]),
                Chain::factory(i - 4),
            ),
        };
        self.fx_notes()?;
        (self.midi.fx.device, self.midi.fx.bank) = (0, 0);
        self.fx_apply(&status, chain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Note;

    fn chain(a: &Studio) -> Chain {
        a.fx_chain().unwrap()
    }
    fn first(a: &Studio) -> Note {
        let roll = &a.midi.roll;
        roll.notes()[roll.first().unwrap()]
    }
    /// Labels and values fit their cards on every page.
    fn check(a: &Studio, page: Page) {
        let tools = a.fx_tools(page);
        let mut cards = vec![];
        for t in &tools {
            if cards.last() != Some(&t.group) {
                cards.push(t.group);
            }
            assert!(t.label.chars().count() <= 16, "{}", t.label);
            assert!(t.value.chars().count() <= 15, "{}: {}", t.label, t.value);
        }
        let mut unique = cards.clone();
        unique.sort_unstable();
        unique.dedup();
        assert!(cards.len() <= 5 && unique.len() == cards.len(), "{cards:?}");
        assert_eq!(tools[0].value, page.name());
    }

    #[test]
    fn every_control_is_safe_in_every_state() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_note_effects()?;
        let full: Vec<_> = Kind::ALL.into_iter().map(Device::new).collect();
        for start in [Chain::default(), Chain::factory(1), Chain(full)] {
            for page in Page::ALL {
                for i in 0..a.fx_tools(page).len() {
                    // Files are tested against a private folder.
                    if page == Page::Library && (13..=14).contains(&i) {
                        continue;
                    }
                    for d in [1, -1] {
                        a.now.track = 0;
                        a.fx_apply("", start.clone())?;
                        a.midi.fx = Editor {
                            page: Some(page),
                            device: 99,
                            bank: 99,
                            lane: 99,
                            slot: 99,
                            copied: None,
                        };
                        a.roll_command(Key::All)?;
                        for _ in 0..3 {
                            let _ = a.midi_tool(i, d);
                            a.midi.fx.page = Some(page);
                            assert!(chain(&a).valid());
                            check(&a, page);
                        }
                    }
                }
            }
        }
        // An audio track, and no track at all.
        for tracks in [6, 0] {
            a.now.track = usize::from(tracks > 0);
            a.now.session.tracks.truncate(tracks);
            for page in Page::ALL {
                for i in 1..a.fx_tools(page).len() {
                    let _ = a.fx_tool(page, i, 1);
                }
                check(&a, page);
            }
        }
        Ok(())
    }

    #[test]
    fn build_reorder_bypass_and_undo_a_chain() -> Result<()> {
        let mut a = Studio::new(None)?;
        let lane = a.now.session.tracks[0].lane.clone();
        a.open_note_effects()?;
        assert!(a.midi_tool(2, 1).is_err());
        a.midi_tool(4, 1)?;
        a.midi_tool(4, 1)?;
        a.midi_tool(2, 1)?;
        let kinds = |a: &Studio| -> Vec<_> { chain(a).0.iter().map(|d| d.kind).collect() };
        assert_eq!(kinds(&a), [Kind::Arpeggiator, Kind::Chord]);
        a.midi_tool(5, -1)?;
        assert_eq!(kinds(&a), [Kind::Chord, Kind::Arpeggiator]);
        assert!(a.midi_tool(5, -1).is_err());
        // The second page of the chord's settings holds voice five.
        a.midi_tool(6, 1)?;
        a.midi_tool(9, 1)?;
        assert_eq!(chain(&a).0[0].get(9), 5);
        a.midi_tool(3, 1)?;
        assert!(!chain(&a).0[0].on && a.fx_seed() > 0);
        a.midi_tool(1, 1)?;
        a.midi_tool(9, 1)?;
        assert_eq!(chain(&a).0[1].get(arp::RATE), 6);
        a.midi_tool(7, 1)?;
        assert_eq!(chain(&a).0[1], Device::new(Kind::Arpeggiator));
        // Several of one kind are fine.
        a.midi_tool(4, 1)?;
        a.midi_tool(4, -1)?;
        assert_eq!(kinds(&a).len(), 2);
        let last = chain(&a);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("effects.tcs");
        a.now.session.save(&path, false)?;
        assert_eq!(chain(&Studio::new(Some(&path))?), last);
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        assert_eq!(a.now.session.tracks[0].lane, lane);
        // F4 leads back to the MIDI tools.
        a.action(Action::Tab(Tab::Tools(3)))?;
        assert!(a.midi.fx.page.is_none());
        assert_eq!(a.midi_tools()[0].label, "New sequence");
        a.midi_tool(16, 1)?;
        assert_eq!(a.midi.fx.page, Some(Page::Devices));
        Ok(())
    }

    #[test]
    fn arpeggiator_steps_are_edited_in_place() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_notefx(Page::Pattern)?;
        assert!(a.midi_tool(4, 1).is_err());
        a.fx_apply("", Chain::factory(3))?;
        assert!(a.midi_tool(4, 1).is_err());
        a.fx_apply(
            "",
            Chain(vec![
                Device::new(Kind::Echo),
                Device::new(Kind::Arpeggiator),
            ]),
        )?;
        for _ in 0..10 {
            a.midi_tool(5, -1)?;
        }
        a.midi_tool(1, 1)?;
        a.midi_tool(6, 1)?;
        a.midi_tool(1, 1)?;
        a.midi_tool(11, -1)?;
        let step = |a: &Studio, i| chain(a).0[1].step(i);
        assert_eq!(step(&a, 1).velocity, 0);
        assert_eq!(step(&a, 2).gate, 110);
        assert_eq!(step(&a, 7).pitch, -1);
        assert!(a.midi_tool(12, 1).is_err());
        a.midi_tool(2, 1)?;
        a.midi_tool(12, 1)?;
        assert_eq!(step(&a, 8).pitch, 1);
        a.midi_tool(3, 1)?;
        assert_eq!(step(&a, 1), Step::default());
        Ok(())
    }

    #[test]
    fn operators_change_the_selection_in_one_step() -> Result<()> {
        let mut a = Studio::new(None)?;
        let before = a.now.session.tracks[0].lane.clone();
        a.open_notefx(Page::Operators)?;
        assert!(a.midi_tool(4, -1).is_err());
        a.midi_tool(1, 1)?;
        assert_eq!(a.midi.roll.count(), 1);
        a.midi_tool(4, -1)?;
        a.midi_tool(4, -1)?;
        assert_eq!(first(&a).ops.chance, 80);
        // The pattern became a sequence, with its own random choices.
        assert!(a.now.session.tracks[0].lane.sequence.is_some() && a.fx_seed() == 1);
        a.midi_tool(5, 1)?;
        assert_eq!(first(&a).ops.occurrence, Occurrence::First);
        a.midi_tool(5, -1)?;
        assert!(a.midi_tool(13, 1).is_err());
        for _ in 0..3 {
            a.midi_tool(6, 1)?;
        }
        a.midi_tool(12, 1)?;
        a.midi_tool(14, 1)?;
        let o = first(&a).ops;
        assert_eq!((o.cycles, o.summary().as_str()), (4, "80%, 2+4/4"));
        // The last loop left can only be muted, and shortening brings all back.
        a.midi_tool(6, -1)?;
        assert!(a.midi_tool(13, 1).is_err());
        a.midi_tool(6, -1)?;
        a.midi_tool(6, -1)?;
        assert_eq!(first(&a).ops.summary(), "80%");
        a.midi_tool(8, 1)?;
        a.midi_tool(9, 1)?;
        a.midi_tool(10, -1)?;
        let o = first(&a).ops;
        assert_eq!((o.repeats, o.curve, o.ramp), (2, 10, -10));
        // One value for the whole selection leaves the others alone.
        a.roll_command(Key::All)?;
        let steps = a.undo.len();
        a.midi_tool(2, 1)?;
        assert_eq!(a.undo.len(), steps + 1);
        let notes = a.midi.roll.notes();
        assert!(notes.iter().all(|n| n.ops.mute));
        assert_eq!(notes.iter().filter(|n| n.ops.repeats == 2).count(), 1);
        a.midi_tool(3, 1)?;
        assert!(a.midi.roll.notes().iter().all(|n| n.ops.is_default()));
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        assert_eq!(a.now.session.tracks[0].lane, before);
        // The same from the keyboard, straight in the roll.
        a.action(Action::Tab(Tab::Notes))?;
        a.roll_key(Key::Pick(1), false)?;
        a.roll_key(Key::Operate(Change::Repeats(1)), false)?;
        a.roll_key(Key::Operate(Change::Mute), false)?;
        assert_eq!(first(&a).ops.summary(), "Muted, x2");
        a.roll_key(Key::Operators, false)?;
        assert_eq!(a.midi.fx.page, Some(Page::Operators));
        assert_eq!(a.midi_tools()[2].value, "Muted");
        Ok(())
    }

    #[test]
    fn groove_page_reaches_project_track_and_clip() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_notefx(Page::Groove)?;
        a.midi_tool(1, 1)?;
        a.midi_tool(4, 1)?;
        a.midi_tool(5, 1)?;
        a.midi_tool(8, 1)?;
        a.midi_tool(11, 1)?;
        a.midi_tool(12, 1)?;
        let p = a.now.session.play;
        let g = p.groove;
        assert!(g.on && (g.shuffle, g.rate, g.accent) == (36, 240, 5));
        assert_eq!((p.fill, p.seed), (1, 1));
        a.roll_sync();
        assert_eq!(a.midi.roll.groove, Some(g));
        // The playhead follows the shifted steps.
        let clock = Clock::new(&a.now.session.tracks[0], BAR).with(Some(g));
        for tick in (0..BAR).step_by(37) {
            let back = clock.tick(clock.frame(tick as f64));
            assert!((back - tick as f64).abs() < 0.08, "{tick} became {back}");
        }
        a.midi_tool(3, 1)?;
        a.roll_sync();
        assert_eq!(a.midi.roll.groove, None);
        a.midi_tool(3, 1)?;
        a.midi_tool(2, 1)?;
        a.roll_sync();
        assert_eq!(a.midi.roll.groove, None);
        a.midi_tool(7, 1)?;
        assert_eq!(a.now.session.play.groove, Groove::default());
        Ok(())
    }

    #[test]
    fn chains_are_copied_and_kept_in_numbered_slots() -> Result<()> {
        let home = tempfile::tempdir()?;
        let dir = home.path().join("NoteEffects");
        let mut a = Studio::new(None)?;
        a.open_notefx(Page::Library)?;
        assert!(a.fx_library(13, 1, &dir).is_err() && a.midi_tool(1, 1).is_err());
        a.midi_tool(5, 1)?;
        assert_eq!(chain(&a), Chain::factory(1));
        a.midi_tool(1, 1)?;
        a.fx_library(13, 1, &dir)?;
        assert!(a.fx_library(13, 1, &dir).is_err());
        a.midi_tool(3, 1)?;
        assert!(chain(&a).is_empty());
        a.fx_library(14, 1, &dir)?;
        assert_eq!(chain(&a), Chain::factory(1));
        a.fx_library(15, 1, &dir)?;
        assert_eq!(a.midi.fx.slot, 1);
        assert!(a.fx_library(14, 1, &dir).is_err());
        std::fs::write(slot_path(&dir, 1), "[{\"kind\":\"Echo\"}]")?;
        assert!(a.fx_library(14, 1, &dir).is_err());
        // Pasting works on another note track, and gives it a seed of its own.
        a.action(Select(5))?;
        a.midi_tool(2, 1)?;
        assert_eq!((chain(&a), a.fx_seed()), (Chain::factory(1), 2));
        a.action(Select(1))?;
        assert!(a.midi_tool(2, 1).is_err());
        Ok(())
    }

    #[test]
    fn a_longer_note_in_a_step_pattern_keeps_its_envelope() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.roll_sync();
        a.midi.roll.cursor = (STEP, 61);
        a.midi.length = 3;
        a.roll_sync();
        a.roll_command(Key::Insert)?;
        let seq = a.now.session.tracks[0].sequence()?;
        assert!(a.now.session.tracks[0].lane.sequence.is_some() && seq.inside);
        a.action(Action::Tab(Tab::Tools(3)))?;
        assert_eq!(a.midi_tools()[11].value, "10 ms");
        // Setting the release asks for one after the note.
        a.midi_tool(11, 1)?;
        let seq = a.now.session.tracks[0].sequence()?;
        assert_eq!((seq.inside, seq.release), (false, 30));
        Ok(())
    }
}
