// SPDX-License-Identifier: GPL-3.0-or-later
//! Controllers that a script drives. A station is one of them: a script, the
//! ports it listens and speaks to, what it looks at in the program, and what
//! it said lately.
//!
//! Scripts run where learned controls are carried out, on the thread of the
//! interface, with the moment each message came. Nothing here is ever called
//! by the thread that plays.
use super::{
    net,
    reach::{Cursor, Reach},
    script::{
        self,
        lang::{self, Program},
        run::{Effect, Script},
        Fault, Value,
    },
    *,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::SystemTime,
};

/// Stations at once.
pub const MOST: usize = 16;
/// Lines of the monitor, and errors that are kept.
const LINES: usize = 400;
const FAULTS: usize = 12;
/// How often the folder is looked at.
const LOOK: Duration = Duration::from_millis(900);
/// What the name of a script file ends with.
pub const ENDING: &str = "script";
const FILES: usize = 200;
/// How long a device has to say who it is.
const ANSWER: Duration = Duration::from_millis(1500);
/// Asks any device who it is.
const WHO: [u8; 6] = [0xf0, 0x7e, 0x7f, 6, 1, 0xf7];

/// The scripts of the program itself, by what they are kept as.
pub const SHIPPED: [(&str, &str); 5] = [
    (":knobs", include_str!("scripts/knobs.script")),
    (":faders", include_str!("scripts/faders.script")),
    (":grid", include_str!("scripts/grid.script")),
    (":buttons", include_str!("scripts/buttons.script")),
    (":keyboard", include_str!("scripts/keyboard.script")),
];

// ---------------------------------------------------------------- settings

