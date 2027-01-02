// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel at the left: properties of whatever is selected, as rows that can
//! be stepped, dragged and typed into. With several clips, notes or tracks
//! selected, a row says whether they agree, and an edit reaches all of them.
//! Stepping keeps the differences between them, typing makes them equal.
use super::{arrange::On, clips::patterns::Aim, comment::brief, launch::Knob, Change as Operate, *};
#[path = "inspector/spread.rs"]
pub mod spread;
use crate::audio::{
    automation::Owner,
    automation::Param,
    modulation::{self, Modulator, Modulators},
    routing::{Master, Output, Side},
};
use nest::tree::Item;
use session::rig::Way as Path;
use session::{
    folders::{Row as Line, MAX_HUE},
    launcher::{Quantum, MAX_COLOR},
    layers::{kind_name, Holder},
    level::MAX_GAIN,
    notefx::Occurrence,
    stemtypes::Type,
    Clip as Region, Note,
};

/// Sections that say what a comment in them is about.
pub const SLOT: &str = "Launcher slot";
pub const SCENE: &str = "Scene";
pub const MARKER: &str = "Marker";
pub const MASTER: &str = "Master";
pub const PROJECT: &str = "Project";
const REMOTES: &str = control::remote::SECTION;
const EARS: &str = "Listening";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    // Track, folder and bus
    Name,
    Color,
    Input,
    /// What a track records from, its MIDI channel, and when that is heard.
    Source,
    Channel,
    Heard,
    /// Which kinds of clips a recording makes there.
    Kind,
    Output,
    Monitor,
    Arm,
    Group,
    Volume,
    Pan,
    Mute,
    Solo,
    Height,
    Bus,
    Cue,
    Side,
    /// What part of the music it is.
    Stem,
    /// Whether the track, clip or slot is active, by its section.
    Active,
    ClipActive,
    SlotActive,
    /// Whether a clip of audio goes through the devices of its track.
    Through,
    /// The comment of whatever the section is about.
    Comment,
    /// The colour of a slot, a scene or a marker.
    Hue,
    /// What follows a slot or a scene.
    Follow(Knob),
    /// Controls of the master, as in `Master::PARAMS`, and the curve.
    Desk(usize),
    Law,
    // Clip
    ClipName,
    ClipColor,
    /// What it plays, and clips that are equal to it.
    Pattern,
    Equal,
    Start,
    Length,
    Offset,
    Gain,
    FadeIn,
    FadeOut,
    Stretch,
    Silent,
    LoopOn,
    LaunchAt,
    LaunchMode,
    /// The kind of a curve of the clip, or of the clip in the slot.
    ClipCurve(usize),
    SlotCurve(usize),
    // Notes
    Pitch,
    Velocity,
    At,
    For,
    Chance,
    Repeats,
    When,
    NoteMute,
    /// The MIDI channel that notes carry.
    Sent,
    /// Of the chosen points of a curve, wherever that is.
    Range,
    Dice,
    /// Operators of the chosen events: a value, or the condition. The passes
    /// that they play in are one row.
    Event(Option<super::events::Act>),
    EventTurn,
    /// A setting of the mode that the chosen events are stretched in.
    Shape(super::stretch::Setting),
    // Devices
    Instrument,
    Preset,
    Device,
    Power,
    Amount,
    /// All sound devices together, one of them by its lasting address, and the
    /// modular patch.
    Sound,
    Module(u16),
    /// A device of an instrument container, or a note effect of a chain that
    /// has some inside of others.
    Nested(Path, Item),
    Patch,
    Plugin,
    /// A modulator of the track, or of the folder's bus.
    Modulator(u16),
    /// Its pages of remote controls, and one of them.
    Remotes,
    Remote(usize),
    /// Something on the channel that listens to a source, and something
    /// anywhere that listens to the channel, by their places.
    Ear(usize),
    Listener(usize),
    /// How one value of several notes, events or clips is spread, whether that
    /// is shown, and the seed that its chaos goes by.
    Spread(spread::Of, spread::Value),
    Histograms,
    Seed,
    /// A note effect, by position, and one parameter of a plug-in.
    Player(usize),
    Knob(u64, u32),
}
/// Parts of the panel that can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A row in view, by its place in the list.
    Row(usize),
    /// The coloured square of a row, which opens the window for colours.
    Mix(usize),
    /// One of the controls below a histogram.
    Dial(usize, spread::Dial),
    /// The panel where no row is.
    Panel,
    /// Hides the panel, or brings it back.
    Fold,
    /// The edge that sets its width.
    Edge,
}
pub struct Row {
    pub field: Field,
    pub section: &'static str,
    pub label: std::borrow::Cow<'static, str>,
    pub value: String,
    /// The selected ones do not agree.
    pub mixed: bool,
    /// Typing works here.
    pub typed: bool,
    /// Switched on, for rows that are switches.
    pub on: bool,
    /// Colour to show beside the value.
    pub color: Option<Tint>,
}
impl Row {
    /// It is on or off, and not a value that can be off.
    pub fn switch(&self) -> bool {
        use Field::*;
        let value = matches!(
            self.field,
            Volume | Pan | Gain | FadeIn | FadeOut | Stretch | Amount | Desk(_) | Knob(..)
        );
        !value && matches!(self.value.as_str(), "On" | "Off")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// Colour of a track or folder, and the place it falls back to.
    Track(u32, usize),
    Folder(u32),
    Clip(u32, u32, usize),
    Scene(u32),
    Marker(u32),
}
#[derive(Default)]
pub struct Inspector {
    pub rows: Vec<Row>,
    /// Row with the focus while the panel has the keys.
    pub at: usize,
    pub focus: bool,
    pub top: usize,
    pub spread: spread::Spreads,
    grab: Option<Grab>,
}
struct Grab {
    field: Field,
    from: (f32, f32),
    base: Revision,
    /// Steps taken so far.
    steps: i32,
    /// Width of the panel when its edge was taken.
    edge: Option<f32>,
}
/// What an edit does to a value.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Change {
    Step(i32, bool),
    Set(String),
    /// Add a typed amount to what each of them has.
    Add(String),
}
const NO_AMOUNT: &str = "This has no amount that could be added to";

impl Field {
    /// Whether an amount can be added to it.
    pub fn adds(self) -> bool {
        matches!(
            self,
            Self::Volume
                | Self::Pan
                | Self::Height
                | Self::Start
                | Self::Length
                | Self::Offset
                | Self::Gain
                | Self::FadeIn
                | Self::FadeOut
                | Self::Pitch
                | Self::Velocity
                | Self::At
                | Self::For
                | Self::Chance
                | Self::Repeats
                | Self::Range
        ) || match self {
            Self::Event(a) => a.is_some_and(|a| a != super::events::Act::Rate),
            Self::Shape(s) => s.typed(),
            _ => false,
        }
    }
}
/// A typed length of time as quarter notes or as frames.
enum Span {
    Beats(f64),
    Frames(f64),
}
/// `usual` is the unit of a number without one, `bar` the quarters of a bar.
fn span(text: &str, usual: &str, bar: f64) -> Result<Span> {
    let (n, unit) = number(text)?;
    let unit = if unit.is_empty() { usual } else { &unit };
    Ok(match unit {
        "s" | "sec" | "seconds" => Span::Frames(n * RATE as f64),
        "ms" => Span::Frames(n * RATE as f64 / 1000.),
        "bar" | "bars" => Span::Beats(n * bar),
        "b" | "beat" | "beats" => Span::Beats(n),
        "tick" | "ticks" => Span::Beats(n / session::PPQ as f64),
        _ => anyhow::bail!("Type an amount such as 2 beats, 1 bar or 20 ms"),
    })
}

/// A row for each modulator: its kind, whether it is on, and how much it moves.
/// Curves of the selected clip, each with its kind.
pub const CURVES: &str = "Curves of the clip";
/// The setting that a curve is for, without its kind.
fn curve_name(s: &Session, track: usize, c: &audio::automation::Curve) -> String {
    let info = audio::automation::info(s, Owner::Track(track), c.param.base());
    info.map_or(c.label.clone(), |i| i.name)
}
fn modulators(all: &Modulators) -> Vec<(Field, &'static str, String)> {
    let one = |m: &Modulator| {
        let routes = arrange::count(m.routes.len(), "route");
        let mut text = format!("{}, {routes}", on_off(m.on));
        if !m.name.is_empty() {
            text = format!("{}, {}", on_off(m.on), m.name);
        }
        (Field::Modulator(m.id), m.kind.name(), text)
    };
    all.list.iter().map(one).collect()
}
/// Whether all values are the same, and the first of them in words.
pub(super) fn agree<T: PartialEq>(
    mut all: impl Iterator<Item = T>,
    show: impl Fn(&T) -> String,
) -> (String, bool) {
    let Some(first) = all.next() else {
        return (String::new(), false);
    };
    let mixed = all.any(|x| x != first);
    (show(&first), mixed)
}
fn decibels(x: f64) -> String {
    match x < 0.0005 {
        true => "-inf dB".into(),
        false => format!("{:.1} dB", (200. * x.log10()).round() / 10. + 0.),
    }
}
fn pan_name(p: f64) -> String {
    match (p * 100.).round() as i32 {
        0 => "Centre".into(),
        n if n < 0 => format!("{} L", -n),
        n => format!("{n} R"),
    }
}
fn on_off(on: bool) -> String {
    if on { "On" } else { "Off" }.into()
}
/// The same for a device that may be deactivated.
fn resting(off: bool, text: String) -> String {
    if off {
        "Deactivated".into()
    } else {
        text
    }
}
/// A typed number, with whatever unit was typed after it.
pub(super) fn number(text: &str) -> Result<(f64, String)> {
    let text = text.trim().replace(',', ".").replace('−', "-");
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c)))
        .unwrap_or(text.len());
    let n: f64 = text[..end]
        .parse()
        .map_err(|_| anyhow::anyhow!("Type a number"))?;
    ensure!(n.is_finite(), "Type a number");
    Ok((n, text[end..].trim().to_lowercase()))
}
/// Decibels as linear gain, up to `most`. "-inf" and "off" are silence.
fn gain(text: &str, most: f64) -> Result<f64> {
    let low = text.trim().to_lowercase();
    if ["-inf", "off", "-inf db"].contains(&low.as_str()) {
        return Ok(0.);
    }
    let (n, unit) = number(text)?;
    let g = match unit.as_str() {
        "%" => n / 100.,
        "" | "db" => 10f64.xpowf(n / 20.),
        _ => anyhow::bail!("Type a level such as -6 dB"),
    };
    Ok(g.clamp(0., most))
}
fn pan(text: &str) -> Result<f64> {
    let low = text.trim().to_lowercase();
    if low.starts_with('c') {
        return Ok(0.);
    }
    let (n, side) = number(&low)?;
    let n = match side.as_str() {
        "l" | "left" => -n.abs(),
        "r" | "right" | "" | "%" => n,
        _ => anyhow::bail!("Type a place such as 30 L"),
    };
    Ok((n / 100.).clamp(-1., 1.))
}
/// "30 A", "30 B" or "C", from -1 to 1.
fn fade_place(text: &str) -> Result<f64> {
    let low = text.trim().to_lowercase();
    if low.starts_with('c') {
        return Ok(0.);
    }
    if let "a" | "b" = &low[..] {
        return Ok(if low == "a" { -1. } else { 1. });
    }
    let (n, side) = number(&low)?;
    let n = match side.trim_start_matches('%').trim() {
        "a" => -n.abs(),
        "b" | "" => n,
        _ => anyhow::bail!("Type a place such as 30 A"),
    };
    Ok((n / 100.).clamp(-1., 1.))
}
fn color_name(c: u32) -> String {
    session::colors::short(c)
}
/// "off" and "on", or anything that begins like them.
fn switch(text: &str) -> Result<bool> {
    match text.trim().to_lowercase().as_str() {
        "on" | "yes" | "1" => Ok(true),
        "off" | "no" | "0" => Ok(false),
        _ => anyhow::bail!("Type on or off"),
    }
}
const KEYS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
fn key_name(k: u8) -> String {
    format!("{}{}", KEYS[k as usize % 12], k as i32 / 12 - 1)
}
/// "C#4" or a MIDI key number.
pub(super) fn key(text: &str) -> Result<u8> {
    let text = text.trim();
    if let Ok(n) = text.parse::<u8>() {
        ensure!(n < 128, "Keys go from 0 to 127");
        return Ok(n);
    }
    let up = text.to_uppercase();
    let split = up.find(|c: char| c == '-' || c.is_ascii_digit());
    let (name, octave) = up.split_at(split.context("Type a key such as C4")?);
    let at = KEYS.iter().position(|k| *k == name);
    let at = at.context("Type a key such as C4")? as i32;
    let n = (octave.parse::<i32>().context("Type a key such as C4")? + 1) * 12 + at;
    ensure!((0..128).contains(&n), "Keys go from C-1 to G9");
    Ok(n as u8)
}

