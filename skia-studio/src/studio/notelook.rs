// SPDX-License-Identifier: GPL-3.0-or-later
//! What the colours of notes say, and what lies behind them. Each window
//! remembers its own choice, with its tools. Nothing here is in the project.
//!
//! A note carries a channel of its own, mostly the first. It goes out on the one of its
//! track, unless a note effect of the track sends it to another.
use super::*;
use crate::{
    session::{
        control,
        notefx::{nest::layer, Device, Kind},
        rig, Note, Track,
    },
    theme::*,
};

#[cfg(test)]
#[path = "notelook_tests.rs"]
mod tests;

/// What tells notes apart by their colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tint {
    /// The colour of the clip or its track.
    #[default]
    Clip,
    Channel,
    /// The same in every octave.
    Pitch,
    Velocity,
    /// The layer or pad that a note plays.
    Layer,
}
impl Tint {
    pub const ALL: [Self; 5] = [
        Self::Clip,
        Self::Channel,
        Self::Pitch,
        Self::Velocity,
        Self::Layer,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Clip => "Clip",
            Self::Channel => "Channel",
            Self::Pitch => "Pitch class",
            Self::Velocity => "Velocity",
            Self::Layer => "Layer or pad",
        }
    }
    pub fn next(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as i32;
        Self::ALL[(at + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// How a window shows notes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct NoteLook {
    pub tint: Tint,
    /// The names of the colours stand above the notes.
    pub legend: bool,
    /// Sound that lies behind them on the piano roll.
    pub behind: midi::behind::Behind,
}
impl Default for NoteLook {
    fn default() -> Self {
        Self {
            tint: Tint::Clip,
            legend: true,
            behind: Default::default(),
        }
    }
}

/// Colours with a number. After the last one they begin again.
pub const HUES: [u32; 16] = [
    NOTE_1, NOTE_2, NOTE_3, NOTE_4, NOTE_5, NOTE_6, NOTE_7, NOTE_8, NOTE_9, NOTE_10, NOTE_11,
    NOTE_12, NOTE_13, NOTE_14, NOTE_15, NOTE_16,
];
/// From the softest note to the loudest.
const LEVELS: [u32; 5] = [NOTE_9, NOTE_6, NOTE_4, NOTE_2, NOTE_1];

/// The colour of a number. Those that follow each other are far apart.
pub fn numbered(n: u16) -> u32 {
    let n = usize::from(n) % HUES.len();
    match n < 12 {
        true => HUES[n * 7 % 12],
        false => HUES[n],
    }
}
pub fn leveled(velocity: u8) -> u32 {
    let at = f32::from(velocity.clamp(1, 127) - 1) / 126. * (LEVELS.len() - 1) as f32;
    let i = (at as usize).min(LEVELS.len() - 2);
    mix(LEVELS[i], LEVELS[i + 1], at - i as f32)
}

/// Where the notes of a track go, by key and velocity.
#[derive(Clone, Debug, PartialEq)]
enum Places {
    None,
    /// Pads from this key on. Without an end every key is one.
    Pads(u8, Option<u8>),
    /// A kit with a pad for every note.
    Kit(u8),
    /// Lowest and highest key, softest and loudest note, and the number.
    Cells(Vec<([u8; 4], u16)>),
}
fn plays(d: &&Device) -> bool {
    d.plays()
}
/// A layer of note effects takes these notes.
fn bounds(d: &Device) -> [u8; 4] {
    [layer::LOW, layer::HIGH, layer::SOFT, layer::LOUD].map(|i| d.get(i).clamp(0, 127) as u8)
}
fn inside(b: &[u8; 4], n: &Note) -> bool {
    (b[0]..=b[1]).contains(&n.key) && (b[2]..=b[3]).contains(&n.velocity)
}
fn chain(t: &Track) -> &[Device] {
    t.lane.sequence.as_ref().map_or(&[], |s| &s.fx.0)
}
impl Places {
    fn of(t: &Track) -> Self {
        let l = &t.lane;
        let Some(s) = &l.sequence else {
            return Self::None;
        };
        if let Some(p) = s.patch.as_deref().filter(|_| s.percussive()) {
            return Self::Kit(p.base());
        }
        if s.percussive() {
            return Self::Pads(0, None);
        }
        let numbered = |all: Vec<[u8; 4]>| {
            let all = all.into_iter().enumerate();
            Self::Cells(all.map(|(i, b)| (b, i as u16)).collect())
        };
        if let Some(r) = l.rig.as_ref().filter(|r| r.plays() && !r.cells.is_empty()) {
            return numbered(r.cells.iter().map(|c| c.bounds).collect());
        }
        let layered = |d: &&Device| matches!(d.kind, Kind::Layers | Kind::Selector);
        if let Some(d) = s.fx.0.iter().filter(plays).find(layered) {
            return numbered(d.inside().iter().map(bounds).collect());
        }
        if !s.pads.is_empty() {
            let root = s.sample.map_or(0, |s| s.root);
            return Self::Pads(root, Some(s.pads.len().min(128) as u8));
        }
        let zones = s.patch.as_deref().map_or(&[][..], |p| &p.zones);
        match zones.is_empty() {
            true => Self::None,
            false => numbered(
                zones
                    .iter()
                    .map(|z| [z.low, z.high, z.soft, z.loud])
                    .collect(),
            ),
        }
    }
    /// The first that takes the note.
    fn find(&self, n: &Note) -> Option<u16> {
        match self {
            Self::None => None,
            Self::Kit(base) => Some(crate::audio::instruments::key_pad(*base, n.key) as u16),
            Self::Pads(base, count) => {
                let i = n.key.checked_sub(*base)?;
                count.is_none_or(|c| i < c).then_some(i.into())
            }
            Self::Cells(all) => all.iter().find(|c| inside(&c.0, n)).map(|c| c.1),
        }
    }
    fn name(t: &Track, n: &Note, i: u16) -> String {
        let l = &t.lane;
        let i = usize::from(i);
        let from_one = |what: &str| format!("{what} {}", i + 1);
        let Some(s) = &l.sequence else {
            return from_one("Layer");
        };
        if s.percussive() {
            return crate::workspace::hit_name(t, n.key).unwrap_or_else(|| from_one("Pad"));
        }
        let cells = l.rig.as_ref().filter(|r| r.plays());
        if let Some(c) = cells.and_then(|r| r.cells.get(i)) {
            return match c.lane.name.is_empty() {
                true => from_one(rig_word(cells.map(|r| r.kind))),
                false => c.title().into(),
            };
        }
        let layered = |d: &&Device| matches!(d.kind, Kind::Layers | Kind::Selector);
        if let Some(d) = s.fx.0.iter().filter(plays).find(layered) {
            return d
                .inside()
                .get(i)
                .map_or_else(|| from_one("Layer"), |d| d.numbered(i));
        }
        if !s.pads.is_empty() {
            return from_one("Slice");
        }
        let zone = s.patch.as_deref().and_then(|p| p.zones.get(i));
        match zone.filter(|z| !z.name.is_empty()) {
            Some(z) => z.name.clone(),
            None => from_one("Zone"),
        }
    }
}
fn rig_word(kind: Option<rig::Kind>) -> &'static str {
    match kind {
        Some(rig::Kind::Corners) => "Corner",
        _ => "Layer",
    }
}
/// The channel of a note behind these effects, from zero.
fn sent(all: &[Device], n: &Note, mut channel: i16) -> i16 {
    for d in all.iter().filter(plays) {
        channel = match d.kind {
            Kind::ChannelMap if d.get(0) == 0 || d.get(0) - 1 == channel => d.get(1) - 1,
            Kind::Group => sent(d.inside(), n, channel),
            Kind::Layers | Kind::Selector => {
                let mut layers = d.inside().iter().filter(plays);
                let own = layers.find(|l| inside(&bounds(l), n));
                own.map_or(channel, |l| sent(l.inside(), n, channel))
            }
            _ => channel,
        };
    }
    channel
}

/// The colours of the notes of one track.
pub struct Ink<'a> {
    tint: Tint,
    track: Option<&'a Track>,
    base: u32,
    out: Option<&'a control::Output>,
    places: Places,
}
impl<'a> Ink<'a> {
    pub fn new(tint: Tint, track: Option<&'a Track>, base: u32) -> Self {
        Self {
            tint,
            track,
            base,
            out: track.and_then(|t| t.lane.midi.output.as_ref()),
            places: match track.filter(|_| tint == Tint::Layer) {
                Some(t) => Places::of(t),
                None => Places::None,
            },
        }
    }
    pub fn plain(&self) -> bool {
        self.tint == Tint::Clip
    }
    /// What the colour stands for, as a number.
    pub fn sort(&self, n: &Note) -> Option<u16> {
        match self.tint {
            Tint::Clip | Tint::Velocity => None,
            Tint::Pitch => Some(u16::from(n.key % 12)),
            Tint::Channel => Some(match self.out {
                Some(o) => o.channel.into(),
                None => {
                    let own = i16::from(n.ops.channel);
                    sent(self.track.map_or(&[], chain), n, own).clamp(0, 15) as u16
                }
            }),
            Tint::Layer => self.places.find(n),
        }
    }
    pub fn of(&self, n: &Note) -> u32 {
        match self.tint {
            Tint::Clip => self.base,
            Tint::Velocity => leveled(n.velocity),
            _ => self.sort(n).map_or(NEUTRAL_HUE, numbered),
        }
    }
    /// The name of its colour.
    pub fn name(&self, n: &Note) -> String {
        let Some(i) = self.sort(n) else {
            return match self.tint {
                Tint::Layer => "No layer".into(),
                _ => String::new(),
            };
        };
        match (self.tint, self.track) {
            (Tint::Channel, _) => format!("Channel {}", i + 1),
            (Tint::Layer, Some(t)) => Places::name(t, n, i),
            _ => String::new(),
        }
    }
}

