// SPDX-License-Identifier: GPL-3.0-or-later
//! What a plugin offers besides its sound and its settings, and what it can be
//! told about the place where it is.
use super::*;

/// Entries of any one list that are taken from a plugin.
pub const MOST: usize = 4096;

/// Asked for once it runs, and again whenever it says that something changed.
/// None of it is kept in a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offers {
    /// What single keys are called, as those of a drum kit.
    pub keys: Vec<KeyName>,
    /// Remote controls that the plugin arranged itself.
    pub pages: Vec<Page>,
    pub voices: Option<Voices>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// Other choices of channels, and the one in use.
    pub layouts: Vec<Layout>,
    pub layout: Option<u32>,
    /// The kinds of notes that it understands.
    pub speaks: Vec<String>,
    /// Exclusive messages that it takes, and that it can send.
    pub takes: bool,
    pub gives: bool,
    pub programs: Vec<Programs>,
    /// It shows which parameters have a curve or a controller.
    pub marks: bool,
    /// It wants to know the name and the colour of its track.
    pub track: bool,
    /// It has entries for the menu of a parameter.
    pub menu: bool,
    /// It works with numbers of 64 bits only.
    pub doubles: bool,
}
impl Offers {
    /// What a key is called on a channel, 0 to 15.
    pub fn key(&self, channel: u8, key: u8) -> Option<&str> {
        let fits = |x: Option<u8>, y: u8| x.is_none_or(|x| x == y);
        let mut all = self.keys.iter();
        let found = all.find(|k| fits(k.key, key) && fits(k.channel, channel))?;
        Some(&found.name)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyName {
    /// Any, if it does not say.
    pub key: Option<u8>,
    pub channel: Option<u8>,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: u32,
    /// What several pages are grouped under.
    pub section: String,
    pub name: String,
    pub params: [Option<u32>; 8],
    /// Made for the present preset, and not for good.
    pub preset: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voices {
    /// How many it plays at most as it is set now, and as it could be set.
    pub now: u32,
    pub most: u32,
    /// The same key can sound several times at once.
    pub overlap: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub name: String,
    pub channels: u8,
    pub main: bool,
    /// Something is connected to it, so the plugin works it out.
    pub on: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub id: u32,
    pub name: String,
}
/// A list of programs, for the whole plugin or a part of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Programs {
    pub list: i32,
    pub unit: i32,
    /// What it belongs to, and the list itself.
    pub part: String,
    pub name: String,
    pub names: Vec<String>,
    /// The parameter that chooses one, with the present one.
    pub param: Option<u32>,
    pub now: Option<usize>,
}

/// The channel that a plugin is on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    /// Red, green and blue.
    pub color: Option<[u8; 3]>,
    pub kind: Channel,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    #[default]
    Track,
    Return,
    Bus,
    Master,
}
/// What happens to a parameter outside of the plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: u32,
    pub curve: Curve,
    /// The controller that moves it.
    pub control: Option<String>,
    pub color: [u8; 3],
}
/// What the curve of a parameter does. The numbers are those of CLAP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Curve {
    #[default]
    None,
    Present,
    Playing,
    Recording,
    Overriding,
}
/// A line of a menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub text: String,
    pub on: bool,
    pub checked: bool,
    /// How many menus it is inside of.
    pub depth: u8,
    pub what: What,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Entry(u32),
    Line,
    Title,
    /// Opens the entries below it that are one deeper.
    Menu,
}
/// Something to be told, on the plugin's main thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tell {
    Track(Track),
    Marks(Vec<Mark>),
    Layout(u32),
    /// An entry of the menu of a parameter, or of the whole plugin.
    Pick(Option<u32>, u32),
    /// A program of a list, by number.
    Program(i32, usize),
    /// What is around its editor.
    Desk(super::window::Desk),
}
/// What a state is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose {
    Preset = 1,
    Copy = 2,
    Project = 3,
}
impl Purpose {
    pub fn read(byte: Option<&u8>) -> Result<Self> {
        Ok(match byte {
            Some(1) => Self::Preset,
            Some(2) => Self::Copy,
            Some(3) => Self::Project,
            _ => bail!("Unknown purpose of a state"),
        })
    }
}
/// What the program can do for a parameter that a plugin shows the menu of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deed {
    ShowCurve,
    ClearCurve,
    Reset,
    Learn,
    ShowLane,
}
impl Deed {
    /// Plug-ins know them by their places here, so new ones come last.
    pub const ALL: [Self; 5] = [
        Self::ShowCurve,
        Self::ClearCurve,
        Self::Reset,
        Self::Learn,
        Self::ShowLane,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::ShowCurve => "Show its curve",
            Self::ClearCurve => "Clear its curve",
            Self::Reset => "Back to the saved value",
            Self::Learn => "Move it with a controller",
            Self::ShowLane => "Show its lane",
        }
    }
}
