// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages for the selected track's instrument, reached from F4 or with
//! Shift+F4. The first control of every page chooses the next one. Settings
//! come from the instrument's own list, so a new one needs no code here.
use super::browser::slots::{self, Shelf};
use super::*;
use crate::session::preset::rack::Voice;
use crate::{
    audio::{
        automation::{Owner, Place},
        instruments::{
            factory, percussion::NAMES, room, shows, unfold, zones, Kind, Patch, Zone, ACCENT,
            ENGINES, MAX_VOICES, MAX_ZONES, PADS, PAD_SIZE, SAMPLE, STACKED, TURNS,
        },
        io::bay,
    },
    bridge::Tool,
    session::{
        bank::{self, Bank},
        interchange::multisample::Format,
        Media,
    },
};
use std::sync::Arc;
#[path = "sampler.rs"]
pub mod sampler;
#[path = "stretched.rs"]
pub mod stretched;
#[path = "variants.rs"]
pub mod variants;
#[path = "waves.rs"]
pub(in crate::studio) mod waves;

const OUTSIDE: &str = "Hardware plays these notes, each of them once and with its own voices. The stack is for the instrument on this page";
const SLOTS: usize = 32;
/// Factory sounds on the page at once.
const SOUNDS: usize = 16;
const BANK: usize = 16;
/// Turning one control again within this time is one undo step.
const GESTURE: Duration = Duration::from_millis(1500);

/// Cards of settings that share a page, by the first part of their ids.
type Section = (&'static str, &'static [&'static str]);
const SYNTH: &[Section] = &[
    ("Oscillators", &["osc1", "osc2", "mix", "waves"]),
    ("Unison, amp", &["unison", "amp_env", "out"]),
    ("Filter", &["filter", "filter_env", "touch"]),
    ("LFO 1, voices", &["lfo1", "lfo1_to", "voice", "stack"]),
    ("LFO 2", &["lfo2", "lfo2_to"]),
    ("Pair, filter 2", &["pair", "filter2", "paths"]),
    ("Envelope 3", &["env3", "env3_to", "curves", "play"]),
];
const FM: &[Section] = &[
    ("Operator 1", &["op1", "op1_env", "to1"]),
    ("Operator 2", &["op2", "op2_env", "to2"]),
    ("Operator 3", &["op3", "op3_env", "to3"]),
    ("Operator 4", &["op4", "op4_env", "to4"]),
    ("Filter, noise", &["filter", "filter_env", "extra"]),
    ("LFO", &["lfo1", "lfo1_to"]),
    ("Voices", &["voice", "stack", "feel"]),
];
const PHASE: &[Section] = &[
    ("Operator 1", &["op1", "op1_bend", "op1_env"]),
    ("Operator 2", &["op2", "op2_bend", "op2_env"]),
    ("Operator 3", &["op3", "op3_bend", "op3_env"]),
    ("Operator 4", &["op4", "op4_bend", "op4_env"]),
    ("Matrix", &["to1", "to2", "to3", "to4"]),
    ("Bend, noise", &["bend_env", "extra"]),
    ("Filter", &["filter", "filter_env"]),
    ("LFO", &["lfo1", "lfo1_to"]),
    ("Voices", &["voice", "stack", "feel"]),
];
const ORGAN: &[Section] = &[
    ("Drawbars", &["low", "high", "percussion"]),
    ("Speaker, keys", &["speaker", "keys", "out", "stack"]),
];
const SAMPLER: &[Section] = &[
    ("Playback", &["play", "amp_env", "voice", "more"]),
    ("Filter, stack", &["filter", "filter_env", "touch", "stack"]),
    ("LFO, pitch", &["lfo1", "lfo1_to", "pitch_env"]),
    ("Motion", &["motion", "cycle", "fragments"]),
    ("Grains, bins", &["grains", "spray", "spectral"]),
    (
        "Slices, tone",
        &["slices", "character", "partials", "groups"],
    ),
    (
        "Groups 1 and 2",
        &["group1", "group1_env", "group2", "group2_env"],
    ),
    (
        "Groups 3 and 4",
        &["group3", "group3_env", "group4", "group4_env"],
    ),
    (
        "Groups 5 and 6",
        &["group5", "group5_env", "group6", "group6_env"],
    ),
    (
        "Groups 7 and 8",
        &["group7", "group7_env", "group8", "group8_env"],
    ),
];
const DRUM: &[Section] = &[
    ("Drum", &["hit", "knob", "out"]),
    (
        "Filter, voices",
        &["filter", "filter_env", "voice", "stack"],
    ),
];
const PARTS: &[Section] = &[
    ("Oscillator", &["osc", "wave", "unison", "sub"]),
    ("Filter", &["filter", "tone", "filter_form", "filter_env"]),
    ("Amp, noise", &["amp_form", "amp_env", "noise", "out"]),
    ("Voices", &["voice", "stack", "touch"]),
    ("Further", &["more", "cross", "levels"]),
];
const KIT: &[Section] = &[("Voices", &["stack"])];
/// Controls ahead of the settings on a page of settings.
fn ahead(kind: Kind) -> usize {
    if kind == Kind::Parts {
        5
    } else {
        4
    }
}
fn sections(kind: Kind) -> &'static [Section] {
    match kind {
        Kind::Polysynth | Kind::Wavetable => SYNTH,
        Kind::Fm => FM,
        Kind::Phase => PHASE,
        Kind::Organ => ORGAN,
        Kind::Sampler => SAMPLER,
        Kind::Drums => KIT,
        Kind::Drum => DRUM,
        Kind::Parts => PARTS,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Zones,
    /// Zones over keys and velocities, and the sample of one, as pictures that
    /// take the pointer and keys.
    Map,
    Wave,
    /// What else a zone can do.
    Setup,
    Slices,
    Pads,
    /// Strips of a bank of pads.
    Mixer,
    /// Zones, and pads, that are stretched as clips are.
    ZoneStretch,
    PadStretch,
    Settings(usize),
    /// The table that an oscillator reads.
    Waves,
    Presets,
}
impl Page {
    fn all(kind: Kind) -> Vec<Self> {
        let first: &[Self] = match kind {
            Kind::Sampler => &[
                Self::Zones,
                Self::Map,
                Self::Wave,
                Self::Setup,
                Self::Slices,
                Self::ZoneStretch,
            ],
            Kind::Drums => &[Self::Pads, Self::Mixer, Self::PadStretch],
            _ => &[],
        };
        let rest = (0..sections(kind).len()).map(Self::Settings);
        let waves = (!kind.tables().is_empty()).then_some(Self::Waves);
        first
            .iter()
            .copied()
            .chain(rest)
            .chain(waves)
            .chain([Self::Presets])
            .collect()
    }
    fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Zones => "Zones",
            Self::Map => "Zone map",
            Self::Wave => "Waveform",
            Self::Setup => "Zone setup",
            Self::Slices => "Slices",
            Self::Pads => "Pads",
            Self::Mixer => "Pad mixer",
            Self::ZoneStretch | Self::PadStretch => "Stretch",
            Self::Settings(i) => sections(kind).get(i).map_or("-", |s| s.0),
            Self::Waves => "Wavetables",
            Self::Presets => "Presets",
        }
    }
}

/// Where samples from a file go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Pad(usize),
    Zones,
    /// Every sample next to the chosen file.
    Folder,
    /// A file with several samples, in place of the sampler on show.
    Sound,
    /// The same, on a new track.
    Track,
    /// Variants of a pad or zone.
    Join(variants::Joins),
}
struct Job {
    worker: JoinHandle<Result<sampler::Done>>,
    target: Target,
    track: usize,
    way: session::rig::Way,
}
#[derive(Default)]
pub(in crate::studio) struct Editor {
    open: bool,
    /// The page of an instrument container is in front instead.
    rack: bool,
    pub(in crate::studio) page: usize,
    pub pad: usize,
    pub zone: usize,
    slot: usize,
    /// Which sixteen factory sounds are on show.
    sounds: usize,
    /// The file browser picks for this.
    wants: Option<Target>,
    job: Option<Job>,
    /// Files that were dropped together, for the next job.
    waiting: Vec<(PathBuf, Target)>,
    /// The file that is read now, if it holds several samples.
    file: Option<PathBuf>,
    /// What files that are dropped together become, of `variants::SEVERAL`.
    several: usize,
    /// The pictures of zones and pads.
    more: sampler::State,
    pub waves: waves::State,
    /// Revision, page and control of the last change, and when.
    last: Option<(u64, usize, usize, Instant)>,
}
impl Editor {
    /// Whether the page is open and that of a container, which each window has
    /// for itself.
    pub fn opened(&mut self) -> (&mut bool, &mut bool) {
        (&mut self.open, &mut self.rack)
    }
    /// Which page it is and which oscillator that is about, also for each
    /// window by itself.
    pub fn seen(&mut self) -> (&mut usize, &mut usize) {
        (&mut self.page, &mut self.waves.osc)
    }
    pub fn close(&mut self) {
        (self.open, self.rack) = (false, false);
    }
    pub fn rack(&self) -> bool {
        self.rack
    }
    pub fn show_rack(&mut self) {
        (self.open, self.rack) = (false, true);
    }
    /// The file list opens anew, for whoever says so afterwards.
    pub fn forget(&mut self) {
        self.wants = None;
        self.waves.forget();
    }
    pub fn loading(&self) -> bool {
        self.job.is_some() || !self.waiting.is_empty()
    }
}
/// What the instrument page draws beside its controls.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub patch: &'a Patch,
    pub bank: &'a Bank,
    pub page: Page,
    pub pad: usize,
    pub zone: usize,
    /// The oscillator whose table is on show.
    pub osc: usize,
    /// Cards of settings on this page.
    pub groups: &'static [&'static str],
    pub sight: sampler::Sight<'a>,
}