impl Session {
    /// Bar, beat and sixteenth of a frame.
    pub(super) fn position(&self, frame: u64) -> String {
        let (bar, beat, part) = self.section(frame).spell(frame);
        format!("{bar}.{beat}.{part}")
    }
    /// The frame of "5", "5.2" or "5.2.3", or of seconds such as "12.5 s".
    fn frame_of(&self, text: &str) -> Result<u64> {
        let text = text.trim();
        let low = text.to_lowercase();
        if let Some(n) = low.strip_suffix('s') {
            let (n, _) = number(n)?;
            return Ok((n.max(0.) * RATE as f64).round() as u64);
        }
        let parts: Vec<u64> = text
            .split(['.', ':', ' '])
            .filter(|p| !p.is_empty())
            .map(|p| {
                p.parse()
                    .map_err(|_| anyhow::anyhow!("Type a place such as 5.1.1"))
            })
            .collect::<Result<_>>()?;
        ensure!(
            (1..=3).contains(&parts.len()) && parts.iter().all(|p| *p > 0),
            "Type a place such as 5.1.1"
        );
        let bar = parts[0];
        let map = self.sections();
        let start = tempo::bar(&map, bar);
        let unit = tempo::at(&map, start).unit();
        let six = parts.get(1).map_or(0, |b| b - 1) * 4 + parts.get(2).map_or(0, |p| p - 1);
        let from = tempo::snapped(&map, start as i64);
        let frame = tempo::frame(&map, from + six as f64 * unit / 4.);
        ensure!(frame <= MAX_FRAMES, "Timeline limit reached");
        Ok(frame)
    }
}

/// A name that begins further to the right the more devices are around it.
fn inset(name: &str, depth: usize) -> String {
    "  ".repeat(depth.min(8)) + name
}
impl Inspector {
    /// A value is held.
    pub(super) fn turns(&self) -> bool {
        let g = self.grab.as_ref();
        g.is_some_and(|g| g.edge.is_none() && Studio::drags(g.field))
    }
}
/// The colour that comes after this one, out of so many, each with its row.

