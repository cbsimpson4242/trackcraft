// SPDX-License-Identifier: GPL-3.0-or-later
//! Controllers and MIDI connections as a project keeps them: what moves which
//! parameter, pages of remote controls, and where the notes of a track come
//! from and go to.
use super::LiveMidi;
use crate::lang::say;
use crate::audio::automation::Param;
use serde::{Deserialize, Serialize};

pub mod strips;
pub mod tags;
pub use strips::{Strip, Whose};

/// Most mappings in one place.
pub const MAX_MAPPINGS: usize = 1024;
/// Controls on one page of remote controls, and most pages of one device. The
/// largest patch has room for all of its settings.
pub const SLOTS: usize = 8;
pub const MAX_PAGES: usize = 4096;

fn is_default<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}
fn yes(x: &f32) -> bool {
    *x == 1.
}
fn one() -> f32 {
    1.
}

// --------------------------------------------------------------- mappings

/// What a control sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Signal {
    /// A controller of seven bits.
    Cc(u8),
    /// A pair of controllers with fourteen, named by the first.
    Fine(u8),
    Nrpn(u16),
    Bend,
    /// Channel pressure.
    Pressure,
    Note(u8),
}
impl Signal {
    pub fn valid(self) -> bool {
        match self {
            Self::Cc(n) => n < 120,
            Self::Fine(n) => n < 32,
            Self::Nrpn(n) => n < 1 << 14,
            Self::Note(n) => n < 128,
            Self::Bend | Self::Pressure => true,
        }
    }
    pub fn name(self) -> String {
        match self {
            Self::Cc(n) => format!("CC {n}"),
            Self::Fine(n) => format!("CC {n}+{}", n + 32),
            Self::Nrpn(n) => format!("NRPN {n}"),
            Self::Bend => say("Pitch bend").into(),
            Self::Pressure => say("Pressure").into(),
            Self::Note(n) => told!("Note {n}", n),
        }
    }
}
/// How the values of a control are meant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reading {
    /// A position.
    #[default]
    Absolute,
    /// Steps: 1 up and 127 down, 65 and 63, or 1 and 65.
    Twos,
    Offset,
    Signed,
    /// Each press changes sides, or it only holds while pressed.
    Toggle,
    Hold,
}
impl Reading {
    pub const ALL: [Self; 6] = [
        Self::Absolute,
        Self::Twos,
        Self::Offset,
        Self::Signed,
        Self::Toggle,
        Self::Hold,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Absolute => "Absolute",
            Self::Twos => "Relative 1/127",
            Self::Offset => "Relative 65/63",
            Self::Signed => "Relative 1/65",
            Self::Toggle => "Toggle",
            Self::Hold => "Hold",
        }
    }
    /// Steps of a relative control. None for any other.
    pub fn steps(self, value: u8) -> Option<i32> {
        let v = value as i32;
        Some(match self {
            Self::Twos if v < 64 => v,
            Self::Twos => v - 128,
            Self::Offset => v - 64,
            Self::Signed if v < 64 => v,
            Self::Signed => 64 - v,
            _ => return None,
        })
    }
}
/// What happens while a control and its parameter are apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Takeover {
    /// The parameter jumps to the control.
    Jump,
    /// Nothing moves until the control passes the parameter.
    #[default]
    Pickup,
    /// Both move, faster or slower, until they meet at an end.
    Scale,
}
impl Takeover {
    pub const ALL: [Self; 3] = [Self::Jump, Self::Pickup, Self::Scale];
    pub fn name(self) -> &'static str {
        match self {
            Self::Jump => "Jump",
            Self::Pickup => "Pick up",
            Self::Scale => "Scale",
        }
    }
}