/// What a script looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Looks {
    /// The selected track and its device in focus.
    #[default]
    Selection,
    /// A track of its own, which nothing else moves.
    Own,
    /// A track that all stations with this setting share.
    Shared,
}
impl Looks {
    pub const ALL: [Self; 3] = [Self::Selection, Self::Own, Self::Shared];
    pub fn name(self) -> &'static str {
        match self {
            Self::Selection => "Selection",
            Self::Own => "Its own",
            Self::Shared => "Shared",
        }
    }
}
/// The value of a setting, as the file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Plain {
    Switch(bool),
    Number(f64),
    Text(String),
}
impl Plain {
    fn of(v: &Value) -> Option<Self> {
        Some(match v {
            Value::Bool(b) => Self::Switch(*b),
            Value::Num(n) => Self::Number(*n),
            Value::Text(t) => Self::Text(t.to_string()),
            _ => return None,
        })
    }
    fn value(&self) -> Value {
        match self {
            Self::Switch(b) => (*b).into(),
            Self::Number(n) => (*n).into(),
            Self::Text(t) => Value::text(t),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Setup {
    /// A file of the folder, or one of `SHIPPED`.
    pub script: String,
    pub on: bool,
    /// Ports by the names that last. None is no port at all.
    pub input: Option<String>,
    pub output: Option<String>,
    pub looks: Looks,
    pub values: BTreeMap<String, Plain>,
    /// Where it may send network messages, and hear them from.
    pub allowed: Vec<String>,
}
/// Everything about scripts and the network that outlasts the program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Kept {
    pub automatic: bool,
    pub stations: Vec<Setup>,
    /// Ports whose script was taken away by hand.
    pub alone: Vec<String>,
    pub network: net::host::Setup,
}
impl Default for Kept {
    fn default() -> Self {
        Self {
            automatic: true,
            stations: vec![],
            alone: vec![],
            network: Default::default(),
        }
    }
}

// ----------------------------------------------------------------- scripts

/// A script file, read.
pub struct Entry {
    pub key: String,
    pub text: Rc<str>,
    pub program: std::result::Result<Rc<Program>, Fault>,
    /// Goes up whenever the text changes.
    revision: u64,
    stamp: Option<(SystemTime, u64)>,
}
impl Entry {
    fn new(key: &str, text: std::result::Result<String, String>, revision: u64) -> Self {
        let (text, program) = match text {
            Ok(t) => {
                let program = lang::read(&t);
                (t, program)
            }
            Err(e) => (String::new(), Err(Fault::new(1, e))),
        };
        Self {
            key: key.into(),
            text: text.into(),
            program,
            revision,
            stamp: None,
        }
    }
    pub fn own(&self) -> bool {
        !self.key.starts_with(':')
    }
    /// What it calls itself, or its file while it cannot be read.
    pub fn name(&self) -> &str {
        match &self.program {
            Ok(p) => &p.name,
            Err(_) => &self.key,
        }
    }
}
pub struct Library {
    pub all: Vec<Entry>,
    revision: u64,
}
impl Default for Library {
    fn default() -> Self {
        let read = |(key, text): &(&str, &str)| Entry::new(key, Ok((*text).into()), 0);
        Self {
            all: SHIPPED.iter().map(read).collect(),
            revision: 0,
        }
    }
}
impl Library {
    pub fn find(&self, key: &str) -> Option<&Entry> {
        self.all.iter().find(|e| e.key == key)
    }
    /// Look at the folder. Only files that changed are read. True if any did.
    fn look(&mut self, folder: Option<&Path>, all: bool) -> bool {
        let files = folder.and_then(|f| std::fs::read_dir(f).ok());
        let files = files.into_iter().flatten().flatten().map(|e| e.path());
        let mut files: Vec<_> = files
            .filter(|p| p.extension().is_some_and(|e| e == ENDING))
            .collect();
        files.sort();
        let mut news = false;
        let mut seen = vec![];
        for (n, path) in files.into_iter().take(FILES + 1).enumerate() {
            let Some(key) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Ok(meta) = path.metadata() else { continue };
            seen.push(key.to_string());
            let stamp = (
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                meta.len(),
            );
            let at = self.all.iter().position(|e| e.key == key);
            let known = at.and_then(|i| self.all[i].stamp);
            // One more than are read stands in the list to say so.
            let over = n == FILES;
            let same = match over {
                true => at.is_some_and(|i| self.all[i].stamp.is_none()),
                false => known == Some(stamp) && !all,
            };
            if same {
                continue;
            }
            let text = match meta.len() as usize > lang::MAX_FILE || !meta.is_file() {
                _ if over => Err(told!("Up to {FILES} scripts are read, in order of name", FILES)),
                true => Err(say("The file is too large for a script").into()),
                false => std::fs::read_to_string(&path)
                    .map_err(|e| told!("The file could not be read: {e}", e)),
            };
            // Touched, and still the same.
            let same = |e: &Entry| text.as_ref().is_ok_and(|t| **t == *e.text);
            if let Some(e) = at.map(|i| &mut self.all[i]).filter(|e| !all && same(e)) {
                e.stamp = Some(stamp);
                continue;
            }
            self.revision += 1;
            let mut e = Entry::new(key, text, self.revision);
            e.stamp = (!over).then_some(stamp);
            news = true;
            match at {
                Some(i) => self.all[i] = e,
                None => self.all.push(e),
            }
        }
        let n = self.all.len();
        self.all.retain(|e| !e.own() || seen.contains(&e.key));
        news || self.all.len() != n
    }
    /// The first script that knows a port by its name, the user's own first.
    fn fits(&self, name: &str) -> Option<&Entry> {
        let name = name.to_lowercase();
        let own = self.all.iter().filter(|e| e.own());
        let rest = self.all.iter().filter(|e| !e.own());
        own.chain(rest).find(|e| {
            let ports = e.program.as_ref().map_or(&[][..], |p| &p.ports);
            ports.iter().any(|p| name.contains(&p.to_lowercase()))
        })
    }
    /// The same by what a device says it is.
    fn answers(&self, bytes: &[u8]) -> Option<&Entry> {
        let own = self.all.iter().filter(|e| e.own());
        let rest = self.all.iter().filter(|e| !e.own());
        own.chain(rest).find(|e| {
            let all = e.program.as_ref().map_or(&[][..], |p| &p.identities);
            all.iter().any(|p| script::fits(p, bytes))
        })
    }
    fn asks(&self) -> bool {
        let asks = |e: &Entry| e.program.as_ref().is_ok_and(|p| !p.identities.is_empty());
        self.all.iter().any(asks)
    }
}

// ---------------------------------------------------------------- stations

/// Which way a line of the monitor went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    In,
    Out,
    Said,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: Instant,
    pub way: Way,
    pub text: String,
}
/// Lines that came last. Old ones make way.
#[derive(Default)]
pub struct Feed {
    pub lines: VecDeque<Line>,
    /// Nothing is added while somebody reads.
    pub held: bool,
}
impl Feed {
    pub fn add(&mut self, at: Instant, way: Way, text: String) {
        if self.held {
            return;
        }
        if self.lines.len() >= LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(Line { at, way, text });
    }
}

/// What a script was started with. It starts again when this changes.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    input: Option<(String, u64)>,
    output: Option<(String, u64)>,
    revision: u64,
}
struct Live {
    script: Script,
    key: Key,
    out: Option<ports::Out>,
}
impl Live {
    fn send(&mut self) {
        for e in self.script.effects.drain(..) {
            if let (Effect::Bytes(b) | Effect::Later(b), Some(out)) = (e, &self.out) {
                out.later(b);
            }
        }
    }
}
/// How a station is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    /// The script is not in the folder.
    Gone,
    Away,
    Busy,
    Broken,
    /// The file has a mistake, and what was read before it goes on.
    Before,
    Stopped,
    Runs,
}
impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Gone => "No script",
            Self::Away => "Not here",
            Self::Busy => "Busy",
            Self::Broken => "Error",
            Self::Before => "Runs as before",
            Self::Stopped => "Stopped",
            Self::Runs => "Runs",
        }
    }
}
pub struct Station {
    pub setup: Setup,
    /// Tells stations apart, wherever they stand in the list.
    pub serial: u64,
    live: Option<Box<Live>>,
    tried: Option<Key>,
    cursor: Cursor,
    /// It was found, and nobody has been told yet.
    found: bool,
    /// Why it could not be started.
    pub broken: Option<Fault>,
    /// What went wrong since, and how often.
    pub faults: Vec<(Fault, u32)>,
    pub feed: Feed,
}
impl Station {
    fn new(setup: Setup, serial: u64) -> Self {
        Self {
            cursor: match setup.looks {
                Looks::Own => Cursor::own(0),
                _ => Cursor::default(),
            },
            setup,
            serial,
            live: None,
            tried: None,
            found: false,
            broken: None,
            faults: vec![],
            feed: Feed::default(),
        }
    }
    fn uses(&self, id: &str) -> bool {
        let is = |p: &Option<String>| p.as_deref() == Some(id);
        is(&self.setup.input) || is(&self.setup.output)
    }
    fn blame(&mut self, f: Fault) {
        if let Some(old) = self.faults.iter_mut().find(|o| o.0 == f) {
            old.1 = old.1.saturating_add(1);
            return;
        }
        if self.faults.len() >= FAULTS {
            self.faults.remove(0);
        }
        self.faults.push((f, 1));
    }
}
/// A port that is asked who it is.
struct Probe {
    port: String,
    asked: Option<Instant>,
    began: Instant,
}

