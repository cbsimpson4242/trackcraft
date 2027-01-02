// SPDX-License-Identifier: GPL-3.0-or-later
//! What is around the window of an editor: the window of the program that it
//! stays in front of, the keys that are the program's, the size that it had, and
//! editors that bring a window of their own along.
//!
//! On X11 an editor is put inside of a window that is made here, or makes its
//! own where it cannot be put anywhere. On Wayland no program can place its
//! window inside of another one's, so there only an editor with a window of its
//! own can be shown, and nobody but the desktop decides where it is and what it
//! is in front of. Editors that need X11 run there as well if the desktop has an
//! X server beside it.
use super::{
    editor::{Editor, Place},
    helper::Effect,
    *,
};
use std::{collections::BTreeMap, ffi::CString, os::fd::RawFd};

/// Who gets the keys that the program has a use for while an editor has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Typing {
    /// The program, unless the plugin has taken the keyboard for itself, as it
    /// does for text, or says that it used the key.
    #[default]
    Shared,
    /// The plugin gets every key.
    Plugin,
    /// The program, whatever the plugin does.
    Program,
}
/// A key by its X11 number, with the state bits for Shift, Ctrl and Alt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub key: u32,
    pub mods: u32,
}
impl Chord {
    pub const SHIFT: u32 = 1;
    pub const CTRL: u32 = 4;
    pub const ALT: u32 = 8;
    /// A character that somebody could mean to type.
    fn types(self) -> bool {
        let shown = (0x21..0xfe00).contains(&self.key) || self.key >= 0x0100_0000;
        shown && self.mods & !Self::SHIFT == 0
    }
    /// Whether the program takes it from an editor that is typed in like this.
    pub fn taken(self, typing: Typing) -> bool {
        match typing {
            Typing::Shared => !self.types(),
            Typing::Plugin => false,
            Typing::Program => true,
        }
    }
}
/// Told ahead of the window that it is for, and whenever it changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    /// The program's window, if that is on X11 and is to stay behind.
    pub above: Option<u64>,
    pub chords: Vec<Chord>,
    pub typing: Typing,
    /// The size that the editor had when it was closed.
    pub size: Option<(u32, u32)>,
}

/// What the user wants of the windows of editors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    /// They stay in front of the program.
    pub above: bool,
    /// The program's own page of parameters is shown instead.
    pub plain: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    each: BTreeMap<String, Habit>,
}
/// The same for one plugin, where it differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habit {
    #[serde(skip_serializing_if = "plain")]
    pub plain: Option<bool>,
    #[serde(skip_serializing_if = "plain")]
    pub typing: Typing,
}
impl Default for Habits {
    fn default() -> Self {
        Self {
            above: true,
            plain: false,
            each: BTreeMap::new(),
        }
    }
}
const HABITS: &str = "plugin-windows.json";
impl Habits {
    /// The usual ones, if there is no file or a damaged one.
    pub fn load() -> Self {
        let text = config().ok().and_then(|d| fs::read(d.join(HABITS)).ok());
        text.and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default()
    }
    pub fn of(&self, p: &Plugin) -> Habit {
        self.each
            .get(&process::name(p))
            .copied()
            .unwrap_or_default()
    }
    pub fn prefers_plain(&self, p: &Plugin) -> bool {
        self.of(p).plain.unwrap_or(self.plain)
    }
    /// Changes and keeps them. They are read again first, as another window of
    /// the program may have changed others.
    pub fn change(edit: impl FnOnce(&mut Self)) -> Result<Self> {
        let mut now = Self::load();
        edit(&mut now);
        process::write_config(HABITS, &serde_json::to_vec_pretty(&now)?)?;
        Ok(now)
    }
    pub fn set(&mut self, p: &Plugin, edit: impl FnOnce(&mut Habit)) {
        let mut one = self.of(p);
        edit(&mut one);
        match one == Habit::default() {
            true => self.each.remove(&process::name(p)),
            false => self.each.insert(process::name(p), one),
        };
    }
}

/// How a window may change its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Give {
    pub wide: bool,
    pub tall: bool,
    /// Width to height, if that has to stay.
    pub aspect: Option<(u32, u32)>,
}
impl Give {
    pub const FREE: Self = Self {
        wide: true,
        tall: true,
        aspect: None,
    };
    pub const NONE: Self = Self {
        wide: false,
        tall: false,
        aspect: None,
    };
}