impl Studio {
    /// How this window shows notes.
    pub fn note_look(&self) -> &NoteLook {
        &self.midi.roll.tools.look
    }
    pub(super) fn note_tint(&mut self, d: i32) -> Result<()> {
        let look = &mut self.midi.roll.tools.look;
        look.tint = look.tint.next(d);
        self.status = format!("Colors of notes by   •   {}", look.tint.name());
        Ok(())
    }
    pub(super) fn note_legend(&mut self) -> Result<()> {
        let look = &mut self.midi.roll.tools.look;
        look.legend = !look.legend;
        self.status = match (look.legend, look.tint) {
            (false, _) => "The colors of notes are not named",
            (_, Tint::Clip) => "Names of colors   •   Shown once they stand for something",
            _ => "Names of colors above the notes",
        }
        .into();
        Ok(())
    }
}

/// Commands for windows that show notes only small.
#[rustfmt::skip]
pub(super) fn commands(r: &mut commands::Rows) {
    use commands::Run::Call;
    r.add("view.note-colors", &[], "Next colors of notes", "Color notes in this window like their clip, or by channel, pitch class, velocity, layer or pad", Call(|a| a.note_tint(1)));
    r.add("view.note-colors-back", &[], "Previous colors of notes", "Go back to the choice before for the colors of notes in this window", Call(|a| a.note_tint(-1)));
}