pub struct Stations {
    pub list: Vec<Station>,
    pub library: Library,
    pub automatic: bool,
    alone: Vec<String>,
    shared: Cursor,
    /// Notes that scripts play, until they are taken.
    notes: Vec<(Instant, LiveMidi)>,
    probes: Vec<Probe>,
    asked: Vec<String>,
    /// Ports that were there when they were last matched.
    met: Vec<String>,
    serial: u64,
    /// Goes up when another project comes on show.
    pub epoch: u64,
    pub(super) looked: Option<Instant>,
    saved: Option<Kept>,
}
impl Default for Stations {
    fn default() -> Self {
        Self {
            list: vec![],
            library: Library::default(),
            automatic: true,
            alone: vec![],
            shared: Cursor::own(0),
            notes: vec![],
            probes: vec![],
            asked: vec![],
            met: vec![],
            serial: 0,
            epoch: 0,
            looked: None,
            saved: None,
        }
    }
}
impl Stations {
    fn place(&self, serial: u64) -> Option<usize> {
        self.list.iter().position(|s| s.serial == serial)
    }
    /// Whether scripts have to be looked after even when nothing moves.
    pub fn busy(&self) -> bool {
        !self.probes.is_empty() || self.list.iter().any(|s| s.live.is_some())
    }
    /// A script listens to this port.
    pub fn hears(&self, id: &str) -> bool {
        let mine = |s: &Station| s.live.is_some() && s.setup.input.as_deref() == Some(id);
        self.list.iter().any(mine)
    }
    /// The rest of what comes from this port plays notes.
    pub fn plays(&self, id: &str) -> bool {
        let keys = |s: &Station| s.live.as_ref().is_some_and(|l| l.script.program.keys);
        let mine = |s: &Station| s.setup.input.as_deref() == Some(id) && keys(s);
        self.list.iter().any(mine)
    }
    /// A script speaks to this port or listens to it, so nothing else may.
    pub fn has(&self, id: &str) -> bool {
        self.list.iter().any(|s| s.live.is_some() && s.uses(id))
    }
    pub fn moved_on(&mut self) {
        self.epoch += 1;
        self.shared.moved_on();
        self.list.iter_mut().for_each(|s| s.cursor.moved_on());
    }
    /// The last words of every script, without a program to look at.
    pub fn leave(&mut self) {
        for live in self.list.iter_mut().filter_map(|s| s.live.as_mut()) {
            live.script.leave();
            live.send();
        }
        self.list.iter_mut().for_each(|s| s.live = None);
    }
    /// Ports that have to be open for reading and writing.
    fn wants(&self) -> BTreeMap<String, (bool, bool)> {
        let mut out: BTreeMap<String, (bool, bool)> = BTreeMap::new();
        for s in self.list.iter().filter(|s| s.setup.on) {
            if self.library.find(&s.setup.script).is_none() && s.live.is_none() {
                continue;
            }
            if let Some(id) = &s.setup.input {
                out.entry(id.clone()).or_default().0 = true;
            }
            if let Some(id) = &s.setup.output {
                out.entry(id.clone()).or_default().1 = true;
            }
        }
        for p in &self.probes {
            out.insert(p.port.clone(), (true, true));
        }
        out
    }
}