/// A key that the plugin is offered. `code` is the number that VST3 has for keys
/// without a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub char: u16,
    pub code: i16,
    pub chord: Chord,
    pub down: bool,
}
impl Press {
    pub fn new(chord: Chord, down: bool) -> Self {
        let code = match chord.key {
            0xff08 => 1,
            0xff09 => 2,
            0xff0d => 4,
            0xff1b => 6,
            0x20 => 7,
            0xff57 => 9,
            0xff50 => 10,
            0xff51 => 11,
            0xff52 => 12,
            0xff53 => 13,
            0xff54 => 14,
            0xff55 => 15,
            0xff56 => 16,
            0xff8d => 19,
            0xff63 => 21,
            0xffff => 22,
            // The number pad, and the function keys.
            k @ 0xffb0..=0xffb9 => 24 + (k - 0xffb0) as i16,
            k @ 0xffbe..=0xffc9 => 40 + (k - 0xffbe) as i16,
            _ => 0,
        };
        let char = match chord.key {
            k @ 0x20..=0xff => k as u16,
            // Any other character has its number, marked as such.
            k @ 0x0100_0100..=0x0100_ffff => (k & 0xffff) as u16,
            _ => 0,
        };
        Self {
            char,
            code,
            chord,
            down,
        }
    }
}

/// The window of an editor.
pub enum Window {
    Framed(Box<Editor>),
    /// Made by the plugin on Wayland.
    Own,
}
impl Window {
    /// Opens the editor where it can be shown. With the program on Wayland, a
    /// window that the plugin has there comes first. Every other one is on X11,
    /// where it can be sized, typed in and remembered as usual.
    pub fn open(title: &str, place: Place, effect: &dyn Effect) -> Result<Self> {
        let ahead = place.wayland.then(|| own(title, effect));
        if let Some(Ok(())) = ahead {
            return Ok(Self::Own);
        }
        let framed = Editor::connect().and_then(|mut new| {
            new.show(title, place, effect)?;
            Ok(new)
        });
        let e = match framed {
            Ok(new) => return Ok(Self::Framed(new.into())),
            Err(e) => e,
        };
        let last = match ahead {
            Some(tried) => tried,
            None if wayland() => own(title, effect),
            None => return Err(e),
        };
        match last {
            Ok(()) => Ok(Self::Own),
            Err(own) => Err(e.context(format!("{own:#}"))),
        }
    }
    /// The connection to the screen, or -1.
    pub fn fd(&self) -> RawFd {
        match self {
            Self::Framed(w) => w.fd(),
            Self::Own => -1,
        }
    }
    pub fn pending(&self) -> bool {
        matches!(self, Self::Framed(w) if w.pending())
    }
    pub fn raise(&mut self, effect: &dyn Effect) {
        match self {
            Self::Framed(w) => w.raise(effect),
            Self::Own => effect.lift(),
        }
    }
    /// Takes up what is around it now.
    pub fn follow(&mut self, effect: &dyn Effect) {
        if let Self::Framed(w) = self {
            w.follow(effect);
        }
    }
    /// Serves it once. True when it should close.
    pub fn turn(&mut self, effect: &dyn Effect) -> bool {
        match self {
            Self::Framed(w) => w.turn(effect),
            Self::Own => effect.room().requests().closed,
        }
    }
    /// Takes the editor down. Where it was, and the size that the user gave it.
    #[allow(clippy::type_complexity)]
    pub fn close(self, effect: &dyn Effect) -> (Option<(i32, i32)>, Option<(u32, u32)>) {
        match self {
            Self::Framed(mut w) => {
                w.close(effect);
                (w.at, w.resized())
            }
            Self::Own => {
                effect.detach();
                (None, None)
            }
        }
    }
}
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}
fn own(title: &str, effect: &dyn Effect) -> Result<()> {
    effect.room().requests().closed = false;
    let done = effect.prepare_wayland().and_then(|_| {
        let title = CString::new(told!("{cleaned} - TrackCraft", cleaned = cleaned(title)))?;
        effect.float(&title, None)
    });
    if done.is_err() {
        effect.detach();
    }
    done
}
/// A title as a window can have it.
pub fn cleaned(title: &str) -> String {
    let shown = title.chars().filter(|c| !c.is_control());
    shown.take(200).collect()
}
