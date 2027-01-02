// SPDX-License-Identifier: GPL-3.0-or-later
//! Key chords and the user's own shortcuts. The registry in `commands.rs` holds
//! the defaults. This file resolves presses, changes bindings, keeps them in a
//! small file and writes the key list. Only differences from the defaults are
//! stored, so new defaults reach people who changed something else. Sets of keys
//! with a name are in `keymap/sets.rs`.
use super::{
    commands::{registry, Command, Context, Registry},
    older,
};
use crate::session;
use crate::lang::{self, say, twice, Context as _, Show};
use anyhow::Result;
use sdl2::keyboard::{Keycode as K, Mod};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
pub const ANY: u8 = SHIFT | CTRL | ALT;
#[path = "keymap/sets.rs"]
pub mod sets;

const VERSION: u64 = 1;
const LARGEST: u64 = 1 << 20;
/// Most keys one action may have.
pub const MOST: usize = 6;

/// A key with the modifiers held. Lock keys and left or right do not matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: K,
    pub mods: u8,
}
/// Keys without a printable character. Names are stored in the shortcut file.
const NAMES: [(K, &str); 64] = [
    (K::SPACE, twice::KEY_SPACE),
    (K::RETURN, "Enter"),
    (K::KP_ENTER, "Keypad Enter"),
    (K::TAB, "Tab"),
    (K::ESCAPE, "Esc"),
    (K::BACKSPACE, "Backspace"),
    (K::DELETE, twice::KEY_DELETE),
    (K::INSERT, twice::KEY_INSERT),
    (K::HOME, twice::KEY_HOME),
    (K::END, twice::KEY_END),
    (K::PAGEUP, "Page Up"),
    (K::PAGEDOWN, "Page Down"),
    (K::LEFT, twice::KEY_LEFT),
    (K::RIGHT, twice::KEY_RIGHT),
    (K::UP, twice::KEY_UP),
    (K::DOWN, twice::KEY_DOWN),
    (K::F1, "F1"),
    (K::F2, "F2"),
    (K::F3, "F3"),
    (K::F4, "F4"),
    (K::F5, "F5"),
    (K::F6, "F6"),
    (K::F7, "F7"),
    (K::F8, "F8"),
    (K::F9, "F9"),
    (K::F10, "F10"),
    (K::F11, "F11"),
    (K::F12, "F12"),
    (K::F13, "F13"),
    (K::F14, "F14"),
    (K::F15, "F15"),
    (K::F16, "F16"),
    (K::F17, "F17"),
    (K::F18, "F18"),
    (K::F19, "F19"),
    (K::F20, "F20"),
    (K::F21, "F21"),
    (K::F22, "F22"),
    (K::F23, "F23"),
    (K::F24, "F24"),
    (K::KP_0, "Keypad 0"),
    (K::KP_1, "Keypad 1"),
    (K::KP_2, "Keypad 2"),
    (K::KP_3, "Keypad 3"),
    (K::KP_4, "Keypad 4"),
    (K::KP_5, "Keypad 5"),
    (K::KP_6, "Keypad 6"),
    (K::KP_7, "Keypad 7"),
    (K::KP_8, "Keypad 8"),
    (K::KP_9, "Keypad 9"),
    (K::KP_PLUS, "Keypad +"),
    (K::KP_MINUS, "Keypad -"),
    (K::KP_MULTIPLY, "Keypad *"),
    (K::KP_DIVIDE, "Keypad /"),
    (K::KP_PERIOD, "Keypad ."),
    (K::KP_EQUALS, "Keypad ="),
    (K::PAUSE, "Pause"),
    (K::PRINTSCREEN, "Print Screen"),
    (K::APPLICATION, "Menu"),
    (K::AUDIOPLAY, "Media Play"),
    (K::AUDIOSTOP, "Media Stop"),
    (K::AUDIONEXT, "Media Next"),
    (K::AUDIOPREV, "Media Previous"),
    (K::AUDIOMUTE, "Media Mute"),
];
/// SDL marks keys without a character of their own with this bit.
const SCANCODE: i32 = 1 << 30;