/// Where a message has to come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The lasting name of a port. Empty for any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub port: String,
    /// Counted from zero. None for any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    pub signal: Signal,
}
/// What a control moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Goal {
    /// A parameter of whichever track is selected.
    Selected(Param),
    /// A parameter of one track, by the identity it keeps, or of one bus.
    Track(u16, Param),
    Bus(u16, Param),
    Master,
    /// One of the eight controls of the page that is shown for the device in
    /// focus.
    Remote(u8),
    /// Any registered action.
    Command(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub from: Source,
    #[serde(default, skip_serializing_if = "is_default")]
    pub reading: Reading,
    #[serde(default, skip_serializing_if = "is_default")]
    pub takeover: Takeover,
    pub to: Goal,
    /// What the ends of the control stand for, 0 to 1 of the parameter.
    #[serde(default, skip_serializing_if = "is_default")]
    pub low: f32,
    #[serde(default = "one", skip_serializing_if = "yes")]
    pub high: f32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub invert: bool,
    /// The parameter's name when it was last known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}
impl Mapping {
    pub fn new(from: Source, to: Goal) -> Self {
        Self {
            from,
            reading: Reading::Absolute,
            takeover: Takeover::default(),
            to,
            low: 0.,
            high: 1.,
            invert: false,
            label: String::new(),
        }
    }
    pub fn valid(&self) -> bool {
        let part = |x: f32| (0. ..=1.).contains(&x);
        self.from.signal.valid()
            && self.from.channel.is_none_or(|c| c < 16)
            && self.from.port.chars().count() <= 200
            && part(self.low)
            && part(self.high)
            && self.label.chars().count() <= 200
            && match &self.to {
                Goal::Remote(n) => (*n as usize) < SLOTS,
                Goal::Command(id) => id.len() <= 200,
                _ => true,
            }
    }
    /// The parameter's value for a position of the control, and back.
    pub fn value(&self, x: f32) -> f32 {
        let x = if self.invert { 1. - x } else { x };
        self.low + (self.high - self.low) * x.clamp(0., 1.)
    }
    pub fn position(&self, value: f32) -> f32 {
        let span = self.high - self.low;
        let x = if span.abs() < 1e-6 {
            0.
        } else {
            ((value - self.low) / span).clamp(0., 1.)
        };
        if self.invert {
            1. - x
        } else {
            x
        }
    }
}
pub fn valid(all: &[Mapping]) -> bool {
    all.len() <= MAX_MAPPINGS && all.iter().all(Mapping::valid)
}

// --------------------------------------------------------- remote controls

/// A named place for a knob.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// Empty to use the parameter's own name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub param: Param,
    /// Whose setting it is, where the page reaches further than what it belongs
    /// to. Only pages of folders and of the project do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Whose>,
}
impl Slot {
    pub fn new(param: Param) -> Self {
        Self {
            name: String::new(),
            param,
            of: None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Page {
    /// The module of a rack it belongs to. Zero for the whole device.
    #[serde(skip_serializing_if = "is_default")]
    pub module: u16,
    pub name: String,
    pub slots: [Option<Slot>; SLOTS],
    /// Words that it is found by, in small letters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}
/// Pages that a device brings along, wherever it goes. Empty while it has the
/// ones that are made for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Book(pub Vec<Page>);
impl Book {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn valid(&self) -> bool {
        self.0.len() <= MAX_PAGES
            && self.0.iter().all(|p| {
                let slots = p.slots.iter().flatten();
                p.name.chars().count() <= 80
                    && tags::valid(&p.tags)
                    && slots.into_iter().all(|s| s.name.chars().count() <= 80)
            })
    }
}

// ------------------------------------------------------------- one track

/// Which notes a track listens to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    /// The lasting name of a port, or every one that is open for notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// Counted from zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    #[serde(skip_serializing_if = "is_default")]
    pub off: bool,
    /// The lowest and the highest key that it takes, or all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<[u8; 2]>,
    /// The softest and the loudest velocity, or any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<[u8; 2]>,
}
impl Input {
    pub const KEYS: [u8; 2] = [0, 127];
    pub const FORCE: [u8; 2] = [1, 127];
    /// Whether a message is for this track, both while it is played live and
    /// when it is recorded. `port` is None for keys of the program itself, which
    /// have neither a port nor a channel.
    pub fn hears(&self, port: Option<&str>, m: LiveMidi) -> bool {
        let from = port.is_none_or(|port| {
            !self.off
                && self.port.as_ref().is_none_or(|p| p == port)
                && self.channel.is_none_or(|c| c == m.channel() & 15)
        });
        from && self.takes(m)
    }
    /// Whether a note is in the ranges of this track. What is about a key goes
    /// with the key, whatever its velocity was: nothing comes of it where the
    /// key was not struck. What is about a whole channel goes everywhere.
    pub fn takes(&self, m: LiveMidi) -> bool {
        let within = |all: Option<[u8; 2]>, x: u8| all.is_none_or(|[a, b]| (a..=b).contains(&x));
        match m {
            LiveMidi::On {
                key,
                velocity: velocity @ 1..,
                ..
            } => within(self.keys, key) && within(self.force, velocity),
            LiveMidi::On { key, .. }
            | LiveMidi::Off { key, .. }
            | LiveMidi::Lift { key, .. }
            | LiveMidi::Express { key, .. }
            | LiveMidi::Pressure { key: Some(key), .. } => within(self.keys, key),
            _ => true,
        }
    }
    /// Whether it leaves some keys or velocities to others.
    pub fn part(&self) -> bool {
        self.keys.is_some() || self.force.is_some()
    }
    fn valid(&self) -> bool {
        let range = |all: Option<[u8; 2]>, [low, high]: [u8; 2]| {
            all.is_none_or(|[a, b]| low <= a && a <= b && b <= high)
        };
        self.channel.is_none_or(|c| c < 16)
            && range(self.keys, Self::KEYS)
            && range(self.force, Self::FORCE)
    }
}
/// An instrument outside of the computer that plays the notes of a track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Output {
    /// The lasting name of a port.
    pub port: String,
    /// Counted from zero.
    pub channel: u8,
    /// Member channels of an MPE zone to spread the notes over. Zero plays
    /// them all on one channel.
    #[serde(skip_serializing_if = "is_default")]
    pub members: u8,
    /// Semitones the instrument bends for a full wheel.
    pub bend: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank: Option<u16>,
    /// Controllers with their resting values. They are parameters of the
    /// track, so curves and knobs can move them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<(u8, u8)>,
    /// Where its sound comes back: 0 for the first pair of inputs, or one
    /// input counted from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<u8>,
    #[serde(skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            port: String::new(),
            channel: 0,
            members: 0,
            bend: 2,
            program: None,
            bank: None,
            controls: vec![],
            audio: None,
            remotes: Book::default(),
        }
    }
}
/// The MIDI connections of a track.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Midi {
    #[serde(skip_serializing_if = "is_default")]
    pub input: Input,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Output>,
}
impl Midi {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.input.valid()
            && self.output.as_ref().is_none_or(|o| {
                o.channel < 16
                    && o.members <= 15
                    && (1..=96).contains(&o.bend)
                    && o.program.is_none_or(|p| p < 128)
                    && o.bank.is_none_or(|b| b < 1 << 14)
                    && o.audio.is_none_or(|a| a <= 16)
                    && o.controls.len() <= 128
                    && o.remotes.valid()
                    && o.controls.iter().all(|c| c.0 < 120 && c.1 < 128)
                    && o.controls
                        .iter()
                        .enumerate()
                        .all(|(i, c)| o.controls[..i].iter().all(|x| x.0 != c.0))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_encodings_count_both_ways() {
        let read = |r: Reading, v: [u8; 4]| v.map(|v| r.steps(v).unwrap());
        assert_eq!(read(Reading::Twos, [1, 5, 127, 123]), [1, 5, -1, -5]);
        assert_eq!(read(Reading::Offset, [65, 69, 63, 59]), [1, 5, -1, -5]);
        assert_eq!(read(Reading::Signed, [1, 5, 65, 69]), [1, 5, -1, -5]);
        assert_eq!(Reading::Absolute.steps(1), None);
    }

    #[test]
    fn a_track_takes_its_part_of_the_keyboard() -> anyhow::Result<()> {
        let on = |channel, key, velocity| LiveMidi::On {
            channel,
            key,
            velocity,
        };
        let all = Input::default();
        assert!(all.hears(Some("Keys"), on(3, 0, 1)) && all.hears(None, on(0, 127, 127)));
        assert_eq!(serde_json::to_string(&all)?, "{}");
        let part = Input {
            channel: Some(3),
            keys: Some([48, 59]),
            force: Some([1, 80]),
            ..all
        };
        let hears = |m| part.hears(Some("Keys"), m);
        assert!(hears(on(3, 48, 80)) && hears(on(19, 59, 1)));
        for m in [on(2, 48, 80), on(3, 47, 80), on(3, 60, 80), on(3, 48, 81)] {
            assert!(!hears(m), "{m:?}");
        }
        // The program's own keys have no channel.
        assert!(part.hears(None, on(2, 48, 80)) && !part.hears(None, on(2, 60, 80)));
        // A key comes up whatever its velocity was, and a wheel is for all.
        assert!(hears(LiveMidi::Off { channel: 3, key: 50 }));
        assert!(!hears(LiveMidi::Off { channel: 3, key: 60 }));
        assert!(hears(LiveMidi::Bend { channel: 3, value: 9 }));
        let text = serde_json::to_string(&part)?;
        assert_eq!(text, r#"{"channel":3,"keys":[48,59],"force":[1,80]}"#);
        assert_eq!(serde_json::from_str::<Input>(&text)?, part);
        let mut midi = Midi::default();
        for (keys, force, good) in [
            (Some([0, 127]), Some([1, 127]), true),
            (Some([5, 5]), None, true),
            (Some([6, 5]), None, false),
            (Some([0, 128]), None, false),
            (None, Some([0, 9]), false),
        ] {
            (midi.input.keys, midi.input.force) = (keys, force);
            assert_eq!(midi.valid(), good, "{keys:?} {force:?}");
        }
        Ok(())
    }

    #[test]
    fn a_range_can_be_part_of_a_parameter_and_run_backwards() {
        let from = Source {
            port: String::new(),
            channel: None,
            signal: Signal::Cc(1),
        };
        let mut m = Mapping::new(from, Goal::Master);
        (m.low, m.high) = (0.2, 0.6);
        assert!((m.value(0.5) - 0.4).abs() < 1e-6 && (m.position(0.4) - 0.5).abs() < 1e-6);
        assert_eq!(m.position(0.9), 1.);
        m.invert = true;
        assert!((m.value(0.) - 0.6).abs() < 1e-6 && (m.position(0.6)).abs() < 1e-6);
        // The same by swapping the ends.
        (m.low, m.high, m.invert) = (0.6, 0.2, false);
        assert!((m.value(0.) - 0.6).abs() < 1e-6 && (m.position(0.6)).abs() < 1e-6);
        assert!(m.valid());
        m.high = f32::NAN;
        assert!(!m.valid());
    }

    #[test]
    fn mappings_are_stored_briefly_and_come_back() -> anyhow::Result<()> {
        let from = Source {
            port: "Keys:0".into(),
            channel: Some(2),
            signal: Signal::Nrpn(1000),
        };
        let mut m = Mapping::new(from, Goal::Track(3, Param::Send(2)));
        let text = serde_json::to_string(&m)?;
        assert_eq!(
            text,
            r#"{"from":{"port":"Keys:0","channel":2,"signal":{"nrpn":1000}},"to":{"track":[3,{"Send":2}]}}"#
        );
        assert_eq!(serde_json::from_str::<Mapping>(&text)?, m);
        (m.reading, m.takeover, m.invert) = (Reading::Signed, Takeover::Scale, true);
        let text = serde_json::to_string(&m)?;
        assert_eq!(serde_json::from_str::<Mapping>(&text)?, m);
        Ok(())
    }
}