pub(in crate::studio) fn sounds() -> Result<PathBuf> {
    Ok(home()?.join("Music/TrackCraft/Skia/Instruments"))
}
/// Settings alone, or a small project when the sound has samples.
pub(in crate::studio) fn slot_paths(dir: &Path, slot: usize) -> [PathBuf; 2] {
    ["json", "tcs"].map(|ext| dir.join(format!("Instrument-{:02}.{ext}", slot + 1)))
}
fn used(dir: &Path, slot: usize) -> bool {
    slot_paths(dir, slot).iter().any(|p| p.exists())
}
fn store(dir: &Path, slot: usize, patch: &Patch, bank: &Bank) -> Result<()> {
    ensure!(
        !used(dir, slot),
        "Slot {} is in use. Choose another",
        slot + 1
    );
    std::fs::create_dir_all(dir)?;
    let [plain, project] = slot_paths(dir, slot);
    // A table is long, and a project keeps it better.
    if bank.is_empty() && patch.waves.iter().all(Option::is_none) {
        let data = serde_json::to_vec_pretty(patch)?;
        return session::atomic_file(&plain, false, |f| {
            use std::io::Write;
            Ok(f.write_all(&data)?)
        });
    }
    let mut seq = Sequence::new(300, 1);
    seq.play_with(patch.clone());
    let mut s = Session::default();
    let t = session::sequence::instrument_track("Sound".into(), seq, 0, bank.clone())?;
    s.tracks.push(t);
    s.save(&project, false)
}
pub(in crate::studio) fn recall(dir: &Path, slot: usize) -> Result<(Patch, Bank)> {
    let [_, project] = slot_paths(dir, slot);
    if project.is_file() {
        let mut s = Session::open(&project)?;
        let t = s.tracks.pop().context("This slot holds no instrument")?;
        let patch = t.lane.sequence.and_then(|s| s.patch);
        return Ok((*patch.context("This slot holds no instrument")?, t.bank));
    }
    Ok((recall_plain(dir, slot)?, vec![]))
}
/// One without samples.
pub(in crate::studio) fn recall_plain(dir: &Path, slot: usize) -> Result<Patch> {
    use std::io::Read;
    let [plain, _] = slot_paths(dir, slot);
    ensure!(plain.is_file(), "Slot {} is empty", slot + 1);
    let mut data = vec![];
    // Bounded, as the file may have been replaced since it was saved.
    std::fs::File::open(plain)?
        .take(1 << 20)
        .read_to_end(&mut data)?;
    let patch: Patch = serde_json::from_slice(&data)?;
    ensure!(patch.fits(&[]), "The samples of this sound are missing");
    Ok(patch)
}
fn audio_file(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let ext = ext.to_ascii_lowercase();
    ["wav", "flac", "mp3", "ogg", "opus", "aif", "aiff", "m4a"].contains(&ext.as_str())
}
fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}
fn seconds(frames: u64) -> String {
    format!("{:.3} s", frames as f64 / RATE as f64)
}
/// Put loaded sounds in place of an empty zone list, or next to the others.
fn add_zones(
    patch: &mut Patch,
    bank: &mut Bank,
    loaded: Vec<sampler::Heard>,
    all: bool,
) -> Result<()> {
    ensure!(
        patch.zones.len() + loaded.len() <= MAX_ZONES,
        "A sampler holds up to {MAX_ZONES} zones"
    );
    let mut fresh = sampler::lay_out(&loaded);
    if all {
        patch.zones.clear();
        bank.clear();
    } else if !patch.zones.is_empty() {
        // Beside others a sample only takes its own key.
        for z in &mut fresh {
            let taken = |k: u8| patch.zones.iter().any(|z| z.low == k && z.high == k);
            let key = (z.root..128).find(|k| !taken(*k)).unwrap_or(z.root);
            (z.low, z.high) = (key, key);
        }
    }
    for (mut z, heard) in fresh.into_iter().zip(loaded) {
        z.sample = bank.len() as u16;
        bank.push(heard.media);
        patch.zones.push(z);
    }
    Ok(())
}
/// Let a pad play a whole sample, open and as it was recorded.
fn put_sample(p: &mut Patch, bank: &mut Bank, pad: usize, heard: sampler::Heard) {
    let at = |i: usize| crate::audio::instruments::pad_place(pad, i);
    for (i, x) in [
        (0, SAMPLE as f32),
        (1, 0.),
        (2, 1e9),
        (3, 100.),
        (4, 0.),
        (11, 0.),
        (crate::audio::instruments::MODEL, 0.),
        (crate::audio::instruments::LATER, 0.),
        (crate::audio::instruments::LATEST, 0.),
    ] {
        p.put(at(i), x);
    }
    *p.pad_mut(pad) = crate::audio::instruments::Pad {
        name: heard.name,
        sample: Some(bank.len() as u16),
        ..Default::default()
    };
    bank.push(heard.media);
}
/// Lay the zones out again from their names.
fn remap(patch: &mut Patch) {
    let files: Vec<_> = patch
        .zones
        .iter()
        .map(|z| (z.name.clone(), z.end))
        .collect();
    for (z, n) in patch.zones.iter_mut().zip(zones::map(&files)) {
        (z.low, z.high, z.soft, z.loud) = (n.low, n.high, n.soft, n.loud);
        (z.turn, z.root) = (n.turn, n.root);
    }
}
fn shifted(value: u8, d: i32, low: u8, high: u8) -> u8 {
    (value as i32 + d).clamp(low as i32, high as i32) as u8
}