impl Chord {
    pub fn of(key: K, m: Mod) -> Self {
        let mut mods = 0;
        for (mask, bit) in [
            (Mod::LSHIFTMOD | Mod::RSHIFTMOD, SHIFT),
            (Mod::LCTRLMOD | Mod::RCTRLMOD, CTRL),
            (Mod::LALTMOD | Mod::RALTMOD, ALT),
        ] {
            if m.intersects(mask) {
                mods |= bit;
            }
        }
        Self { key, mods }
    }
    /// Written like "Ctrl+Shift+Page Up".
    pub fn parse(text: &str) -> Option<Self> {
        let (mut rest, mut mods) = (text.trim(), 0);
        'mods: loop {
            for (name, bit) in [("Ctrl+", CTRL), ("Alt+", ALT), ("Shift+", SHIFT)] {
                if let Some(next) = rest.strip_prefix(name).filter(|n| !n.is_empty()) {
                    (rest, mods) = (next, mods | bit);
                    continue 'mods;
                }
            }
            break;
        }
        let named = NAMES.iter().find(|n| n.1.eq_ignore_ascii_case(rest));
        let mut chars = rest.chars();
        let key = match (named, chars.next(), chars.next()) {
            (Some(n), ..) => n.0,
            (_, Some(c), None) if !c.is_control() && !c.is_whitespace() => {
                let mut low = c.to_lowercase();
                K::from_i32(low.next()? as i32).filter(|_| low.next().is_none())?
            }
            _ => K::from_i32(rest.strip_prefix("Key ")?.parse().ok()?)?,
        };
        Some(Self { key, mods })
    }
    /// The same key with more modifiers held.
    pub fn with(mut self, shift: bool, ctrl: bool) -> Self {
        self.mods |= if shift { SHIFT } else { 0 } | if ctrl { CTRL } else { 0 };
        self
    }
    fn letter(self) -> Option<char> {
        let code = self.key.into_i32();
        let c = char::from_u32(code as u32).filter(|_| code & SCANCODE == 0)?;
        (!c.is_control() && !c.is_whitespace()).then_some(c)
    }
    /// A modifier or lock key pressed by itself. Never a binding.
    pub fn bare(self) -> bool {
        matches!(
            self.key,
            K::LCTRL
                | K::RCTRL
                | K::LSHIFT
                | K::RSHIFT
                | K::LALT
                | K::RALT
                | K::LGUI
                | K::RGUI
                | K::MODE
                | K::CAPSLOCK
                | K::NUMLOCKCLEAR
                | K::SCROLLLOCK
        )
    }
    /// Would put a character into a text field.
    pub fn types(self) -> bool {
        let keypad = (K::KP_DIVIDE.into_i32()..=K::KP_PERIOD.into_i32())
            .contains(&self.key.into_i32())
            && self.key != K::KP_ENTER;
        self.mods & (CTRL | ALT) == 0 && (self.letter().is_some() || self.key == K::SPACE || keypad)
    }
}
/// As the keys are called where the language is spoken. Files have the names
/// that `Display` gives.
impl Show for Chord {
    fn show(&self) -> std::borrow::Cow<'_, str> {
        let mut text = String::new();
        for (bit, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.mods & bit != 0 {
                text += say(name);
            }
        }
        match NAMES.iter().find(|n| n.0 == self.key) {
            Some(n) => text += say(n.1),
            None => text += &Chord { mods: 0, ..*self }.to_string(),
        }
        text.into()
    }
}
impl Chord {
    pub fn label(&self) -> String {
        self.show().into_owned()
    }
}
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.mods & bit != 0 {
                f.write_str(name)?;
            }
        }
        if let Some(n) = NAMES.iter().find(|n| n.0 == self.key) {
            return f.write_str(n.1);
        }
        match self.letter() {
            Some(c) => {
                let mut up = c.to_uppercase();
                match (up.next(), up.next()) {
                    (Some(u), None) => write!(f, "{u}"),
                    _ => write!(f, "{c}"),
                }
            }
            None => write!(f, "Key {}", self.key.into_i32()),
        }
    }
}
/// A key with Ctrl as the tool pages write it, such as "Ctrl D".
pub fn with_ctrl(key: char) -> String {
    format!("{} {key}", say("Ctrl+").trim_end_matches('+'))
}
/// Several keys in few words: "Ctrl+Left / Right", "Arrows", "A, B".
pub fn brief(chords: &[Chord]) -> String {
    let Some(first) = chords.first() else {
        return String::new();
    };
    let plain = |c: &Chord| Chord { mods: 0, ..*c }.label();
    if chords.len() == 1 || chords.iter().any(|c| c.mods != first.mods) {
        let all: Vec<_> = chords.iter().map(Chord::label).collect();
        return all.join(", ");
    }
    let held = first.label();
    let held = held.strip_suffix(&plain(first)).unwrap_or_default();
    let arrows = [K::LEFT, K::RIGHT, K::UP, K::DOWN];
    if chords.len() == 4 && arrows.iter().all(|k| chords.iter().any(|c| c.key == *k)) {
        return format!("{held}{}", say("Arrows"));
    }
    let all: Vec<_> = chords.iter().map(plain).collect();
    match all.as_slice() {
        [_, _] if chords[0].key == K::PAGEUP && chords[1].key == K::PAGEDOWN => {
            format!("{held}{}", say("Page Up / Down"))
        }
        _ if held.is_empty() => all.join(", "),
        _ => {
            let text = |all: &[String]| format!("{held}{}", all.join(" / "));
            let less = |k: &String| lang::shorter(k).map_or_else(|| k.clone(), Into::into);
            let whole = text(&all);
            lang::could_be(&whole, || text(&all.iter().map(less).collect::<Vec<_>>()));
            whole
        }
    }
}

