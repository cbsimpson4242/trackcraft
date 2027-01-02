// SPDX-License-Identifier: GPL-3.0-or-later
//! Controller profiles: files that say what a device sends, what that does and
//! which lights answer. Some are built in, and the user's own are in
//! `controllers` in the settings folder. `profiles/example.json` explains the
//! format to whoever writes one.
use crate::session::{
    control::{self, Mapping, Reading, Signal, Takeover},
    LiveMidi,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, path::Path, sync::Arc};

pub const FORMAT: u64 = 1;
/// Largest file that is read, and most controls in it.
const MAX_FILE: u64 = 1 << 20;
const MAX_CONTROLS: usize = 2048;
/// Tracks in the window that a surface is on.
pub const WINDOW: usize = 8;

const BUILT_IN: [&str; 4] = [
    include_str!("profiles/keyboard.json"),
    include_str!("profiles/grid.json"),
    include_str!("profiles/scenes.json"),
    include_str!("profiles/motors.json"),
];
/// Built-in profiles that had another name once, and their names of today.
/// Settings, files of the user and learned knobs may still have the older one.
const OLDER: [(&str, &str); 1] = [("Mackie Control", "Surface with 8 motor faders")];
/// The name that a profile has today.
pub fn today(name: &str) -> &str {
    let older = OLDER.iter().find(|(old, _)| *old == name);
    older.map_or(name, |(_, new)| new)
}
/// The commented file that is written for the user to start from.
pub const EXAMPLE: &str = include_str!("profiles/example.json");

/// Tracks of the window, by strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strip {
    Volume,
    Pan,
    /// By position among the sends of a track.
    Send(u8),
    Mute,
    Solo,
    Arm,
    Select,
}
/// What a control does. A number is its place in the window or on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    Play,
    Stop,
    Record,
    Loop,
    Click,
    Undo,
    Redo,
    Jog,
    Master,
    Track(Strip, u8),
    /// Move the window by so many tracks.
    Bank(i8),
    Remote(u8),
    Page(i8),
    Device(i8),
    /// A scene of the window, or of the whole project.
    Scene(u8),
    SceneAt(u8),
    StopTrack(u8),
    StopAll,
    /// Move the grid by so many tracks and scenes.
    Grid(i8, i8),
    /// While it is held, pads launch the second way.
    Second,
    Command(String),
}
impl Deed {
    fn parse(name: &str, i: u8) -> Option<Self> {
        if let Some(id) = name.strip_prefix("command.") {
            return Some(Self::Command(id.into()));
        }
        if let Some(n) = name.strip_prefix("track.send.") {
            let n: u8 = n.parse().ok().filter(|n| (1..=crate::audio::routing::MAX_SENDS as u8).contains(n))?;
            return Some(Self::Track(Strip::Send(n - 1), i));
        }
        let one = 1;
        Some(match name {
            "transport.play" => Self::Play,
            "transport.stop" => Self::Stop,
            "transport.record" => Self::Record,
            "transport.loop" => Self::Loop,
            "transport.click" => Self::Click,
            "edit.undo" => Self::Undo,
            "edit.redo" => Self::Redo,
            "jog" => Self::Jog,
            "master.volume" => Self::Master,
            "track.volume" => Self::Track(Strip::Volume, i),
            "track.pan" => Self::Track(Strip::Pan, i),
            "track.mute" => Self::Track(Strip::Mute, i),
            "track.solo" => Self::Track(Strip::Solo, i),
            "track.arm" => Self::Track(Strip::Arm, i),
            "track.select" => Self::Track(Strip::Select, i),
            "bank.next" => Self::Bank(WINDOW as i8),
            "bank.previous" => Self::Bank(-(WINDOW as i8)),
            "bank.right" => Self::Bank(one),
            "bank.left" => Self::Bank(-one),
            "remote.value" => Self::Remote(i),
            "remote.next" => Self::Page(one),
            "remote.previous" => Self::Page(-one),
            "device.next" => Self::Device(one),
            "device.previous" => Self::Device(-one),
            "scene.launch" => Self::SceneAt(i),
            "grid.scene" => Self::Scene(i),
            "grid.stop" => Self::StopTrack(i),
            "grid.stop-all" => Self::StopAll,
            "grid.second" => Self::Second,
            "grid.left" => Self::Grid(-one, 0),
            "grid.right" => Self::Grid(one, 0),
            "grid.up" => Self::Grid(0, -one),
            "grid.down" => Self::Grid(0, one),
            _ => return None,
        })
    }
    /// Turned rather than pressed.
    pub fn continuous(&self) -> bool {
        matches!(
            self,
            Self::Jog
                | Self::Master
                | Self::Remote(_)
                | Self::Track(Strip::Volume | Strip::Pan | Strip::Send(_), _)
        )
    }
}