impl Studio {
    /// Which rows there are now, and what they say.
    pub(super) fn inspect_refresh(&mut self) {
        self.spread_refresh();
        let mut rows = vec![];
        let s = &self.now.session;
        let mut row = |section, field, label: &str, (value, mixed): (String, bool), typed| {
            rows.push(Row {
                field,
                section,
                label: label.to_string().into(),
                value,
                mixed,
                typed,
                on: false,
                color: None,
            })
        };
        let mut spreads = self.spread_rows().into_iter().peekable();
        // Notes come first while they are being edited.
        let notes = self.picked_notes();
        if !notes.is_empty() {
            const N: &str = "Notes";
            let all = || notes.iter().map(|i| self.midi.roll.notes()[*i]);
            let ticks = |t: &u32| self.midi.roll.meters.place(*t);
            row(
                N,
                Field::Pitch,
                "Pitch",
                agree(all().map(|n| n.key), |k| key_name(*k)),
                true,
            );
            row(
                N,
                Field::Velocity,
                "Velocity",
                agree(all().map(|n| n.velocity), u8::to_string),
                true,
            );
            row(
                N,
                Field::At,
                "Start",
                agree(all().map(|n| n.tick), ticks),
                true,
            );
            let long = |t: &u32| format!("{} ticks", t);
            row(
                N,
                Field::For,
                "Length",
                agree(all().map(|n| n.len), long),
                true,
            );
            row(
                N,
                Field::Chance,
                "Chance",
                agree(all().map(|n| n.ops.chance), |c| format!("{c}%")),
                true,
            );
            row(
                N,
                Field::Repeats,
                "Repeats",
                agree(all().map(|n| n.ops.repeats), u8::to_string),
                true,
            );
            row(
                N,
                Field::When,
                "Plays",
                agree(all().map(|n| n.ops.occurrence), |o| o.name().into()),
                false,
            );
            row(
                N,
                Field::NoteMute,
                "Mute",
                agree(all().map(|n| n.ops.mute), |m| on_off(*m)),
                true,
            );
            row(
                N,
                Field::Sent,
                "Channel",
                agree(all().map(|n| n.ops.channel), |c| (c + 1).to_string()),
                true,
            );
        }
        for (field, label, value, typed) in self.range_rows() {
            row("Points", field, label, value, typed);
        }
        while let Some((of, field, label, value)) = spreads.next_if(|r| r.0 != spread::Of::Clips) {
            row(of.section(), field, label, (value, false), true);
        }
        for (field, label, value, typed) in self.events_rows() {
            row("Events", field, label, value, typed);
        }
        let shapes = self.stretch_values();
        let shaped = !shapes.is_empty();
        for (field, label, value, typed) in shapes {
            row("Stretch", field, label, value, typed);
        }
        let note = |text: &String| match brief(text) {
            "" => "None".to_string(),
            text => text.into(),
        };
        if self.grid_ready() {
            let (i, j) = (self.now.track, self.live.slot);
            let slot = s.tracks[i].lane.slot(j).filter(|_| !self.live.head);
            let sweep = self.sweep_shown();
            let on = match self.live.head && sweep.is_none() && self.live.bus.is_none() {
                true => SCENE,
                false => SLOT,
            };
            if let Some((rail, x)) = sweep {
                let active = (on_off(!x.off), false);
                row(on, Field::SlotActive, "Active", active, true);
                let hue = (color_name(x.cue().color), false);
                row(on, Field::Hue, "Color", hue, true);
                let text = (note(&x.comment), false);
                row(on, Field::Comment, "Comment", text, true);
                for (k, c) in x.curves.iter().enumerate() {
                    let kind = kind_name(c.param.layer()).to_string();
                    let info = audio::automation::info(s, rail.owner(), c.param.base());
                    let name = info.map_or(c.label.clone(), |i| i.name);
                    row(on, Field::SlotCurve(k), &name, (kind, false), false);
                }
            } else if let Some(c) = slot {
                row(
                    on,
                    Field::SlotActive,
                    "Active",
                    (on_off(!c.off), false),
                    true,
                );
                let hue = (color_name(c.cue().color), false);
                row(on, Field::Hue, "Color", hue, true);
                row(
                    on,
                    Field::Comment,
                    "Comment",
                    (note(&c.comment), false),
                    true,
                );
                for (k, x) in c.curves.iter().enumerate() {
                    let kind = kind_name(x.param.layer()).to_string();
                    let name = curve_name(s, i, x);
                    row(on, Field::SlotCurve(k), &name, (kind, false), false);
                }
            } else if self.live.head && self.live.bus.is_none() {
                let hue = (color_name(s.scene(j).color), false);
                row(on, Field::Hue, "Color", hue, true);
                let text = s.scene(j).comment;
                row(on, Field::Comment, "Comment", (note(&text), false), true);
            }
            for chip in self.grid_chips() {
                use Knob::{Bars, Beats, Chance, Plays, SceneBars, SceneThen, Second, Then};
                if let Then | Plays | Bars | Beats | Chance | Second | SceneThen | SceneBars =
                    chip.knob
                {
                    let field = Field::Follow(chip.knob);
                    row(on, field, chip.label, (chip.value, false), false);
                }
            }
        }
        let clips = self.picked();
        if self.arrange.folder.is_none() && self.arrange.on != On::Tracks && !clips.is_empty() {
            const C: &str = "Clip";
            let all = || clips.iter().map(|&(i, j)| &s.tracks[i].lane.clips[j]);
            let beats = |c: &Region| (s.quarters(c.start, c.end()) * 100.).round() / 100.;
            let named = |c: &Region| match c.cue().name.as_str() {
                "" => String::new(),
                n => n.to_string(),
            };
            let (name, mixed) = agree(all().map(named), String::clone);
            let own = &s.tracks[clips[0].0].lane.name;
            let one = clips.iter().all(|c| c.0 == clips[0].0);
            let name = match name.is_empty() {
                true if one => own.clone(),
                true => "By track".into(),
                false => name,
            };
            row(C, Field::ClipName, "Name", (name, mixed), true);
            row(
                C,
                Field::ClipColor,
                "Color",
                agree(all().map(|c| c.cue().color), |c| color_name(*c)),
                true,
            );
            if clips.iter().any(|&(i, j)| !s.tracks[i].lane.clips[j].is_blank()) {
                let links = clips.iter().map(|&(i, j)| (i, session::takes::Place::Clip(j)));
                let links = agree(links.map(|x| self.link_text(x)), String::clone);
                row(C, Field::Pattern, "Pattern", links, false);
                row(C, Field::Equal, "Equal clips", ("Link".into(), false), false);
            }
            row(
                C,
                Field::Start,
                "Start",
                agree(all().map(|c| c.start), |f| s.position(*f)),
                true,
            );
            row(
                C,
                Field::Length,
                "Length",
                agree(all().map(beats), |b| format!("{b:.2} beats")),
                true,
            );
            let secs = |f: &u64| format!("{:.3} s", *f as f64 / RATE as f64);
            row(
                C,
                Field::Offset,
                "Source in",
                agree(all().map(Region::source_start), secs),
                true,
            );
            row(
                C,
                Field::Gain,
                "Gain",
                agree(all().map(|c| c.level.gain), |g| decibels(*g as f64)),
                true,
            );
            let ms = |f: &u64| match f {
                0 => "Off".into(),
                f => format!("{} ms", (*f as f64 * 1000. / RATE as f64).round()),
            };
            row(
                C,
                Field::FadeIn,
                "Fade in",
                agree(all().map(|c| edit::fade_len(c, true)), ms),
                true,
            );
            row(
                C,
                Field::FadeOut,
                "Fade out",
                agree(all().map(|c| edit::fade_len(c, false)), ms),
                true,
            );
            // Chosen events have a section of their own for it.
            if !shaped && clips.iter().any(|c| s.tracks[c.0].sound_at(c.1)) {
                let mode = |c: &Region| stretch::mode_of(c).unwrap_or(Ok(s.usual_mode()));
                // The events of a clip each have their own.
                let show = |m: &Result<session::stretch::Mode, ()>| {
                    m.map_or("Several", |m| m.name()).to_string()
                };
                row(
                    C,
                    Field::Stretch,
                    "Stretch",
                    agree(all().map(mode), show),
                    false,
                );
            }
            row(
                C,
                Field::Silent,
                "Mute",
                agree(all().map(|c| c.silent), |m| on_off(*m)),
                true,
            );
            let active = agree(all().map(|c| !c.off), |on| on_off(*on));
            row(C, Field::ClipActive, "Active", active, true);
            if clips.iter().any(|c| s.tracks[c.0].sound_at(c.1)) {
                let sounds = clips.iter().filter(|c| s.tracks[c.0].sound_at(c.1));
                let past = sounds.map(|(i, j)| s.tracks[*i].lane.clips[*j].past);
                let through = agree(past, |past| on_off(!*past));
                row(C, Field::Through, "Through devices", through, true);
            }
            let text = agree(all().map(|c| &c.comment), |c| note(c));
            row(C, Field::Comment, "Comment", text, true);
            if let [(i, j)] = clips[..] {
                for (k, x) in s.tracks[i].lane.clips[j].curves.iter().enumerate() {
                    let kind = kind_name(x.param.layer()).to_string();
                    let name = curve_name(s, i, x);
                    row(CURVES, Field::ClipCurve(k), &name, (kind, false), false);
                }
            }
            const L: &str = "In the launcher";
            row(
                L,
                Field::LoopOn,
                "Loop",
                agree(all().map(|c| c.cue().looped), |m| on_off(*m)),
                true,
            );
            let at = |q: &Option<Quantum>| q.map_or("Project".into(), |q| q.name().to_string());
            row(
                L,
                Field::LaunchAt,
                "Launch at",
                agree(all().map(|c| c.cue().quantum), at),
                false,
            );
            row(
                L,
                Field::LaunchMode,
                "Mode",
                agree(all().map(|c| c.cue().mode), |m| format!("{m:?}")),
                false,
            );
        }
        for (of, field, label, value) in spreads {
            row(of.section(), field, label, (value, false), true);
        }
        if let Some(f) = self.arrange.folder.and_then(|id| s.folder(id)) {
            const F: &str = "Folder";
            let one = |v: String| (v, false);
            row(F, Field::Name, "Name", one(f.name.clone()), true);
            row(
                F,
                Field::Color,
                "Color",
                one(color_name(f.look.color)),
                true,
            );
            row(F, Field::Stem, "Stem type", one(self.stem_told(&f.stem)), true);
            row(F, Field::Bus, "Bus", one(on_off(f.bus != 0)), true);
            if let Some(b) = s.routing.bus(f.bus) {
                row(
                    F,
                    Field::Output,
                    "Output",
                    one(self.output_name(b.output)),
                    false,
                );
                row(
                    F,
                    Field::Volume,
                    "Volume",
                    one(decibels(b.gain as f64)),
                    true,
                );
                row(F, Field::Pan, "Pan", one(pan_name(b.pan as f64)), true);
                row(F, Field::Mute, "Mute", one(on_off(b.mute)), true);
                row(F, Field::Solo, "Solo", one(on_off(b.solo)), true);
                row(F, Field::Cue, "Cue", one(on_off(b.cue)), true);
                let side = cue::side_name(b.side).to_string();
                row(F, Field::Side, "Crossfader", one(side), false);
                row(F, Field::Active, "Active", one(on_off(!b.off)), true);
                row(F, Field::Comment, "Comment", one(note(&b.comment)), true);
            }
            row(
                F,
                Field::Height,
                "Height",
                one(format!("{}%", f.look.percent())),
                true,
            );
            if let Some(b) = s.routing.bus(f.bus) {
                for (field, label, value) in modulators(&b.modulation) {
                    row("Modulators", field, label, one(value), true);
                }
            }
        } else if let Some(t) = s.tracks.get(self.now.track) {
            const T: &str = "Track";
            let (tracks, _) = self.chosen();
            let all = || tracks.iter().map(|i| &s.tracks[*i].lane);
            row(
                T,
                Field::Name,
                "Name",
                agree(all().map(|l| l.name.clone()), String::clone),
                true,
            );
            row(
                T,
                Field::Color,
                "Color",
                agree(all().map(|l| l.look.color), |c| color_name(*c)),
                true,
            );
            let marks = agree(all().map(|l| &l.stem), |t| self.stem_told(t));
            row(T, Field::Stem, "Stem type", marks, true);
            row(
                T,
                Field::Volume,
                "Volume",
                agree(all().map(|l| l.volume), |v| decibels(*v)),
                true,
            );
            row(
                T,
                Field::Pan,
                "Pan",
                agree(all().map(|l| l.pan), |p| pan_name(*p)),
                true,
            );
            row(
                T,
                Field::Mute,
                "Mute",
                agree(all().map(|l| l.mute), |m| on_off(*m)),
                true,
            );
            row(
                T,
                Field::Solo,
                "Solo",
                agree(all().map(|l| l.solo), |m| on_off(*m)),
                true,
            );
            let cued = agree(all().map(|l| l.routing.cue), |m| on_off(*m));
            row(T, Field::Cue, "Cue", cued, true);
            let side = |s: &Option<Side>| cue::side_name(*s).to_string();
            let side = agree(all().map(|l| l.routing.side), side);
            row(T, Field::Side, "Crossfader", side, false);
            let active = agree(all().map(|l| !l.rest.track), |m| on_off(*m));
            row(T, Field::Active, "Active", active, true);
            let text = agree(all().map(|l| &l.comment), |c| note(c));
            row(T, Field::Comment, "Comment", text, true);
            let armed = tracks.iter().map(|i| self.live.armed(*i));
            row(T, Field::Arm, "Arm", agree(armed, |m| on_off(*m)), true);
            let out = agree(all().map(|l| l.routing.output), |o| self.output_name(*o));
            row(T, Field::Output, "Output", out, false);
            let group = |l: &&session::Lane| match (l.bus, l.duck) {
                (true, _) => format!("{} fader", l.group + 1),
                (_, true) => format!("{} ducks it", l.group + 1),
                _ => "None".to_string(),
            };
            // Only projects that could not be brought up to date have them.
            if all().any(|l| l.bus || l.duck) {
                row(
                    T,
                    Field::Group,
                    "Older group",
                    agree(all().map(|l| group(&l)), String::clone),
                    true,
                );
            }
            let from = tracks.iter().map(|i| self.source_name(*i));
            row(
                T,
                Field::Source,
                "Records",
                agree(from, String::clone),
                false,
            );
            let from = all().map(|l| l.midi.input.channel);
            let text = |c: &Option<u8>| c.map_or("All".into(), |c| (c + 1).to_string());
            let kinds = tracks.iter().map(|i| self.kinds_name(*i));
            let kinds = agree(kinds, |k| k.to_string());
            row(T, Field::Kind, "Kind", kinds, false);
            let records = |k| s.tracks[tracks[0]].lane.records(k);
            if records(session::mixed::Kind::Notes) {
                row(T, Field::Channel, "Channel", agree(from, text), false);
            }
            let heard = all().map(|l| l.record.monitor);
            let heard = agree(heard, |m| m.name().to_string());
            row(T, Field::Heard, "Heard", heard, false);
            let input = self.device_title(true).to_string();
            row(T, Field::Input, "Input, all", (input, false), false);
            row(
                T,
                Field::Monitor,
                "Monitor, all",
                (on_off(self.panel.listen), false),
                true,
            );
            row(
                T,
                Field::Height,
                "Height",
                agree(all().map(|l| l.look.percent()), |p| format!("{p}%")),
                true,
            );
            const D: &str = "Devices";
            let patch = t.lane.sequence.as_ref().map(|q| (q, q.patch.as_deref()));
            if let Some((q, patch)) = patch {
                let name = match patch {
                    _ if t.lane.mute_keys() => "No instrument".into(),
                    _ if t.lane.rigged().is_some() || t.lane.instrument().is_some() => {
                        nest::tree::plays(&t.lane)
                    }
                    Some(p) => p.kind.name().to_string(),
                    None => format!("{:?}", q.instrument),
                };
                let off = match t.lane.rigged() {
                    Some(r) => r.off,
                    None => t.lane.rest.instrument,
                };
                let name = resting(off && !t.lane.mute_keys(), name);
                row(D, Field::Instrument, "Plays", (name, false), false);
                if let Some(p) = patch.filter(|_| t.lane.rigged().is_none()) {
                    let name = if p.name.is_empty() { "Own" } else { &p.name };
                    row(D, Field::Preset, "Preset", (name.into(), false), false);
                }
            }
            // Everything in a container of instruments, step by step inwards.
            let tree = self.tree_of(self.now.track);
            let holds = |r: &nest::tree::Row| matches!(r.item, Item::Notes(_)) && r.depth > 0;
            let deep = tree.iter().any(holds);
            for r in &tree {
                let listed = match r.item {
                    Item::Rig | Item::Cell(_) => true,
                    Item::Notes(_) => deep || !r.way.path().is_empty(),
                    _ => !r.way.path().is_empty(),
                };
                if listed {
                    let name = inset(&r.name, r.depth);
                    let value = if r.power {
                        on_off(r.on)
                    } else {
                        "Plays".into()
                    };
                    let value = resting(r.off, value);
                    row(
                        D,
                        Field::Nested(r.way, r.item),
                        &name,
                        (value, false),
                        false,
                    );
                }
            }
            if let Some(d) = t.lane.chain.get(self.device_at()) {
                let n = format!("{} {:?}", self.device_at() + 1, d.fx);
                row(D, Field::Device, "Device", (n, false), false);
                let power = resting(d.off, on_off(d.enabled));
                row(D, Field::Power, "Power", (power, false), true);
                let (name, value) = match d.fx {
                    Fx::Filter => ("Cutoff", format!("{:.0} Hz", d.amount)),
                    Fx::Drive => ("Drive", format!("{:.1} dB", d.amount)),
                    Fx::Delay => ("Time", format!("{:.2} beats", d.amount)),
                    Fx::Dry => ("Amount", String::new()),
                };
                row(D, Field::Amount, name, (value, false), true);
            }
            if !t.lane.modular.nodes.is_empty() {
                let p = &t.lane.modular;
                let text = format!(
                    "{}, {}",
                    on_off(p.enabled),
                    arrange::count(p.nodes.len(), "module")
                );
                let text = resting(t.lane.rest.patch, text);
                row(D, Field::Patch, "Patch", (text, false), true);
            }
            let sound = &t.lane.sound;
            if !sound.is_empty() {
                let text = format!(
                    "{}, {}",
                    on_off(sound.enabled),
                    arrange::count(sound.len(), "device")
                );
                row(D, Field::Sound, "Sound", (text, false), true);
                // Those inside splits as well, in reading order.
                for (i, m) in (0..sound.len()).filter_map(|i| Some((i, sound.module(i)?))) {
                    let name = inset(&m.title(), sound.path(i).len());
                    let text = resting(m.off, on_off(m.on));
                    row(D, Field::Module(m.id), &name, (text, false), false);
                }
            }
            if let Some(p) = &t.lane.plugin {
                let text = match t.lane.bypass {
                    true => format!("{}, off", p.name()),
                    false => p.name().to_string(),
                };
                let text = resting(t.lane.rest.plugin, text);
                row(D, Field::Plugin, "Plug-in", (text, false), true);
            }
            for (i, p) in t.lane.players.iter().enumerate() {
                let text = format!("{}, {}", on_off(p.on), p.plugin.name());
                let text = resting(p.off, text);
                row(D, Field::Player(i), "Note effect", (text, false), false);
            }
            for (uid, id, name, value) in self.hosted_rows(self.now.track) {
                row(D, Field::Knob(uid, id), &name, (value, false), true);
            }
            for (field, label, value) in modulators(&t.lane.modulation) {
                row("Modulators", field, label, (value, false), true);
            }
        }
        if self.arrange.folder.is_some() || !s.tracks.is_empty() {
            // Who listens to whom, as far as this channel goes.
            let owner = self.inspected_owner();
            let all = s.listeners();
            for (i, l) in self.listeners_among(&all, owner, 1).into_iter().enumerate() {
                let (name, text) = (s.listener_title(l.who), self.tap_name(&l.tap));
                row(EARS, Field::Ear(i), &name, (text, false), false);
            }
            for (i, l) in self.listeners_among(&all, owner, 0).into_iter().enumerate() {
                let text = s.listener_name(l.who);
                row(EARS, Field::Listener(i), "Heard by", (text, false), false);
            }
            let pages = self.remote_rows();
            let text = match pages.len() {
                0 => "None".into(),
                n => arrange::count(n, "page"),
            };
            let section = REMOTES;
            row(section, Field::Remotes, "Pages", (text, false), false);
            for (i, (name, text)) in pages.into_iter().enumerate() {
                row(section, Field::Remote(i), &name, (text, false), false);
            }
        }
        if let Some(text) = self.marker_here().and_then(|m| self.comment_of(&m)) {
            let text = note(&text.to_string());
            if let Some((color, _)) = self.color_marker().and_then(|m| self.color_of(&m)) {
                row(MARKER, Field::Hue, "Color", (color_name(color), false), true);
            }
            row(MARKER, Field::Comment, "Comment", (text, false), true);
        }
        for (k, name) in ["Position", "Cue level", "Cue mix"].into_iter().enumerate() {
            let text = self.desk_value(&Master::PARAMS[k]);
            row(MASTER, Field::Desk(k), name, (text, false), true);
            if k == 0 {
                let law = s.routing.master.law.name().to_string();
                row(MASTER, Field::Law, "Curve", (law, false), false);
            }
        }
        let text = note(&s.info.comments);
        row(PROJECT, Field::Comment, "Comment", (text, false), true);
        // Colours and switches are drawn as such.
        let clip = clips.first().map(|&(i, j)| {
            let l = &s.tracks[i].lane;
            Tint::Clip(l.clips[j].cue().color, l.look.color, i)
        });
        let track = match self.focus_row() {
            Line::Track(i) => s.tracks.get(i).map(|t| Tint::Track(t.lane.look.color, i)),
            Line::Folder(k) => Some(Tint::Folder(s.folders[k].look.color)),
        };
        let shown = self.sweep_shown().map(|(_, x)| x.cue().color);
        let slot = || {
            let (i, l) = (self.now.track, &s.tracks.get(self.now.track)?.lane);
            let own = match shown {
                Some(c) => c,
                None => l.slot(self.live.slot)?.cue().color,
            };
            Some(Tint::Clip(own, l.look.color, i))
        };
        let marked = self.color_marker().and_then(|m| self.color_of(&m));
        for r in &mut rows {
            let words = matches!(r.field, Field::Comment | Field::Name | Field::ClipName);
            r.on = r.value.starts_with("On") && !r.mixed && !words;
            r.color = match r.field {
                Field::ClipColor => clip,
                Field::Color => track,
                Field::Hue => match r.section {
                    SCENE => Some(Tint::Scene(s.scene(self.live.slot).color)),
                    MARKER => marked.map(|m| Tint::Marker(m.0)),
                    _ => slot(),
                },
                _ => None,
            };
        }
        let i = &mut self.inspector;
        i.rows = rows;
        i.at = i.at.min(i.rows.len().saturating_sub(1));
        i.top = i.top.min(i.rows.len().saturating_sub(1));
    }
    /// Selected notes, while the piano roll is open.
    fn picked_notes(&self) -> Vec<usize> {
        if self.tab != Tab::Notes || !self.roll_ready() || self.layout.mixing() {
            return vec![];
        }
        let roll = &self.midi.roll;
        (0..roll.notes().len())
            .filter(|i| roll.picked(*i))
            .collect()
    }
    pub(super) fn output_name(&self, o: Output) -> String {
        match o {
            Output::Master => "Master".into(),
            Output::Off => "Sends only".into(),
            Output::Port(jack) => self.jack_name(false, jack),
            Output::Bus(id) => {
                let b = self.now.session.routing.bus(id);
                b.map_or("Master".into(), |b| b.name.clone())
            }
        }
    }
    pub(super) fn device_at(&self) -> usize {
        let t = self.now.session.tracks.get(self.now.track);
        let n = t.map_or(0, |t| t.lane.chain.len());
        self.mix.device().min(n.saturating_sub(1))
    }