/// The bytes of a message that came in.
fn bytes_of(m: LiveMidi) -> Option<[u8; 3]> {
    Some(match m {
        LiveMidi::On {
            channel,
            key,
            velocity,
        } => [0x90 | channel & 15, key, velocity],
        LiveMidi::Off { channel, key } => [0x80 | channel & 15, key, 0],
        LiveMidi::Control {
            channel,
            control,
            value,
        } => [0xb0 | channel & 15, control, value],
        LiveMidi::Bend { channel, value } => {
            let v = (value as i32 + 8192).clamp(0, 16383) as u16;
            [0xe0 | channel & 15, (v & 127) as u8, (v >> 7) as u8]
        }
        LiveMidi::Pressure {
            channel,
            key: Some(key),
            value,
        } => [0xa0 | channel & 15, key, value],
        LiveMidi::Pressure { channel, value, .. } => [0xd0 | channel & 15, value, 0],
        LiveMidi::Lift { .. } | LiveMidi::Express { .. } => return None,
    })
}
/// Bytes with what they mean.
pub fn words(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    const SHOWN: usize = 24;
    let mut out = String::new();
    for (i, b) in bytes.iter().take(SHOWN).enumerate() {
        let _ = write!(out, "{}{b:02x}", if i > 0 { " " } else { "" });
    }
    if bytes.len() > SHOWN {
        out += &told!(" and {n} more", n = bytes.len() - SHOWN);
    }
    let [first, a, b] = [0, 1, 2].map(|i| bytes.get(i).copied().unwrap_or(0));
    let channel = (first & 15) + 1;
    let meaning = match first >> 4 {
        0x8 => told!("Note {a} up", a),
        0x9 if b == 0 => told!("Note {a} up", a),
        0x9 => told!("Note {a} down, {b}", a, b),
        0xa => told!("Pressure of note {a}, {b}", a, b),
        0xb => told!("CC {a}, {b}", a, b),
        0xc => told!("Program {number}", number = a + 1),
        0xd => told!("Pressure, {a}", a),
        0xe => told!("Pitch bend, {what}", what = (b as u16) << 7 | a as u16),
        _ => return out,
    };
    // Several in a row are told by the first.
    if bytes.len() > 3 {
        return out;
    }
    told!("{out}  •  {meaning}, channel {channel}", out, meaning, channel)
}

impl Studio {
    // ------------------------------------------------------------- settings