/// A message as a file names it. Channels count from 1 there and from 0 here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Send {
    pub signal: Signal,
    pub channel: Option<u8>,
}
impl Send {
    fn read(v: &Value) -> Result<Self> {
        let map = v.as_object().context("\"send\" has to name a message")?;
        let channel = |v: &Value| -> Result<u8> {
            let n = v.as_u64().filter(|n| (1..=16).contains(n));
            Ok(n.context("Channels go from 1 to 16")? as u8 - 1)
        };
        let mut own = map.get("channel").map(channel).transpose()?;
        let mut signal = None;
        for (name, v) in map {
            let n = v.as_u64().and_then(|n| u16::try_from(n).ok());
            signal = Some(match (name.as_str(), n) {
                ("channel", _) => continue,
                ("cc", Some(n)) if n < 120 => Signal::Cc(n as u8),
                ("fine", Some(n)) if n < 32 => Signal::Fine(n as u8),
                ("note", Some(n)) if n < 128 => Signal::Note(n as u8),
                ("nrpn", Some(n)) if n < 1 << 14 => Signal::Nrpn(n),
                ("bend" | "pressure", _) => {
                    own = Some(channel(v)?);
                    if name == "bend" {
                        Signal::Bend
                    } else {
                        Signal::Pressure
                    }
                }
                _ => anyhow::bail!("Unknown message {name}: {v}"),
            });
        }
        Ok(Self {
            signal: signal.context("\"send\" has to name a message")?,
            channel: own,
        })
    }
    /// The same message so many places further.
    fn moved(self, by: i32, channels: bool) -> Option<Self> {
        let mut out = self;
        if channels {
            let to = self.channel.unwrap_or(0) as i32 + by;
            out.channel = Some(u8::try_from(to).ok().filter(|c| *c < 16)?);
            return Some(out);
        }
        let to = |n: i32| u8::try_from(n + by).ok();
        out.signal = match self.signal {
            Signal::Cc(n) => Signal::Cc(to(n.into())?),
            Signal::Fine(n) => Signal::Fine(to(n.into())?),
            Signal::Note(n) => Signal::Note(to(n.into())?),
            Signal::Nrpn(n) => Signal::Nrpn(u16::try_from(n as i32 + by).ok()?),
            Signal::Bend | Signal::Pressure if by == 0 => self.signal,
            _ => return None,
        };
        out.signal.valid().then_some(out)
    }
    pub fn is(&self, channel: u8, signal: Signal) -> bool {
        self.signal == signal && self.channel.is_none_or(|c| c == channel)
    }
    /// The message that gives this place a value from 0 to 1, or a plain one.
    pub fn bytes(&self, value: f32, plain: Option<u8>, channel: Option<u8>) -> Vec<u8> {
        let ch = channel.or(self.channel).unwrap_or(0);
        let seven = plain.unwrap_or((value.clamp(0., 1.) * 127.).round() as u8) & 127;
        let raw = (value.clamp(0., 1.) * 16383.).round() as u16;
        let (high, low) = ((raw >> 7) as u8, (raw & 127) as u8);
        let cc = 0xb0 | ch;
        match self.signal {
            Signal::Cc(n) => vec![cc, n, seven],
            Signal::Note(n) => vec![0x90 | ch, n, seven],
            Signal::Pressure => vec![0xd0 | ch, seven],
            Signal::Bend => vec![0xe0 | ch, low, high],
            Signal::Fine(n) => vec![cc, n, high, cc, n + 32, low],
            Signal::Nrpn(n) => {
                let (a, b) = ((n >> 7) as u8, (n & 127) as u8);
                vec![cc, 99, a, cc, 98, b, cc, 6, high, cc, 38, low]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// The value itself, for motors and rings.
    Value(Send),
    /// Off, on, and waiting for its turn.
    States(Send, [Color; 3]),
}
/// A value for a light, on another channel than usual if the device wants it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub value: u8,
    pub channel: Option<u8>,
}
impl Color {
    fn read(v: &Value) -> Result<Self> {
        let seven = |v: &Value| v.as_u64().filter(|n| *n < 128).map(|n| n as u8);
        if let Some(value) = seven(v) {
            return Ok(Self {
                value,
                channel: None,
            });
        }
        let value = v.get("value").and_then(seven);
        let channel = v.get("channel").and_then(Value::as_u64);
        ensure!(
            channel.is_none_or(|c| (1..=16).contains(&c)),
            "Channels go from 1 to 16"
        );
        Ok(Self {
            value: value.context("A color is a number from 0 to 127")?,
            channel: channel.map(|c| c as u8 - 1),
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub send: Send,
    pub deed: Deed,
    pub reading: Reading,
    pub takeover: Takeover,
    pub light: Option<Light>,
}

/// What a pad can show, in the order of `Grid::colors`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    Empty,
    Armed,
    Loaded,
    Queued,
    Playing,
    Recording,
    Stopping,
}
impl Pad {
    pub fn name(self) -> &'static str {
        PADS[self as usize]
    }
}
const PADS: [&str; 7] = [
    "empty",
    "armed",
    "loaded",
    "queued",
    "playing",
    "recording",
    "stopping",
];
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub tracks: u8,
    pub scenes: u8,
    /// The pad of every track and scene.
    pub pads: Vec<(u8, u8, Send)>,
    pub colors: [Color; 7],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    Plain,
    Motors,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub names: Vec<String>,
    pub protocol: Protocol,
    pub notes: bool,
    pub follow: bool,
    pub hello: Vec<Vec<u8>>,
    pub goodbye: Vec<Vec<u8>>,
    pub controls: Vec<Control>,
    pub grids: Vec<Grid>,
    pub mappings: Vec<Mapping>,
    /// Entries that this build could not use, in words.
    pub left_out: Vec<String>,
    pub built_in: bool,
}

/// Take comments out of a file, but not out of its texts.
fn uncomment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
                continue;
            }
            '"' => quoted = !quoted,
            '/' if !quoted && chars.peek() == Some(&'/') => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    out
}
fn hex(text: &str) -> Result<Vec<u8>> {
    let bytes = text.split_whitespace().map(|b| u8::from_str_radix(b, 16));
    let bytes: Vec<u8> = bytes
        .collect::<Result<_, _>>()
        .context("Bytes are written as F0 7E")?;
    ensure!(
        bytes.first().is_some_and(|b| *b >= 0x80) && bytes.len() <= 256,
        "A message begins with a status byte"
    );
    Ok(bytes)
}
/// What an entry says beyond its message.
#[derive(Deserialize)]
struct Entry {
    send: Value,
    #[serde(rename = "do")]
    deed: String,
    #[serde(default)]
    index: u8,
    count: Option<u16>,
    step: Option<i16>,
    #[serde(default)]
    per: String,
    reading: Option<Reading>,
    takeover: Option<Takeover>,
    light: Option<Value>,
}
fn controls(v: &Value) -> Result<Vec<Control>> {
    let e: Entry = serde_json::from_value(v.clone())?;
    let send = Send::read(&e.send)?;
    let count = e.count.unwrap_or(1);
    ensure!((1..=128).contains(&count), "\"count\" goes from 1 to 128");
    ensure!(
        matches!(e.per.as_str(), "" | "number" | "channel"),
        "\"per\" is \"number\" or \"channel\""
    );
    let step = e.step.unwrap_or(1) as i32;
    (0..count as i32)
        .map(|i| {
            let send = send.moved(i * step, e.per == "channel");
            let send = send.context("The last of these is out of range")?;
            let place = u8::try_from(e.index as i32 + i)?;
            let deed = Deed::parse(&e.deed, place);
            let deed = deed.with_context(|| format!("Unknown function {}", e.deed))?;
            let light = match &e.light {
                None => None,
                Some(Value::String(s)) if s == "value" => Some(Light::Value(send)),
                Some(v) => {
                    let to = v.get("to").map(Send::read).transpose()?;
                    let to = to.map(|t| t.moved(i * step, e.per == "channel"));
                    let to = to.unwrap_or(Some(send));
                    let color = |name: &str| v.get(name).map(Color::read).transpose();
                    let on = color("on")?.unwrap_or(Color {
                        value: 127,
                        channel: None,
                    });
                    let states = [
                        color("off")?.unwrap_or_default(),
                        on,
                        color("wait")?.unwrap_or(on),
                    ];
                    Some(Light::States(
                        to.context("The last light is out of range")?,
                        states,
                    ))
                }
            };
            Ok(Control {
                reading: e.reading.unwrap_or(if deed.continuous() {
                    Reading::Absolute
                } else {
                    Reading::Hold
                }),
                takeover: e.takeover.unwrap_or_default(),
                send,
                deed,
                light,
            })
        })
        .collect()
}
fn grid(v: &Value) -> Result<Grid> {
    let number = |name: &str, usual: i64| v.get(name).map_or(Some(usual), Value::as_i64);
    let size = |name: &str| {
        let n = number(name, WINDOW as i64).filter(|n| (1..=16).contains(n));
        n.with_context(|| format!("\"{name}\" goes from 1 to 16"))
    };
    let (rows, columns) = (size("rows")?, size("columns")?);
    let send = Send::read(v.get("send").context("A grid needs its first pad")?)?;
    let across = number("across", 1).context("Bad distance")? as i32;
    let down = number("down", -(columns)).context("Bad distance")? as i32;
    let turned = match v.get("tracks").and_then(Value::as_str) {
        None | Some("columns") => false,
        Some("rows") => true,
        Some(other) => anyhow::bail!("\"tracks\" cannot be {other}"),
    };
    let mut pads = vec![];
    for r in 0..rows as i32 {
        for c in 0..columns as i32 {
            let pad = send.moved(r * down + c * across, false);
            let pad = pad.context("A pad is out of range")?;
            let (track, scene) = if turned { (r, c) } else { (c, r) };
            pads.push((track as u8, scene as u8, pad));
        }
    }
    let mut colors = [0, 1, 1, 127, 127, 127, 127].map(|value| Color {
        value,
        channel: None,
    });
    for (color, name) in colors.iter_mut().zip(PADS) {
        if let Some(v) = v.get("colors").and_then(|c| c.get(name)) {
            *color = Color::read(v)?;
        }
    }
    let (tracks, scenes) = if turned {
        (rows, columns)
    } else {
        (columns, rows)
    };
    Ok(Grid {
        tracks: tracks as u8,
        scenes: scenes as u8,
        pads,
        colors,
    })
}