    // --------------------------------------------------------------- input

    pub(super) fn inspect_focus(&mut self, d: i32) {
        let n = self.inspector.rows.len().max(1) as i32;
        self.inspector.focus = true;
        self.inspector.at = (self.inspector.at as i32 + d).rem_euclid(n) as usize;
        self.inspect_say();
    }
    fn inspect_say(&mut self) {
        if let Some(r) = self.inspector.rows.get(self.inspector.at) {
            let value = if r.mixed {
                "different values"
            } else {
                &r.value
            };
            let typed = if r.typed { "   T types a value" } else { "" };
            let keys = match (r.switch(), self.listed(r.field)) {
                (_, true) => "Enter opens the list   Shift+Enter goes back one",
                (true, _) => "Enter changes it over",
                _ => "Enter uses it   Shift+Enter −",
            };
            self.status = format!("{} • {value}   {keys}{typed}", r.label);
        }
    }
    /// Show the panel and give it the keys.
    pub fn inspect_enter(&mut self) -> Result<()> {
        self.release()?;
        self.layout.show_side(true);
        self.arrange.focus = false;
        self.inspect_refresh();
        self.inspect_focus(0);
        Ok(())
    }
    pub(super) fn inspect_leave(&mut self) -> Result<()> {
        self.inspector.focus = false;
        self.arrange.focus = true;
        self.status = "Keys go to the arrangement".into();
        Ok(())
    }
    /// The property with the focus.
    fn inspected(&self) -> Result<Field> {
        let r = self.inspector.rows.get(self.inspector.at);
        Ok(r.context("Nothing is selected")?.field)
    }
    pub(super) fn inspect_adjust(&mut self, d: i32, fine: bool) -> Result<()> {
        let f = self.inspected()?;
        self.inspect_do(f, Change::Step(d, fine))?;
        self.inspect_refresh();
        self.inspect_say();
        Ok(())
    }
    /// Why the property with the focus cannot be changed now.
    pub(super) fn inspect_refusal(&self, typed: bool) -> Option<&'static str> {
        let Some(r) = self.inspector.rows.get(self.inspector.at) else {
            return Some("Nothing is selected");
        };
        // The launcher and the master are for playing with.
        let free = matches!(r.section, SLOT | SCENE | MASTER | REMOTES) || r.field == Field::Active;
        if self.live.running && !free {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if r.field == Field::Comment {
            return self.comment_refusal(&self.comment_in(r.section));
        }
        if typed {
            return (!r.typed).then_some("This property has a list of choices");
        }
        let names = matches!(r.field, Field::Name | Field::ClipName);
        names.then_some("Type a name with T")
    }
    /// The tracks, or the bus of the folder, that the rows are about.
    fn inspected_strips(&self) -> (Vec<usize>, Vec<u16>) {
        match self
            .arrange
            .folder
            .and_then(|id| self.now.session.folder(id))
        {
            Some(f) if f.bus != 0 => (vec![], vec![f.bus]),
            Some(_) => (vec![], vec![]),
            None => (self.chosen().0, vec![]),
        }
    }
    /// The track, or the bus of the folder, that the rows are about.
    pub(super) fn inspected_owner(&self) -> Owner {
        let folder = self.arrange.folder;
        let folder = folder.and_then(|id| self.now.session.folder(id));
        match folder.filter(|f| f.bus != 0) {
            Some(f) => Owner::Bus(f.bus),
            None => Owner::Track(self.now.track),
        }
    }
    /// The setting behind the row with the focus, where it can be learned and
    /// automated.
    pub(super) fn inspected_param(&self) -> Option<(Owner, Param)> {
        let own = |p| Some((self.inspected_owner(), p));
        match self.inspected().ok()? {
            Field::Volume => own(Param::Volume),
            Field::Pan => own(Param::Balance),
            Field::Mute => own(Param::Mute),
            Field::Amount => self.parameter(Action::Amount(self.device_at())),
            Field::Desk(k) => Some((Owner::PROJECT, Master::PARAMS.get(k)?.clone())),
            Field::Knob(uid, id) => self.hosted_setting(uid, id),
            _ => None,
        }
    }
    /// Show the page that edits what a property belongs to.
    pub fn inspect_open(&mut self) -> Result<()> {
        if let Some(why) = self.inspect_open_refusal() {
            anyhow::bail!(why);
        }
        self.release()?;
        let track = self.now.track;
        match self.inspected()? {
            Field::Device | Field::Power | Field::Amount => {
                self.action(Action::Tab(Tab::Devices))?;
            }
            Field::Nested(way, item) => {
                self.tree_go(way, item);
                let row = self.chosen_device().context("This device is gone")?;
                self.nest_show(&row)?;
            }
            Field::Sound => self.open_device(0)?,
            Field::Module(id) => {
                self.walk_to(Path::default());
                let at = self.now.session.tracks[track].lane.sound.index_of(id);
                self.open_device(at.context("This device is gone")?)?;
            }
            Field::Patch => self.action(Action::Tab(Tab::Tools(11)))?,
            Field::Plugin => {
                let p = self.now.session.tracks[track].lane.plugin.as_ref();
                let uid = p.context("This plug-in is gone")?.uid();
                self.show_plugin(uid)?;
            }
            Field::Modulator(id) => {
                self.show_modulator(self.inspected_owner(), Default::default(), id)?;
            }
            Field::Player(i) => {
                let p = self.now.session.tracks[track].lane.players.get(i);
                let uid = p.context("This plug-in is gone")?.plugin.uid();
                self.show_plugin(uid)?;
            }
            Field::Knob(uid, _) => self.show_plugin(uid)?,
            Field::Remotes => self.remote_show_strip(0)?,
            Field::Remote(page) => self.remote_show_strip(page)?,
            Field::Ear(at) => return self.listener_open(true, at),
            Field::Listener(at) => return self.listener_open(false, at),
            Field::Instrument if self.now.session.tracks[track].lane.rigged().is_some() => {
                self.tree_go(Path::default(), Item::Rig);
                self.open_container()?;
            }
            Field::Instrument | Field::Preset => {
                self.walk_to(Path::default());
                let seq = self.now.session.tracks[track].lane.sequence.as_ref();
                match seq.is_some_and(|s| s.patch.is_some()) {
                    true => self.open_instrument()?,
                    false => {
                        self.show_control(controls::Sheet::Midi, "Instrument", "Instrument")?;
                    }
                }
            }
            // Clips and notes are edited in the same place.
            _ => self.action(Action::Tab(Tab::Notes))?,
        }
        let key = self.desk.map.label("view.inspect");
        self.status = format!("{key} gives the keys back to the inspector");
        Ok(())
    }
    pub(super) fn inspect_open_refusal(&self) -> Option<&'static str> {
        let Some(r) = self.inspector.rows.get(self.inspector.at) else {
            return Some("Nothing is selected");
        };
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let own = matches!(
            r.section,
            "Devices" | "Modulators" | "Clip" | "Notes" | "In the launcher" | REMOTES | EARS
        );
        (!own).then_some("This property has no page of its own")
    }
    /// One property of the selected track, from elsewhere.
    pub(super) fn inspect_step(&mut self, f: Field, d: i32) -> Result<()> {
        self.inspect_do(f, Change::Step(d, false))
    }
    pub(super) fn inspect_type(&mut self) -> Result<()> {
        if self.spread_focus().is_some() {
            return self.spread_ask(None);
        }
        self.release()?;
        let r = self.inspector.rows.get(self.inspector.at);
        let r = r.context("Nothing is selected")?;
        ensure!(
            r.typed,
            "{} has a list of choices. Enter opens it",
            r.label
        );
        let (f, title) = (r.field, r.label.to_string());
        if f == Field::Comment {
            return self.comment_open(self.comment_in(r.section));
        }
        let text = if r.mixed {
            String::new()
        } else {
            r.value.clone()
        };
        let note = match f {
            Field::Start => "Bar, beat and sixteenth such as 5.2.1, or seconds such as 12.5 s",
            Field::Length => "Beats, or bars such as 2 bars, or seconds such as 1.5 s",
            Field::Offset => "Seconds, or milliseconds such as 20 ms",
            Field::Gain | Field::Volume | Field::Desk(1) => "Decibels such as -6, or off",
            Field::Color | Field::ClipColor | Field::Hue => "A name such as Teal, a number, or hex such as #3FAE9F",
            Field::Desk(0) => "Percent towards a side, such as 30 A, 30 B or C",
            Field::Desk(_) => "Percent of the cue. 50 has both at full level",
            Field::Pan => "30 L, 30 R or C",
            Field::Seed => "A number from 1 up. The same one gives the same chaos",
            Field::Pitch => "A key such as C#4, or its number",
            Field::At => "Bar, beat and sixteenth, or ticks such as 960 ticks",
            Field::For => "Ticks. A beat has 480",
            Field::EventTurn => "The passes that play, such as 1 3 4",
            Field::Shape(s) => s.unit(),
            Field::Range => "How far to both sides, such as 10. 0 takes it away",
            _ if r.mixed => "Every selected one gets this value",
            _ => "",
        };
        self.enter(entry::What::Field(f), &title, text, note);
        Ok(())
    }
    pub(super) fn inspect_typed(&mut self, f: Field, text: &str) -> Result<()> {
        ensure!(
            !text.is_empty() || f == Field::ClipName,
            "Type a value first"
        );
        self.inspect_do(f, Change::Set(text.into()))?;
        self.inspect_refresh();
        Ok(())
    }
    /// The typed amount goes on top of what each one has.
    pub(super) fn inspect_added(&mut self, f: Field, text: &str) -> Result<()> {
        ensure!(!text.is_empty(), "Type an amount first");
        self.inspect_do(f, Change::Add(text.into()))?;
        self.inspect_refresh();
        Ok(())
    }
    pub(super) fn inspect_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Fold => return self.layout_side(),
            Part::Dial(k, dial) => return self.spread_press(k, dial, x, y),
            Part::Mix(k) => return self.color_row(k),
            Part::Panel => {
                self.inspector.focus = true;
                self.arrange.focus = false;
            }
            Part::Edge => {
                self.inspector.grab = Some(Grab {
                    field: Field::Name,
                    from: (x, y),
                    base: self.now.clone(),
                    steps: 0,
                    edge: Some(self.layout.side()),
                });
            }
            Part::Row(k) => {
                let r = self.inspector.rows.get(k).context("Nothing is selected")?;
                let field = r.field;
                self.inspector.at = k;
                self.inspector.focus = true;
                self.arrange.focus = false;
                let typed = r.typed;
                if self.wave.twice() && typed {
                    return self.inspect_type();
                }
                if self.wave.twice() && self.inspect_open_refusal().is_none() {
                    return self.inspect_open();
                }
                if self.desk.hand.is_some() && self.listed(field) {
                    return self.by_choice(|a| a.inspect_adjust(1, false));
                }
                self.inspect_say();
                self.inspector.grab = Some(Grab {
                    field,
                    from: (x, y),
                    base: self.now.clone(),
                    steps: 0,
                    edge: None,
                });
            }
        }
        Ok(())
    }
    /// Rows that are one of several things, and open a list.
    pub fn listed(&self, f: Field) -> bool {
        match f {
            Field::Input
            | Field::Source
            | Field::Channel
            | Field::Heard
            | Field::Kind
            | Field::Output
            | Field::Stretch
            | Field::Preset
            | Field::Device
            | Field::Ear(_)
            | Field::Side
            | Field::Stem
            | Field::Law
            | Field::Color
            | Field::ClipColor
            | Field::Hue
            | Field::ClipCurve(_)
            | Field::SlotCurve(_)
            | Field::LaunchAt
            | Field::LaunchMode
            | Field::When
            | Field::Event(None) => true,
            // A container has a page of its own, which opens instead.
            Field::Instrument => {
                let t = self.now.session.tracks.get(self.now.track);
                t.is_some_and(|t| t.lane.rigged().is_none() && t.lane.sequence.is_some())
            }
            Field::Follow(knob) => knob.listed(),
            Field::Shape(s) => matches!(s, stretch::Setting::Gaps | stretch::Setting::After),
            Field::Knob(uid, id) => self.hosted_listed(uid, id),
            _ => false,
        }
    }
    /// Rows whose value can be dragged. Others would do too much on the way.
    fn drags(f: Field) -> bool {
        !matches!(
            f,
            Field::Name
                | Field::ClipName
                | Field::Input
                | Field::Source
                | Field::Channel
                | Field::Heard
                | Field::Kind
                | Field::Output
                | Field::Monitor
                | Field::Arm
                | Field::Stretch
                | Field::Instrument
                | Field::Preset
                | Field::Device
                | Field::Module(_)
                | Field::Nested(..)
                | Field::Player(_)
                | Field::Remotes
                | Field::Remote(_)
                | Field::Ear(_)
                | Field::Listener(_)
                | Field::Patch
                | Field::Bus
                | Field::Cue
                | Field::Side
                | Field::Stem
                | Field::Active
                | Field::ClipActive
                | Field::Through
                | Field::SlotActive
                | Field::ClipCurve(_)
                | Field::SlotCurve(_)
                | Field::Pattern
                | Field::Equal
                | Field::Comment
                | Field::Hue
                | Field::Spread(..)
                | Field::Histograms
                | Field::Seed
                | Field::Follow(_)
                | Field::Desk(_)
                | Field::Law
                | Field::Pitch
                | Field::Velocity
                | Field::At
                | Field::For
                | Field::Chance
                | Field::Repeats
                | Field::When
                | Field::NoteMute
                | Field::Sent
                | Field::Range
                | Field::Dice
                | Field::Event(_)
                | Field::EventTurn
                | Field::Shape(_)
        )
    }
    pub(super) fn inspect_motion(&mut self, x: f32, y: f32) -> bool {
        if self.spread_motion(x, y) {
            return true;
        }
        let Some(g) = &self.inspector.grab else {
            return false;
        };
        if let Some(side) = g.edge {
            self.layout.set_side(side + x - g.from.0);
            return true;
        }
        let steps = ((g.from.1 - y) / 4.).round() as i32 + ((x - g.from.0) / 8.).round() as i32;
        if steps == g.steps || !Self::drags(g.field) || self.editable().is_err() {
            return true;
        }
        let (field, base) = (g.field, g.base.clone());
        let fine = self.midi.roll.mods.shift;
        self.inspector.grab.as_mut().unwrap().steps = steps;
        self.now = base;
        if steps != 0 {
            let mut next = self.now.clone();
            if self
                .inspect_edit(&mut next.session, field, &Change::Step(steps, fine))
                .is_ok()
            {
                self.now = next;
            }
        }
        self.arrange_refresh();
        self.inspect_refresh();
        self.inspect_say();
        if matches!(
            field,
            Field::Volume | Field::Pan | Field::Mute | Field::Solo
        ) {
            self.update_mix();
        }
        true
    }
    pub(super) fn inspect_release(&mut self) -> Result<bool> {
        if self.inspector.spread.holding() {
            return self.spread_finish().map(|()| true);
        }
        let Some(g) = self.inspector.grab.take() else {
            return Ok(false);
        };
        if g.steps != 0 && Self::drags(g.field) {
            let changed = std::mem::replace(&mut self.now, g.base);
            let label = self.inspect_label(g.field);
            // Through the usual way, so that it is checked and undone as one.
            self.arrange_change(&label, |s| {
                *s = changed.session;
                Ok(())
            })?;
        }
        Ok(true)
    }
    pub(super) fn inspect_wheel(&mut self, up: f32) {
        let i = &mut self.inspector;
        let last = i.rows.len().saturating_sub(1) as i64;
        i.top = (i.top as i64 - up.round() as i64).clamp(0, last) as usize;
    }
    /// Let the selected clip of audio go through the devices of its track, or
    /// come in behind them.
    pub(super) fn clip_through(&mut self, on: bool) -> Result<()> {
        let (i, j) = (self.now.track, self.now.clip);
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        ensure!(t.sound_at(j), "Select a clip of audio");
        if t.lane.clips[j].past != on {
            return Ok(());
        }
        let label = self.inspect_label(Field::Through);
        self.arrange_change(&label, |s| {
            s.tracks[i].lane.clips[j].past = !on;
            Ok(())
        })?;
        Ok(())
    }
    fn inspect_label(&self, f: Field) -> String {
        let r = self.inspector.rows.iter().find(|r| r.field == f);
        r.map_or("Change".into(), |r| match r.section {
            "Clip" | "In the launcher" => format!("Clip {}", r.label.to_lowercase()),
            s => format!("{s} {}", r.label.to_lowercase()),
        })
    }

    // --------------------------------------------------------------- edits

    pub(super) fn inspect_do(&mut self, f: Field, change: Change) -> Result<()> {
        let step = match &change {
            Change::Step(d, _) => Some(*d),
            Change::Set(_) => None,
            Change::Add(_) => {
                ensure!(f.adds(), NO_AMOUNT);
                None
            }
        };
        // These belong to the program, or have an editor that does the work.
        match (f, step) {
            (Field::Input, Some(d)) => return self.device_step(true, d),
            (Field::Source | Field::Kind | Field::Channel | Field::Heard, Some(d)) => {
                let tracks = self.chosen().0;
                return self.as_one(|a| {
                    tracks.into_iter().try_for_each(|i| match f {
                        Field::Source => a.source_step(i, d),
                        Field::Channel => a.channel_step(i, d),
                        Field::Kind => a.kinds_step(i, d),
                        _ => a.monitor_step(i, d),
                    })
                });
            }
            (Field::Knob(uid, id), _) => {
                let by = match &change {
                    Change::Step(d, _) => Ok(*d),
                    Change::Set(words) | Change::Add(words) => Err(words.as_str()),
                };
                return self.hosted_type(uid, id, by);
            }
            (Field::Monitor, _) => {
                self.panel.listen = match &change {
                    Change::Set(t) => switch(t)?,
                    _ => !self.panel.listen,
                };
                self.status = "Use headphones for monitoring to prevent feedback".into();
                return Ok(());
            }
            (Field::Arm, _) => {
                self.grid_tidy();
                let tracks = self.chosen().0;
                let on = match &change {
                    Change::Set(t) => switch(t)?,
                    _ => tracks.iter().any(|i| !self.live.armed(*i)),
                };
                for i in tracks {
                    if self.live.armed(i) != on {
                        self.arm(i)?;
                    }
                }
                return Ok(());
            }
            (Field::Bus, _) => return self.folder_bus(),
            (Field::Remotes, _) => return self.remote_use_strip(0),
            (Field::Remote(page), _) => return self.remote_use_strip(page),
            (Field::Ear(at), Some(d)) => return self.ear_turn(at, d),
            (Field::Listener(at), _) => return self.listener_open(false, at),
            (Field::Spread(of, v), _) => {
                return match &change {
                    Change::Step(d, fine) => {
                        self.spread_turn((of, v), Default::default(), *d, *fine)
                    }
                    Change::Set(t) => self.spread_typed((of, v), None, t),
                    Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                };
            }
            (Field::Range | Field::Dice, _) => {
                return self.range_edit(
                    f,
                    match &change {
                        Change::Step(d, fine) => Ok((*d, *fine)),
                        Change::Set(t) => Err((t, false)),
                        Change::Add(t) => Err((t, true)),
                    },
                );
            }
            (Field::Histograms, _) => {
                let shown = !self.inspector.spread.hidden;
                return match &change {
                    Change::Set(t) if switch(t)? == shown => Ok(()),
                    _ => self.spread_toggle(),
                };
            }
            (Field::Seed, _) => {
                return match &change {
                    Change::Step(d, _) => self.spread_reseed(*d),
                    Change::Set(t) => self.spread_seed_set(t),
                    Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                };
            }
            (Field::Comment, _) => {
                let r = self.inspector.rows.get(self.inspector.at);
                let about = self.comment_in(r.map_or("", |r| r.section));
                return self.comment_open(about);
            }
            (Field::Hue, _) => {
                let r = self.inspector.rows.get(self.inspector.at);
                let of = self.color_in(r.map_or("", |r| r.section));
                if let Some(why) = self.color_refusal(of.as_ref()) {
                    anyhow::bail!(why);
                }
                let of = of.context("Nothing is selected")?;
                let now = self.color_of(&of).map_or(0, |c| c.0);
                let next = Self::color_turned(now, &change, MAX_COLOR)?;
                return self.color_set(&of, next);
            }
            (Field::Follow(knob), Some(d)) => return self.grid_knob(knob, d),
            (Field::SlotActive, _) => {
                let (i, j) = (self.now.track, self.live.slot);
                let t = self.now.session.tracks.get(i);
                let was = match self.sweep_shown() {
                    Some((_, x)) => x.off,
                    None => {
                        let c = t.and_then(|t| t.lane.slot(j));
                        c.context("This slot is empty")?.off
                    }
                };
                let off = match &change {
                    Change::Set(t) => !switch(t)?,
                    _ => !was,
                };
                return self.slot_off(i, j, off);
            }
            (Field::Pattern, Some(_)) => return self.pattern_choose(Aim::Clips),
            (Field::Equal, Some(_)) => return self.equal_link(Aim::Clips),
            (Field::SlotCurve(k), Some(d)) if self.sweep_here().is_some() => {
                let at = self.sweep_here().context("This slot is empty")?;
                let s = &self.now.session;
                let curve = s.sweep(at.0, at.1).and_then(|x| x.curves.get(k));
                let param = curve.context("The curves changed")?.param.clone();
                let next = self.sweep_kind_turn(at, &param, d)?;
                return self.grid_change("Kind of automation curve", |s| {
                    s.turn_sweep_kind(at, &param, next).map(drop)
                });
            }
            (Field::ClipCurve(k) | Field::SlotCurve(k), Some(d)) => {
                let at = match f {
                    Field::SlotCurve(_) => Holder::Slot(self.now.track, self.live.slot),
                    _ => {
                        let (i, j) = *self.picked().first().context("Select a clip first")?;
                        Holder::Clip(i, j)
                    }
                };
                let s = &self.now.session;
                let curve = s.held_clip(at).and_then(|c| c.curves.get(k));
                let param = curve.context("The curves changed")?.param.clone();
                let next = self.clip_kind_turn(at, &param, d)?;
                return self.arrange_change("Kind of clip curve", |s| {
                    s.turn_kind(at, &param, next).map(drop)
                });
            }
            (Field::Active, _) => {
                let (tracks, buses) = self.inspected_strips();
                let s = &self.now.session;
                let track = tracks.first().map(|i| s.tracks[*i].lane.rest.track);
                let bus = buses
                    .first()
                    .and_then(|id| s.routing.bus(*id))
                    .map(|b| b.off);
                let off = track.or(bus).context("This folder has no bus")?;
                let off = match &change {
                    Change::Set(t) => !switch(t)?,
                    _ => !off,
                };
                return self.strips_off(&tracks, &buses, off);
            }
            (Field::Law, Some(d)) => return self.law_step(d),
            (Field::Desk(k), _) => {
                let param = Master::PARAMS[k].clone();
                return match &change {
                    Change::Step(d, fine) => self.desk_turn(&param, *d, *fine),
                    Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                    Change::Set(t) => {
                        let v = match param {
                            Param::Crossfade => (fade_place(t)? + 1.) / 2.,
                            Param::CueLevel => gain(t, 2.)? / 2.,
                            _ => number(t)?.0 / 100.,
                        };
                        self.desk_set(&param, v as f32)
                    }
                };
            }
            // A deactivated device comes back first.
            (
                Field::Power | Field::Module(_) | Field::Player(_) | Field::Plugin | Field::Patch,
                _,
            ) if self
                .part_of_field(f)
                .is_some_and(|(o, p)| self.part_off(o, p)) =>
            {
                let (owner, part) = self.part_of_field(f).context("This device is gone")?;
                return self.part_turn(owner, part);
            }
            (Field::Preset, Some(d)) => {
                self.walk_to(Path::default());
                return self.inst_preset(d);
            }
            (Field::Instrument, Some(_))
                if self.now.session.tracks[self.now.track]
                    .lane
                    .rigged()
                    .is_some() =>
            {
                self.tree_go(Path::default(), Item::Rig);
                return self.open_container();
            }
            (Field::Instrument, Some(d)) => {
                self.walk_to(Path::default());
                if choices::listing() {
                    // The list is at the row, so the page stays as it is.
                    return self.midi_tool(8, d);
                }
                let k = self.show_control(controls::Sheet::Midi, "Instrument", "Instrument")?;
                return self.adjust(k, d);
            }
            (Field::Nested(way, item), _) => {
                let row = self
                    .tree()
                    .into_iter()
                    .find(|r| (r.way, r.item) == (way, item));
                return self.nest_switch(vec![row.context("This device is gone")?]);
            }
            (Field::Device, Some(d)) => {
                let t = self.now.session.tracks.get(self.now.track);
                let n = t.map_or(0, |t| t.lane.chain.len());
                ensure!(n > 0, "This track has no devices");
                let name = |k: usize| match t.and_then(|t| t.lane.chain.get(k)) {
                    Some(x) => format!("{}   {:?}", k + 1, x.fx),
                    None => String::new(),
                };
                let next = choices::pick(self.device_at(), d, n, name)?;
                self.mix.set_device(next);
                return Ok(());
            }
            (Field::Stretch, Some(d)) => {
                let mode = match self.stretch_chosen().first() {
                    Some((_, w)) => w.style().mode,
                    None => {
                        let c = self.wave_clip().context("Select an audio clip first")?;
                        let mode = stretch::mode_of(c).and_then(|m| m.ok());
                        mode.unwrap_or(self.now.session.usual_mode())
                    }
                };
                let all = session::stretch::Mode::ALL;
                return self.stretch_mode(choices::turn(&all, &mode, d, |m| m.name())?);
            }
            (
                Field::Pitch
                | Field::Velocity
                | Field::At
                | Field::For
                | Field::Chance
                | Field::Repeats
                | Field::When
                | Field::NoteMute
                | Field::Sent,
                _,
            ) => return self.inspect_notes(f, &change),
            (Field::Event(_) | Field::EventTurn, _) => return self.events_inspect(f, &change),
            (Field::Shape(s), _) => return self.stretch_inspect(s, &change),
            _ => {}
        }
        let label = self.inspect_label(f);
        self.editable()?;
        if f == Field::Output {
            self.ask_channels(false);
        }
        let mut next = self.now.session.phrased()?;
        self.inspect_edit(&mut next, f, &change)?;
        let strip = matches!(f, Field::Volume | Field::Pan | Field::Mute | Field::Solo);
        if strip && self.arrange.folder.is_none() {
            // As the mixer does it, so that armed automation writes the move.
            let base = self.now.clone();
            self.now.session = next;
            self.saying = Some(label.clone());
            self.commit(base);
            self.saying = None;
            self.update_mix();
            self.status = format!("{label}   •   Ctrl+Z to undo");
            return Ok(());
        }
        self.arrange_change(&label, |s| {
            *s = next;
            Ok(())
        })
    }
    /// The same edit for every selected thing.
    fn inspect_edit(&self, s: &mut Session, f: Field, change: &Change) -> Result<()> {
        // Everything with a gain and a pan works in the same way.
        let level = |now: f64, most: f64| -> Result<f64> {
            Ok(match change {
                Change::Set(t) => gain(t, most)?,
                _ => {
                    let by = match change {
                        Change::Step(d, fine) => *d as f64 * if *fine { 0.1 } else { 1. },
                        Change::Set(t) | Change::Add(t) => {
                            let (n, unit) = number(t)?;
                            ensure!(["", "db"].contains(&&*unit), "Type decibels such as -3");
                            n
                        }
                    };
                    let db = 20. * now.max(1e-4).xlog10() + by;
                    if db < -72. {
                        0.
                    } else {
                        10f64.xpowf(db / 20.).min(most)
                    }
                }
            })
        };
        let place = |now: f64| -> Result<f64> {
            Ok(match change {
                Change::Set(t) => pan(t)?,
                Change::Add(t) => (now + pan(t)?).clamp(-1., 1.),
                Change::Step(d, fine) => {
                    let step = if *fine { 1. } else { 5. };
                    (((now * 100.).round() + *d as f64 * step) / 100.).clamp(-1., 1.)
                }
            })
        };
        let flip = |on: bool| -> Result<bool> {
            Ok(match change {
                Change::Set(t) => switch(t)?,
                Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                Change::Step(d, _) => on ^ (d % 2 != 0),
            })
        };
        let hue = |now: u32, most: u8| Self::color_turned(now, change, most);
        let tall = |now: u16| -> Result<i32> {
            Ok(match change {
                Change::Set(t) => number(t)?.0.round() as i32,
                Change::Add(t) => now as i32 + number(t)?.0.round() as i32,
                Change::Step(d, fine) => now as i32 + d * if *fine { 5 } else { 25 },
            })
        };
        if let Field::Modulator(id) = f {
            let all = modulation::all_mut(s, self.inspected_owner());
            let m = all.and_then(|all| all.get_mut(id));
            let m = m.context("This modulator is gone")?;
            m.on = flip(m.on)?;
            return Ok(());
        }
        if f == Field::Solo && self.solo_ends() {
            let folder = self.arrange.folder;
            let bus = folder.and_then(|id| s.folder(id)).map(|f| f.bus);
            let tracks = match folder {
                Some(_) => vec![],
                None => self.chosen().0,
            };
            ensure!(bus != Some(0), "This folder has no bus");
            // Off is what it always was, and so is on where it is on alone.
            let turned = match change {
                Change::Set(t) => switch(t)?,
                _ => flip(false)?,
            };
            if turned && !solos::only(s, &tracks, bus) && matches!(change, Change::Set(_)) {
                solos::only(s, &tracks, bus);
            }
            if turned || !matches!(change, Change::Set(_)) {
                return Ok(());
            }
        }
        if let Some(id) = self.arrange.folder {
            let folder = s.folder_mut(id).context("This folder is gone")?;
            match f {
                Field::Color => {
                    folder.look.color = hue(folder.look.color, MAX_HUE)?;
                    return Ok(());
                }
                Field::Stem => {
                    folder.stem = match change {
                        Change::Set(t) => Type::parse(t)?,
                        Change::Step(d, _) => {
                            self.stem_step(&self.now.session, &folder.stem, *d)?
                        }
                        Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                    };
                    return Ok(());
                }
                Field::Height => {
                    let p = tall(folder.look.percent())?;
                    folder.look.set_percent(p);
                    return Ok(());
                }
                _ => {}
            }
            let bus = folder.bus;
            if let (Field::Name, Change::Set(t)) = (f, change) {
                folder.name = t.clone();
            }
            let at = s.routing.index(bus);
            if f == Field::Output {
                let Change::Step(d, _) = change else {
                    return Ok(());
                };
                let at = at.context("This folder has no bus")?;
                let now = s.routing.buses[at].output;
                let ways = self.outputs(s, &[s.tracks.len() + at], None);
                s.routing.buses[at].output = self.output_turn(&ways, now, true, *d)?;
                return Ok(());
            }
            let Some(at) = at else {
                ensure!(f == Field::Name, "This folder has no bus");
                return Ok(());
            };
            let b = &mut s.routing.buses[at];
            match (f, change) {
                (Field::Name, Change::Set(t)) => b.name = t.clone(),
                (Field::Volume, _) => b.gain = level(b.gain as f64, 2.)? as f32,
                (Field::Pan, _) => b.pan = place(b.pan as f64)? as f32,
                (Field::Mute, _) => b.mute = flip(b.mute)?,
                (Field::Solo, _) => b.solo = flip(b.solo)?,
                (Field::Cue, _) => b.cue = flip(b.cue)?,
                (Field::Side, Change::Step(d, _)) => b.side = cue::side_step(b.side, *d)?,
                _ => anyhow::bail!("Type a name with T"),
            }
            return Ok(());
        }
        let clips = self.picked();
        let is_clip = matches!(
            f,
            Field::ClipName
                | Field::ClipColor
                | Field::Start
                | Field::Length
                | Field::Offset
                | Field::Gain
                | Field::FadeIn
                | Field::FadeOut
                | Field::Silent
                | Field::LoopOn
                | Field::LaunchAt
                | Field::LaunchMode
                | Field::ClipActive
                | Field::Through
        );
        if is_clip {
            return self.inspect_clips(s, &clips, f, change, &level, &flip, &hue);
        }
        if let (Field::Output, Change::Step(d, _)) = (f, change) {
            let tracks = self.chosen().0;
            let ways = self.outputs(s, &tracks, None);
            let mut plays = tracks.iter().map(|i| s.tracks[*i].lane.routing.output);
            let first = plays.next();
            let agree = plays.all(|o| Some(o) == first);
            for i in tracks {
                let now = s.tracks[i].lane.routing.output;
                s.tracks[i].lane.routing.output = self.output_turn(&ways, now, agree, *d)?;
            }
            return Ok(());
        }
        for i in self.chosen().0 {
            let device = self.device_at();
            let l = &mut s.tracks[i].lane;
            match (f, change) {
                (Field::Name, Change::Set(t)) => l.name = t.clone(),
                (Field::Name, _) => anyhow::bail!("Type a name with T"),
                (Field::Color, _) => l.look.color = hue(l.look.color, MAX_HUE)?,
                (Field::Stem, Change::Set(t)) => l.stem = Type::parse(t)?,
                (Field::Stem, Change::Step(d, _)) => {
                    l.stem = self.stem_step(&self.now.session, &l.stem, *d)?
                }
                (Field::Volume, _) => l.volume = level(l.volume, 2.)?,
                (Field::Pan, _) => l.pan = place(l.pan)?,
                (Field::Mute, _) => l.mute = flip(l.mute)?,
                (Field::Solo, _) => l.solo = flip(l.solo)?,
                (Field::Cue, _) => l.routing.cue = flip(l.routing.cue)?,
                (Field::Side, Change::Step(d, _)) => {
                    l.routing.side = cue::side_step(l.routing.side, *d)?
                }
                (Field::Height, _) => {
                    let p = tall(l.look.percent())?;
                    l.look.set_percent(p);
                }
                (Field::Group, Change::Set(t)) if number(t).is_ok() => {
                    anyhow::bail!("Groups with a number are from older projects. Give the track a bus")
                }
                (Field::Group, _) => (l.bus, l.duck) = (false, false),
                _ if i != self.now.track => {}
                (Field::Power, _) => {
                    let d = l
                        .chain
                        .get_mut(device)
                        .context("This track has no devices")?;
                    d.enabled = flip(d.enabled)?;
                }
                (Field::Amount, _) => {
                    let d = l
                        .chain
                        .get_mut(device)
                        .context("This track has no devices")?;
                    let (low, high) = match d.fx {
                        Fx::Filter => (30., 20_000.),
                        Fx::Drive => (0., 24.),
                        _ => (0.0625, 2.),
                    };
                    let next = match change {
                        Change::Add(_) => anyhow::bail!(NO_AMOUNT),
                        Change::Set(t) => {
                            let (n, unit) = number(t)?;
                            n * if unit.starts_with('k') { 1000. } else { 1. }
                        }
                        Change::Step(n, fine) => {
                            let n = *n as f64 * if *fine { 0.1 } else { 1. };
                            match d.fx {
                                Fx::Filter => d.amount * 2f64.xpowf(n / 12.),
                                Fx::Drive => d.amount + n,
                                _ => d.amount + n * 0.0625,
                            }
                        }
                    };
                    d.amount = next.clamp(low, high);
                }
                (Field::Sound, _) => l.sound.enabled = flip(l.sound.enabled)?,
                (Field::Module(id), _) => {
                    let at = l.sound.index_of(id);
                    let m = at.and_then(|at| l.sound.module_mut(at));
                    let m = m.context("This device is gone")?;
                    m.on = flip(m.on)?;
                }
                (Field::Patch, _) => l.modular.enabled = flip(l.modular.enabled)?,
                (Field::Plugin, _) => l.bypass = !flip(!l.bypass)?,
                (Field::Player(i), _) => {
                    let p = l.players.get_mut(i).context("This device is gone")?;
                    p.on = flip(p.on)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn inspect_clips(
        &self,
        s: &mut Session,
        clips: &[(usize, usize)],
        f: Field,
        change: &Change,
        level: &dyn Fn(f64, f64) -> Result<f64>,
        flip: &dyn Fn(bool) -> Result<bool>,
        hue: &dyn Fn(u32, u8) -> Result<u32>,
    ) -> Result<()> {
        let (first, _) = s.clip_span(clips).context("Select a clip first")?;
        if f == Field::Start {
            // They keep their distances. The earliest goes where it is told.
            let to = match change {
                Change::Set(t) => s.frame_of(t)? as i64,
                Change::Add(t) => {
                    let bar = tempo::at(&s.sections(), first).measure();
                    first as i64
                        + match span(t, "beats", bar)? {
                            Span::Beats(n) => s.stretch_of(first, n).round() as i64,
                            Span::Frames(n) => n.round() as i64,
                        }
                }
                Change::Step(d, true) => first as i64 + *d as i64 * 48,
                Change::Step(d, false) => s.ahead(first, *d as f64 / 4.) as i64,
            };
            s.move_clips_along(clips, to.max(0) - first as i64, Some, false)?;
            return Ok(());
        }
        // One answer for all of them, where a list of choices is stepped.
        let lead = &s.tracks[clips[0].0].lane.clips[clips[0].1];
        let (quantum, mode) = (lead.cue().quantum, lead.cue().mode);
        for &(i, j) in clips {
            let map = s.sections();
            let from = s.tracks[i].lane.clips[j].start;
            let bar = tempo::at(&map, from).measure();
            let zero = tempo::beat(&map, from as f64);
            // Frames that quarter notes from the start of the clip take.
            let beats = |n: f64| tempo::place(&map, zero + n) - from as f64;
            let t = &mut s.tracks[i];
            let whole = t.room(&t.lane.clips[j]);
            let sound = t.sound_at(j);
            let c = &mut t.lane.clips[j];
            let (low, high) = c.elastic_bounds().unwrap_or((0, whole));
            match f {
                Field::ClipName => match change {
                    Change::Set(name) => c.set_cue(|c| c.name = name.clone()),
                    _ => anyhow::bail!("Type a name with T"),
                },
                Field::ClipColor => {
                    let next = hue(c.cue().color, MAX_COLOR)?;
                    c.set_cue(|c| c.color = next);
                }
                Field::Length => {
                    let want = match change {
                        Change::Set(t) => {
                            let (n, unit) = number(t)?;
                            match unit.as_str() {
                                "s" | "sec" | "seconds" => n * RATE as f64,
                                "ms" => n * RATE as f64 / 1000.,
                                "bar" | "bars" => beats(n * bar),
                                "" | "b" | "beat" | "beats" => beats(n),
                                _ => anyhow::bail!("Type a length such as 4 beats"),
                            }
                        }
                        Change::Add(t) => match span(t, "beats", bar)? {
                            // From its end on, where the tempo may be another.
                            Span::Beats(n) => {
                                let end = tempo::beat(&map, c.end() as f64);
                                tempo::place(&map, end + n) - from as f64
                            }
                            Span::Frames(n) => c.len as f64 + n,
                        },
                        Change::Step(d, true) => c.len as f64 + *d as f64 * 48.,
                        Change::Step(d, false) => c.len as f64 + beats(*d as f64 / 4.),
                    };
                    ensure!(want >= 1., "A clip needs some length");
                    let most = high.saturating_sub(c.offset).min(MAX_FRAMES - c.start);
                    c.len = (want.round() as u64).clamp(1, most.max(1));
                }
                Field::Offset => {
                    let now = c.source_start() as f64;
                    let to = match change {
                        Change::Set(t) => {
                            let (n, unit) = number(t)?;
                            match unit.as_str() {
                                "ms" => n * RATE as f64 / 1000.,
                                "" | "s" => n * RATE as f64,
                                _ => anyhow::bail!("Type seconds, or ms"),
                            }
                        }
                        Change::Add(t) => match span(t, "s", bar)? {
                            Span::Beats(n) => now + beats(n),
                            Span::Frames(n) => now + n,
                        },
                        Change::Step(d, fine) => now + *d as f64 * if *fine { 48. } else { 480. },
                    };
                    let last = high.saturating_sub(c.len).max(low);
                    let moved = c.offset as f64 + to - now;
                    c.offset = moved.round().clamp(low as f64, last as f64) as u64;
                }
                Field::Gain => c.level.gain = level(c.level.gain as f64, MAX_GAIN as f64)? as f32,
                Field::FadeIn | Field::FadeOut => {
                    let rising = f == Field::FadeIn;
                    let now = edit::fade_len(c, rising) as f64;
                    let want = match change {
                        Change::Set(t) if t.eq_ignore_ascii_case("off") => 0.,
                        Change::Set(t) => {
                            let (n, unit) = number(t)?;
                            n * RATE as f64 / if unit == "s" { 1. } else { 1000. }
                        }
                        Change::Add(t) => match span(t, "ms", bar)? {
                            Span::Beats(n) => now + beats(n),
                            Span::Frames(n) => now + n,
                        },
                        Change::Step(d, fine) => now + *d as f64 * if *fine { 48. } else { 480. },
                    };
                    edit::set_fade(c, rising, want.max(0.) as u64);
                }
                Field::Silent => c.silent = flip(c.silent)?,
                Field::ClipActive => c.off = !flip(!c.off)?,
                Field::Through if sound => c.past = !flip(!c.past)?,
                Field::LoopOn => {
                    let on = flip(c.cue().looped)?;
                    c.set_cue(|c| c.looped = on);
                }
                Field::LaunchAt => {
                    let Change::Step(d, _) = change else { continue };
                    let next = launch::quantum_step(quantum, *d)?;
                    c.set_cue(|c| c.quantum = next);
                }
                Field::LaunchMode => {
                    let Change::Step(d, _) = change else { continue };
                    let all = session::launcher::Mode::ALL;
                    let next = choices::turn(&all, &mode, *d, |m| format!("{m:?}"))?;
                    c.set_cue(|c| c.mode = next);
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn inspect_notes(&mut self, f: Field, change: &Change) -> Result<()> {
        self.editable()?;
        self.release()?;
        let picked = self.picked_notes();
        ensure!(!picked.is_empty(), "Select notes first");
        let roll = &self.midi.roll;
        let mut notes: Vec<Note> = roll.notes().to_vec();
        let end = roll.ticks();
        let flags: Vec<bool> = (0..notes.len()).map(|i| roll.picked(i)).collect();
        let step =
            |now: i64, d: i32, by: i64, low: i64, high: i64| (now + d as i64 * by).clamp(low, high);
        let lead = notes[picked[0]].ops.occurrence;
        let meters = &roll.meters;
        let ticks = |t: &str, usual: &str, at: u32| -> Result<f64> {
            let bar = meters.sizes(at).0 as f64 / session::PPQ as f64;
            match span(t, usual, bar)? {
                Span::Beats(n) => Ok(n * session::PPQ as f64),
                Span::Frames(_) => anyhow::bail!("Type beats, bars or ticks"),
            }
        };
        for i in picked {
            let n = &mut notes[i];
            let set = |t: &str, low: f64, high: f64| -> Result<i64> {
                Ok(number(t)?.0.round().clamp(low, high) as i64)
            };
            match (f, change) {
                // Hits of a layer keep to their drum.
                (Field::Pitch, _) if roll::deck::is_hit(n) => {}
                (Field::Pitch, Change::Set(t)) => n.key = key(t)?,
                (Field::Pitch, Change::Add(t)) => {
                    let (x, unit) = number(t)?;
                    let by = if unit.starts_with("oct") { 12. } else { 1. };
                    n.key = (n.key as f64 + (x * by).round()).clamp(0., 127.) as u8;
                }
                (Field::Pitch, Change::Step(d, fine)) => {
                    // Shift is an octave, as in the piano roll.
                    let by = if *fine { 12 } else { 1 };
                    n.key = step(n.key as i64, *d, by, 0, 127) as u8;
                }
                (Field::Velocity, Change::Set(t)) => n.velocity = set(t, 1., 127.)? as u8,
                (Field::Velocity, Change::Add(t)) => {
                    let (x, unit) = number(t)?;
                    let now = n.velocity as f64;
                    // Percent of what each has, so that accents stay.
                    let to = if unit == "%" { now * x / 100. } else { now + x };
                    n.velocity = to.round().clamp(1., 127.) as u8;
                }
                (Field::Velocity, Change::Step(d, fine)) => {
                    let by = if *fine { 1 } else { 8 };
                    n.velocity = step(n.velocity as i64, *d, by, 1, 127) as u8;
                }
                (Field::At, Change::Set(t)) => {
                    let (x, unit) = number(t)?;
                    let tick = if unit.starts_with("tick") {
                        x as i64
                    } else {
                        let p: Vec<i64> = t
                            .split('.')
                            .map(|p| p.trim().parse().context("Type a place such as 1.3.1"))
                            .collect::<Result<_>>()?;
                        ensure!(p.iter().all(|p| *p > 0), "Type a place such as 1.3.1");
                        let part = |k: usize| p.get(k).map_or(0, |v| v - 1);
                        self.midi.roll.meters.start(part(0), part(1))
                            + part(2) * session::STEP as i64
                    };
                    n.tick = tick.clamp(0, (end - n.len.min(end)) as i64) as u32;
                }
                (Field::At, Change::Add(t)) => {
                    let last = (end - n.len.min(end)) as f64;
                    let by = ticks(t, "beats", n.tick)?;
                    n.tick = (n.tick as f64 + by).round().clamp(0., last) as u32;
                }
                (Field::At, Change::Step(d, fine)) => {
                    let by = if *fine { 5 } else { session::STEP as i64 };
                    let last = (end - n.len.min(end)) as i64;
                    n.tick = step(n.tick as i64, *d, by, 0, last) as u32;
                }
                (Field::For, Change::Set(t)) => {
                    let (x, unit) = number(t)?;
                    let x = if unit.starts_with("beat") {
                        x * session::PPQ as f64
                    } else {
                        x
                    };
                    n.len = (x.round() as i64).clamp(1, (end - n.tick) as i64) as u32;
                }
                (Field::For, Change::Add(t)) => {
                    let by = ticks(t, "ticks", n.tick)?;
                    let most = (end - n.tick) as f64;
                    n.len = (n.len as f64 + by).round().clamp(1., most) as u32;
                }
                (Field::For, Change::Step(d, fine)) => {
                    let by = if *fine { 5 } else { session::STEP as i64 };
                    n.len = step(n.len as i64, *d, by, 1, (end - n.tick) as i64) as u32;
                }
                (Field::Chance, Change::Set(t)) => n.ops.chance = set(t, 0., 100.)? as u8,
                (Field::Chance, Change::Add(t)) => {
                    let to = n.ops.chance as f64 + number(t)?.0;
                    n.ops.chance = to.round().clamp(0., 100.) as u8;
                }
                (Field::Chance, Change::Step(d, fine)) => {
                    let by = if *fine { 1 } else { 10 };
                    n.ops.chance = step(n.ops.chance as i64, *d, by, 0, 100) as u8;
                }
                (Field::Repeats, _) => {
                    let to = match change {
                        Change::Set(t) => set(t, 1., 64.)?,
                        Change::Add(t) => {
                            let to = n.ops.repeats as f64 + number(t)?.0;
                            to.round().clamp(1., 64.) as i64
                        }
                        Change::Step(d, _) => n.ops.repeats as i64 + *d as i64,
                    };
                    // One at a time, as the operators page does, so its limits hold.
                    while (n.ops.repeats as i64) != to {
                        let before = n.ops.repeats;
                        let d = if to > before as i64 { 1 } else { -1 };
                        Operate::Repeats(d).apply(&mut n.ops)?;
                        if n.ops.repeats == before {
                            break;
                        }
                    }
                }
                (Field::When, Change::Step(d, _)) => {
                    let all = Occurrence::ALL;
                    n.ops.occurrence = choices::turn(&all, &lead, *d, |o| o.name())?;
                }
                (Field::Sent, Change::Set(t)) => n.ops.channel = set(t, 1., 16.)? as u8 - 1,
                (Field::Sent, Change::Add(t)) => {
                    let to = n.ops.channel as f64 + number(t)?.0;
                    n.ops.channel = to.round().clamp(0., 15.) as u8;
                }
                (Field::Sent, Change::Step(d, _)) => {
                    n.ops.channel = step(n.ops.channel as i64, *d, 1, 0, 15) as u8;
                }
                (Field::NoteMute, Change::Set(t)) => n.ops.mute = switch(t)?,
                (Field::NoteMute, Change::Step(d, _)) => n.ops.mute ^= d % 2 != 0,
                _ => {}
            }
        }
        // Notes are kept in order, and the selection goes with them.
        let mut all: Vec<(Note, bool)> = notes.into_iter().zip(flags).collect();
        all.sort_by_key(|n| roll::deck::order(&n.0));
        let (notes, picked) = all.into_iter().unzip();
        let label = self.inspect_label(f);
        let edit = roll::Edit {
            notes,
            picked,
            bars: end / session::BAR,
            cursor: self.midi.roll.cursor,
            label,
        };
        self.roll_apply(edit)
    }
}

#[cfg(test)]
#[path = "inspector_tests.rs"]
mod tests;
