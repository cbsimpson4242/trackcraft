// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effect, operator and groove pages of the MIDI tools. The first control
//! of every page chooses the next one.
use super::browser::slots::{self, Shelf};
use super::*;
#[path = "notefx/rows.rs"]
pub mod rows;
use crate::{
    audio::automation::lilt::Beat,
    bridge::Tool,
    session::notefx::{
        arp, listens_at, nest, source, steps, twelve, Chain, Chords, Device, Groove, Kind,
        Occurrence, Operators, Play, ScaleFile, Step, FIELDS, FILE, LONG, NOTES, OWN, PATTERN,
        SHAPES, SKIP, STEPS,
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
            Self::Pattern => "Steps",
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
pub(in crate::studio) struct Editor {
    pub page: Option<Page>,
    pub(in crate::studio) device: usize,
    bank: usize,
    /// Velocity, gate or pitch of the arpeggiator steps.
    lane: usize,
    slot: usize,
    copied: Option<Chain>,
    /// Which sixteen steps of a long pattern are on the page.
    part: usize,
    /// The device an open file list is for, with its track.
    wanted: Option<(usize, usize)>,
    /// Chords of another track for live keys, with the revision and the track
    /// they were read from.
    chords: Option<(u64, u16, Chords)>,
    /// A chord that is being taken from a keyboard.
    learn: Option<Learn>,
    /// The page of a generator with rows of steps.
    pub(in crate::studio) rows: rows::Rows,
}
/// The keys that are down and all of the chord so far, for one effect of one
/// track.
struct Learn {
    home: (usize, usize),
    down: Vec<u8>,
    chord: Vec<u8>,
}
/// The device on the page, for the picture beside its settings.
pub struct NoteDevice<'a> {
    pub device: &'a Device,
    pub bpm: session::Bpm,
    /// The key of the project at the playhead.
    pub key: Option<session::key::Key>,
    /// The pattern page is open, on these sixteen steps.
    pub part: Option<usize>,
    pub lane: usize,
    /// What the page of rows is at.
    pub rows: Option<rows::Sight>,
}
/// Cards of the pattern page, for every sixteen steps of the longest one.
const GROUPS: [&str; LONG / 4] = [
    "Steps 1-4",
    "Steps 5-8",
    "Steps 9-12",
    "Steps 13-16",
    "Steps 17-20",
    "Steps 21-24",
    "Steps 25-28",
    "Steps 29-32",
    "Steps 33-36",
    "Steps 37-40",
    "Steps 41-44",
    "Steps 45-48",
    "Steps 49-52",
    "Steps 53-56",
    "Steps 57-60",
    "Steps 61-64",
];

fn library() -> Result<PathBuf> {
    Ok(home()?.join("Music/TrackCraft/Skia/NoteEffects"))
}
pub(in crate::studio) fn slot_path(dir: &Path, slot: usize) -> PathBuf {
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
pub(in crate::studio) fn recall(dir: &Path, slot: usize) -> Result<Chain> {
    use std::io::Read;
    let path = slot_path(dir, slot);
    ensure!(path.is_file(), "Slot {} is empty", slot + 1);
    let mut data = vec![];
    // Bounded, as the file may have been replaced since it was saved.
    std::fs::File::open(path)?
        .take((1 << 20) + 1)
        .read_to_end(&mut data)?;
    let mut chain = Chain::from_json(&data)?;
    // The tracks it listened to belong to the project it was made in.
    chain.relisten(|_| 0);
    Ok(chain)
}
fn next_of(all: &[(u32, &str)], now: u32, d: i32) -> Result<u32> {
    let i = all.iter().position(|x| x.0 == now).unwrap_or(0);
    Ok(all[choices::pick_to(i, d.signum(), all.len(), |i| all[i].1)?].0)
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

/// Factory chains ahead of the slots on the library page.
const FIRST: usize = 8;
/// Which setting says how long the pattern of a device is.
fn place_of(d: &Device) -> usize {
    match d.kind {
        Kind::StepPlayer => steps::LENGTH,
        _ => arp::LENGTH,
    }
}
fn pattern_length(d: &Device) -> usize {
    d.get(place_of(d)) as usize
}
/// Values each step of a pattern has. The step player rolls dice where the
/// arpeggiator skips.
const LANES: usize = 4;
/// The name of a value of the steps.
pub fn lane_name(d: Option<&Device>, lane: usize) -> &'static str {
    match lane % LANES {
        0 => "Velocity",
        1 => "Gate",
        2 => "Pitch",
        _ if d.is_some_and(skips) => "Skip",
        _ => "Chance",
    }
}
/// Lets the setting `place` of a note effect name another track.
fn listen_to(
    s: &mut Session,
    (track, way): (usize, crate::session::rig::Way),
    (at, place): (usize, usize),
    id: u16,
) -> Result<()> {
    let t = &mut s.tracks[track];
    if t.lane.sequence.is_none() {
        t.lane.sequence = Some(t.sequence()?);
    }
    let q = t
        .lane
        .within_mut(way.path())
        .and_then(|l| l.sequence.as_mut());
    let device = q.and_then(|q| q.fx.get_mut(at));
    let device = device.context("This effect is gone")?;
    let all = device.kind.specs().iter().skip(device.values.len());
    device.values.extend(all.map(|s| s.default));
    device.values[place] = i16::try_from(id).context("Too many tracks")?;
    Ok(())
}
fn skips(d: &Device) -> bool {
    d.kind == Kind::Arpeggiator
}
/// Every setting has a place of its own, those that were missing with their
/// defaults.
fn fill(d: &mut Device) {
    let all = d.kind.specs().iter().skip(d.values.len());
    d.values.extend(all.map(|s| s.default));
}
/// Settings whose card shows more than their number.
fn own_text(d: &Device, k: usize) -> bool {
    listens_at(d) == Some(k)
        || d.kind == Kind::Retune && (NOTES..NOTES + 12).contains(&k) && twelve(d).is_some()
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
    Channel(i8),
    Clear,
}
impl Change {
    pub fn apply(self, o: &mut Operators) -> Result<()> {
        match self {
            Self::Mute => o.mute = !o.mute,
            Self::Chance(d) => o.chance = step_by(o.chance, d as i32, 10, 0, 100),
            Self::When(d) => {
                let all = Occurrence::ALL;
                o.occurrence = choices::turn(&all, &o.occurrence, d.into(), |x| x.name())?;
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
                    "Keep one loop, or mute it"
                );
                o.mask = mask;
            }
            Self::Repeats(d) => {
                o.repeats = step_by(o.repeats, d as i32, 1, 1, Operators::MAX_REPEATS as i32)
            }
            Self::Timing(d) => o.curve = signed(o.curve, d as i32),
            Self::Loudness(d) => o.ramp = signed(o.ramp, d as i32),
            Self::Channel(d) => {
                o.channel = step_by(o.channel, d as i32, 1, 0, Operators::CHANNELS as i32 - 1)
            }
            Self::Clear => {
                let layer = o.layer;
                *o = Operators {
                    layer,
                    ..Operators::default()
                }
            }
        }
        Ok(())
    }
}

/// The settings of the groove that have automation lanes, by their controls.
const GROOVE: [(usize, Beat); 5] = [
    (4, Beat::Shuffle),
    (5, Beat::Step),
    (8, Beat::Accent),
    (9, Beat::Every),
    (10, Beat::Phase),
];

impl Studio {
    /// Ctrl+F4, and the button beside the piano roll.
    pub fn open_note_effects(&mut self) -> Result<()> {
        self.open_notefx(Page::Devices)
    }
    /// Choose the effect whose settings the page shows.
    #[cfg(test)]
    pub(in crate::studio) fn choose_notefx(&mut self, device: usize) {
        self.midi.fx.device = device;
    }
    pub(in crate::studio) fn open_notefx(&mut self, page: Page) -> Result<()> {
        ensure!(!self.midi_recording(), "Stop MIDI recording first");
        self.action(Action::Tab(Tab::Tools(3)))?;
        self.midi.expression = false;
        self.midi.fx.page = Some(page);
        self.status = format!("{}   •   Page changes section   •   F4 closes", page.name());
        Ok(())
    }
    /// The effect whose settings are shown, by its place in the chain.
    pub(in crate::studio) fn fx_at(&self) -> Option<usize> {
        self.midi.fx.page?;
        let n = self.fx_chain().map_or(0, |c| c.all().len());
        Some(self.midi.fx.device.min(n.saturating_sub(1)))
    }
    /// Notes effects now apply to, or nothing on tracks without notes.
    fn fx_chain(&self) -> Option<Chain> {
        let t = self.now.session.tracks.get(self.now.track)?;
        if self.way().out().is_none() {
            return t.sequence().ok().map(|s| s.fx);
        }
        let q = self.lane()?.sequence.as_ref();
        q.map(|q| q.fx.clone())
    }
    /// A seed no track uses yet.
    pub(in crate::studio) fn fresh_seed(&self) -> u32 {
        let tracks = self.now.session.tracks.iter();
        let used = tracks.filter_map(|t| t.lane.sequence.as_ref().map(|s| s.seed));
        used.max().unwrap_or(0) % 999_999 + 1
    }
    fn fx_apply(&mut self, status: &str, mut chain: Chain) -> Result<()> {
        // What is at rest is not written down, as before there was more of it.
        chain.each_mut(&mut |d| d.trim());
        ensure!(chain.valid(), Chain::full());
        let seed = self.fresh_seed();
        let way = self.way();
        if way.out().is_some() {
            let (mut seq, bank) = self.own_sequence()?;
            if seq.fx == chain {
                self.status = "Nothing to change".into();
                return Ok(());
            }
            seq.fx = chain;
            return self.midi_apply(status, |s, i| {
                s.put_own(i, way, seq, bank)?;
                // Random choices in a chain are those of its track.
                let q = s.tracks[i].lane.sequence.as_mut();
                if let Some(q) = q.filter(|q| q.seed == 0) {
                    q.seed = seed;
                }
                Ok(())
            });
        }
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

    /// All of these, with a step player first where steps are asked for.
    #[cfg(test)]
    pub(in crate::studio) fn midi_effects_for_test(
        &mut self,
        kinds: impl IntoIterator<Item = Kind>,
    ) -> Result<()> {
        let mut all: Vec<_> = kinds.into_iter().map(Device::new).collect();
        all.sort_by_key(|d| d.kind != Kind::StepPlayer);
        self.midi.fx.device = 0;
        self.fx_apply("", Chain(all))
    }

    pub(super) fn fx_tools(&self, page: Page) -> Vec<Tool> {
        let e = &self.midi.fx;
        let chain = self.fx_chain();
        let shown = chain.is_some();
        let chain = chain.unwrap_or_default();
        let turn = tool("Note effects", "Page", page.name(), false);
        match page {
            Page::Devices => {
                let all = chain.all();
                let at = e.device.min(all.len().saturating_sub(1));
                let device = all.get(at).copied();
                let specs = device.map_or(&[][..], |d| d.kind.specs());
                let banks = specs.len().div_ceil(BANK).max(1);
                let bank = e.bank.min(banks - 1);
                let count = all.len();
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
                        match device {
                            Some(d) if d.off => "Deactivated",
                            Some(d) if d.on => "On",
                            _ => "Off",
                        },
                        device.is_some_and(|d| d.on && !d.off),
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
                        (Some(d), Some(s)) if own_text(d, k) => {
                            tool(group, s.name, self.fx_text(d, k), d.get(k) != s.default)
                        }
                        (Some(d), Some(s)) => {
                            tool(group, s.name, s.show(d.get(k)), d.get(k) != s.default)
                        }
                        _ => tool(group, "-", "", false),
                    });
                }
                if let Some(d) = device.filter(|d| d.kind == Kind::Retune) {
                    let name = d.scale.as_ref().map_or("None", |s| s.name.as_str());
                    let name = name.chars().take(15).collect::<String>();
                    out.push(tool(
                        "More settings",
                        "Load scale file",
                        name,
                        d.scale.is_some(),
                    ));
                }
                if device.is_some_and(|d| d.kind == Kind::Chord) {
                    let on = self.fx_learns();
                    let value = if on { "Hold a chord" } else { "Off" };
                    out.push(tool("More settings", "Learn chord", value, on));
                }
                if let Some(d) = device.filter(|d| d.kind == Kind::Humanize) {
                    let name = d.shape().map_or("Your own", |i| SHAPES[i].0);
                    out.push(tool("More settings", "Timing shape", name, d.shape().is_some()));
                }
                out
            }
            Page::Pattern => {
                let device = self.fx_arp(&chain).and_then(|i| chain.get(i));
                if let Some(d) = device.filter(|d| matches!(d.kind, Kind::Rows | Kind::Strum)) {
                    return self.rows_tools(turn, self.rows_shown().unwrap_or(d));
                }
                let length = device.map_or(0, pattern_length);
                let part = device.map_or(0, |d| self.fx_part(d));
                let long = device.is_some_and(|d| d.kind.pattern() > STEPS);
                let lane = e.lane % LANES;
                let mut out = vec![
                    turn,
                    tool("Note effects", "Show", lane_name(device, lane), false),
                    tool(
                        "Note effects",
                        "Steps",
                        device.map_or("No arp".into(), |_| length.to_string()),
                        false,
                    ),
                    tool("Note effects", "Reset steps", "", false),
                ];
                for i in part * STEPS..(part + 1) * STEPS {
                    let s = device.map_or(Step::default(), |d| d.step(i));
                    let value = match lane {
                        3 if device.is_some_and(skips) => match (i < length, s.skip) {
                            (false, _) => "-".into(),
                            (_, true) => "Skipped".into(),
                            _ => "Played".into(),
                        },
                        3 => format!("{}%", s.chance),
                        _ if i >= length => "-".into(),
                        0 if s.velocity == 0 => "Rest".into(),
                        0 => format!("{}%", s.velocity),
                        1 => format!("{}%", s.gate),
                        _ => signed_text(s.pitch),
                    };
                    let on = i < length && s != Step::default();
                    out.push(tool(GROUPS[i / 4], &format!("Step {}", i + 1), value, on));
                }
                out.push(tool(
                    GROUPS[part * 4 + 3],
                    "Part",
                    if long {
                        format!("{} of {}", part + 1, LONG / STEPS)
                    } else {
                        "All shown".into()
                    },
                    false,
                ));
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
                // Where an automation curve has it, if there is one.
                let now = |b: Beat, own: String| {
                    let param = auto::Param::Groove(b);
                    if !s.steers(Owner::PROJECT, &param) {
                        return own;
                    }
                    let at = self.param_now(Owner::PROJECT, &param);
                    let info = auto::info(s, Owner::PROJECT, &param);
                    let text = at.zip(info).map(|(v, i)| i.scale.show(v).replace(' ', ""));
                    text.map_or(own, |t| format!("{t} now"))
                };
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
                    tool("Shuffle", "Amount", now(Beat::Shuffle, format!("{}%", g.shuffle)), false),
                    tool(
                        "Shuffle",
                        "Step",
                        now(Beat::Step, name_of(&Groove::STEPS, g.rate).into()),
                        false,
                    ),
                    tool("Shuffle", "Triplet feel", "33%", g.shuffle == 33),
                    tool("Shuffle", "Reset groove", "", false),
                    tool(
                        "Accent",
                        "Amount",
                        now(Beat::Accent, format!("{}%", g.accent)),
                        g.accent > 0,
                    ),
                    tool(
                        "Accent",
                        "Every",
                        now(Beat::Every, name_of(&Groove::ACCENTS, g.accent_rate).into()),
                        false,
                    ),
                    tool(
                        "Accent",
                        "Phase",
                        now(Beat::Phase, format!("{}%", g.phase)),
                        g.phase > 0,
                    ),
                    tool(
                        "Accent",
                        "Fills",
                        fill.map_or("Off", |f| f.1),
                        s.play.fill > 0,
                    ),
                    tool("Random choices", "Project seed", s.play.seed, false),
                    tool("Random choices", "New track seed", self.fx_seed(), false),
                    tool(
                        "Random choices",
                        "New dice",
                        match self.dice_song_refusal() {
                            None => "For all ranges",
                            Some(_) => "No ranges",
                        },
                        false,
                    ),
                ]
            }
            Page::Library => {
                let slot = e.slot % SLOTS;
                let used = match self.slots_on() {
                    true => self.slot_used(Shelf::Notes, slot),
                    false => library().is_ok_and(|d| slot_path(&d, slot).exists()),
                };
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
                        chain.all().len().to_string(),
                        false,
                    ),
                ];
                for (i, name) in Chain::FACTORY.iter().enumerate().take(FIRST) {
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
                for (i, name) in Chain::FACTORY.iter().enumerate().skip(FIRST) {
                    let on = chain == Chain::factory(i);
                    let value = if on { "Loaded" } else { "Load" };
                    out.push(tool("Still more chains", name, value, on));
                }
                out
            }
        }
    }
    fn fx_seed(&self) -> u32 {
        let t = self.now.session.tracks.get(self.now.track);
        t.and_then(|t| t.lane.sequence.as_ref())
            .map_or(0, |s| s.seed)
    }
    /// The device on the page and what else its picture depends on.
    pub(in crate::studio) fn note_device(&self) -> Option<NoteDevice<'_>> {
        let page = self.midi.fx.page?;
        if self.control_page().is_some() || self.tab != Tab::Tools(3) {
            return None;
        }
        let chain = &self.lane()?.sequence.as_ref()?.fx;
        let mut rows = None;
        let (device, part) = match page {
            Page::Devices => {
                let at = self.midi.fx.device.min(chain.all().len().saturating_sub(1));
                (chain.get(at)?, None)
            }
            Page::Pattern => {
                let d = chain.get(self.fx_arp(chain)?)?;
                if matches!(d.kind, Kind::Rows | Kind::Strum) {
                    rows = Some(self.rows_sight());
                }
                let d = self.rows_shown().unwrap_or(d);
                (d, Some(self.fx_part(d)))
            }
            _ => return None,
        };
        Some(NoteDevice {
            device,
            bpm: self.now.session.bpm_at(self.cursor),
            key: self.key_here(),
            part,
            lane: self.midi.fx.lane % LANES,
            rows,
        })
    }
    fn fx_part(&self, d: &Device) -> usize {
        self.midi.fx.part % (d.kind.pattern() / STEPS).max(1)
    }
    /// Text for the settings that a number would not explain.
    fn fx_text(&self, d: &Device, k: usize) -> String {
        if listens_at(d) == Some(k) {
            let tracks = self.now.session.tracks.iter();
            let found = source(d).map(|id| tracks.clone().find(|t| t.lane.routing.id == id));
            return match found {
                None => "None".into(),
                Some(None) => "Gone".into(),
                Some(Some(t)) => t.lane.name.chars().take(15).collect(),
            };
        }
        let value = twelve(d).map_or(0, |all| all[k - NOTES]);
        d.kind.specs()[k].show(value)
    }
    /// The next track with notes for a device that listens to one, by its
    /// identity, which it is given if it has none yet.
    fn fx_source(&mut self, at: usize, d: i32) -> Result<()> {
        let chain = self.fx_notes()?;
        let device = chain.get(at).context("This effect is gone")?;
        let place = listens_at(device).context("This effect listens to no track")?;
        let what = match device.kind {
            Kind::Receiver => "Notes from",
            _ => "Chords from",
        };
        let s = &self.now.session;
        let others: Vec<usize> = (0..s.tracks.len())
            .filter(|&i| i != self.now.track && s.tracks[i].sequence().is_ok())
            .collect();
        ensure!(!others.is_empty(), "Add another track with notes first");
        let id = source(device).unwrap_or(0);
        let now = others
            .iter()
            .position(|&i| id > 0 && s.tracks[i].lane.routing.id == id);
        let (track, way) = (self.now.track, self.way());
        // Whatever would play its own notes again is passed over, and named.
        let (mut refused, mut why) = (vec![], None);
        let mut next = now.map_or(0, |i| i + 1);
        let mut first = None;
        if choices::listing() {
            let mut draft = s.clone();
            listen_to(&mut draft, (track, way), (at, place), 0)?;
            let draft = std::cell::RefCell::new(draft);
            let closes = |to: usize| {
                let mut s = draft.borrow_mut();
                // Only one that hears others can lead back to this track.
                if s.posts_alone(to) {
                    return false;
                }
                let Ok(audio::routing::Key::Track(id)) = audio::routing::track_key(&mut s, to)
                else {
                    return false;
                };
                let set = listen_to(&mut s, (track, way), (at, place), id);
                set.and_then(|_| s.check_posts()).is_err()
            };
            let row = |i: usize| match i.checked_sub(1) {
                None => choices::Row::new("No track"),
                Some(k) => {
                    let to = others[k];
                    let why = closes(to).then_some("It would play its own notes again");
                    choices::Row::new(&s.tracks[to].lane.name).id(to as u64).refused(why)
                }
            };
            first = Some(choices::choose(Some(next), others.len() + 1, row, || Ok(next))?);
        }
        for _ in 0..=others.len() {
            // None comes before the first one.
            next = first.take().unwrap_or_else(|| cycle(next, others.len() + 1, d));
            let to = next.checked_sub(1).map(|i| others[i]);
            let name = to.map_or("No track", |i| s.tracks[i].lane.name.as_str());
            let mut draft = s.clone();
            let id = match to {
                Some(to) => match audio::routing::track_key(&mut draft, to)? {
                    audio::routing::Key::Track(id) => id,
                    _ => 0,
                },
                None => 0,
            };
            listen_to(&mut draft, (track, way), (at, place), id)?;
            if let Err(e) = draft.check_posts() {
                why = Some(e);
                refused.push(name.to_string());
                continue;
            }
            let mut status = format!("{what}   •   {name}");
            if !refused.is_empty() {
                status += &format!(
                    "   •   {} would play its own notes again",
                    refused.join(", ")
                );
            }
            return self.midi_apply(&status, |s, i| {
                if let Some(to) = to {
                    audio::routing::track_key(s, to)?;
                }
                let (mut seq, bank) = s.tracks[i].own(way)?;
                let device = seq.fx.get_mut(at).context("This effect is gone")?;
                let all = device.kind.specs().iter().skip(device.values.len());
                device.values.extend(all.map(|s| s.default));
                device.values[place] = id as i16;
                s.put_own(i, way, seq, bank)
            });
        }
        Err(why.context("There is no other track to listen to")?)
    }
    /// List files for the tuning on the page.
    fn fx_browse(&mut self, at: usize) -> Result<()> {
        self.midi.fx.wanted = Some((self.now.track, at));
        self.browse(home()?)?;
        self.status = "Choose a file of a scale, ending in .scl".into();
        Ok(())
    }
    /// A scale that was chosen from the file list or dropped while a tuning is
    /// on the page. False for all other files.
    pub(in crate::studio) fn scale_drop(&mut self, path: &Path) -> Result<bool> {
        use std::io::Read;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("scl"))
        {
            return Ok(false);
        }
        let open = self.note_device().filter(|n| n.device.kind == Kind::Retune);
        let open = open.map(|_| (self.now.track, self.midi.fx.device));
        let listed = self.midi.fx.wanted.filter(|_| self.panel.browser.is_some());
        let (track, at) = listed
            .or(open)
            .context("Open a Retune effect on the note effect page first")?;
        let mut data = vec![];
        std::fs::File::open(path)?
            .take(ScaleFile::MAX_FILE + 1)
            .read_to_end(&mut data)?;
        let scale = ScaleFile::from_scl(&data)?;
        ensure!(track == self.now.track, "Another track was selected");
        let mut chain = self.fx_notes()?;
        let at = at.min(chain.all().len().saturating_sub(1));
        let device = chain.get_mut(at).context("This effect is gone")?;
        ensure!(device.kind == Kind::Retune, "This effect is gone");
        let count = scale.steps.len();
        fill(device);
        device.values[0] = FILE as i16;
        device.scale = Some(scale);
        self.panel.browser = None;
        self.open_notefx(Page::Devices)?;
        self.midi.fx.wanted = None;
        self.midi.fx.device = at;
        self.fx_apply(
            &format!("Scale of {count} notes loaded, stored with the project"),
            chain,
        )?;
        Ok(true)
    }
    /// Tell the effects of live keys the chord on another track, and where the
    /// song is.
    pub(super) fn fx_board(&mut self) {
        let Some(cue) = self.cue() else { return };
        let board = cue.board.clone();
        let s = &self.now.session;
        let track = s.tracks.get(self.now.track);
        let lanes = track.map(|t| t.lane.lanes()).unwrap_or_default();
        let mut all = lanes.iter().filter_map(|l| l.sequence.as_ref());
        let hears = |d: &&Device| d.on && d.kind == Kind::ChordFit;
        let id = all.find_map(|q| q.fx.all().into_iter().filter(hears).find_map(source));
        let other = id.and_then(|id| s.tracks.iter().find(|t| t.lane.routing.id == id));
        let fresh = |c: &(u64, u16, Chords)| (c.0, c.1) == (self.now.id, id.unwrap_or(0));
        if !self.midi.fx.chords.as_ref().is_some_and(fresh) {
            self.midi.fx.chords = other.zip(id).map(|(t, id)| {
                let list = session::notefx::Plan::held(s, t, &s.sections().into());
                (self.now.id, id, list)
            });
        }
        let list = self.midi.fx.chords.as_ref().map(|c| &c.2);
        let chord = list.and_then(|l| {
            let i = l.partition_point(|c| c.0 <= self.cursor);
            Some(l[i.checked_sub(1)?].1)
        });
        board.hold(chord.unwrap_or(0));
        board.tune(s.tonal.at(self.cursor));
        if self.play.is_some() {
            let here = s.section(self.cursor);
            let beats = here.beat_at(self.cursor as f64);
            let time = (beats * session::notefx::PPQ_TIME as f64) as i64;
            board.sync(time, here.bpm_at(self.cursor));
        }
    }
    /// The parameter that control `i` of a page sets.
    pub(super) fn fx_param(&self, page: Page, i: usize) -> Option<auto::Param> {
        let l = self.lane()?;
        let chain = &l.sequence.as_ref()?.fx;
        let e = &self.midi.fx;
        let (at, param) = match page {
            Page::Devices => {
                let at = e.device.min(chain.all().len().checked_sub(1)?);
                let count = chain.get(at)?.kind.specs().len();
                let bank = e.bank.min(count.div_ceil(BANK).max(1) - 1);
                let k = i.checked_sub(8).filter(|k| *k < BANK)?;
                (at, bank * BANK + k)
            }
            Page::Pattern if self.rows_at().is_some() => {
                let at = self.rows_at()?;
                (at, self.rows_param(chain.get(at)?, i)?)
            }
            Page::Pattern if i == 2 => {
                let at = self.fx_arp(chain)?;
                (at, place_of(chain.get(at)?))
            }
            Page::Pattern => {
                let at = self.fx_arp(chain)?;
                let k = i.checked_sub(4).filter(|k| *k < STEPS)?;
                let device = chain.get(at)?;
                let step = self.fx_part(device) * STEPS + k;
                match e.lane % LANES {
                    3 if skips(device) => (at, SKIP as usize + step),
                    lane => (at, PATTERN as usize + step * FIELDS + lane),
                }
            }
            _ => return None,
        };
        auto::note_param(l, at, param as u16).map(|p| self.on_track(p))
    }
    /// The chosen device with a pattern, or the first one.
    fn fx_arp(&self, chain: &Chain) -> Option<usize> {
        let all = chain.all();
        let arp = |i: &usize| all[*i].kind.pattern() > 0 || matches!(all[*i].kind, Kind::Rows | Kind::Strum);
        let chosen = self.midi.fx.device.min(all.len().saturating_sub(1));
        let first = || (0..all.len()).find(arp);
        (!chain.is_empty())
            .then_some(chosen)
            .filter(arp)
            .or_else(first)
    }

    /// Apply control `i`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn fx_tool(&mut self, page: Page, i: usize, d: i32) -> Result<()> {
        if i == 0 {
            let all = Page::ALL;
            self.midi.fx.page = Some(choices::turn(&all, &page, d, |p| p.name())?);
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
            .context(crate::studio::clips::NO_NOTES)
    }
    fn fx_device(&mut self, i: usize, d: i32) -> Result<()> {
        let mut chain = self.fx_notes()?;
        let count = chain.all().len();
        let shown = self.midi.fx.device.min(count.saturating_sub(1));
        let listens = chain.get(shown).and_then(listens_at);
        let bank = self.midi.fx.bank;
        match chain.get(shown).map(|d| (d.kind, d.kind.specs().len())) {
            Some((Kind::Retune, _)) if i == 8 + BANK => return self.fx_browse(shown),
            Some((Kind::Chord, _)) if i == 8 + BANK => return self.fx_learn(shown, d),
            Some((Kind::Humanize, _)) if i == 8 + BANK => {
                let device = chain.get_mut(shown).context("This effect is gone")?;
                let n = SHAPES.len();
                let now = device.shape();
                let step = || {
                    Ok(match now {
                        Some(now) => cycle(now, n, d),
                        None if d > 0 => 0,
                        None => n - 1,
                    })
                };
                let next = choices::choose(now, n, |i| SHAPES[i].0, step)?;
                *device = device.clone().shaped(next);
                let status = format!("Timing shape   •   {}", SHAPES[next].0);
                return self.fx_apply(&status, chain);
            }
            Some((_, n)) if i >= 8 => {
                let k = bank.min(n.div_ceil(BANK).max(1) - 1) * BANK + i - 8;
                if listens == Some(k) {
                    return self.fx_source(shown, d);
                }
            }
            _ => {}
        }
        // What is new here begins as the user wants it to.
        let chosen = chain.get(shown);
        let next = match (i, chosen) {
            (2, Some(device)) => {
                ensure!(
                    device.kind != Kind::Layer,
                    "A layer stays one. Its container can become another kind"
                );
                let full = device.count() > 1;
                let (holds, layered) = (device.kind.holds(), device.kind.layered());
                // What is inside comes along, so it has to fit.
                let fits = |k: &&Kind| !full || k.holds() == holds && k.layered() == layered;
                let all: Vec<Kind> = Kind::ALL.iter().filter(fits).copied().collect();
                ensure!(all.len() > 1, "Unwrap or empty it first");
                choices::turn(&all, &device.kind, d, |k| k.name())?
            }
            _ => Kind::Arpeggiator,
        };
        let next = self.fresh_notes(next).unwrap_or_else(|| Device::new(next));
        let e = &mut self.midi.fx;
        let at = shown;
        if i == 4 && d > 0 {
            // Behind this one and all that is in it, on the same level.
            let old = chain.get(at);
            let layer = old.is_some_and(|d| d.kind == Kind::Layer);
            let behind = old.map_or(0, |d| at + d.count());
            let new = match layer {
                true => Device::layer(vec![]),
                false => next,
            };
            match nest::locate(&mut chain.0, at) {
                Some((list, i)) => list.insert(i + 1, new),
                None => chain.0.push(new),
            }
            (e.device, e.bank) = (behind, 0);
            let status = match layer {
                true => "Layer added after this one",
                false => "Effect added after this one. Choose its type",
            };
            return self.fx_apply(status, chain);
        }
        let names: Vec<String> = match i {
            1 => chain.all().iter().map(|d| d.title().to_string()).collect(),
            _ => vec![],
        };
        let list = nest::locate(&mut chain.0, at).context("Add an effect first");
        let (list, place) = list?;
        let device = &mut list[place];
        let specs = device.kind.specs();
        let status = match i {
            1 => {
                let name = |i: usize| format!("{} {}", i + 1, names[i]);
                (e.device, e.bank) = (choices::pick(at, d, count, name)?, 0);
                return Ok(());
            }
            2 => {
                // It stays the home of its modulators.
                let old = std::mem::replace(device, next);
                (device.id, device.on, device.off) = (old.id, old.on, old.off);
                if !old.name.is_empty() {
                    device.name = old.name.clone();
                }
                if old.count() > 1 {
                    device.chains = old.chains;
                }
                e.bank = 0;
                device.kind.name().to_string()
            }
            // A deactivated effect comes back first.
            3 if device.off => {
                device.off = false;
                format!("{} active again", device.kind.name())
            }
            3 => {
                device.on = !device.on;
                let state = if device.on { "on" } else { "bypassed" };
                format!("{} {state}", device.kind.name())
            }
            4 => {
                let gone = list.remove(place);
                e.device = at.saturating_sub(1);
                e.bank = 0;
                match gone.count() - 1 {
                    0 => format!("{} removed", gone.kind.name()),
                    n => format!("{} removed with {n} inside", gone.kind.name()),
                }
            }
            5 => {
                let to = place as i32 + d;
                ensure!(
                    (0..list.len() as i32).contains(&to),
                    "This effect is already {}",
                    if d > 0 { "last" } else { "first" }
                );
                let past = list[to as usize].count();
                list.swap(place, to as usize);
                e.device = if d > 0 { at + past } else { at - past };
                format!("Moved to place {} of {}", to + 1, list.len())
            }
            6 => {
                let name = |i: usize| {
                    let end = specs.len().min((i + 1) * BANK);
                    let first = specs.get(i * BANK).map_or("None", |s| s.name);
                    format!("{} to {end}, from {first}", i * BANK + 1)
                };
                e.bank = choices::pick(e.bank, d, specs.len().div_ceil(BANK).max(1), name)?;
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
                let chains = std::mem::take(&mut device.chains);
                *device = Device {
                    id: device.id,
                    on: device.on,
                    name: std::mem::take(&mut device.name),
                    ..Device::new(device.kind)
                };
                if device.kind.holds() {
                    device.chains = chains;
                }
                "Device reset".into()
            }
            _ => {
                let k = e.bank.min(specs.len().div_ceil(BANK).max(1) - 1) * BANK + i - 8;
                let Some(spec) = specs.get(k) else {
                    return Ok(());
                };
                fill(device);
                if device.kind == Kind::Retune && (NOTES..NOTES + 12).contains(&k) {
                    // A note is changed from where the tuning in use has it.
                    let all = twelve(device);
                    let all = all.context("Choose a tuning of twelve notes to change one")?;
                    device.values[NOTES..NOTES + 12].copy_from_slice(&all);
                    device.values[0] = OWN as i16;
                }
                if device.kind == Kind::Retune && k == 0 && device.scale.is_none() {
                    // Without a file there is nothing behind the last choice.
                    let now = device.get(0) as usize;
                    let next = choices::pick(now, d, FILE, |i| spec.show(i as i16))?;
                    device.values[0] = next as i16;
                    let status = format!("{}   •   {}", spec.name, spec.show(next as i16));
                    return self.fx_apply(&status, chain);
                }
                let value = choices::settings::notes(spec, device.get(k), d)?;
                device.values[k] = value;
                format!("{}   •   {}", spec.name, spec.show(value))
            }
        };
        self.fx_apply(&status, chain)
    }
    /// Whether the chord effect on the page takes the next chord.
    fn fx_learns(&self) -> bool {
        let home = (self.now.track, self.midi.fx.device);
        let open = self.midi.fx.page == Some(Page::Devices) && self.tab == Tab::Tools(3);
        open && self.midi.fx.learn.as_ref().is_some_and(|l| l.home == home)
    }
    /// Wait for a chord from any keyboard, or take the notes that are selected
    /// in the piano roll.
    fn fx_learn(&mut self, at: usize, d: i32) -> Result<()> {
        if d > 0 {
            if self.fx_learns() {
                self.midi.fx.learn = None;
                self.status = "The chord stays as it was".into();
                return Ok(());
            }
            self.midi.fx.device = at;
            self.midi.fx.learn = Some(Learn {
                home: (self.now.track, at),
                down: vec![],
                chord: vec![],
            });
            self.status = "Hold a chord on any keyboard and let go".into();
            return Ok(());
        }
        let roll = &self.midi.roll;
        let picked = (0..roll.notes().len()).filter(|&i| roll.picked(i));
        let chord: Vec<u8> = picked.map(|i| roll.notes()[i].key).collect();
        ensure!(
            !chord.is_empty(),
            "Select the notes of a chord in the piano roll first"
        );
        self.fx_learned(at, &chord)
    }
    fn fx_learned(&mut self, at: usize, chord: &[u8]) -> Result<()> {
        let mut chain = self.fx_notes()?;
        let device = chain.0.get_mut(at).context("This effect is gone")?;
        ensure!(device.kind == Kind::Chord, "This effect is gone");
        let count = device.learn(chord)?;
        let many = if count == 1 { "note" } else { "notes" };
        self.fx_apply(
            &format!("Learned: {count} {many} above the lowest key"),
            chain,
        )
    }
    /// A key of a chord that is being learned. False if none is.
    pub(super) fn fx_hear(&mut self, key: u8, down: bool) -> Result<bool> {
        if !self.fx_learns() {
            self.midi.fx.learn = None;
            return Ok(false);
        }
        let Some(l) = &mut self.midi.fx.learn else {
            return Ok(false);
        };
        l.down.retain(|k| *k != key);
        if down {
            l.down.push(key);
            if !l.chord.contains(&key) {
                l.chord.push(key);
            }
            return Ok(true);
        }
        if !l.down.is_empty() || l.chord.is_empty() {
            return Ok(true);
        }
        let chord = std::mem::take(&mut l.chord);
        let at = l.home.1;
        // It goes on listening after a single note or a chord that is too wide.
        self.fx_learned(at, &chord)?;
        self.midi.fx.learn = None;
        Ok(true)
    }
    fn fx_pattern(&mut self, i: usize, d: i32) -> Result<()> {
        if self.rows_at().is_some() {
            return self.rows_tool(i, d);
        }
        let mut chain = self.fx_notes()?;
        if i == 1 {
            let now = self.midi.fx.lane % LANES;
            self.midi.fx.lane = choices::pick(now, d, LANES, |i| lane_name(None, i))?;
            return Ok(());
        }
        let at = self
            .fx_arp(&chain)
            .context("Add an arpeggiator or a step player on the Effects page first")?;
        self.midi.fx.device = at;
        let gone = "This effect is gone";
        let part = self.fx_part(chain.get(at).context(gone)?);
        let device = chain.get_mut(at).context(gone)?;
        let lane = self.midi.fx.lane % LANES;
        let skips = skips(device);
        let place = place_of(device);
        if i == 4 + STEPS {
            let parts = device.kind.pattern() / STEPS;
            ensure!(parts > 1, "All steps of an arpeggiator are shown");
            let name = |i: usize| format!("{} to {}", i * STEPS + 1, (i + 1) * STEPS);
            self.midi.fx.part = choices::pick(part, d, parts, name)?;
            return Ok(());
        }
        let status = match i {
            2 => {
                let spec = device.kind.specs()[place];
                let length = spec.turn(device.get(place), d);
                fill(device);
                device.values[place] = length;
                format!("{length} pattern steps")
            }
            3 => {
                device.steps.clear();
                "Every step is plain again".into()
            }
            _ => {
                let k = part * STEPS + i - 4;
                let length = pattern_length(device);
                ensure!(k < length, "Raise Steps to use step {}", k + 1);
                let s = &mut device.pattern()[k];
                match lane {
                    3 if skips => s.skip = !s.skip,
                    3 => s.chance = step_by(s.chance, d, 10, 0, 100),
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
    /// The setting of the song that a control of the groove page has.
    pub(in crate::studio) fn groove_param(&self, i: usize) -> Option<(Owner, auto::Param)> {
        let here = self.sheet() == Some(controls::Sheet::NoteFx);
        let here = here && self.midi.fx.page == Some(Page::Groove);
        let at = GROOVE.iter().find(|x| here && x.0 == i)?;
        Some((Owner::PROJECT, auto::Param::Groove(at.1)))
    }
    /// Open the groove page at one of its settings.
    pub(in crate::studio) fn groove_show(&mut self, b: Beat) -> Result<()> {
        self.open_notefx(Page::Groove)?;
        self.panel.focus = GROOVE.iter().find(|x| x.1 == b).map(|x| x.0);
        Ok(())
    }
    fn fx_groove(&mut self, i: usize, d: i32) -> Result<()> {
        let moved = self.groove_param(i);
        let moved = moved.is_some_and(|(o, p)| self.now.session.steers(o, &p) && !self.armed());
        match i {
            2 => {
                self.fx_notes()?;
                return self.midi_edit("Groove for this track changed", |s| {
                    s.straight = !s.straight;
                    Ok(())
                });
            }
            13 => return self.fx_reseed(d),
            14 => return self.dice_song(),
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
                5 => g.rate = next_of(&Groove::STEPS, g.rate, d)?,
                6 => (g.shuffle, g.on) = (33, true),
                7 => *g = Groove::default(),
                8 => g.accent = step_by(g.accent, d, 5, 0, 100),
                9 => g.accent_rate = next_of(&Groove::ACCENTS, g.accent_rate, d)?,
                10 => g.phase = (g.phase as i32 + 5 * d).rem_euclid(100) as u8,
                11 => {
                    let all = Play::FILLS;
                    let now = all.iter().position(|f| f.0 == p.fill).unwrap_or(0);
                    p.fill = all[choices::pick(now, d, all.len(), |i| all[i].1)?].0;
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
            _ if moved => "An automation curve moves this. Its lane is below the master".into(),
            _ => "Updated • Ctrl+Z to undo".into(),
        };
        Ok(())
    }
    fn fx_library(&mut self, i: usize, d: i32, dir: &Path) -> Result<()> {
        let on = self.slots_on();
        self.midi.fx.slot %= SLOTS;
        let slot = self.midi.fx.slot;
        let mine = match i {
            14 if on => Some(self.slot_load(Shelf::Notes, slot)?.notes),
            _ => None,
        };
        let e = &mut self.midi.fx;
        let (status, mut chain) = match i {
            12 => {
                e.slot = choices::pick(e.slot, d, SLOTS, |i| (i + 1).to_string())?;
                return Ok(());
            }
            15 if on => {
                self.midi.fx.slot = self.slot_next(Shelf::Notes, slot)?;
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
                } else if on {
                    ensure!(!chain.is_empty(), "Add a note effect first");
                    let name = match &chain.0[..] {
                        [one] => one.kind.name().to_string(),
                        _ => format!(
                            "{} note effects",
                            self.owner_name(Owner::Track(self.now.track))
                        ),
                    };
                    self.slot_save(Shelf::Notes, slot, &name, &slots::of_notes(chain))?;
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
            14 => (
                "Effects loaded".into(),
                match mine {
                    Some(chain) => chain,
                    None => recall(dir, e.slot)?,
                },
            ),
            _ => {
                // The later ones come after the slots.
                let i = if i < 12 { i - 4 } else { i - 16 + FIRST };
                (format!("{} loaded", Chain::FACTORY[i]), Chain::factory(i))
            }
        };
        self.fx_notes()?;
        if let Some(l) = self.lane() {
            auto::rename_notes(l, &mut chain);
        }
        (self.midi.fx.device, self.midi.fx.bank, self.midi.fx.part) = (0, 0, 0);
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
        let line = Chain::factory(11);
        for start in [Chain::default(), Chain::factory(1), Chain(full), line] {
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
                            part: 99,
                            ..Editor::default()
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
    fn a_chord_is_learned_from_a_keyboard_or_the_roll() -> Result<()> {
        use session::LiveMidi;
        let mut a = Studio::new(None)?;
        a.open_note_effects()?;
        a.fx_apply("", Chain(vec![Device::new(Kind::Chord)]))?;
        let steps = |a: &Studio| -> Vec<i16> {
            let d = &chain(a).0[0];
            let on = (0..8).filter(|k| d.get(k * 2 + 1) > 0);
            on.map(|k| d.get(k * 2)).collect()
        };
        let press = |a: &mut Studio, key: u8, down: bool| {
            let channel = 0;
            a.live_note(match down {
                true => LiveMidi::On {
                    channel,
                    key,
                    velocity: 90,
                },
                false => LiveMidi::Off { channel, key },
            })
        };
        let value = |a: &Studio| a.fx_tools(Page::Devices)[16].value.clone();
        // Nothing is learned unasked.
        press(&mut a, 50, true)?;
        press(&mut a, 50, false)?;
        assert_eq!((steps(&a), value(&a).as_str()), (vec![4, 7], "Off"));
        let undo = a.undo.len();
        a.midi_tool(16, 1)?;
        assert_eq!(value(&a), "Hold a chord");
        // One key is no chord, and leaves it waiting.
        press(&mut a, 50, true)?;
        assert!(press(&mut a, 50, false).is_err());
        for key in [62, 50, 57, 65] {
            press(&mut a, key, true)?;
        }
        for key in [50, 62, 65] {
            press(&mut a, key, false)?;
        }
        assert_eq!(steps(&a), [4, 7]);
        press(&mut a, 57, false)?;
        assert_eq!((steps(&a), value(&a).as_str()), (vec![7, 12, 15], "Off"));
        assert_eq!(a.undo.len(), undo + 1);
        // Another effect on the page ends it.
        a.midi_tool(16, 1)?;
        a.midi_tool(4, 1)?;
        press(&mut a, 40, true)?;
        press(&mut a, 45, true)?;
        press(&mut a, 40, false)?;
        press(&mut a, 45, false)?;
        assert_eq!(steps(&a), [7, 12, 15]);
        a.midi_tool(4, -1)?;
        // From the roll, without any keyboard.
        a.roll_command(Key::Escape)?;
        assert!(a.midi_tool(16, -1).is_err());
        a.roll_command(Key::All)?;
        let mut keys: Vec<u8> = a.midi.roll.notes().iter().map(|n| n.key).collect();
        keys.sort_unstable();
        keys.dedup();
        a.midi_tool(16, -1)?;
        let want: Vec<i16> = keys[1..].iter().map(|k| (k - keys[0]) as i16).collect();
        assert_eq!(steps(&a), want);
        Ok(())
    }

    #[test]
    fn long_patterns_are_edited_sixteen_steps_at_a_time() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_notefx(Page::Pattern)?;
        a.fx_apply("", Chain(vec![Device::new(Kind::StepPlayer)]))?;
        // Longer first, then on to the last sixteen.
        for _ in 0..60 {
            a.midi_tool(2, 1)?;
        }
        assert_eq!(chain(&a).0[0].get(steps::LENGTH), 64);
        a.midi_tool(20, -1)?;
        let tools = a.fx_tools(Page::Pattern);
        assert_eq!(
            (tools[4].label.as_str(), tools[4].group),
            ("Step 49", "Steps 49-52")
        );
        assert_eq!(tools[20].value, "4 of 4");
        a.midi_tool(4, 1)?;
        // The fourth value of a step is how often it plays.
        a.midi_tool(1, -1)?;
        a.midi_tool(19, -1)?;
        let step = |a: &Studio, i| chain(a).0[0].step(i);
        assert_eq!((step(&a, 48).velocity, step(&a, 63).chance), (110, 90));
        assert_eq!(a.note_device().unwrap().part, Some(3));
        // An arpeggiator has no other part, and skips instead.
        a.fx_apply("", Chain(vec![Device::new(Kind::Arpeggiator)]))?;
        assert!(a.midi_tool(20, 1).is_err());
        assert_eq!(a.fx_tools(Page::Pattern)[1].value, "Skip");
        a.midi_tool(6, 1)?;
        assert_eq!(a.fx_tools(Page::Pattern)[6].value, "Skipped");
        assert!(chain(&a).0[0].step(2).skip && chain(&a).0[0].step(2).chance == 100);
        let param = a.fx_param(Page::Pattern, 6).unwrap();
        let owner = auto::Owner::Track(0);
        let info = auto::info(&a.now.session, owner, &param).unwrap();
        assert!(info.name.ends_with("Step 3 skipped"), "{}", info.name);
        Ok(())
    }

    /// Draw a whole frame and keep its hits, as the main loop does.
    fn draw(a: &mut Studio, w: f32, h: f32) -> Result<()> {
        use crate::{paint, workspace};
        a.tick()?;
        a.refresh_tools(h);
        let size = (w as i32, h as i32);
        let mut surface = skia_safe::surfaces::raster_n32_premul(size).context("no surface")?;
        let mut hits = vec![];
        let mut d = paint::Draw {
            canvas: surface.canvas(),
            fonts: &paint::Fonts::new()?,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        };
        workspace::draw(&mut d, &a.view(), w, h);
        a.hits = hits;
        Ok(())
    }
    #[test]
    fn pictures_draw_at_every_size_and_steps_take_the_pointer() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_note_effects()?;
        for (w, h) in [(1440., 900.), (1160., 740.)] {
            for kind in Kind::ALL {
                for end in 0..3 {
                    let mut d = Device::new(kind);
                    let specs = kind.specs().iter();
                    d.values = specs.map(|s| [s.default, s.min, s.max][end]).collect();
                    a.fx_apply("", Chain(vec![d]))?;
                    draw(&mut a, w, h)?;
                    let tools = a.hits.iter().filter(|h| matches!(h.action, Tool(_)));
                    let tools: Vec<_> = tools.copied().collect();
                    assert_eq!(tools.len(), a.panel.tools.len(), "{kind:?}");
                    for t in tools {
                        assert!(t.x >= 0. && t.x + t.w <= w && t.y + t.h <= h, "{kind:?}");
                        assert!(t.w > 90. && t.h >= 20., "{kind:?} {} {}", t.w, t.h);
                    }
                }
            }
        }
        a.fx_apply("", Chain::factory(11))?;
        a.midi_tool(0, 1)?;
        draw(&mut a, 1440., 900.)?;
        // The last place of step three is in the picture.
        let hit = a.hits.iter().rfind(|h| h.action == Tool(6)).copied();
        let hit = hit.context("no step")?;
        let (x, y) = (hit.x + hit.w / 2., hit.y + hit.h / 2.);
        assert!(x > 1000.);
        a.press(x, y)?;
        a.release()?;
        assert_eq!(chain(&a).0[0].step(2).velocity, 90);
        a.secondary(x, y)?;
        assert_eq!(chain(&a).0[0].step(2).velocity, 80);
        Ok(())
    }

    #[test]
    fn tunings_are_chosen_changed_and_read_from_files() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_note_effects()?;
        a.fx_apply("", Chain(vec![Device::new(Kind::Retune)]))?;
        a.midi_tool(8, 1)?;
        let device = |a: &Studio| chain(a).0[0].clone();
        assert_eq!(device(&a).get(0), 1);
        // The cards show the notes of the tuning. A change starts from there.
        let tools = a.fx_tools(Page::Devices);
        assert_eq!(
            (tools[8].value.as_str(), tools[13].value.as_str()),
            ("Just", "+11.7 c")
        );
        a.midi_tool(13, 1)?;
        let d = device(&a);
        assert_eq!(
            (d.get(0), d.get(NOTES + 1), d.get(NOTES + 4)),
            (OWN as i16, 127, -137)
        );
        // No file, no choice of one.
        a.midi_tool(8, 1)?;
        assert_eq!(device(&a).get(0), 0);
        a.midi_tool(8, -1)?;
        assert_eq!(device(&a).get(0), OWN as i16);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("slendro.scl");
        std::fs::write(&path, "! x\nFive steps\n5\n240.\n480.\n720.\n960.\n2/1\n")?;
        a.midi_tool(16, 1)?;
        assert!(a.panel.browser.is_some());
        a.browse(dir.path().into())?;
        a.refresh_tools(740.);
        assert!(a.panel.tools.iter().any(|t| t.label == "slendro.scl"));
        a.drop_file(&path)?;
        let d = device(&a);
        assert_eq!(d.get(0), FILE as i16);
        assert_eq!(d.scale.as_ref().unwrap().name, "Five steps");
        assert_eq!(a.fx_tools(Page::Devices)[16].value, "Five steps");
        assert!(a.panel.browser.is_none() && a.midi.fx.page == Some(Page::Devices));
        // It is kept with the project.
        let kept = dir.path().join("tuned.tcs");
        a.now.session.save(&kept, false)?;
        assert_eq!(chain(&Studio::new(Some(&kept))?).0[0], d);
        std::fs::write(&path, "nothing")?;
        assert!(a.drop_file(&path).is_err());
        assert_eq!(device(&a), d);
        // Without a tuning on the page there is nowhere to put it.
        a.fx_apply("", Chain::factory(0))?;
        assert!(a.drop_file(&path).is_err());
        Ok(())
    }

    #[test]
    fn a_device_listens_to_a_track_by_name() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.open_note_effects()?;
        a.fx_apply("", Chain(vec![Device::new(Kind::ChordFit)]))?;
        let value = |a: &Studio| a.fx_tools(Page::Devices)[9].value.clone();
        assert_eq!(value(&a), "None");
        let undo = a.undo.len();
        a.midi_tool(9, 1)?;
        let id = source(&chain(&a).0[0]).unwrap();
        let tracks = &a.now.session.tracks;
        let other = tracks.iter().position(|t| t.lane.routing.id == id).unwrap();
        assert!(other != 0 && tracks[other].sequence().is_ok());
        let name: String = tracks[other].lane.name.chars().take(15).collect();
        assert_eq!((value(&a), a.undo.len()), (name, undo + 1));
        // Its chords are held out to live keys.
        a.cursor = 0;
        a.midi.idle_cue = Some(audio::audition::Cue::pair(RATE, session::Rate::FILE).0);
        a.fx_board();
        let list = a.midi.fx.chords.as_ref().unwrap().2.clone();
        assert!(!list.is_empty());
        a.midi_tool(9, -1)?;
        assert_eq!(value(&a), "None");
        // A track that is gone is not taken for another one.
        a.midi_tool(9, 1)?;
        a.now.session.tracks.remove(other);
        assert_eq!(value(&a), "Gone");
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
        let lean = a.midi.roll.groove.clone();
        assert_eq!(lean.as_ref().map(|l| l.pair(0.)), Some((240., 0.36)));
        // The playhead follows the shifted steps.
        let clock = Clock::new(&a.now.session.tracks[0], BAR).with(lean, &Default::default());
        for tick in (0..BAR).step_by(37) {
            let back = clock.tick(clock.frame(tick as f64));
            assert!((back - tick as f64).abs() < 0.08, "{tick} became {back}");
        }
        a.midi_tool(3, 1)?;
        a.roll_sync();
        assert!(a.midi.roll.groove.is_none());
        a.midi_tool(3, 1)?;
        a.midi_tool(2, 1)?;
        a.roll_sync();
        assert!(a.midi.roll.groove.is_none());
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