impl Profile {
    pub fn parse(text: &str) -> Result<Self> {
        let v: Value = serde_json::from_str(&uncomment(text)).context("Not a profile")?;
        let format = v.get("format").and_then(Value::as_u64);
        match format {
            Some(FORMAT) => {}
            Some(n) if n > FORMAT => anyhow::bail!("This profile needs a newer TrackCraft"),
            _ => anyhow::bail!("Not a profile: \"format\" is missing"),
        }
        let word = |name: &str| v.get(name).and_then(Value::as_str);
        let name = word("name").map(str::trim).filter(|n| !n.is_empty());
        let name = name.context("The profile has no name")?;
        ensure!(name.chars().count() <= 80, "The name is too long");
        let flag = |name: &str, usual| v.get(name).and_then(Value::as_bool).unwrap_or(usual);
        let list = |name: &str| v.get(name).and_then(Value::as_array).into_iter().flatten();
        let mut out = Self {
            name: today(name).into(),
            names: list("match")
                .filter_map(|x| x.as_str().map(str::to_lowercase))
                .filter(|x| !x.is_empty())
                .collect(),
            notes: flag("notes", true),
            follow: flag("follow", true),
            ..Self::default()
        };
        let mut left = vec![];
        match word("protocol") {
            None => {}
            // The second word is how files say it that were written earlier.
            Some("motors" | "mackie") => out.protocol = Protocol::Motors,
            Some(other) => anyhow::bail!("This profile needs the protocol {other}"),
        }
        for (name, to) in [("hello", &mut out.hello), ("goodbye", &mut out.goodbye)] {
            for x in list(name) {
                match hex(x.as_str().unwrap_or_default()) {
                    Ok(bytes) => to.push(bytes),
                    Err(e) => left.push(format!("{name}: {e:#}")),
                }
            }
        }
        for (i, x) in list("controls").enumerate() {
            match controls(x) {
                Ok(all) => out.controls.extend(all),
                Err(e) => left.push(format!("Control {}: {e:#}", i + 1)),
            }
        }
        for (i, x) in list("grids").enumerate() {
            match grid(x) {
                Ok(g) => out.grids.push(g),
                Err(e) => left.push(format!("Grid {}: {e:#}", i + 1)),
            }
        }
        for (i, x) in list("mappings").enumerate() {
            match serde_json::from_value::<Mapping>(x.clone()) {
                Ok(m) if m.valid() => out.mappings.push(m),
                _ => left.push(format!("Mapping {}: unknown", i + 1)),
            }
        }
        ensure!(
            out.controls.len() <= MAX_CONTROLS
                && out.grids.len() <= 8
                && control::valid(&out.mappings),
            "The profile has too many controls"
        );
        out.left_out = left;
        Ok(out)
    }
    pub fn fits(&self, port: &str) -> bool {
        let port = port.to_lowercase();
        self.names.iter().any(|n| port.contains(n))
    }
    /// The control that a message comes from.
    pub fn find(&self, channel: u8, signal: Signal) -> Option<usize> {
        self.controls
            .iter()
            .position(|c| c.send.is(channel, signal))
    }
    pub fn pad(&self, channel: u8, signal: Signal) -> Option<(usize, u8, u8)> {
        self.grids.iter().enumerate().find_map(|(i, g)| {
            let mut pads = g.pads.iter();
            let (track, scene, _) = pads.find(|p| p.2.is(channel, signal))?;
            Some((i, *track, *scene))
        })
    }
    /// Whether a key belongs to the surface rather than to the music.
    pub fn takes(&self, message: LiveMidi) -> bool {
        let (channel, key) = match message {
            LiveMidi::On { channel, key, .. } | LiveMidi::Off { channel, key } => (channel, key),
            _ => return false,
        };
        let signal = Signal::Note(key);
        !self.notes
            || self.find(channel & 15, signal).is_some()
            || self.pad(channel & 15, signal).is_some()
    }
}