    fn stations_file(&self) -> Option<PathBuf> {
        Some(self.control.folder.as_ref()?.join("controllers.json"))
    }
    /// Read what is remembered about controllers with scripts.
    pub(super) fn stations_load(&mut self) {
        let folder = self.profile_folder();
        self.control.stations.library.look(folder.as_deref(), true);
        let Some(path) = self.stations_file() else {
            return;
        };
        let read = || -> Result<Kept> {
            ensure!(path.metadata()?.len() < 1 << 20, "The file is too large");
            Ok(serde_json::from_slice(&std::fs::read(&path)?)?)
        };
        match read() {
            Ok(kept) => self.stations_take(kept),
            Err(_) if !path.exists() => {}
            Err(e) => {
                // Kept as it is until something new is stored.
                let _ = std::fs::copy(&path, path.with_extension("json.old"));
                self.status = said!("Controller settings could not be read   •   {e:#}", e);
            }
        }
        self.control.stations.saved = Some(self.stations_kept());
    }
    fn stations_take(&mut self, kept: Kept) {
        let s = &mut self.control.stations;
        s.automatic = kept.automatic;
        s.alone = kept.alone.into_iter().take(256).collect();
        s.list.clear();
        for mut setup in kept.stations.into_iter().take(MOST) {
            setup.allowed.retain(|a| net::host::target(a).is_some());
            setup.allowed.truncate(net::host::TARGETS);
            s.serial += 1;
            s.list.push(Station::new(setup, s.serial));
        }
        self.control.net.set = kept.network.sane();
    }
    fn stations_kept(&self) -> Kept {
        let s = &self.control.stations;
        Kept {
            automatic: s.automatic,
            stations: s.list.iter().map(|s| s.setup.clone()).collect(),
            alone: s.alone.clone(),
            network: self.control.net.set.clone(),
        }
    }
    pub(super) fn stations_store(&mut self) {
        let Some(path) = self.stations_file() else {
            return;
        };
        let now = self.stations_kept();
        if self.control.stations.saved.as_ref() == Some(&now) {
            return;
        }
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::swap_file(&path, |f| Ok(serde_json::to_writer_pretty(f, &now)?))
        };
        if let Err(e) = write() {
            self.status = said!("Controller settings could not be saved   •   {e:#}", e);
        }
        self.control.stations.saved = Some(now);
    }

    // --------------------------------------------------------- connections

    /// Say which ports scripts need, before ports are opened and closed.
    pub(super) fn stations_ports(&mut self) {
        self.stations_look();
        self.stations_match();
        self.control.ports.scripted = self.control.stations.wants();
    }
    /// Read scripts that have changed, now and then.
    fn stations_look(&mut self) {
        let folder = self.profile_folder();
        let s = &mut self.control.stations;
        if folder.is_none() || s.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        s.looked = Some(Instant::now());
        if s.library.look(folder.as_deref(), false) {
            // Another script may know a port that is here already.
            s.met.clear();
            s.asked.clear();
        }
    }
    /// Read every script again, changed or not, and start those in use.
    pub fn stations_reload(&mut self) -> Result<()> {
        let folder = self.profile_folder();
        let s = &mut self.control.stations;
        s.library.look(folder.as_deref(), true);
        for x in &mut s.list {
            (x.tried, x.broken) = (None, None);
            x.faults.clear();
            if let Some(l) = &mut x.live {
                l.key.revision = u64::MAX;
            }
        }
        s.met.clear();
        s.asked.clear();
        let broken = s.library.all.iter().find(|e| e.program.is_err());
        self.status = match broken {
            Some(e) => {
                let why = e.program.as_ref().err().map(Fault::to_string);
                said!("{key}   •   {why}", key = e.key, why = why.unwrap_or_default())
            }
            None => said!("{all} controller scripts", all = s.library.all.len()),
        };
        self.control_connect()
    }
    /// Give a script to ports that one of them knows.
    fn stations_match(&mut self) {
        let known: Vec<(String, String, bool)> = self
            .control
            .ports
            .known
            .iter()
            .filter(|p| p.input)
            .map(|p| (p.id.clone(), p.name.clone(), p.output))
            .collect();
        let c = &mut self.control;
        let s = &mut c.stations;
        s.met.retain(|id| known.iter().any(|k| k.0 == *id));
        s.asked.retain(|id| known.iter().any(|k| k.0 == *id));
        if !s.automatic {
            s.probes.clear();
            return;
        }
        let mut found = vec![];
        let asks = s.library.asks();
        for (id, name, output) in &known {
            let role = c.ports.setups.get(id).map(|p| p.roles).unwrap_or_default();
            let free = !role.surface && !s.alone.contains(id) && !s.list.iter().any(|x| x.uses(id));
            if !free {
                s.probes.retain(|p| p.port != *id);
                continue;
            }
            if !s.met.contains(id) {
                s.met.push(id.clone());
                if let Some(e) = s.library.fits(name) {
                    found.push((id.clone(), *output, e.key.clone()));
                    continue;
                }
            }
            // Only a port that nothing uses is asked anything.
            if asks && *output && !role.any() && !s.asked.contains(id) {
                s.asked.push(id.clone());
                s.probes.push(Probe {
                    port: id.clone(),
                    asked: None,
                    began: Instant::now(),
                });
            }
        }
        let mut done = vec![];
        for (i, p) in s.probes.iter_mut().enumerate() {
            let here = known.iter().find(|k| k.0 == p.port);
            let Some((id, _, output)) = here else {
                done.push(i);
                continue;
            };
            match (p.asked, c.ports.out(id)) {
                (None, Some(out)) => {
                    out.now(WHO.to_vec());
                    p.asked = Some(Instant::now());
                }
                (Some(_), _) => {
                    let slot = c.ports.slot_of(id);
                    let all = slot.map_or(vec![], |k| c.ports.system(k));
                    if let Some(e) = all.iter().find_map(|b| s.library.answers(b)) {
                        found.push((id.clone(), *output, e.key.clone()));
                        done.push(i);
                    }
                }
                _ => {}
            }
            let since = p.asked.unwrap_or(p.began);
            if since.elapsed() > ANSWER && !done.contains(&i) {
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            s.probes.remove(i);
        }
        for (id, output, key) in found {
            if self.station_add(&key, Some(id), output).is_ok() {
                if let Some(x) = self.control.stations.list.last_mut() {
                    x.found = true;
                }
                self.stations_store();
            }
        }
    }
    /// A new station. Its serial number tells it apart.
    pub fn station_add(&mut self, key: &str, port: Option<String>, both: bool) -> Result<u64> {
        let s = &mut self.control.stations;
        ensure!(s.list.len() < MOST, "There are {MOST} controllers already", MOST);
        s.serial += 1;
        let setup = Setup {
            script: key.into(),
            on: true,
            output: port.clone().filter(|_| both),
            input: port,
            ..Setup::default()
        };
        s.list.push(Station::new(setup, s.serial));
        Ok(s.serial)
    }
    pub fn station_remove(&mut self, i: usize) -> Result<()> {
        ensure!(i < self.control.stations.list.len(), "It is gone");
        self.station_stop(i);
        let s = &mut self.control.stations;
        let old = s.list.remove(i);
        // Or it would be back at once.
        s.alone.extend(old.setup.input);
        s.alone.dedup();
        self.stations_store();
        self.control_connect()
    }
    /// Change what a station is made of. Whatever has to start again does.
    pub fn station_change(&mut self, i: usize, edit: impl FnOnce(&mut Setup)) -> Result<()> {
        let Some(x) = self.control.stations.list.get_mut(i) else {
            bail!("Add a controller first");
        };
        let old = x.setup.clone();
        let mut new = old.clone();
        edit(&mut new);
        if new.script != old.script || new.looks != old.looks {
            self.station_stop(i);
        }
        let s = &mut self.control.stations;
        let x = &mut s.list[i];
        if new.script != old.script || new.looks != old.looks {
            (x.broken, x.tried) = (None, None);
            x.faults.clear();
        }
        if new.looks != old.looks {
            x.cursor = match new.looks {
                Looks::Own => Cursor::own(self.now.track),
                _ => Cursor::default(),
            };
        }
        if let Some(id) = &new.input {
            s.alone.retain(|a| a != id);
        }
        x.setup = new;
        self.stations_store();
        self.control_connect()
    }
    /// Change one of the script's own settings, without a new start.
    pub fn station_set(&mut self, i: usize, name: &str, v: &Value) {
        let Some(x) = self.control.stations.list.get_mut(i) else {
            return;
        };
        if let Some(p) = Plain::of(v) {
            x.setup.values.insert(name.into(), p);
        }
        let serial = x.serial;
        self.station_event(serial, Instant::now(), |s, w| s.set(name, v, w));
        self.stations_store();
    }
    /// The value of a setting now.
    pub fn station_value(&self, i: usize, s: &lang::Setting) -> Value {
        let x = self.control.stations.list.get(i);
        let v = x
            .and_then(|x| x.setup.values.get(&s.name))
            .map(Plain::value);
        v.filter(|v| s.fits(v)).unwrap_or_else(|| s.first.clone())
    }
    fn station_stop(&mut self, i: usize) {
        let Some(x) = self.control.stations.list.get(i) else {
            return;
        };
        let serial = x.serial;
        self.station_event(serial, Instant::now(), |s, w| {
            s.stop(w);
            w.let_all_go();
        });
        if let Some(i) = self.control.stations.place(serial) {
            self.control.stations.list[i].live = None;
        }
    }
    pub fn station_state(&self, x: &Station) -> State {
        let ports = &self.control.ports;
        let away = |id: &String| ports.slot_of(id).is_none();
        let busy = |id: &String| ports.trouble(id).is_some_and(|t| t != say("Disconnected"));
        let all = [&x.setup.input, &x.setup.output];
        match &x.live {
            _ if !x.setup.on => State::Off,
            Some(l) if x.broken.is_some() && !l.script.over => State::Before,
            _ if x.broken.is_some() => State::Broken,
            Some(l) if l.script.over => State::Stopped,
            Some(_) => State::Runs,
            None if self
                .control
                .stations
                .library
                .find(&x.setup.script)
                .is_none() =>
            {
                State::Gone
            }
            None if all.into_iter().flatten().any(busy) => State::Busy,
            None if all.into_iter().flatten().any(away) => State::Away,
            None => State::Away,
        }
    }
    /// Start and stop scripts as their ports, files and settings are now.
    pub(super) fn stations_connect(&mut self) {
        for i in 0..self.control.stations.list.len() {
            let c = &self.control;
            let x = &c.stations.list[i];
            let entry = c.stations.library.find(&x.setup.script);
            let port = |id: &String| {
                let open = c.ports.slot_of(id).is_some() && c.ports.trouble(id).is_none();
                open.then(|| (id.clone(), c.opened.get(id).copied().unwrap_or(0)))
            };
            let input = x.setup.input.as_ref().map(port);
            let output = x.setup.output.as_ref().and_then(port);
            if !x.setup.on || input == Some(None) {
                if x.live.is_some() {
                    self.station_stop(i);
                }
                self.control.stations.list[i].tried = None;
                continue;
            }
            // A file that has gone for a moment is being saved. What runs
            // goes on, as it does with a file that has a mistake in it.
            let Some(entry) = entry else { continue };
            let key = Key {
                input: input.flatten(),
                output,
                revision: entry.revision,
            };
            if x.live.as_ref().is_some_and(|l| l.key == key) || x.tried.as_ref() == Some(&key) {
                continue;
            }
            let values = x.setup.values.iter();
            let values = values.map(|(k, v)| (k.clone(), v.value())).collect();
            let made = entry.program.clone();
            let made = made.and_then(|p| Script::new(p, &values));
            let ports = |k: &Key| (k.input.clone(), k.output.clone());
            let moved = x
                .live
                .as_ref()
                .is_some_and(|l| ports(&l.key) != ports(&key));
            let out = key.output.as_ref().and_then(|k| c.ports.out(&k.0));
            if made.is_ok() || moved {
                self.station_stop(i);
            }
            let x = &mut self.control.stations.list[i];
            x.tried = Some(key.clone());
            match made {
                Err(e) => x.broken = Some(e),
                Ok(script) => {
                    x.broken = None;
                    x.faults.clear();
                    let found = std::mem::take(&mut x.found).then(|| script.program.name.clone());
                    let port = x.setup.input.clone();
                    x.live = Some(Box::new(Live { script, key, out }));
                    let serial = x.serial;
                    let now = Instant::now();
                    if let (Some(name), Some(id)) = (found, port) {
                        self.status = said!("{port_name}   •   {name}", port_name = self.port_name(&id), name);
                    }
                    self.station_event(serial, now, |s, w| s.start(w, now));
                }
            }
        }
    }

    // ------------------------------------------------------------- messages

    /// Let a script do something in the program, and carry out what it wants
    /// done elsewhere. None if it does not run, or is at it already.
    fn station_event<T>(
        &mut self,
        serial: u64,
        at: Instant,
        f: impl FnOnce(&mut Script, &mut Reach<'_>) -> T,
    ) -> Option<T> {
        let s = &mut self.control.stations;
        let i = s.place(serial)?;
        let mut live = s.list[i].live.take()?;
        let shares = s.list[i].setup.looks == Looks::Shared;
        let mut cursor = std::mem::take(match shares {
            true => &mut s.shared,
            false => &mut s.list[i].cursor,
        });
        let epoch = s.epoch;
        let mut notes = std::mem::take(&mut s.notes);
        let done = f(
            &mut live.script,
            &mut Reach::new(self, &mut cursor, at, &mut notes),
        );
        // A command may have put another project on show, or changed the list.
        let s = &mut self.control.stations;
        if s.epoch != epoch {
            cursor.moved_on();
        }
        notes.append(&mut s.notes);
        s.notes = notes;
        let place = s.place(serial);
        match (shares, place) {
            (true, _) => s.shared = cursor,
            (false, Some(i)) => s.list[i].cursor = cursor,
            _ => {}
        }
        let Some(i) = place else {
            live.script.leave();
            live.send();
            return Some(done);
        };
        let now = Instant::now();
        let effects = std::mem::take(&mut live.script.effects);
        let faults = std::mem::take(&mut live.script.faults);
        let x = &mut s.list[i];
        faults.into_iter().for_each(|f| x.blame(f));
        let mut far = vec![];
        let mut told = None;
        for e in effects {
            match e {
                Effect::Bytes(b) | Effect::Later(b) if live.out.is_none() => {
                    x.feed
                        .add(now, Way::Out, told!("No port   {words}", words = words(&b)));
                }
                Effect::Bytes(b) => {
                    x.feed.add(now, Way::Out, words(&b));
                    live.out.iter().for_each(|o| o.now(b.clone()));
                }
                Effect::Later(b) => {
                    x.feed.add(now, Way::Out, words(&b));
                    live.out.iter().for_each(|o| o.later(b.clone()));
                }
                Effect::Notify(t) => told = Some(t),
                Effect::Log(t) => x.feed.add(now, Way::Said, t),
                Effect::Osc {
                    to,
                    address,
                    values,
                } => far.push((to, address, values)),
            }
        }
        x.live = Some(live);
        for (to, address, values) in far {
            let allowed = &self.control.stations.list[i].setup.allowed;
            let sent = self.control.net.send(allowed, &to, &address, &values);
            let x = &mut self.control.stations.list[i];
            match sent {
                Ok(text) => x.feed.add(now, Way::Out, text),
                Err(e) => x.blame(Fault::new(0, e)),
            }
        }
        if let Some(t) = told {
            self.status = t.into();
        }
        Some(done)
    }
    fn stations_on(&self, id: &str) -> Vec<u64> {
        let all = self.control.stations.list.iter();
        let mine = all.filter(|s| s.live.is_some() && s.setup.input.as_deref() == Some(id));
        mine.map(|s| s.serial).collect()
    }
    /// Give a message to the scripts of its port. True if one had a use for it.
    pub(super) fn station_message(&mut self, h: &Heard, id: &str) -> bool {
        let mut used = false;
        for serial in self.stations_on(id) {
            if let (Some(b), Some(i)) = (bytes_of(h.message), self.control.stations.place(serial)) {
                let n = if b[0] >> 4 == 0xd { 2 } else { 3 };
                let feed = &mut self.control.stations.list[i].feed;
                feed.add(h.at, Way::In, words(&b[..n]));
            }
            let heard = self.station_event(serial, h.at, |s, w| s.hear(h.message, w, h.at));
            used |= heard == Some(true);
        }
        used
    }
    /// Whether a script has made this control one of the user's own knobs,
    /// which are learned as such.
    pub(super) fn station_frees(&mut self, h: &Heard, id: &str) -> bool {
        let mut all = self.stations_on(id).into_iter();
        all.any(|serial| {
            self.station_event(serial, h.at, |s, w| s.turns_free(h.message, w, h.at)) == Some(true)
        })
    }
    /// Exclusive messages of the ports of scripts.
    pub(super) fn stations_system(&mut self) {
        let all = self.control.stations.list.iter();
        let mut ports: Vec<String> = all
            .filter(|s| s.live.is_some())
            .filter_map(|s| s.setup.input.clone())
            .collect();
        ports.sort();
        ports.dedup();
        for id in ports {
            let slot = self.control.ports.slot_of(&id);
            let all = slot.map_or(vec![], |i| self.control.ports.system(i));
            for bytes in all {
                let now = Instant::now();
                for serial in self.stations_on(&id) {
                    if let Some(i) = self.control.stations.place(serial) {
                        let feed = &mut self.control.stations.list[i].feed;
                        feed.add(now, Way::In, words(&bytes));
                    }
                    self.station_event(serial, now, |s, w| s.exclusive(&bytes, w, now));
                }
            }
        }
    }
    /// A network message for the scripts that may hear its sender. True if one
    /// had a use for it.
    pub(super) fn stations_far(
        &mut self,
        from: std::net::SocketAddr,
        address: &str,
        values: &[Value],
        at: Instant,
    ) -> bool {
        let hears = |x: &&Station| {
            let mut all = x.setup.allowed.iter().filter_map(|a| net::host::target(a));
            x.live.is_some() && all.any(|a| a.ip() == from.ip())
        };
        let all = self.control.stations.list.iter().filter(hears);
        let all: Vec<u64> = all.map(|x| x.serial).collect();
        let mut used = false;
        for serial in all {
            let heard = self.station_event(serial, at, |s, w| s.osc(address, values, w, at));
            if heard == Some(true) {
                used = true;
                if let Some(i) = self.control.stations.place(serial) {
                    let feed = &mut self.control.stations.list[i].feed;
                    feed.add(at, Way::In, net::host::shown(address, values));
                }
            }
        }
        used
    }
    /// Timers, changes, and what the devices show.
    pub(super) fn stations_tick(&mut self) {
        let all = self.control.stations.list.iter();
        let all: Vec<u64> = all.filter(|s| s.live.is_some()).map(|s| s.serial).collect();
        for serial in all {
            let now = Instant::now();
            self.station_event(serial, now, |s, w| s.tick(w, now));
        }
    }
    /// Notes that scripts have played since the last time.
    pub(super) fn stations_notes(&mut self) -> Vec<(Instant, LiveMidi)> {
        std::mem::take(&mut self.control.stations.notes)
    }
    /// Where the scripts of the user are.
    pub(super) fn script_folder(&self) -> Option<PathBuf> {
        self.profile_folder()
    }
    /// Put a copy of a script in the user's folder, to change it there.
    pub fn station_copy(&mut self, i: usize) -> Result<PathBuf> {
        let folder = self
            .script_folder()
            .context("There is no settings folder")?;
        let x = self.control.stations.list.get(i);
        let key = x.context("Add a controller first")?.setup.script.clone();
        let entry = self.control.stations.library.find(&key);
        let entry = entry.context("The script is gone")?;
        let stem = key.trim_start_matches(':');
        let stem = stem.strip_suffix(&format!(".{ENDING}")).unwrap_or(stem);
        let text = entry.text.to_string();
        std::fs::create_dir_all(&folder)?;
        for n in 1..1000 {
            let name = match n {
                1 => format!("my-{stem}.{ENDING}"),
                n => format!("my-{stem}-{n}.{ENDING}"),
            };
            let path = folder.join(&name);
            if path.exists() {
                continue;
            }
            session::atomic_file(&path, false, |f| {
                Ok(std::io::Write::write_all(f, text.as_bytes())?)
            })?;
            self.control.stations.library.look(Some(&folder), false);
            self.station_change(i, |s| s.script = name)?;
            return Ok(path);
        }
        bail!("There are too many copies already")
    }
}
#[cfg(test)]
impl Studio {
    /// The cursor of a station, for tests that look at where it is.
    pub fn station_bank(&self, i: usize) -> usize {
        self.control.stations.list[i].cursor.bank
    }
}