/// What to do with a key that already runs something else in the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    /// Leave everything as it is and name the other action.
    Ask,
    /// The other action gets the key this one gives up.
    Swap,
    /// The other action loses the key.
    Take,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Done,
    /// The key belongs to this action, by registry position.
    Taken(usize),
}

pub struct Keymap {
    /// None keeps changes in memory, as tests do.
    path: Option<PathBuf>,
    /// The user's own choice for each action that differs from its defaults.
    own: BTreeMap<String, Vec<Chord>>,
    /// Entries for actions this version does not know, written back untouched.
    stale: Map<String, Value>,
    /// The file could not be fully understood. Keep a copy before replacing it.
    keep: bool,
    /// The last save failed, so this window knows more than the file.
    unsaved: bool,
    /// Keys in force for every action, free of clashes.
    live: Vec<Vec<Chord>>,
    /// The set in use, which follows every change, and all of them by name.
    set: Option<String>,
    shelf: sets::Shelf,
}
/// Keys as a file holds them, once they are understood.
struct Read {
    own: BTreeMap<String, Vec<Chord>>,
    stale: Map<String, Value>,
    bad: usize,
}
impl Default for Keymap {
    fn default() -> Self {
        let mut map = Self {
            path: None,
            own: BTreeMap::new(),
            stale: Map::new(),
            keep: false,
            unsaved: false,
            live: vec![],
            set: None,
            shelf: sets::Shelf::default(),
        };
        map.settle();
        map
    }
}
impl Keymap {
    /// `$XDG_CONFIG_HOME/trackcraft/keys.json`, or the same under `~/.config`.
    pub fn place(config: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
        let dir = config
            .filter(|p| p.is_absolute())
            .or_else(|| Some(home?.join(".config")))?;
        Some(dir.join("trackcraft/keys.json"))
    }
    /// Never fails: whatever cannot be read falls back to the defaults. The
    /// second value says so in words.
    pub fn load(path: PathBuf) -> (Self, Option<String>) {
        let mut map = Self {
            path: Some(path),
            ..Self::default()
        };
        let note = map.read();
        map.settle();
        (map, note)
    }
    /// The keys that would be in force with these choices. Kept nowhere.
    pub(super) fn with(own: BTreeMap<String, Vec<Chord>>) -> Self {
        let mut map = Self {
            own,
            ..Self::default()
        };
        map.settle();
        map
    }
    /// Whether an action may have a key, and nothing in the same place has it.
    pub(super) fn free(&self, c: &Command, chord: Chord) -> bool {
        let barred = refuse(c, chord).or_else(|| muffled(c, chord));
        barred.is_none() && holder(&self.live, registry(), c.context, chord).is_none()
    }
    fn read(&mut self) -> Option<String> {
        let path = self.path.as_ref()?;
        let data = match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.own.clear();
                self.stale.clear();
                (self.keep, self.set) = (false, None);
                return None;
            }
            Ok(m) if m.is_file() && m.len() <= LARGEST => std::fs::read(path).ok(),
            _ => None,
        };
        let value = data.and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        let Some(Value::Object(keys)) = value.as_ref().and_then(|v| v.get("keys")) else {
            self.keep = true;
            return Some(told!(
                "Shortcuts file unreadable, defaults in use: {path}",
                path = path.display()
            ));
        };
        let of = |name: &str| value.as_ref().and_then(|v| v.get(name));
        let newer = of("version").and_then(Value::as_u64) != Some(VERSION);
        let set = of("set").and_then(Value::as_str);
        self.set = set.filter(|n| sets::name(n).is_ok()).map(String::from);
        let read = Self::understand(keys);
        (self.own, self.stale) = (read.own, read.stale);
        self.keep = newer || read.bad > 0;
        let bad = read.bad;
        (bad > 0).then(|| told!("Skipped {bad} shortcuts that could not be read", bad))
    }
    /// Take from a file whatever this version can use.
    fn understand(keys: &Map<String, Value>) -> Read {
        let (mut own, mut stale, mut bad) = (BTreeMap::new(), Map::new(), 0);
        let mut gone = BTreeMap::new();
        for (id, list) in keys {
            if older::now(id).is_some() {
                let list = list.as_array().into_iter().flatten();
                let list = list.filter_map(|t| Chord::parse(t.as_str()?));
                gone.insert(id.clone(), list.take(MOST).collect());
                continue;
            }
            let Some(i) = registry().find(id) else {
                stale.insert(id.clone(), list.clone());
                continue;
            };
            let Some(list) = list.as_array() else {
                bad += 1;
                continue;
            };
            let mut chords: Vec<Chord> = vec![];
            for text in list {
                let chord = text.as_str().and_then(Chord::parse);
                match chord.filter(|c| refuse(&registry().list[i], *c).is_none()) {
                    Some(c) if chords.contains(&c) || chords.len() == MOST => {}
                    Some(c) => chords.push(c),
                    None => bad += 1,
                }
            }
            // A list with nothing usable left is damage, not a cleared key.
            if !chords.is_empty() || list.is_empty() {
                own.insert(id.clone(), chords);
            }
        }
        older::give(&mut own, gone);
        Read { own, stale, bad }
    }
    /// Work out the keys in force. The user's keys come before defaults, so a
    /// default added by a later version never takes a key away.
    fn settle(&mut self) {
        let reg = registry();
        self.own
            .retain(|id, keys| reg.find(id).is_some_and(|i| reg.list[i].defaults != *keys));
        self.live = vec![vec![]; reg.list.len()];
        for mine in [true, false] {
            for (i, c) in reg.list.iter().enumerate() {
                let keys = match self.own.get(c.id.as_ref()) {
                    Some(keys) if mine => keys,
                    None if !mine => &c.defaults,
                    _ => continue,
                };
                for chord in keys {
                    if holder(&self.live, reg, c.context, *chord).is_none() {
                        self.live[i].push(*chord);
                    }
                }
            }
        }
    }
    pub fn keys(&self, i: usize) -> &[Chord] {
        &self.live[i]
    }
    /// First key of an action, or nothing.
    pub fn label(&self, id: &str) -> String {
        let keys = registry().find(id).map_or(&[][..], |i| self.keys(i));
        keys.first().map_or(String::new(), Chord::label)
    }
    /// First keys of several actions, shortened.
    pub fn labels(&self, ids: &[&str]) -> String {
        let first = |id: &&str| self.keys(registry().find(id)?).first().copied();
        brief(&ids.iter().filter_map(first).collect::<Vec<_>>())
    }
    pub fn changed(&self, i: usize) -> bool {
        self.own.contains_key(registry().list[i].id.as_ref())
    }
    pub fn changes(&self) -> usize {
        self.own.len()
    }
    /// The action a press runs. Exact keys win in every layer, first layer
    /// first. After that a default key still works with a modifier its action
    /// ignores, as in Shift+Space.
    pub fn find(&self, layers: &[Context], chord: Chord) -> Option<usize> {
        let reg = registry();
        let exact = |c: &Context| holder(&self.live, reg, *c, chord);
        layers.iter().find_map(exact).or_else(|| {
            layers.iter().find_map(|layer| {
                let near = |i: &usize| {
                    let c = &reg.list[*i];
                    let fits = |k: &&Chord| {
                        k.key == chord.key
                            && k.mods & !chord.mods == 0
                            && chord.mods & !k.mods & !c.loose == 0
                            && c.defaults.contains(k)
                    };
                    let best = self.live[*i].iter().filter(fits);
                    best.map(|k| k.mods.count_ones()).max()
                };
                (0..reg.list.len())
                    .filter(|i| reg.list[*i].context == *layer)
                    .filter_map(|i| Some((near(&i)?, std::cmp::Reverse(i))))
                    .max()
                    .map(|(_, i)| i.0)
            })
        })
    }
    /// Other actions with this key in the same place, or in one that works
    /// together with it.
    fn rivals(&self, i: usize, chord: Chord) -> impl Iterator<Item = usize> + '_ {
        let list = &registry().list;
        let here = list[i].context;
        let near = move |k: usize| list[k].context == here || joined(here, list[k].context);
        let all = self.live.iter().enumerate();
        let found = all.filter(move |(k, keys)| *k != i && keys.contains(&chord) && near(*k));
        found.map(|x| x.0)
    }
    fn rival(&self, i: usize, chord: Chord) -> Option<usize> {
        self.rivals(i, chord).next()
    }
    /// The key that `other` gets if `i` takes one of its keys.
    fn spare(&self, i: usize, other: usize) -> Option<Chord> {
        let c = &registry().list[other];
        let fits = |k: &Chord| {
            let free = self.rivals(other, *k).all(|r| r == i);
            free && refuse(c, *k).or_else(|| muffled(c, *k)).is_none()
        };
        self.live[i].iter().copied().find(fits)
    }
    /// Whether two actions can give each other their keys.
    pub fn swaps(&self, i: usize, other: usize) -> bool {
        self.spare(i, other).is_some()
    }
    /// Give action `i` a key, in place of its others or beside them.
    pub fn bind(&mut self, i: usize, chord: Chord, add: bool, clash: Clash) -> Result<Bound> {
        self.refresh();
        let c = &registry().list[i];
        if let Some(why) = refuse(c, chord).or_else(|| muffled(c, chord)) {
            bail!("{why}", why);
        }
        let old = self.live[i].clone();
        ensure!(
            !add || old.contains(&chord) || old.len() < MOST,
            "An action has at most {MOST} keys",
            MOST);
        // The row of modulators can meet the same key on several pages.
        while let Some(other) = self.rival(i, chord) {
            if clash == Clash::Ask {
                return Ok(Bound::Taken(other));
            }
            let mut theirs = self.live[other].clone();
            let at = theirs.iter().position(|k| *k == chord);
            // Adding a key gives none up, so there is nothing to hand over.
            let spare = self.spare(i, other).filter(|_| clash == Clash::Swap && !add);
            match (at, spare.filter(|k| !theirs.contains(k))) {
                (Some(at), Some(k)) => theirs[at] = k,
                (Some(at), None) => drop(theirs.remove(at)),
                _ => {}
            }
            if spare.is_some() {
                // It leaves here first, or the other could not have it.
                self.put(i, vec![]);
            }
            self.put(other, theirs);
        }
        let mut keys = if add { old } else { vec![] };
        if !keys.contains(&chord) {
            keys.push(chord);
        }
        self.put(i, keys);
        self.save()?;
        Ok(Bound::Done)
    }
    pub fn clear(&mut self, i: usize) -> Result<()> {
        self.refresh();
        if let Some(why) = locked(&registry().list[i]) {
            bail!("{why}", why);
        }
        self.put(i, vec![]);
        self.save()
    }
    /// Back to the defaults. A default key that now runs another action needs
    /// `Clash::Take`, since there is nothing to swap it for.
    pub fn reset(&mut self, i: usize, clash: Clash) -> Result<Bound> {
        self.refresh();
        let c = &registry().list[i];
        for chord in &c.defaults {
            while let Some(other) = self.rival(i, *chord) {
                if clash == Clash::Ask {
                    return Ok(Bound::Taken(other));
                }
                let mut theirs = self.live[other].clone();
                theirs.retain(|k| k != chord);
                self.put(other, theirs);
            }
        }
        self.own.remove(c.id.as_ref());
        self.settle();
        self.save()?;
        Ok(Bound::Done)
    }
    /// The keys that the program came with. A set with a name stays as it is,
    /// and is no longer in use.
    pub fn reset_all(&mut self) -> Result<()> {
        self.refresh();
        self.own.clear();
        if self.set.take().is_some() {
            // They are in the set, and still are.
            self.stale.clear();
        }
        self.settle();
        self.save()
    }
    fn put(&mut self, i: usize, keys: Vec<Chord>) {
        self.own.insert(registry().list[i].id.to_string(), keys);
        self.settle();
    }
    /// Another window may have changed the file since. Take its keys first.
    fn refresh(&mut self) {
        if self.unsaved || !self.path.as_ref().is_some_and(|p| p.exists()) {
            return;
        }
        let was = (self.own.clone(), self.stale.clone(), self.set.clone());
        if self.read().is_some() {
            // Unreadable now, but this window still knows good keys.
            (self.own, self.stale, self.set) = was;
        }
        self.settle();
    }
    /// The keys as a file holds them.
    fn written(&self) -> Map<String, Value> {
        let mut keys = self.stale.clone();
        for (id, chords) in &self.own {
            let list: Vec<_> = chords.iter().map(Chord::to_string).collect();
            keys.insert(id.clone(), json!(list));
        }
        keys
    }
    fn save(&mut self) -> Result<()> {
        let kept = self.keep_set();
        let keys = self.written();
        let Some(path) = &self.path else {
            return kept;
        };
        let mut write = || -> Result<()> {
            let dir = path.parent().context("Missing settings folder")?;
            std::fs::create_dir_all(dir)?;
            if self.keep && path.is_file() {
                std::fs::copy(path, path.with_extension("json.bak"))?;
                self.keep = false;
            }
            let mut data = json!({ "version": VERSION, "keys": keys });
            if let Some(name) = &self.set {
                data["set"] = json!(name);
            }
            session::atomic_file(path, true, |f| Ok(serde_json::to_writer_pretty(f, &data)?))
        };
        let result = write();
        self.unsaved = result.is_err();
        result.with_context(|| {
            let path = path.display();
            told!("Shortcut changed until you close TrackCraft, but not saved in {path}", path)
        })?;
        kept
    }
    /// The whole key map as a Markdown document.
    pub fn markdown(&self) -> String {
        let reg = registry();
        let clean = |s: &str| s.replace('|', "\\|");
        let keys = |i: usize| {
            let all: Vec<_> = self.keys(i).iter().map(|k| clean(&k.to_string())).collect();
            all.join(", ")
        };
        let mut out = told!(
            "# TrackCraft shortcuts\n\nLeft click raises a control on a tool page and right click lowers it. \
             Tab moves the focus, Enter raises and Shift+Enter lowers.\n"
        );
        let mut last = "";
        for (i, c) in reg.list.iter().enumerate() {
            if c.category != last {
                last = c.category;
                out += &told!("\n## {last}\n\n| Action | Keys | Where | What it does |\n", last);
                out += "| --- | --- | --- | --- |\n";
            }
            out += &told!(
                "| {clean} | {keys} | {clean2} | {clean3} |\n",
                clean = clean(&c.name.text()),
                keys = keys(i),
                clean2 = clean(c.context.name()),
                clean3 = clean(&c.about.text()),
            );
        }
        out
    }
    pub fn write_list(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        session::atomic_file(
            path,
            false,
            |f| Ok(f.write_all(self.markdown().as_bytes())?),
        )
    }
}
fn holder(live: &[Vec<Chord>], reg: &Registry, context: Context, chord: Chord) -> Option<usize> {
    let here =
        |(i, keys): &(usize, &Vec<Chord>)| reg.list[*i].context == context && keys.contains(&chord);
    live.iter().enumerate().find(here).map(|x| x.0)
}
/// Why an action keeps the keys it has.
pub fn locked(c: &Command) -> Option<&'static str> {
    c.context
        .fixed()
        .then_some("These keys are fixed so text fields and lists always work")
}
/// Why a key cannot be given to an action. Text fields must keep every key
/// they need, and Esc must always lead out.
pub fn refuse(c: &Command, chord: Chord) -> Option<&'static str> {
    if c.defaults.contains(&chord) {
        return None;
    }
    if let Some(why) = locked(c) {
        return Some(why);
    }
    if chord.bare() {
        return Some("Hold it together with another key");
    }
    if chord.key == K::ESCAPE {
        return Some("Esc always cancels. Choose another key");
    }
    if c.typing {
        if chord.types() {
            return Some("This works while you type, so it needs Ctrl, Alt or a function key");
        }
        let used = |x: &Command| x.context.fixed() && x.defaults.contains(&chord);
        if registry().list.iter().any(used) {
            return Some("Text fields and lists need this key. Choose another");
        }
    }
    None
}
/// Pages with the row of modulators below them. Its keys work on all of them,
/// so none of them may have one of the same.
pub fn over_modulators(c: Context) -> bool {
    use super::controls::Sheet as S;
    use Context as C;
    match c {
        C::Mixer | C::Device | C::Devices | C::Tree | C::Canvas => true,
        C::ZoneMap | C::Sample | C::Drawn | C::Rows => true,
        C::Sheet(s) => matches!(
            s,
            S::NoteFx
                | S::Instrument
                | S::Container
                | S::Detail
                | S::Midi
                | S::Remotes
                | S::TrackMidi
                | S::Controllers
                | S::Network
                | S::Inserts
                | S::Buses
                | S::Sound
                | S::Hosted
                | S::Patch
                | S::Modulators
        ),
        _ => false,
    }
}
/// Two places whose keys work at the same time and must not meet.
fn joined(a: Context, b: Context) -> bool {
    let one = |a, b| a == Context::Modulators && over_modulators(b);
    one(a, b) || one(b, a)
}
/// The computer keys that play notes have the letters while they are on, so
/// whatever is about them would not hear one.
fn muffled(c: &Command, chord: Chord) -> Option<&'static str> {
    let plays = matches!(chord.letter(), Some('a'..='z' | ';' | '\''));
    let hidden = c.id.starts_with("keys.") && plays && chord.mods & (CTRL | ALT) == 0;
    hidden.then_some("This letter plays a note while the piano is on. Use Ctrl, Alt or a function key")
}