/// Every profile there is. One of the user's with the name of a built-in one
/// takes its place.
pub fn load(folder: Option<&Path>) -> (Vec<Arc<Profile>>, Vec<String>) {
    let mut all: Vec<Profile> = vec![];
    let mut trouble = vec![];
    for text in BUILT_IN {
        let mut p = Profile::parse(text).expect("built-in profiles are checked by a test");
        p.built_in = true;
        all.push(p);
    }
    let files = folder.and_then(|f| fs::read_dir(f).ok());
    let files = files.into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<_> = files
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.ends_with(".json") && !name.ends_with(MAPPED)
        })
        .collect();
    files.sort();
    for path in files {
        let read = || -> Result<Profile> {
            ensure!(path.metadata()?.len() <= MAX_FILE, "The file is too large");
            Profile::parse(&fs::read_to_string(&path)?)
        };
        match read() {
            Ok(p) => {
                all.retain(|x| x.name != p.name);
                all.push(p);
            }
            Err(e) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                trouble.push(format!("{name}: {e:#}"));
            }
        }
    }
    // Knobs that were learned for a profile are beside it, so that nothing
    // rewrites a file with somebody's comments in it.
    for p in &mut all {
        let Some(path) = folder.map(|f| f.join(mapped(&p.name))) else {
            continue;
        };
        let mut read = fs::read(&path).ok();
        // Those that were learned under an older name, until others are kept.
        if let (None, Some(f)) = (&read, folder) {
            let mut older = OLDER.iter().filter(|(_, new)| *new == p.name);
            read = older.find_map(|(old, _)| fs::read(f.join(mapped(old))).ok());
        }
        let read = read.and_then(|t| serde_json::from_slice::<Vec<Value>>(&t).ok());
        for v in read.into_iter().flatten() {
            match serde_json::from_value::<Mapping>(v) {
                Ok(m) if m.valid() => p.mappings.push(m),
                _ => p.left_out.push("A mapping of its own: unknown".into()),
            }
        }
    }
    (all.into_iter().map(Arc::new).collect(), trouble)
}
const MAPPED: &str = ".mappings.json";
fn mapped(name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    format!("{slug}{MAPPED}")
}
/// Keep the mappings that were learned for a profile.
pub fn store(folder: &Path, name: &str, mappings: &[Mapping]) -> Result<()> {
    fs::create_dir_all(folder)?;
    crate::session::atomic_file(&folder.join(mapped(name)), true, |file| {
        Ok(serde_json::to_writer_pretty(file, mappings)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::control::{Goal, Source};

    fn built(name: &str) -> Profile {
        let (all, trouble) = load(None);
        assert!(trouble.is_empty());
        let found = all.iter().find(|p| p.name.contains(name)).unwrap();
        (**found).clone()
    }

    #[test]
    fn built_in_profiles_and_the_example_are_whole() -> Result<()> {
        for text in BUILT_IN.into_iter().chain([EXAMPLE]) {
            let p = Profile::parse(text)?;
            assert!(p.left_out.is_empty(), "{}: {:?}", p.name, p.left_out);
        }
        let p = Profile::parse(EXAMPLE)?;
        assert_eq!(p.hello, [[0xf0, 0x7e, 0x7f, 6, 1, 0xf7]]);
        assert!(p.fits("My EXCTRL Port 1") && !p.fits("Other"));
        // Every function that the example lists is one.
        let from = EXAMPLE.find("Everything that \"do\" can be").unwrap();
        let to = EXAMPLE[from..].find("// Pads that show").unwrap();
        let words = EXAMPLE[from..from + to].split_whitespace();
        let words = words.filter(|w| w.contains('.') && !w.contains('<') || *w == "jog");
        let mut n = 0;
        for w in words {
            assert!(Deed::parse(w, 0).is_some(), "{w}");
            n += 1;
        }
        assert!(n > 25, "{n}");
        // Its grid is the one that programmer modes have.
        let g = &p.grids[0];
        let pad = |t, s| g.pads.iter().find(|p| (p.0, p.1) == (t, s)).unwrap().2;
        assert_eq!(pad(0, 0).signal, Signal::Note(81));
        assert_eq!(pad(7, 7).signal, Signal::Note(18));
        assert_eq!(g.colors[Pad::Playing as usize].channel, Some(2));
        Ok(())
    }

    #[test]
    fn generic_profiles_find_their_controls() {
        let p = built("8 knobs");
        let knob = p.find(4, Signal::Cc(23)).unwrap();
        assert_eq!(p.controls[knob].deed, Deed::Remote(2));
        let fader = p.find(0, Signal::Cc(48)).unwrap();
        assert_eq!(p.controls[fader].deed, Deed::Track(Strip::Volume, 7));
        assert_eq!(p.controls[fader].takeover, Takeover::Pickup);
        let on = |key| LiveMidi::On {
            channel: 0,
            key,
            velocity: 1,
        };
        assert!(!p.takes(on(60)));
        let p = built("8 by 8");
        assert_eq!(p.pad(0, Signal::Note(92)), Some((0, 0, 0)));
        assert_eq!(p.pad(0, Signal::Note(36)), Some((0, 0, 7)));
        assert_eq!(p.pad(0, Signal::Note(43)), Some((0, 7, 7)));
        assert!(p.takes(on(60)));
        let p = built("Scene keys");
        assert!(p.takes(on(36)) && p.takes(on(51)) && !p.takes(on(52)));
        let Some(Light::States(to, _)) = p.controls[15].light else {
            panic!("no light")
        };
        assert_eq!(to.bytes(0., Some(127), None), [0xbf, 31, 127]);
        assert_eq!(built("motor faders").protocol, Protocol::Motors);
    }

    #[test]
    fn stale_and_unknown_entries_are_left_out_one_by_one() -> Result<()> {
        let p = Profile::parse(
            r#"{ "format": 1, "name": "Mixed", "smell": true, // later
                "controls": [
                    { "send": { "cc": 1 }, "do": "transport.play", "taste": 1 },
                    { "send": { "cc": 2 }, "do": "transport.fly" },
                    { "send": { "cc": 200 }, "do": "transport.play" },
                    { "send": { "ray": 2 }, "do": "transport.play" },
                    { "send": { "cc": 100 }, "count": 60, "do": "track.pan" },
                    { "send": { "bend": 1 }, "count": 8, "per": "channel", "do": "track.volume",
                      "takeover": "jump", "light": "value" },
                    7
                ],
                "grids": [{ "send": { "note": 0 } }, { "send": { "note": 56 } }],
                "mappings": [{ "from": { "signal": { "cc": 3 } }, "to": "master" }, { "to": 1 }]
            }"#,
        )?;
        assert_eq!(p.left_out.len(), 7, "{:?}", p.left_out);
        assert_eq!(p.controls.len(), 9);
        assert_eq!(p.controls[8].send.channel, Some(7));
        assert!(matches!(p.controls[8].light, Some(Light::Value(_))));
        assert_eq!((p.grids.len(), p.mappings.len()), (1, 1));
        for bad in [
            "",
            "{}",
            r#"{"format":2,"name":"Later"}"#,
            r#"{"format":1}"#,
            r#"{"format":1,"name":"x","protocol":"telepathy"}"#,
        ] {
            assert!(Profile::parse(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn files_of_the_user_replace_built_in_ones_and_keep_their_comments() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let own = r#"// mine
            { "format": 1, "name": "Mackie Control", "match": ["Thing // One"] }"#;
        fs::write(dir.path().join("mine.json"), own)?;
        fs::write(dir.path().join("broken.json"), "{")?;
        fs::write(dir.path().join("notes.txt"), "hello")?;
        let (all, trouble) = load(Some(dir.path()));
        assert_eq!(all.len(), BUILT_IN.len());
        assert_eq!(trouble.len(), 1);
        let mine = all.iter().find(|p| p.name == today("Mackie Control")).unwrap();
        assert!(!mine.built_in && mine.fits("thing // one 2"));
        // Learned knobs go to a file beside it.
        let from = Source {
            port: String::new(),
            channel: None,
            signal: Signal::Cc(9),
        };
        let m = Mapping::new(from, Goal::Master);
        store(dir.path(), &mine.name, std::slice::from_ref(&m))?;
        let (all, _) = load(Some(dir.path()));
        assert_eq!(all.len(), BUILT_IN.len());
        let mine = all.iter().find(|p| p.name == today("Mackie Control")).unwrap();
        assert_eq!(mine.mappings, [m]);
        assert_eq!(fs::read_to_string(dir.path().join("mine.json"))?, own);
        Ok(())
    }

    #[test]
    fn older_names_and_words_of_a_profile_are_still_read() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for (old, new) in OLDER {
            let (all, _) = load(None);
            assert!(all.iter().any(|p| p.name == new) && all.iter().all(|p| p.name != old));
            assert_eq!((today(old), today(new)), (new, new));
            // Knobs that were learned under the older name are still there. Once
            // they are changed, the file with the name of today has the word.
            let from = Source {
                port: String::new(),
                channel: None,
                signal: Signal::Cc(9),
            };
            let m = Mapping::new(from, Goal::Master);
            store(dir.path(), old, std::slice::from_ref(&m))?;
            let knobs = || {
                let (all, _) = load(Some(dir.path()));
                all.iter().find(|p| p.name == new).unwrap().mappings.clone()
            };
            assert_eq!(knobs(), [m]);
            store(dir.path(), new, &[])?;
            assert!(knobs().is_empty());
        }
        let p = Profile::parse(r#"{"format":1,"name":"Mine","protocol":"mackie"}"#)?;
        assert_eq!(p.protocol, Protocol::Motors);
        Ok(())
    }

    #[test]
    fn answers_have_the_form_of_what_was_sent() {
        let send = |signal, channel| Send { signal, channel };
        let at = |s: Send| s.bytes(0.5, None, None);
        assert_eq!(at(send(Signal::Cc(7), Some(1))), [0xb1, 7, 64]);
        assert_eq!(at(send(Signal::Bend, Some(8))), [0xe8, 0, 64]);
        assert_eq!(at(send(Signal::Fine(7), None)), [0xb0, 7, 64, 0xb0, 39, 0]);
        let nrpn = at(send(Signal::Nrpn(130), None));
        assert_eq!(nrpn, [0xb0, 99, 1, 0xb0, 98, 2, 0xb0, 6, 64, 0xb0, 38, 0]);
        let pad = send(Signal::Note(3), None);
        assert_eq!(pad.bytes(0., Some(21), Some(2)), [0x92, 3, 21]);
    }
}