impl Studio {
    /// The built-in synth and drums play this track. They have no pages of
    /// their own, so the way there leads to where another one is chosen.
    fn plainly_played(&self) -> bool {
        let own = self.own_sequence();
        let boxed = self.lane().is_none_or(|l| l.rigged().is_some());
        !boxed && own.is_ok_and(|s| s.0.patch.is_none())
    }
    /// Why `go.instrument` has nowhere to go.
    pub fn instrument_refusal(&self) -> Option<&'static str> {
        self.unplayed().filter(|_| !self.plainly_played())
    }
    pub fn go_instrument(&mut self) -> Result<()> {
        if self.midi_recording() || !self.plainly_played() {
            return self.open_instrument();
        }
        self.show_control(controls::Sheet::Midi, "Instrument", "Instrument")?;
        self.status = "This instrument has no pages of its own   •   Enter lists the others, Shift+Enter takes the one before".into();
        Ok(())
    }
    pub fn open_instrument(&mut self) -> Result<()> {
        ensure!(!self.midi_recording(), "Stop MIDI recording first");
        let seq = self.own_sequence().map(|s| s.0);
        ensure!(
            seq.is_ok_and(|s| s.patch.is_some()),
            "Choose an instrument from the collection on F4 first"
        );
        self.action(Action::Tab(Tab::Tools(3)))?;
        self.midi.expression = false;
        (self.midi.inst.open, self.midi.inst.rack) = (true, false);
        self.status =
            "Instrument   •   Page changes section   •   Ctrl makes small steps   •   F4 closes"
                .into();
        Ok(())
    }
    /// The instrument pages are in front, and there is something to show.
    pub fn inst(&self) -> Option<Shown<'_>> {
        let e = &self.midi.inst;
        if !e.open || self.tab != Tab::Tools(3) {
            return None;
        }
        let t = self.now.session.tracks.get(self.now.track)?;
        let patch = self.lane()?.sequence.as_ref()?.patch.as_deref()?;
        // While something is dragged, its picture is ahead of the project.
        let ahead = e.more.preview.as_deref();
        let patch = ahead.filter(|p| p.kind == patch.kind).unwrap_or(patch);
        let pages = Page::all(patch.kind);
        let page = pages[e.page % pages.len()];
        let zone = e.zone.min(patch.zones.len().saturating_sub(1));
        let z = patch.zones.get(zone);
        let all = z.and_then(|z| t.bank.get(z.sample as usize));
        Some(Shown {
            patch,
            bank: &t.bank,
            page,
            pad: e.pad.min(PADS - 1),
            zone,
            osc: e.waves.at(patch.kind),
            groups: match page {
                Page::Settings(i) => sections(patch.kind).get(i).map_or(&[], |s| s.1),
                _ => &[],
            },
            sight: sampler::Sight {
                chosen: self.zones_chosen(),
                ..e.sight(z, all.map_or(0, |m| m.frames))
            },
        })
    }
    pub(super) fn inst_tools(&self, s: Shown<'_>) -> Vec<Tool> {
        let p = s.patch;
        let mut out = vec![
            tool("Instrument", "Page", s.page.name(p.kind), false),
            tool("Instrument", "Kind", p.kind.name(), false),
        ];
        let loading = self.midi.inst.loading();
        let load = if loading { "Loading" } else { "Browse" };
        match s.page {
            Page::Settings(_) => {
                out.push(tool("Instrument", "Preset", short(&p.name), false));
                out.push(tool("Instrument", "Listen", "", false));
                if p.kind == Kind::Parts {
                    out.push(tool("Instrument", "To a patch", "", false));
                }
                for i in self.inst_params(s) {
                    let layout = p.kind.layout();
                    let param = layout.param(i);
                    let id = layout.id(i);
                    let prefix = id.split('.').next().unwrap_or_default();
                    let group = layout.groups().iter().find(|g| g.prefix == prefix);
                    let title: &'static str = match group.map(|g| &g.title) {
                        Some(std::borrow::Cow::Borrowed(t)) => t,
                        _ => "Settings",
                    };
                    let value = p.at(i);
                    let own = p.kind.tables().iter().position(|t| *t == id);
                    let own = own.and_then(|o| p.waves[o].as_ref());
                    match p.knob_name(i) {
                        _ if own.is_some() => {
                            out.push(tool(title, param.name, waves::named(own), true))
                        }
                        Some("-") => out.push(tool(title, "-", "", false)),
                        // Two settings hold it, which are one control.
                        _ if id == "hit.model" => {
                            out.push(tool(title, param.name, NAMES[p.alone()], p.alone() != 1))
                        }
                        // What it usually is depends on the drum.
                        Some(name) => out.push(tool(title, name, param.show(value), false)),
                        None => out.push(tool(
                            title,
                            param.name,
                            param.show(value),
                            value != param.default,
                        )),
                    }
                    if id == "stack.voices" {
                        let (notes, each) = room(p);
                        let plural = if notes == 1 { "note" } else { "notes" };
                        let text = match self.played_outside() {
                            true => "Hardware".into(),
                            false => format!("{notes} {plural} x {each}"),
                        };
                        out.push(tool("Voice stack", "Most voices", text, each > 1));
                    }
                }
            }
            Page::Pads => {
                let at = |i: usize| crate::audio::instruments::pad_place(s.pad, i);
                let sound = sampler::pad_sound(p, s.pad);
                let model = p.pad_model(s.pad) > 0;
                let show = |i: usize| p.kind.layout().param(at(i)).show(p.at(at(i)));
                let changed = |i: usize| p.at(at(i)) != p.kind.layout().param(at(i)).default;
                out.push(tool("Instrument", "Preset", short(&p.name), false));
                out.push(tool("Instrument", "First key", show_key(p.base()), false));
                out.push(tool(
                    "Instrument",
                    "Soft clip",
                    if p.at(1) > 0. { "On" } else { "Off" },
                    p.at(1) > 0.,
                ));
                out.push(tool(
                    "Instrument",
                    "Output",
                    p.kind.layout().param(2).show(p.at(2)),
                    false,
                ));
                out.push(tool(
                    "Pad",
                    "Bank",
                    format!("{} of {}", s.pad / BANK + 1, PADS / BANK),
                    false,
                ));
                out.push(tool(
                    "Pad",
                    "Pad",
                    format!("{} {}", s.pad + 1, show_key(p.key_of(s.pad))),
                    false,
                ));
                let name = sampler::pad_sound_name(sound);
                out.push(tool("Pad", "Sound", name, sound > 0));
                out.push(tool(
                    "Pad",
                    "Choke group",
                    if p.at(at(9)) > 0. {
                        show(9)
                    } else {
                        "None".into()
                    },
                    changed(9),
                ));
                out.push(tool("Pad", "Load sample", load, sound == SAMPLE));
                out.push(tool("Pad", "Listen", "", false));
                let drum = sound > 0 && sound != ENGINES.len() - 1;
                for (i, name) in [(1, "Tune"), (2, "Decay")] {
                    out.push(tool("Sound", name, show(i), changed(i)));
                }
                let (card, count) = if model {
                    ("Character", 6)
                } else {
                    ("Sound", 4)
                };
                for (k, name) in p.pad_knobs(s.pad).iter().enumerate().take(count) {
                    let live = drum && *name != "-";
                    let place = PAD_KNOBS[k];
                    let value = if live { show(place) } else { String::new() };
                    // Where the knobs of a drum voice usually stand differs.
                    let turned = live && !model && changed(place);
                    out.push(tool(card, name, value, turned));
                }
                for (i, name) in [
                    (7, "Gain"),
                    (8, "Pan"),
                    (10, "Velocity"),
                    (11, "Sample start"),
                    (12, "Classic key"),
                ] {
                    out.push(tool("Level", name, show(i), changed(i)));
                }
                out.push(tool("Level", "Clear pad", "", false));
                out.extend(self.variants_tools(&s));
            }
            Page::ZoneStretch | Page::PadStretch => out.extend(self.stretched_tools(&s)),
            Page::Zones => {
                out.push(tool("Instrument", "Add sample", load, loading));
                out.push(tool("Instrument", "Add folder", load, loading));
                out.push(tool("Instrument", "Map by names", "", false));
                out.push(tool(
                    "Instrument",
                    "Remove zone",
                    plural(p.zones.len(), "zone"),
                    false,
                ));
                let z = p.zones.get(s.zone);
                let of = |f: &dyn Fn(&Zone) -> String| z.map_or("-".into(), f);
                let count = p.zones.len();
                out.push(tool(
                    "Keys",
                    "Zone",
                    of(&|_| format!("{} of {count}", s.zone + 1)),
                    false,
                ));
                out.push(tool("Keys", "Lowest key", of(&|z| show_key(z.low)), false));
                out.push(tool(
                    "Keys",
                    "Highest key",
                    of(&|z| show_key(z.high)),
                    false,
                ));
                out.push(tool("Keys", "Root key", of(&|z| show_key(z.root)), false));
                out.push(tool(
                    "Keys",
                    "Fine tune",
                    of(&|z| match z.cents {
                        0 => "0 ct".into(),
                        n => format!("{n:+} ct"),
                    }),
                    z.is_some_and(|z| z.cents != 0),
                ));
                out.push(tool(
                    "Keys",
                    "Takes turns",
                    of(&|z| {
                        if z.turn == 0 {
                            "Always".into()
                        } else {
                            format!("Turn {}", z.turn)
                        }
                    }),
                    z.is_some_and(|z| z.turn > 0),
                ));
                out.push(tool(
                    "Range",
                    "Softest",
                    of(&|z| z.soft.to_string()),
                    z.is_some_and(|z| z.soft > 1),
                ));
                out.push(tool(
                    "Range",
                    "Loudest",
                    of(&|z| z.loud.to_string()),
                    z.is_some_and(|z| z.loud < 127),
                ));
                out.push(tool(
                    "Range",
                    "Gain",
                    of(&|z| format!("{:.1} dB", z.gain)),
                    z.is_some_and(|z| z.gain != 0.),
                ));
                out.push(tool(
                    "Range",
                    "Pan",
                    of(&|z| {
                        if z.pan == 0. {
                            "Centre".into()
                        } else {
                            format!("{:+.0}%", z.pan * 100.)
                        }
                    }),
                    z.is_some_and(|z| z.pan != 0.),
                ));
                out.push(tool(
                    "Range",
                    "Start",
                    of(&|z| seconds(z.start)),
                    z.is_some_and(|z| z.start > 0),
                ));
                out.push(tool("Range", "End", of(&|z| seconds(z.end)), false));
                let turn = z.and_then(|z| z.repeat);
                let part = |f: fn((u64, u64)) -> u64| turn.map_or("-".into(), |r| seconds(f(r)));
                let how = match (turn, z.is_some_and(|z| z.bounce)) {
                    (None, _) => "Off",
                    (Some(_), false) => "On",
                    (Some(_), true) => "Back and forth",
                };
                out.push(tool("Loop", "Loop", how, turn.is_some()));
                out.push(tool("Loop", "Loop start", part(|r| r.0), false));
                out.push(tool("Loop", "Loop end", part(|r| r.1), false));
                out.push(tool(
                    "Loop",
                    "Crossfade",
                    if turn.is_some() {
                        of(&|z| format!("{} ms", z.fade / 48))
                    } else {
                        "-".into()
                    },
                    z.is_some_and(|z| z.fade > 0),
                ));
                let once = z.is_some_and(|z| z.once);
                out.push(tool(
                    "Loop",
                    "Plays",
                    if once { "To its end" } else { "While held" },
                    once,
                ));
                out.push(tool("Loop", "Listen", "", false));
                out.extend(self.variants_tools(&s));
            }
            Page::Presets => {
                out.push(tool("Instrument", "Reset", "Defaults", false));
                out.push(tool("Instrument", "Listen", "", false));
                let all = factory(p.kind);
                let from = self.first_sound(all.len());
                let count = all.len().saturating_sub(from).min(SOUNDS);
                if all.len() > SOUNDS {
                    let shown = format!("{} to {}", from + 1, from + count);
                    out.push(tool("Instrument", "Sounds", shown, from > 0));
                }
                for (i, f) in all[from..][..count].iter().enumerate() {
                    let on = self.is_preset(p, f);
                    let card = match i {
                        0..=3 => "Factory sounds",
                        4..=9 => "More sounds",
                        _ => "Even more sounds",
                    };
                    out.push(tool(card, &f.name, if on { "Loaded" } else { "Load" }, on));
                }
                let slot = self.midi.inst.slot % SLOTS;
                let taken = match self.slots_on() {
                    true => self.slot_used(Shelf::Instrument, slot),
                    false => sounds().is_ok_and(|d| used(&d, slot)),
                };
                let state = if taken { "In use" } else { "Empty" };
                out.push(tool("Your sounds", "Slot", slot + 1, false));
                out.push(tool("Your sounds", "Save", state, false));
                out.push(tool(
                    "Your sounds",
                    "Load",
                    if taken { "Ready" } else { "Empty" },
                    false,
                ));
                out.push(tool("Your sounds", "Next empty slot", "", false));
                if p.kind == Kind::Sampler {
                    let count = plural(p.zones.len(), "zone");
                    out.push(tool("Sampler file", "Save", count, false));
                    let name = self.program_name();
                    out.push(tool("Sampler file", "Program", name, false));
                    out.push(tool("Sampler file", "Export", "For others", false));
                }
            }
            Page::Waves => out.extend(self.waves_tools(s)),
            _ => out.extend(self.more_tools(s)),
        }
        out
    }
    /// Samples and pads stay when only settings are recalled.
    fn is_preset(&self, p: &Patch, f: &Patch) -> bool {
        p.values() == f.values() && p.waves == f.waves
    }
    /// Positions of the settings on this page, in the order they are shown.
    fn inst_params(&self, s: Shown<'_>) -> Vec<usize> {
        let layout = s.patch.kind.layout();
        let mut out = vec![];
        for prefix in s.groups {
            out.extend((0..layout.len()).filter(|&i| {
                let id = layout.id(i);
                let here = id.split_once('.').is_some_and(|(a, _)| a == *prefix);
                here && !["hit.later", "hit.latest"].contains(&&*id) && (s.patch.kind != Kind::Parts || shows(s.patch, &id))
            }));
        }
        out
    }
    /// The setting behind a control, which is none for the one that only counts
    /// voices.
    fn inst_setting(&self, s: Shown<'_>, i: usize) -> Option<usize> {
        let mut i = i.checked_sub(ahead(s.patch.kind))?;
        let all = self.inst_params(s);
        let layout = s.patch.kind.layout();
        if let Some(at) = all.iter().position(|k| layout.id(*k) == "stack.voices") {
            if i == at + 1 {
                return None;
            }
            i -= usize::from(i > at);
        }
        all.get(i).copied()
    }
    /// Change the instrument as one undo step, with its samples.
    fn inst_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Sequence, &mut Bank) -> Result<()>,
    ) -> Result<()> {
        if !self.way().path().is_empty() {
            // A chain has an instrument of its own, and none of the notes.
            if self.own_edit(status, change)? {
                self.midi_arm();
            }
            return Ok(());
        }
        // Notes are those of the open clip.
        let (now, own) = self.own_sequence()?;
        let before = Sequence {
            // Its samples are numbered as they are in `own`.
            patch: now.patch,
            ..self.sheet_notes()?
        };
        let place = self.sheet_place();
        let (mut seq, mut bank) = (before.clone(), own.clone());
        change(&mut seq, &mut bank)?;
        if seq == before && bank.len() == own.len() {
            self.status = "Nothing to change".into();
            return Ok(());
        }
        self.midi_apply(status, |s, i| {
            let old = s.tracks[i].sequence()?;
            let whole = Sequence {
                notes: old.notes,
                phrases: old.phrases,
                bars: old.bars,
                ..seq.clone()
            };
            s.put_own(i, session::rig::Way::default(), whole, bank)?;
            if (&seq.notes, seq.bars) == (&before.notes, before.bars) {
                return Ok(());
            }
            let place = place.context("Select a clip of this track first")?;
            let l = &s.tracks[i].lane;
            let (voice, swing) = (l.voice, l.swing);
            midi::sheet::put(s, i, place, seq, voice, swing, &[]).map(|_| ())
        })?;
        self.midi_arm();
        Ok(())
    }
    pub(in crate::studio) fn patch_edit(
        &mut self,
        status: &str,
        change: impl FnOnce(&mut Patch, &mut Bank) -> Result<()>,
    ) -> Result<()> {
        self.inst_edit(status, |seq, bank| {
            let patch = seq.patch.as_deref_mut().context("Choose an instrument")?;
            change(patch, bank)
        })
    }
    /// Turn a control. Turning it again soon joins the same undo step.
    fn inst_turn(
        &mut self,
        i: usize,
        status: &str,
        change: impl FnOnce(&mut Patch) -> Result<()>,
    ) -> Result<()> {
        let page = self.midi.inst.page;
        let before = self.now.id;
        let last = self.midi.inst.last.take();
        self.patch_edit(status, |p, _| change(p))?;
        if self.now.id == before {
            self.midi.inst.last = last;
            return Ok(());
        }
        let joins = last.is_some_and(|(id, at, k, when)| {
            (id, at, k) == (before, page, i) && when.elapsed() < GESTURE
        });
        // A saved state keeps a step of its own.
        if joins && self.saved != before && self.undo.len() > 1 {
            self.undo.pop();
        }
        self.midi.inst.last = Some((self.now.id, page, i, Instant::now()));
        Ok(())
    }
    /// Every instrument in the order that F4 steps through them.
    pub(super) fn inst_kinds(seq: &Sequence) -> Vec<(Instrument, Option<Kind>)> {
        let mut all = vec![(Instrument::Synth, None), (Instrument::Drums, None)];
        if seq.sample.is_some() {
            all.push((Instrument::Sampler, None));
        }
        // The drum voice comes before the sampler and the drum machine.
        let order = |k: &Kind| match k {
            Kind::Drum => (Kind::Sampler as usize, 0),
            Kind::Parts => (Kind::Phase as usize, 2),
            k => (*k as usize, 1),
        };
        let mut kinds = Kind::ALL;
        kinds.sort_by_key(order);
        all.extend(kinds.map(|k| (Instrument::Patch, Some(k))));
        all
    }
    /// The next instrument of the track. Notes stay as they are.
    pub(super) fn inst_next(&mut self, d: i32) -> Result<()> {
        let t = &self.now.session.tracks[self.now.track];
        let seq = self.own_sequence()?.0;
        let all = Self::inst_kinds(&seq);
        let own = (seq.instrument, seq.patch.as_ref().map(|p| p.kind));
        let now = all.iter().position(|k| *k == own).unwrap_or(0);
        let name = |i: usize| match all[i] {
            (_, Some(k)) => k.name().to_string(),
            (i, None) => format!("{i:?}"),
        };
        let (instrument, kind) = all[choices::pick(now, d, all.len(), name)?];
        // The older sampler hands its one sample on.
        let old = match (kind, seq.sample) {
            (Some(Kind::Sampler), Some(s)) => {
                let data = t.media.samples(seq.frames(), s.len)?;
                Some((bank::keep(&data)?, s))
            }
            _ => None,
        };
        let mine = kind
            .filter(|_| old.is_none())
            .and_then(|k| self.fresh_voice(k));
        let name = kind.map_or(format!("{instrument:?}"), |k| k.name().into());
        self.inst_edit(&name, |seq, bank| {
            seq.instrument = instrument;
            seq.patch = None;
            bank.clear();
            let Some(kind) = kind else { return Ok(()) };
            if let Some((patch, own)) = mine {
                seq.play_with(patch);
                *bank = own;
                return Ok(());
            }
            let mut patch = factory(kind).swap_remove(0);
            if let Some((media, s)) = old {
                let mut zone = Zone::new("Sample".into(), 0, media.frames, s.root);
                zone.once = false;
                patch.zones.push(zone);
                bank.push(media);
            }
            seq.play_with(patch);
            Ok(())
        })?;
        self.status = match kind {
            None => format!("{name}   •   Notes stay as they are"),
            Some(Kind::Sampler) if self.sampler_empty() => {
                "Multi sampler   •   Shift+F4, then drop samples or a folder".into()
            }
            Some(_) => format!("{name}   •   Shift+F4 edits its sound"),
        };
        Ok(())
    }
    fn sampler_empty(&self) -> bool {
        let seq = self.lane().and_then(|l| l.sequence.as_ref());
        let patch = seq.and_then(|s| s.patch.as_ref());
        patch.is_some_and(|p| p.zones.is_empty())
    }
    /// Another factory sound of the same instrument. Samples stay.
    pub(in crate::studio) fn inst_preset(&mut self, d: i32) -> Result<()> {
        let seq = self.lane().and_then(|l| l.sequence.as_ref());
        let patch = seq.and_then(|s| s.patch.as_deref());
        let patch = patch.context("Choose an instrument from the collection first")?;
        let all = factory(patch.kind);
        let now = all.iter().position(|f| f.name == patch.name);
        let step = || {
            Ok(match (now, d > 0) {
                (Some(i), _) => cycle(i, all.len(), d),
                (None, true) => 0,
                (None, false) => all.len() - 1,
            })
        };
        let next = choices::choose(now, all.len(), |i| all[i].name.as_str(), step)?;
        self.inst_load(all[next].clone())
    }
    fn inst_load(&mut self, mut f: Patch) -> Result<()> {
        self.midi.inst.last = None;
        let status = format!("{} loaded", f.name);
        self.patch_edit(&status, |p, _| {
            f.zones = std::mem::take(&mut p.zones);
            // What is said about the samples stays with them.
            f.origin = p.origin.take();
            *p = f;
            Ok(())
        })
    }
    /// The key that shows off the page: a pad, a zone, or middle C.
    fn inst_listen(&mut self) {
        let Some(s) = self.inst() else { return };
        let (key, velocity) = match s.page {
            Page::Pads | Page::Mixer | Page::PadStretch => (s.patch.key_of(s.pad), 100),
            Page::Zones
            | Page::Map
            | Page::Wave
            | Page::Setup
            | Page::Slices
            | Page::ZoneStretch => {
                match s.patch.zones.get(s.zone) {
                    Some(z) => (z.root.clamp(z.low, z.high), z.loud.min(100).max(z.soft)),
                    None => return,
                }
            }
            _ => match s.patch.kind {
                Kind::Drums => (s.patch.base(), 100),
                _ => (60, 100),
            },
        };
        self.midi.until = Some(Instant::now() + Duration::from_millis(600));
        let on = std::mem::replace(&mut self.midi.roll.audition, true);
        self.roll_voice(Some(key), velocity);
        self.midi.roll.audition &= on;
    }

    /// Apply control `i`: `d` is 1 for a left click and -1 for a right click.
    pub(super) fn inst_page(&mut self, i: usize, d: i32) -> Result<()> {
        let fine = self.midi.roll.mods.ctrl;
        let Some(s) = self.inst() else {
            return Ok(());
        };
        let (page, kind, pad, zone) = (s.page, s.patch.kind, s.pad, s.zone);
        let count = Page::all(kind).len();
        match (page, i) {
            (_, 0) => {
                let all = Page::all(kind);
                let now = self.midi.inst.page % count;
                self.midi.inst.page = choices::pick(now, d, count, |i| all[i].name(kind))?;
                return Ok(());
            }
            (_, 1) => {
                self.inst_next(d)?;
                self.midi.inst.page = 0;
                // The older instruments have no pages of their own.
                if self.inst().is_none() {
                    self.midi.inst.close();
                }
                return Ok(());
            }
            (Page::Settings(_) | Page::Pads, 2) => return self.inst_preset(d),
            (Page::Settings(_) | Page::Presets, 3) => {
                self.inst_listen();
                return Ok(());
            }
            (Page::Settings(_), 4) if kind == Kind::Parts => return self.unfold_instrument(),
            _ => {}
        }
        match page {
            Page::Map | Page::Wave | Page::Setup | Page::Slices | Page::Mixer => {
                self.more_page(i - 2, d, fine)
            }
            Page::Settings(_) => {
                let Some(k) = self.inst_setting(s, i) else {
                    if self.played_outside() {
                        self.status = OUTSIDE.into();
                        return Ok(());
                    }
                    let (notes, each) = room(s.patch);
                    self.status = format!(
                        "{notes} at once with {each} voices each   •   There are {MAX_VOICES} voices, and a stack counts in full"
                    );
                    return Ok(());
                };
                self.inst_param(i, k, d, fine)
            }
            Page::ZoneStretch | Page::PadStretch => self.stretched_page(i, d, fine),
            Page::Waves => self.waves_page(i - 2, d, fine),
            Page::Pads => self.inst_pads(i, d, fine, pad),
            Page::Zones => self.inst_zones(i, d, fine, zone),
            Page::Presets => self.inst_presets(i, d, &sounds()?),
        }
    }
    /// The notes go to an instrument outside of the computer, so none of the
    /// voices here sound.
    fn played_outside(&self) -> bool {
        let owner = Owner::Track(self.now.track);
        let t = self.now.session.tracks.get(self.now.track);
        let sent = t.is_some_and(|t| t.lane.midi.output.is_some());
        let own = self.lane().map(|l| &l.sound);
        let all = own.map(|p| bay::within(owner, self.way(), p, self.now.session.chosen));
        sent || all.is_some_and(|all| all.iter().any(|s| s.notes.is_some()))
    }
    /// Why the instrument cannot become a patch now.
    pub(crate) fn unfold_refusal(&self) -> Option<&'static str> {
        let l = self.lane()?;
        let played = l.sequence.as_ref().filter(|_| l.rigged().is_none());
        let patch = played.and_then(|s| s.patch.as_ref());
        if patch.is_none_or(|p| p.kind != Kind::Parts) {
            return Some("Only the parts synth can become a patch");
        }
        if patch.is_some_and(|p| room(p).1 > 1) {
            return Some(STACKED);
        }
        let full = !l.modular.nodes.is_empty();
        full.then_some("There is a patch here already. Delete its modules first")
    }
    /// Put a patch that sounds the same in the place of the instrument, and
    /// show it.
    pub(crate) fn unfold_instrument(&mut self) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        if let Some(why) = self.unfold_refusal() {
            anyhow::bail!(why);
        }
        self.finish_write();
        let base = self.now.clone();
        let (track, way) = (self.now.track, self.way());
        let told = match unfold(&mut self.now.session, track, way) {
            Ok(told) => told,
            Err(e) => {
                self.now = base;
                return Err(e);
            }
        };
        self.commit(base);
        self.rebuild()?;
        self.action(Action::Tab(Tab::Tools(11)))?;
        let mut said = String::from("The instrument is a patch now • Ctrl+Z to undo");
        if told.fewer {
            said.push_str(" • It has 32 voices at most");
        }
        if told.together > 0 {
            said.push_str(" • What moved single notes moves all of them alike now");
        }
        if told.left > 0 {
            let what = plural(told.left, "movement");
            said.push_str(&format!(" • {what} found no setting in the patch"));
        }
        self.status = said;
        Ok(())
    }
    /// The parameter behind a control of these pages.
    pub(super) fn inst_target(&self, i: usize) -> Option<Param> {
        let s = self.inst()?;
        let kind = s.patch.kind;
        let at = |i: usize| crate::audio::instruments::pad_place(s.pad, i);
        let place = match (s.page, i) {
            (Page::Settings(_), _) => {
                let at = self.inst_setting(s, i)?;
                let layout = kind.layout();
                // The one of the three that names the drum now.
                let at = match kind == Kind::Drum && layout.id(at) == "hit.model" {
                    true if s.patch.get("hit.latest") > Some(0.) => layout.find("hit.latest")?,
                    true if s.patch.get("hit.later") > Some(0.) => layout.find("hit.later")?,
                    _ => at,
                };
                (s.patch.knob_name(at) != Some("-")).then_some(at)?
            }
            (Page::Waves, _) => self.waves_target(s, i.checked_sub(2)?)?,
            (Page::Pads, 8) if s.patch.pad_model(s.pad) > 0 => {
                use crate::audio::instruments::{LATER, LATEST, MODEL};
                let on = |k: &usize| s.patch.at(at(*k)) > 0.;
                at([LATEST, LATER].into_iter().find(on).unwrap_or(MODEL))
            }
            (Page::Pads, 14..=19) if s.patch.pad_model(s.pad) > 0 => {
                let used = s.patch.pad_knobs(s.pad)[i - 14] != "-";
                at(used.then_some(PAD_KNOBS[i - 14])?)
            }
            (Page::Pads, 20..=24) if s.patch.pad_model(s.pad) > 0 => at([7, 8, 10, 11, 12][i - 20]),
            (Page::Mixer, _) => self.more_target(s, i.checked_sub(2)?)?,
            (Page::Pads, 3..=5) => i - 3,
            (Page::Pads, 8) => at(0),
            (Page::Pads, 9) => at(9),
            (Page::Pads, 12 | 13) => at(i - 11),
            (Page::Pads, 14..=17) => {
                let used = s.patch.pad_knobs(s.pad)[i - 14] != "-";
                at(used.then_some(i - 11)?)
            }
            (Page::Pads, 18..=22) => at([7, 8, 10, 11, 12][i - 18]),
            (Page::Zones, _) => {
                let place = match i {
                    10 => Place::Tune,
                    14 => Place::Gain,
                    15 => Place::Pan,
                    _ => return None,
                };
                let zone = auto::zone_param(self.lane()?, s.zone, place);
                return zone.map(|p| self.on_track(p));
            }
            _ => return None,
        };
        let id = kind.layout().id(place);
        Some(self.on_track(Param::Patch { kind, id }))
    }
    fn inst_param(&mut self, i: usize, k: usize, d: i32, fine: bool) -> Result<()> {
        let mut said = String::new();
        self.inst_turn(i, "", |p| {
            let param = p.kind.layout().param(k);
            ensure!(
                p.knob_name(k) != Some("-"),
                "This sound does not use that knob"
            );
            let id = p.kind.layout().id(k);
            let own = p.kind.tables().iter().position(|t| *t == id);
            ensure!(
                own.is_none_or(|o| p.waves[o].is_none()),
                "It reads a table of the project. The Wavetables page changes it"
            );
            let drum = ["hit.model", "hit.later", "hit.latest"].contains(&&*id);
            let drum = p.kind == Kind::Drum && drum;
            let next = match drum {
                true => 0.,
                false => choices::settings::voice(param, p.at(k), d, fine)?,
            };
            if drum {
                // Another drum comes with its knobs where they usually stand.
                let all = &NAMES[1..];
                p.dress_alone(choices::pick(p.alone() - 1, d, all.len(), |i| all[i])? + 1);
                said = format!("Sound   •   {}", NAMES[p.alone()]);
                return Ok(());
            }
            p.put(k, next);
            said = format!("{}   •   {}", param.name, param.show(p.at(k)));
            Ok(())
        })?;
        self.status = said;
        Ok(())
    }
    fn inst_pads(&mut self, i: usize, d: i32, fine: bool, pad: usize) -> Result<()> {
        let at = |i: usize| crate::audio::instruments::pad_place(pad, i);
        // The card of variants comes last. A drum voice has two more knobs.
        let voice = self.inst().is_some_and(|s| s.patch.pad_model(pad) > 0);
        if let Some(k) = i.checked_sub(if voice { 26 } else { 24 }) {
            return self.variants_page(k, i, d);
        }
        match i {
            3..=5 => self.inst_param(i, i - 3, d, fine),
            6 | 7 => {
                let step = if i == 6 { BANK } else { 1 };
                let next = self.pad_turn(pad, step, d)?;
                self.inst_pick(next);
                Ok(())
            }
            8 => {
                self.inst_turn(i, "", |p| {
                    let now = sampler::pad_sound(p, pad);
                    let all = sampler::pad_sounds();
                    let next = choices::pick(now, d, all, sampler::pad_sound_name)?;
                    sampler::put_pad_sound(p, pad, next);
                    Ok(())
                })?;
                let s = self.inst().context("Control changed")?;
                let name = sampler::pad_sound_name(sampler::pad_sound(s.patch, pad));
                self.status = format!("Sound   •   {name}");
                self.inst_listen();
                Ok(())
            }
            9 => self.inst_param(i, at(9), d, fine),
            10 if d < 0 => self.patch_edit("Sample removed from this pad", |p, _| {
                p.pad_mut(pad).play(&[], false);
                if p.pad_model(pad) == 0 && p.at(at(0)) as usize == SAMPLE {
                    p.put(at(0), 0.);
                    p.pad_mut(pad).name.clear();
                }
                Ok(())
            }),
            10 => self.inst_browse(Target::Pad(pad)),
            11 => {
                self.inst_listen();
                Ok(())
            }
            12 | 13 => self.inst_param(i, at(i - 11), d, fine),
            // A drum voice has two more knobs, and the rest follows after them.
            14..=24 if self.inst().is_some_and(|s| s.patch.pad_model(pad) > 0) => match i - 14 {
                k @ 0..=5 => self.inst_knob(i, pad, k, d, fine),
                k => self.inst_param(i, at([7, 8, 10, 11, 12][k - 6]), d, fine),
            },
            14..=17 => self.inst_knob(i, pad, i - 14, d, fine),
            18..=22 => self.inst_param(i, at([7, 8, 10, 11, 12][i - 18]), d, fine),
            _ => self.patch_edit("Pad cleared", |p, _| {
                for i in 0..PAD_SIZE {
                    p.put(at(i), p.kind.layout().param(at(i)).default);
                }
                *p.pad_mut(pad) = Default::default();
                Ok(())
            }),
        }
    }
    fn inst_knob(&mut self, i: usize, pad: usize, k: usize, d: i32, fine: bool) -> Result<()> {
        let p = &self.inst().context("Control changed")?.patch;
        ensure!(
            p.pad_knobs(pad)[k] != "-",
            "This sound does not use that knob"
        );
        let at = crate::audio::instruments::pad_place(pad, PAD_KNOBS[k]);
        self.inst_param(i, at, d, fine)
    }
    /// Select a pad or zone and hear it.
    /// Another pad, or the same pad of another bank.
    pub(super) fn pad_turn(&self, pad: usize, step: usize, d: i32) -> Result<usize> {
        let p = self.inst().context("Control changed")?.patch;
        let name = |i: usize| {
            if step > 1 {
                let (low, high) = (i * step, (i + 1) * step - 1);
                return format!("{} to {}", key_name(p.key_of(low)), key_name(p.key_of(high)));
            }
            let sound = p.pad_name(i).unwrap_or_else(|| "empty".into());
            format!("{}, {sound}", key_name(p.key_of(i)))
        };
        let row = |i: usize| choices::Row::new(name(i)).id(i as u64);
        Ok(choices::pick(pad / step, d, PADS / step, row)? * step + pad % step)
    }
    /// Another zone of the samples.
    pub(super) fn zone_turn(&self, zone: usize, d: i32) -> Result<usize> {
        let all = &self.inst().context("Control changed")?.patch.zones;
        let row = |i: usize| choices::Row::new(format!("{} {}", i + 1, all[i].name)).id(i as u64);
        choices::pick(zone, d, all.len(), row)
    }
    fn inst_pick(&mut self, i: usize) {
        match self.inst().map(|s| s.page) {
            Some(Page::Pads | Page::Mixer | Page::PadStretch) => {
                self.midi.inst.pad = i.min(PADS - 1)
            }
            Some(
                Page::Zones
                | Page::Map
                | Page::Wave
                | Page::Setup
                | Page::Slices
                | Page::ZoneStretch,
            ) => self.midi.inst.zone = i,
            _ => return,
        }
        if let Some(s) = self.inst() {
            self.status = match s.page {
                Page::Pads | Page::Mixer | Page::PadStretch => {
                    let key = show_key(s.patch.key_of(s.pad));
                    let name = s.patch.pad_name(s.pad).unwrap_or("Empty".into());
                    format!("Pad {}   •   {key}   •   {name}", s.pad + 1)
                }
                _ => match s.patch.zones.get(s.zone) {
                    Some(z) => format!("Zone {}   •   {}", s.zone + 1, z.name),
                    None => String::new(),
                },
            };
        }
        self.inst_listen();
    }
    /// A pad or zone in the picture was clicked.
    pub(in crate::studio) fn inst_cell(&mut self, i: usize) -> Result<()> {
        ensure!(self.inst().is_some(), "Control changed");
        self.inst_pick(i);
        Ok(())
    }
    fn inst_zones(&mut self, i: usize, d: i32, fine: bool, zone: usize) -> Result<()> {
        let count = self.inst().map_or(0, |s| s.patch.zones.len());
        match i {
            2 => return self.inst_browse(Target::Zones),
            3 => return self.inst_browse(Target::Folder),
            4 => {
                return self.patch_edit("Zones laid out from their names", |p, _| {
                    remap(p);
                    Ok(())
                })
            }
            5 => {
                ensure!(count > 0, "Add a sample first");
                self.midi.inst.zone = zone.min(count.saturating_sub(2));
                return self.patch_edit("Zone removed", |p, _| {
                    p.zones.remove(zone);
                    Ok(())
                });
            }
            _ => ensure!(count > 0, "Add a sample first, or drop files here"),
        }
        match i {
            6 => {
                let next = self.zone_turn(zone, d)?;
                self.inst_pick(next);
                return Ok(());
            }
            23 => {
                self.inst_listen();
                return Ok(());
            }
            24.. => return self.variants_page(i - 24, i, d),
            _ => {}
        }
        let t = &self.now.session.tracks[self.now.track];
        let frames: Vec<u64> = t.bank.iter().map(|m| m.frames).collect();
        self.inst_turn(i, "Zone updated", |p| {
            let z = p.zones.get_mut(zone).context("Select a zone")?;
            let all = frames.get(z.sample as usize).copied().unwrap_or(z.end);
            let keys = if fine { d } else { d.signum() };
            // Two percent of the sample, or a millisecond.
            let step = if fine { 48 } else { (all / 50).max(48) } as i64 * d as i64;
            let moved = |x: u64, low: u64, high: u64| {
                (x as i64 + step).clamp(low as i64, high.max(low) as i64) as u64
            };
            match i {
                7 => z.low = shifted(z.low, keys, 0, z.high),
                8 => z.high = shifted(z.high, keys, z.low, 127),
                9 => z.root = shifted(z.root, keys, 0, 127),
                10 => {
                    let by = if fine { 1 } else { 5 };
                    z.cents = (z.cents as i32 + by * d).clamp(-1200, 1200) as i16;
                }
                11 => z.turn = shifted(z.turn, keys, 0, TURNS),
                12 => z.soft = shifted(z.soft, if fine { d } else { 8 * d }, 1, z.loud),
                13 => z.loud = shifted(z.loud, if fine { d } else { 8 * d }, z.soft, 127),
                14 => {
                    let by = if fine { 0.1 } else { 1. };
                    z.gain = ((z.gain + by * d as f32) * 10.).round().clamp(-600., 240.) / 10.;
                }
                15 => z.pan = ((z.pan * 100. + 5. * d as f32).round() / 100.).clamp(-1., 1.),
                16 => {
                    let most = z.repeat.map_or(z.end - 1, |r| r.0);
                    z.start = moved(z.start, 0, most);
                }
                17 => {
                    let least = z.repeat.map_or(z.start + 1, |r| r.1);
                    z.end = moved(z.end, least, all);
                }
                18 => sampler::turn_loop(z, d)?,
                22 => z.once = !z.once,
                _ => {
                    let (a, b) = z.repeat.context("Turn the loop on first")?;
                    match i {
                        19 => z.repeat = Some((moved(a, z.start, b.saturating_sub(64)), b)),
                        20 => z.repeat = Some((a, moved(b, a + 64, z.end))),
                        _ => z.fade = moved(z.fade, 0, Zone::room(z.start, a, b)),
                    }
                }
            }
            // A loop never fades over more than it has.
            z.fade = z
                .repeat
                .map_or(0, |(a, b)| z.fade.min(Zone::room(z.start, a, b)));
            Ok(())
        })
    }
    /// The first of so many factory sounds that the page has on show.
    fn first_sound(&self, count: usize) -> usize {
        self.midi.inst.sounds % count.div_ceil(SOUNDS).max(1) * SOUNDS
    }
    fn inst_presets(&mut self, i: usize, d: i32, dir: &Path) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let patch = s.patch.clone();
        let all = factory(patch.kind);
        let slot = self.midi.inst.slot % SLOTS;
        if i == 2 {
            let mut plain = Patch::new(patch.kind);
            plain.name = "Defaults".into();
            return self.inst_load(plain);
        }
        // With more sounds than the page has room for, one control turns it.
        let turns = usize::from(all.len() > SOUNDS);
        if turns > 0 && i == 4 {
            let first = self.first_sound(all.len()) / SOUNDS;
            let name = |i: usize| {
                let end = all.len().min((i + 1) * SOUNDS);
                format!("{} to {end}, from {}", i * SOUNDS + 1, all[i * SOUNDS].name)
            };
            let next = choices::pick(first, d, all.len().div_ceil(SOUNDS), name)?;
            self.midi.inst.sounds = next;
            self.status = format!("Sounds from {}", next * SOUNDS + 1);
            return Ok(());
        }
        let i = i - 4 - turns;
        let from = self.first_sound(all.len());
        let count = all.len().saturating_sub(from).min(SOUNDS);
        if i < count {
            return self.inst_load(all[from + i].clone());
        }
        match i - count {
            0 => self.midi.inst.slot = choices::pick(slot, d, SLOTS, |i| (i + 1).to_string())?,
            4 if patch.kind == Kind::Sampler => return self.sampler_save(),
            5 if patch.kind == Kind::Sampler => return self.sampler_program(d),
            6 if patch.kind == Kind::Sampler => return self.sampler_export(),
            1 if self.slots_on() => {
                let name = match patch.name.as_str() {
                    "" => patch.kind.name().to_string(),
                    name => name.into(),
                };
                let content = slots::of_voice(patch, self.own_sequence()?.1);
                self.slot_save(Shelf::Instrument, slot, &name, &content)?;
            }
            1 => {
                let (seq, bank) = self.own_sequence()?;
                let own = seq.patch.context("Choose an instrument")?;
                store(dir, slot, &own, &bank)?;
                self.status = "Saved in ~/Music/TrackCraft/Skia/Instruments".into();
            }
            2 => {
                let (mut patch, own) = match self.slots_on() {
                    true => match self.slot_load(Shelf::Instrument, slot)?.voice {
                        Some(Voice::Collected(p, bank)) => (*p, bank),
                        _ => anyhow::bail!("Slot {} holds no instrument", slot + 1),
                    },
                    false => recall(dir, slot)?,
                };
                self.midi.inst.last = None;
                if patch.name.is_empty() {
                    patch.name = format!("Slot {}", slot + 1);
                }
                self.inst_edit("Sound loaded", |seq, bank| {
                    seq.play_with(patch);
                    *bank = own;
                    Ok(())
                })?;
                let pages = Page::all(self.inst().context("Control changed")?.patch.kind);
                self.midi.inst.page = pages.len() - 1;
            }
            _ if self.slots_on() => {
                self.midi.inst.slot = self.slot_next(Shelf::Instrument, slot)?;
            }
            _ => {
                self.midi.inst.slot = (0..SLOTS)
                    .map(|n| (slot + n) % SLOTS)
                    .find(|&s| !used(dir, s))
                    .context("Every slot is in use")?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------- samples

    fn inst_browse(&mut self, target: Target) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        let page = self.midi.inst.page;
        self.browse(self.files_start()?)?;
        (self.midi.inst.wants, self.midi.inst.page) = (Some(target), page);
        self.status = match target {
            Target::Pad(i) => format!("Choose a sample for pad {}", i + 1),
            Target::Zones => "Choose a sample to add".into(),
            Target::Folder => "Choose any sample. Its whole folder is loaded".into(),
            Target::Join(_) => "Choose a sample to play in turn with what is there".into(),
            Target::Sound | Target::Track => "Choose a file with several samples".into(),
        };
        Ok(())
    }
    /// Take a file for the instrument, if one of its pages asked for it or is
    /// in front. A sample dropped on a pad goes there.
    pub(in crate::studio) fn inst_takes(&mut self, path: &Path) -> Result<bool> {
        if self.waves_takes(path)? {
            return Ok(true);
        }
        let wants = self.midi.inst.wants.take();
        let picked = wants.filter(|_| self.panel.browser.is_some());
        let several = Format::of(path).is_some() && path.is_file();
        let target = match (picked, self.inst().map(|s| (s.page, s.pad))) {
            (Some(Target::Pad(_)), _) if several => return Ok(false),
            (Some(_), _) if several => Target::Sound,
            (Some(t), _) => t,
            (None, Some((page, pad))) if !several && !path.is_dir() => {
                let over = match self.hover {
                    Some(Action::Cell(i)) if i < PADS => i,
                    Some(Action::Sampler(sampler::Part::Strip(i, _))) => i as usize,
                    _ => pad,
                };
                match (self.joins(page, over), page) {
                    (Some(to), _) => Target::Join(to),
                    (None, Page::Pads | Page::Mixer | Page::PadStretch) => Target::Pad(over),
                    (
                        None,
                        Page::Zones
                        | Page::Map
                        | Page::Wave
                        | Page::Setup
                        | Page::Slices
                        | Page::ZoneStretch,
                    ) => Target::Zones,
                    _ => return Ok(false),
                }
            }
            (None, Some((Page::Pads | Page::Mixer | Page::PadStretch, pad))) if !several => {
                Target::Pad(pad)
            }
            (None, Some(_)) if several && self.inst_kind() == Some(Kind::Sampler) => Target::Sound,
            // Anywhere else it makes a track of its own.
            _ if several => Target::Track,
            (
                None,
                Some((
                    Page::Zones
                    | Page::Map
                    | Page::Wave
                    | Page::Setup
                    | Page::Slices
                    | Page::ZoneStretch,
                    _,
                )),
            ) => Target::Zones,
            _ => return Ok(false),
        };
        let folder = path.is_dir() && !matches!(target, Target::Pad(_) | Target::Join(_));
        if !audio_file(path) && !folder && !several {
            return Ok(false);
        }
        let target = match (target, self.midi.inst.waiting.last()) {
            _ if path.is_dir() => Target::Folder,
            // Files that are dropped together go to one pad after the other.
            (Target::Pad(_), Some((_, Target::Pad(i)))) => Target::Pad((i + 1).min(PADS - 1)),
            (target, _) => target,
        };
        if !matches!(target, Target::Zones | Target::Pad(_) | Target::Join(_)) {
            ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        }
        self.midi.inst.waiting.push((path.to_owned(), target));
        if picked.is_some() {
            self.panel.browser = None;
            self.panel.focus = None;
            self.panel.tools.clear();
            self.tab = Tab::Tools(3);
        }
        self.midi.inst.open |= target != Target::Track;
        self.status = "Loading samples…".into();
        Ok(true)
    }
    pub(in crate::studio) fn inst_kind(&self) -> Option<Kind> {
        let patch = &self.lane()?.sequence.as_ref()?.patch;
        patch.as_ref().map(|p| p.kind)
    }
    /// Begin to read what waits: all samples for zones at once, and those for
    /// pads one by one.
    fn inst_start(&mut self) {
        let way = self.way();
        let e = &mut self.midi.inst;
        if e.job.is_some() || e.waiting.is_empty() {
            return;
        }
        let target = e.waiting[0].1;
        let count = match target {
            Target::Zones => e.waiting.iter().take_while(|w| w.1 == target).count(),
            Target::Join(first) => {
                let mine = |t: Target| matches!(t, Target::Join(j) if j.with(first));
                e.waiting.iter().take_while(|w| mine(w.1)).count()
            }
            _ => 1,
        };
        let files: Vec<PathBuf> = e.waiting.drain(..count).map(|w| w.0).collect();
        e.file = files.first().cloned();
        e.job = Some(Job {
            worker: std::thread::spawn(move || sampler::load(&files, target, 0)),
            target,
            track: self.now.track,
            way,
        });
    }
    pub(super) fn inst_tick(&mut self) -> Result<()> {
        self.inst_start();
        self.more_tick();
        let done = |j: &Job| j.worker.is_finished();
        if self.drag.is_some() || !self.midi.inst.job.as_ref().is_some_and(done) {
            return Ok(());
        }
        let Some(job) = self.midi.inst.job.take() else {
            return Ok(());
        };
        let done = job.worker.join();
        let done = done.map_err(|_| anyhow::anyhow!("Sample loader stopped"));
        let (loaded, failed) = match done.and_then(|d| d) {
            Ok(sampler::Done::Samples(loaded, failed)) => (loaded, failed),
            Ok(sampler::Done::Saved(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.status = format!("Saved   •   ~/Music/TrackCraft/Skia/Instruments/{name}");
                return Ok(());
            }
            Ok(sampler::Done::Shared(path, report)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.status = format!("Written   •   {name}");
                self.exchange_note(name.into_owned(), report, true);
                return Ok(());
            }
            Ok(sampler::Done::Pitches(offer)) => return self.pitches_heard(offer),
            Ok(sampler::Done::Zone(both, said)) => {
                return self.zone_heard((job.track, job.way), both.0, both.1, said)
            }
            Ok(sampler::Done::Sound(sound, programs)) => {
                let file = self.midi.inst.file.take();
                if job.target == Target::Sound {
                    self.now.track = job.track.min(self.now.session.tracks.len() - 1);
                    self.now.clip = 0;
                    self.walk_to(job.way);
                    ensure!(
                        self.inst_kind() == Some(Kind::Sampler),
                        "The instrument changed while samples were loading"
                    );
                }
                return self.sampler_take(*sound, programs, job.target, file);
            }
            Err(e) => {
                self.midi.inst.waiting.clear();
                return Err(e);
            }
        };
        let kind = |a: &Self| {
            let t = a.now.session.tracks.get(job.track)?;
            let l = t.lane.within(job.way.path())?;
            l.sequence.as_ref()?.patch.as_ref().map(|p| p.kind)
        };
        let wanted = match job.target {
            Target::Pad(_) => Kind::Drums,
            Target::Join(to) => to.kind(),
            _ => Kind::Sampler,
        };
        ensure!(
            kind(self) == Some(wanted),
            "The instrument changed while samples were loading"
        );
        self.now.track = job.track;
        self.now.clip = 0;
        self.walk_to(job.way);
        let count = loaded.len();
        self.midi.inst.last = None;
        match job.target {
            Target::Pad(pad) => {
                self.inst_edit("", |seq, bank| {
                    let p = seq.patch.as_deref_mut().context("Choose an instrument")?;
                    let heard = loaded.into_iter().next().context("No sample")?;
                    put_sample(p, bank, pad, heard);
                    Ok(())
                })?;
                self.midi.inst.pad = pad;
                self.status = format!("Sample on pad {}", pad + 1);
            }
            Target::Join(to) => self.variants_take(to, loaded)?,
            target => {
                let all = target == Target::Folder;
                let sure: Vec<_> = loaded.iter().filter_map(|h| h.pitch).collect();
                let heard = match (sure.as_slice(), count) {
                    ([p], 1) => {
                        let (root, _) = p.root();
                        let sure = p.certainty * 100.;
                        format!("   •   Pitch {}, {sure:.0}% sure", key_name(root))
                    }
                    ([], _) => String::new(),
                    (all, _) => format!("   •   Pitch found in {}", all.len()),
                };
                self.patch_edit("", |p, bank| add_zones(p, bank, loaded, all))?;
                let zones = self.inst().map_or(0, |s| s.patch.zones.len());
                self.midi.inst.zone = zones.saturating_sub(count);
                self.status = format!("{} added{heard}", plural(count, "sample"));
            }
        }
        if failed > 0 {
            self.status += &format!("   •   {} could not be read", plural(failed, "file"));
        }
        Ok(())
    }
    /// The selected clip as a new sampler track, whatever its length.
    pub(super) fn inst_from_clip(&mut self) -> Result<()> {
        if self.print_first(bounce::After::Gone, session::bounce::Tail::Silent, Self::inst_from_clip)? {
            return Ok(());
        }
        let s = &self.now.session;
        let track = s.spelled(&s.tracks[self.now.track]);
        let media = track.sample(self.now.clip)?;
        let name = track.lane.name.clone();
        let mut seq = Sequence::new(self.now.session.bpm_at(self.cursor), 1);
        let mut patch = factory(Kind::Sampler).swap_remove(0);
        patch.zones = vec![Zone::new(short(&name), 0, media.frames, 60)];
        seq.play_with(patch);
        let name = short_name(&format!("Sampler {name}"));
        let t = session::sequence::instrument_track(name, seq, 0, vec![media])?;
        self.add_track(t)?;
        self.midi.last = None;
        self.status = "Sampler added. C4 plays the clip at its original pitch".into();
        Ok(())
    }
}
fn short(name: &str) -> String {
    if name.is_empty() {
        return "Own".into();
    }
    name.chars().take(15).collect()
}
fn show_key(key: u8) -> String {
    key_name(key)
}
/// Where the knobs of a pad are among its settings.
const PAD_KNOBS: [usize; 6] = [3, 4, 5, 6, 14, 15];

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(a: &Studio) -> &Patch {
        let t = &a.now.session.tracks[a.now.track];
        t.lane.sequence.as_ref().unwrap().patch.as_ref().unwrap()
    }
    /// A track with two notes on one kind of instrument, with its pages open.
    fn studio(kind: Kind) -> Result<Studio> {
        let mut a = Studio::new(None)?;
        a.midi_tool(0, 1)?;
        a.midi_edit("Notes", |s| {
            s.toggle(0, 36, 240, 100)?;
            s.toggle(480, 60, 480, 80)?;
            Ok(())
        })?;
        while a.now.session.tracks[a.now.track]
            .sequence()?
            .patch
            .is_none_or(|p| p.kind != kind)
        {
            a.inst_next(1)?;
        }
        a.midi.roll.audition = false;
        a.open_instrument()?;
        Ok(a)
    }
    fn find(a: &Studio, label: &str) -> usize {
        let tools = a.midi_tools();
        let i = tools.iter().position(|t| t.label == label);
        i.unwrap_or_else(|| panic!("no {label}"))
    }
    fn open(a: &mut Studio, name: &str) {
        let kind = patch(a).kind;
        let all = Page::all(kind);
        a.midi.inst.page = all.iter().position(|p| p.name(kind) == name).unwrap();
    }
    fn finish(a: &mut Studio) -> Result<()> {
        while a.midi.inst.loading() {
            a.inst_tick()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
    fn samples(dir: &Path, names: &[&str]) -> Result<()> {
        for (i, name) in names.iter().enumerate() {
            let data: Vec<f32> = (0..4_800)
                .map(|n| ((n / (10 + i)) % 2) as f32 * 0.4)
                .collect();
            let media = bank::keep(&data)?;
            std::fs::copy(&media.path, dir.join(name))?;
        }
        Ok(())
    }

    #[test]
    fn every_page_fits_and_every_control_is_safe() -> Result<()> {
        for kind in Kind::ALL {
            let mut a = studio(kind)?;
            let mut seen = std::collections::HashSet::new();
            // What the synth of parts shows depends on the types it is built from.
            const TYPES: &[&str] = &[
                "osc.type",
                "filter.type",
                "filter_form.type",
                "amp_form.type",
            ];
            let builds = if kind == Kind::Parts { 10 } else { 1 };
            for (page, build) in
                (0..Page::all(kind).len()).flat_map(|p| (0..builds).map(move |b| (p, b)))
            {
                if kind == Kind::Parts {
                    a.midi_edit("Types", |s| {
                        let patch = s.patch.as_mut().unwrap();
                        for id in TYPES {
                            let most = kind.layout().param(kind.layout().find(id).unwrap()).max;
                            assert!(patch.set(id, (build as f32).min(most)));
                        }
                        // Behind the types, what stands in place of one.
                        assert!(patch.set("more.type", (build - 6).max(0) as f32));
                        Ok(())
                    })?;
                }
                a.midi.inst.page = page;
                let tools = a.midi_tools();
                let shown = a.inst().unwrap().page;
                assert_eq!(tools[0].value, shown.name(kind));
                let mut cards = vec![];
                for t in &tools {
                    if cards.last() != Some(&t.group) {
                        cards.push(t.group);
                    }
                    assert!(t.label.chars().count() <= 16, "{}", t.label);
                    assert!(t.value.chars().count() <= 15, "{}: {}", t.label, t.value);
                    let rows = tools.iter().filter(|o| o.group == t.group).count();
                    assert!(rows <= 6, "{kind:?} {}", t.group);
                }
                let mut unique = cards.clone();
                unique.sort_unstable();
                unique.dedup();
                assert!(cards.len() <= 5 && unique.len() == cards.len(), "{cards:?}");
                if let Page::Settings(_) = shown {
                    seen.extend(a.inst_params(a.inst().unwrap()));
                }
                for (i, t) in tools.iter().enumerate() {
                    // Files are tested against private folders.
                    let files = shown == Page::Presets && ["Save", "Load"].contains(&&*t.label);
                    let browse = [
                        "Load sample",
                        "Add sample",
                        "Add variant",
                        "Add folder",
                        "Load file",
                    ]
                    .contains(&&*t.label);
                    // This one has a test of its own.
                    let patch = t.label == "To a patch";
                    if files || patch || (browse && i > 0) || i == 1 {
                        continue;
                    }
                    for d in [1, -1, -1] {
                        a.midi.inst.page = page;
                        let _ = a.midi_tool(i, d);
                        let seq = a.now.session.tracks[a.now.track].sequence()?;
                        assert_eq!(seq.patch.unwrap().kind, kind, "{}", t.label);
                    }
                }
            }
            // Every setting has its place on one of the pages. Three of a drum
            // choose its sound together, in one place.
            if kind != Kind::Drums {
                let two = 2 * usize::from(kind == Kind::Drum);
                assert_eq!(seen.len() + two, kind.layout().len(), "{kind:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_synth_of_parts_becomes_a_patch_and_comes_back() -> Result<()> {
        let mut a = studio(Kind::Parts)?;
        a.midi_tool(find(&a, "Type"), 1)?;
        let i = find(&a, "To a patch");
        let steps = a.undo.len();
        a.midi_tool(i, 1)?;
        assert_eq!(a.undo.len(), steps + 1);
        let lane = &a.now.session.tracks[a.now.track].lane;
        assert!(lane.modular.active() && lane.modular.nodes.len() > 10);
        assert!(
            a.patch_ready() && a.status.contains("Ctrl+Z"),
            "{}",
            a.status
        );
        // Not twice, and not over a patch that is there.
        assert!(a.unfold_refusal().is_some() && a.unfold_instrument().is_err());
        a.action(Undo)?;
        assert!(a.now.session.tracks[a.now.track]
            .lane
            .modular
            .nodes
            .is_empty());
        assert!(a.unfold_refusal().is_none());
        a.inst_next(1)?;
        assert!(a.unfold_refusal().is_some());
        Ok(())
    }
    /// In a layer of a container it becomes a patch of that layer, by its key.
    #[test]
    fn a_synth_of_parts_in_a_layer_becomes_the_patch_of_that_layer() -> Result<()> {
        use crate::session::rig::{Kind as Rigs, Way};
        let mut a = studio(Kind::Parts)?;
        let track = a.now.track;
        let t = &mut a.now.session.tracks[track];
        for kind in [Rigs::Layers, Rigs::Selector] {
            t.enclose(kind)?;
        }
        let rig = t.lane.rig.as_ref().unwrap();
        let outer = rig.cells[0].id;
        let inner = rig.cells[0].lane.rig.as_ref().unwrap().cells[0].id;
        let way = Way::new(&[outer, inner]);
        let around = rig.clone();
        // On the track itself there is no synth to turn.
        a.walk_to(Way::default());
        assert!(a.unfold_refusal().is_some() && a.unfold_instrument().is_err());
        a.walk_to(way);
        a.open_instrument()?;
        a.refresh_tools(740.);
        assert_eq!(a.inst().unwrap().patch.kind, Kind::Parts);
        assert!(a.unfold_refusal().is_none());
        let steps = a.undo.len();
        let chord = keymap::Chord::parse("Ctrl+Shift+2").unwrap();
        a.modifiers(true, true, false);
        a.key(chord, false)?;
        a.modifiers(false, false, false);
        assert_eq!(a.undo.len(), steps + 1, "{}", a.status);
        assert!(a.patch_ready() && a.way() == way, "{}", a.status);
        let lane = &a.now.session.tracks[track].lane;
        assert!(lane.modular.nodes.is_empty());
        assert!(lane.within(way.path()).unwrap().modular.active());
        // Nothing else is another one.
        let mut now = lane.rig.clone().unwrap();
        let own = &mut now.cells[0].lane.rig.as_mut().unwrap().cells[0].lane;
        own.modular = Default::default();
        assert!(now == around);
        assert!(a.unfold_refusal().is_some());
        a.action(Undo)?;
        assert!(a.now.session.tracks[track].lane.rig.as_ref() == Some(&around));
        Ok(())
    }
    /// Notes that go to hardware start no voices here, and the page says so
    /// instead of a number.
    #[test]
    fn a_stack_counts_nothing_while_hardware_plays() -> Result<()> {
        use crate::{
            audio::sound::{Kind as Dev, Module},
            session::rig::{Kind as Rigs, Way},
        };
        for nested in [false, true] {
            let mut a = studio(Kind::Parts)?;
            let track = a.now.track;
            if nested {
                let id = a.now.session.tracks[track].enclose(Rigs::Layers)?;
                a.walk_to(Way::new(&[id]));
                a.open_instrument()?;
            }
            let way = a.way();
            assert_eq!(way.path().is_empty(), !nested);
            let shown = |a: &mut Studio| {
                let found = (0..Page::all(Kind::Parts).len()).find(|page| {
                    a.midi.inst.page = *page;
                    let tools = a.midi_tools();
                    tools.iter().any(|t| t.label == "Stacked voices")
                });
                assert!(found.is_some());
                let i = find(a, "Stacked voices");
                let tools = a.midi_tools();
                (i, tools[i].value.clone(), tools[i + 1].value.clone())
            };
            let (i, ..) = shown(&mut a);
            a.midi_tool(i, 1)?;
            assert_eq!(shown(&mut a).1, "2");
            let most = shown(&mut a).2;
            assert!(most.ends_with("x 2"), "{most}");
            let lane = |a: &mut Studio, f: &dyn Fn(&mut session::Lane)| {
                f(a.now.session.tracks[track]
                    .lane
                    .within_mut(way.path())
                    .unwrap());
            };
            let mut m = Module::new(Dev::HardwareSynth);
            m.port = Some("synth".into());
            lane(&mut a, &|l| {
                l.sound.enabled = true;
                l.sound.insert(None, m.clone()).unwrap();
            });
            // The setting stays with the instrument of the page.
            assert_eq!(shown(&mut a), (i, "2".into(), "Hardware".into()));
            a.midi_tool(i + 1, 1)?;
            assert!(a.status.contains("Hardware plays"), "{}", a.status);
            // Switched off, the voices here play again.
            lane(&mut a, &|l| {
                let all = l.sound.modules.iter_mut();
                all.filter(|m| m.kind == Dev::HardwareSynth)
                    .for_each(|m| m.on = false);
            });
            assert_eq!(shown(&mut a).2, most);
            // The same for a track whose notes go to a port.
            let l = &mut a.now.session.tracks[track].lane;
            l.midi.output = Some(Default::default());
            assert_eq!(shown(&mut a).2, "Hardware");
        }
        Ok(())
    }
    #[test]
    fn every_instrument_has_a_stack_and_tells_how_many_voices_are_left() -> Result<()> {
        for kind in Kind::ALL {
            let mut a = studio(kind)?;
            // Turned from its page, wherever that is.
            let i = (0..Page::all(kind).len()).find_map(|page| {
                a.midi.inst.page = page;
                let tools = a.midi_tools();
                tools.iter().position(|t| t.label == "Stacked voices")
            });
            let i = i.with_context(|| format!("no stack in {kind:?}"))?;
            let most = |a: &Studio| a.midi_tools()[i + 1].value.clone();
            let before = most(&a);
            assert!(before.ends_with(" x 1"), "{before}");
            let steps = a.undo.len();
            for _ in 0..3 {
                a.midi_tool(i, 1)?;
            }
            assert_eq!(a.undo.len(), steps + 1, "one step for one turn");
            assert_eq!(patch(&a).get("stack.voices"), Some(4.));
            assert_eq!(a.midi_tools()[i].value, "4");
            let (notes, each) = room(patch(&a));
            assert_eq!(most(&a), format!("{notes} notes x {each}"));
            assert!(notes * each <= MAX_VOICES, "{kind:?}");
            // The count itself is no setting, and says so.
            assert_eq!(a.midi_tools()[i + 1].label, "Most voices");
            a.midi_tool(i + 1, 1)?;
            assert!(a.status.contains("with 4 voices each"), "{}", a.status);
            assert_eq!(a.undo.len(), steps + 1);
            // What comes behind the two keeps its own setting.
            let id = |a: &Studio, i| {
                let at = a.inst_setting(a.inst().unwrap(), i);
                at.map(|k| kind.layout().id(k))
            };
            assert_eq!(id(&a, i).as_deref(), Some("stack.voices"));
            assert_eq!(id(&a, i + 1), None);
            for (k, t) in a.midi_tools().iter().enumerate().skip(i + 2) {
                let at = kind.layout().find(&id(&a, k).unwrap()).unwrap();
                assert_eq!(kind.layout().param(at).name, t.label, "{kind:?}");
            }
            if kind == Kind::Parts {
                assert_eq!(a.unfold_refusal(), Some(STACKED));
                assert!(a.unfold_instrument().is_err());
            }
            a.action(Undo)?;
            assert_eq!(patch(&a).get("stack.voices"), Some(1.));
        }
        Ok(())
    }
    #[test]
    fn f4_steps_through_every_instrument_and_keeps_the_notes() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Action::Tab(Tab::Tools(3)))?;
        let notes = a.now.session.tracks[0].sequence()?.notes;
        let mut names = vec![];
        for _ in 0..2 + Kind::ALL.len() {
            a.midi_tool(8, 1)?;
            let tools = a.midi_tools();
            assert_eq!(tools.len(), 20);
            names.push(tools[8].value.clone());
            assert_eq!(a.now.session.tracks[0].sequence()?.notes, notes);
        }
        assert_eq!(names[0], "Drums");
        assert_eq!(names.last().unwrap(), "Synth");
        assert!(names.contains(&"FM synth".into()) && names.contains(&"Drum machine".into()));
        // Pages open for the collection only, and F4 closes them.
        assert!(a.open_instrument().is_err());
        a.midi_tool(8, -1)?;
        a.midi_tool(8, -1)?;
        assert_eq!(patch(&a).kind, Kind::Sampler);
        a.midi_tool(8, -1)?;
        let first = patch(&a).name.clone();
        a.midi_tool(10, 1)?;
        assert_ne!(patch(&a).name, first);
        a.midi_tool(9, 1)?;
        assert!(a.inst().is_some());
        a.action(Action::Tab(Tab::Tools(3)))?;
        assert!(a.inst().is_none());
        // Undo walks all the way back.
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        assert!(a.now.session.tracks[0].lane.sequence.is_none());
        Ok(())
    }

    #[test]
    fn turning_one_knob_is_one_undo_step() -> Result<()> {
        let mut a = studio(Kind::Polysynth)?;
        open(&mut a, "Filter");
        let steps = a.undo.len();
        let i = find(&a, "Cutoff");
        let first = patch(&a).get("filter.cutoff").unwrap();
        for _ in 0..5 {
            a.midi_tool(i, -1)?;
        }
        assert_eq!(a.undo.len(), steps + 1);
        let low = patch(&a).get("filter.cutoff").unwrap();
        assert!(low < first / 2. && a.status.contains("Cutoff"));
        // Ctrl makes a small step. Another knob starts another undo step.
        a.modifiers(false, true, false);
        a.midi_tool(i, 1)?;
        let fine = patch(&a).get("filter.cutoff").unwrap();
        assert!((fine / low - 1.0595).abs() < 0.01);
        a.modifiers(false, false, false);
        a.midi_tool(find(&a, "Resonance"), 1)?;
        assert_eq!(a.undo.len(), steps + 2);
        a.action(Undo)?;
        a.action(Undo)?;
        assert_eq!(patch(&a).get("filter.cutoff"), Some(first));
        Ok(())
    }

    #[test]
    fn sounds_are_kept_in_numbered_slots_with_their_samples() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (files, slots) = (dir.path().join("in"), dir.path().join("slots"));
        std::fs::create_dir(&files)?;
        samples(&files, &["Bell C3.wav", "Bell C4.wav"])?;
        let mut a = studio(Kind::Fm)?;
        open(&mut a, "Presets");
        let count = factory(Kind::Fm).len();
        let (slot, save, load, next) = (4 + count, 5 + count, 6 + count, 7 + count);
        a.midi_tool(6, 1)?;
        let sound = patch(&a).clone();
        assert_eq!(sound.name, factory(Kind::Fm)[2].name);
        a.inst_presets(save, 1, &slots)?;
        assert!(
            a.inst_presets(save, 1, &slots).is_err(),
            "slots are not replaced"
        );
        a.midi_tool(2, 1)?;
        assert_ne!(patch(&a), &sound);
        a.inst_presets(load, 1, &slots)?;
        assert_eq!(patch(&a), &sound);
        a.inst_presets(next, 1, &slots)?;
        assert_eq!(a.midi.inst.slot, 1);
        assert!(a.inst_presets(load, 1, &slots).is_err());

        // A sampler takes its samples along, onto any other instrument.
        let mut b = studio(Kind::Sampler)?;
        assert!(b.inst_takes(&files.join("Bell C4.wav"))?);
        finish(&mut b)?;
        b.midi.inst.job = None;
        assert_eq!(patch(&b).zones[0].root, 60);
        assert!(b.inst_takes(&files)?);
        finish(&mut b)?;
        let zones = patch(&b).zones.clone();
        assert_eq!((zones.len(), zones[0].root, zones[0].high), (2, 48, 54));
        open(&mut b, "Presets");
        b.midi.inst.slot = 1;
        let save = 5 + factory(Kind::Sampler).len();
        b.inst_presets(save, 1, &slots)?;
        a.inst_presets(load, 1, &slots)?;
        assert_eq!(patch(&a).zones, zones);
        assert_eq!(a.now.session.tracks[a.now.track].bank.len(), 2);
        a.midi.inst.slot = 0;
        std::fs::write(
            slot_paths(&slots, 2)[0].clone(),
            "{\"kind\":\"Fm\",\"values\":{\"x\":1}}",
        )?;
        assert!(recall(&slots, 2).is_err());
        assert_eq!(slot, save - 1 + count - factory(Kind::Sampler).len());
        Ok(())
    }

    #[test]
    fn samples_land_on_the_pad_under_the_pointer_or_the_chosen_one() -> Result<()> {
        let dir = tempfile::tempdir()?;
        samples(dir.path(), &["Clang.wav", "Thud.wav"])?;
        let mut a = studio(Kind::Drums)?;
        a.midi_tool(find(&a, "Pad"), 1)?;
        a.midi_tool(find(&a, "Pad"), 1)?;
        a.drop_file(&dir.path().join("Clang.wav"))?;
        finish(&mut a)?;
        assert_eq!(patch(&a).pad_name(2).unwrap(), "Clang");
        assert_eq!(a.midi_tools()[find(&a, "Sound")].value, "Sample");
        a.hover = Some(Action::Cell(7));
        a.drop_file(&dir.path().join("Thud.wav"))?;
        finish(&mut a)?;
        assert_eq!(patch(&a).pad_name(7).unwrap(), "Thud");
        let bank = |a: &Studio| a.now.session.tracks[a.now.track].bank.len();
        assert_eq!((a.midi.inst.pad, bank(&a)), (7, 2));
        // With keys: open the browser, choose the file, and come back.
        a.hover = None;
        a.midi_tool(find(&a, "Pad"), 1)?;
        a.midi.inst.wants = Some(Target::Pad(8));
        let wants = a.midi.inst.wants;
        a.browse(dir.path().to_owned())?;
        a.midi.inst.wants = wants;
        a.refresh_tools(800.);
        a.action(Tool(4))?;
        finish(&mut a)?;
        assert_eq!(patch(&a).pad_name(8).unwrap(), "Clang");
        assert!(a.inst().is_some() && a.panel.browser.is_none());
        // The next one is looked for where this one was.
        assert_eq!(a.files_start()?, dir.path());
        // Clearing the pads drops their samples. Undo brings them back.
        for pad in [2, 7, 8] {
            a.inst_cell(pad)?;
            a.midi_tool(find(&a, "Clear pad"), 1)?;
        }
        assert_eq!((bank(&a), patch(&a).pad_name(7)), (0, None));
        a.action(Undo)?;
        assert_eq!(bank(&a), 1);
        // Other files, and other pages, go on to the arrangement.
        let tracks = a.now.session.tracks.len();
        a.action(Action::Tab(Tab::Tools(0)))?;
        a.drop_file(&dir.path().join("Thud.wav"))?;
        assert_eq!(a.now.session.tracks.len(), tracks + 1);
        Ok(())
    }

    #[test]
    fn zones_are_edited_within_their_sample() -> Result<()> {
        let dir = tempfile::tempdir()?;
        samples(dir.path(), &["a.wav", "b.wav", "c.wav"])?;
        let mut a = studio(Kind::Sampler)?;
        assert!(a.midi_tool(find(&a, "Root key"), 1).is_err());
        a.drop_file(&dir.path().join("a.wav"))?;
        finish(&mut a)?;
        a.drop_file(&dir.path().join("b.wav"))?;
        finish(&mut a)?;
        assert_eq!(a.midi.inst.zone, 1);
        let turn = |a: &mut Studio, label: &str, times: i32| -> Result<()> {
            for _ in 0..times.abs() {
                a.midi_tool(find(a, label), times.signum())?;
            }
            Ok(())
        };
        turn(&mut a, "Loop", 1)?;
        turn(&mut a, "Crossfade", 200)?;
        turn(&mut a, "Loop start", -60)?;
        turn(&mut a, "Loop end", -10)?;
        turn(&mut a, "Start", 5)?;
        turn(&mut a, "End", -80)?;
        turn(&mut a, "Highest key", 4)?;
        turn(&mut a, "Softest", 3)?;
        turn(&mut a, "Takes turns", 2)?;
        turn(&mut a, "Gain", -6)?;
        turn(&mut a, "Pan", 30)?;
        let z = patch(&a).zones[1].clone();
        assert!(z.valid() && z.repeat.is_some());
        assert_eq!((z.soft, z.turn, z.gain, z.pan), (25, 2, -6., 1.));
        let (start, end) = z.repeat.unwrap();
        assert!(z.start <= start && end <= z.end && z.end <= 2_400);
        a.midi_tool(find(&a, "Remove zone"), 1)?;
        assert_eq!(patch(&a).zones.len(), 1);
        assert_eq!(a.now.session.tracks[a.now.track].bank.len(), 1);
        // The whole folder replaces what was there.
        a.drop_file(dir.path())?;
        finish(&mut a)?;
        assert_eq!(patch(&a).zones.len(), 3);
        let path = dir.path().join("zones.tcs");
        a.now.session.save(&path, false)?;
        let b = Studio::new(Some(&path))?;
        let track = b.now.session.tracks.last().unwrap();
        assert_eq!(track.sequence()?.patch.unwrap().zones, patch(&a).zones);
        Ok(())
    }

    #[test]
    fn a_long_clip_becomes_a_sampler_without_being_cut() -> Result<()> {
        let mut a = Studio::new(None)?;
        let long = session::create("Long".into(), |w| {
            (0..RATE * 45 * 2).try_for_each(|i| Ok(w.write_sample((i % 97) as f32 / 200.)?))
        })?;
        a.add_track(long)?;
        a.midi_tool(8, 1)?;
        let p = patch(&a);
        assert_eq!((p.kind, p.zones[0].end), (Kind::Sampler, RATE as u64 * 45));
        Ok(())
    }

    #[test]
    fn note_detail_reaches_timbre_and_pressure() -> Result<()> {
        let mut a = studio(Kind::Polysynth)?;
        a.action(Action::Tab(Tab::Tools(3)))?;
        a.midi_tool(0, -1)?;
        assert_eq!(a.midi_tools().len(), 16);
        a.midi_tool(12, 1)?;
        a.midi_tool(13, 1)?;
        let x = a.now.session.tracks[a.now.track].sequence()?.notes[0].expression;
        assert_eq!((x.timbre, x.touch), (10, 10));
        a.midi_tool(14, 1)?;
        assert!(a.inst().is_some());
        Ok(())
    }

    #[test]
    fn every_moving_control_shows_the_curve_of_its_setting() -> Result<()> {
        use crate::{
            audio::automation::{self as auto, Owner},
            bridge::Hit,
        };
        for kind in Kind::ALL {
            let mut a = studio(kind)?;
            if kind == Kind::Sampler {
                let tone: Vec<f32> = (0..9_600).map(|i| (i as f32 * 0.05).sin()).collect();
                let media = bank::keep(&tone)?;
                a.patch_edit("", |p, bank| {
                    p.zones = vec![Zone::new("Tone".into(), 0, 4_800, 60)];
                    *bank = vec![media];
                    Ok(())
                })?;
            }
            let track = Owner::Track(a.now.track);
            let mut found = 0;
            for page in 0..Page::all(kind).len() {
                a.midi.inst.page = page;
                a.refresh_tools(900.);
                let count = a.panel.tools.len();
                for i in 0..count {
                    let t = &a.panel.tools[i];
                    let Some((owner, p)) = a.parameter(Tool(i)) else {
                        continue;
                    };
                    found += 1;
                    assert!(owner == track && p.played(), "{kind:?} {}", t.label);
                    // It is the setting that the control shows.
                    let s = &a.now.session;
                    let info = auto::info(s, owner, &p).context("no setting")?;
                    let now = auto::read(s, owner, &p).context("no value")?;
                    let own = matches!(p, auto::Param::Patch { .. });
                    let same = info.scale.show(now) == t.value || info.name == t.label;
                    assert!(
                        same || !own,
                        "{kind:?} {}: {} {}",
                        t.label,
                        t.value,
                        info.name
                    );
                }
                // The first one that moves: Ctrl steps, Alt opens its curve.
                let first = (4..count).find(|i| a.parameter(Tool(*i)).is_some());
                let Some(i) = first else { continue };
                a.hits = vec![Hit {
                    action: Tool(i),
                    x: 0.,
                    y: 0.,
                    w: 10.,
                    h: 10.,
                }];
                a.modifiers(false, true, false);
                a.press(5., 5.)?;
                a.release()?;
                assert_eq!(a.tab, Tab::Tools(3), "Ctrl makes small steps");
                a.modifiers(false, false, true);
                a.press(5., 5.)?;
                a.release()?;
                a.modifiers(false, false, false);
                assert_eq!(a.tab, Tab::Tools(10));
                a.open_instrument()?;
            }
            assert!(found >= 10, "{kind:?}: {found}");
        }
        Ok(())
    }
}
