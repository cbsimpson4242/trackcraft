// SPDX-License-Identifier: GPL-3.0-or-later
//! Every MIDI port at once. A port has a lasting name, roles that say what it
//! is used for, and settings that are kept for when it is plugged in again.
//!
//! A thread looks for ports that come and go. Every open input has a thread
//! that notes when each message came, and every open output one that writes, so
//! a slow device holds up neither the screen nor the sound.
use super::{
    direct::{Direct, Wall},
    *,
};
use crate::{
    audio::Board,
    session::{
        mpe::{Resolver, Zones},
        Beat, LiveMidi, MidiInput,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{ErrorKind, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::Duration,
};

/// Ports that can be open for notes at once. Each has 16 channels of its own
/// in `session::CHANNELS`.
pub const MOST: usize = crate::session::CHANNELS / 16;

/// A port as the system lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    /// Stays the same when the device is plugged in again.
    pub id: String,
    pub name: String,
    pub input: bool,
    pub output: bool,
    pub path: PathBuf,
}
/// Where ports come from.
pub trait Backend: Send + Sync {
    fn list(&self) -> Vec<Port>;
    /// Reading must never block. No data may read as `WouldBlock`.
    fn input(&self, port: &Port) -> Result<Box<dyn Read + Send>>;
    fn output(&self, port: &Port) -> Result<Box<dyn Write + Send>>;
}

/// The raw MIDI ports of ALSA. The kernel names cards by their kind, so a
/// device keeps its name in another socket.
pub struct Alsa {
    pub dev: PathBuf,
    pub proc: PathBuf,
}
impl Default for Alsa {
    fn default() -> Self {
        Self {
            dev: "/dev/snd".into(),
            proc: "/proc/asound".into(),
        }
    }
}
const O_NONBLOCK: i32 = 0o4000;
impl Alsa {
    fn port(&self, path: PathBuf) -> Option<Port> {
        let file = path.file_name()?.to_str()?;
        let (card, device) = file.strip_prefix("midiC")?.split_once('D')?;
        let (card, device): (u32, u32) = (card.parse().ok()?, device.parse().ok()?);
        let folder = self.proc.join(format!("card{card}"));
        let id = std::fs::read_to_string(folder.join("id")).ok();
        let id = id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let id = id.unwrap_or_else(|| format!("card{card}"));
        // The name, then a part for each direction that the device has.
        let info = std::fs::read_to_string(folder.join(format!("midi{device}"))).ok();
        let info = info.unwrap_or_default();
        let name = info.lines().next().unwrap_or("").trim();
        let has = |what: &str| info.lines().any(|l| l.trim_start().starts_with(what));
        let known = has("Input") || has("Output");
        Some(Port {
            name: if name.is_empty() { &id } else { name }.into(),
            id: told!("{id}:{device}", id, device),
            input: !known || has("Input"),
            output: !known || has("Output"),
            path,
        })
    }
    fn open(&self, port: &Port, write: bool) -> Result<std::fs::File> {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        let there = port.path.metadata();
        ensure!(
            there.is_ok_and(|m| m.file_type().is_char_device()),
            "{name} is not connected",
            name = port.name
        );
        std::fs::OpenOptions::new()
            .read(!write)
            .write(write)
            .custom_flags(O_NONBLOCK)
            .open(&port.path)
            .with_context(|| told!("{name} is busy or needs audio group access", name = port.name))
    }
}
impl Backend for Alsa {
    fn list(&self) -> Vec<Port> {
        let files = std::fs::read_dir(&self.dev).into_iter().flatten().flatten();
        let mut all: Vec<_> = files.filter_map(|e| self.port(e.path())).collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }
    fn input(&self, port: &Port) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(self.open(port, false)?))
    }
    fn output(&self, port: &Port) -> Result<Box<dyn Write + Send>> {
        Ok(Box::new(self.open(port, true)?))
    }
}

/// What a port is used for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Roles {
    pub notes: bool,
    pub surface: bool,
    pub clock_in: bool,
    pub clock_out: bool,
    pub instrument: bool,
}
impl Roles {
    fn reads(&self) -> bool {
        self.notes || self.surface || self.clock_in
    }
    fn writes(&self) -> bool {
        self.surface || self.clock_out || self.instrument
    }
    pub fn any(&self) -> bool {
        self.reads() || self.writes()
    }
}
/// Everything that is remembered about a port.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Setup {
    pub name: String,
    pub roles: Roles,
    pub zones: Zones,
    /// Milliseconds that an instrument there is late. It is sent its notes so
    /// much earlier.
    pub latency: f32,
    /// The controller profile that drives it, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}
impl Setup {
    fn valid(&self) -> bool {
        self.zones.valid() && self.latency.abs() <= LATENCY && self.name.chars().count() <= 200
    }
}
/// Most latency either way. Notes are known no longer than this beforehand.
pub const LATENCY: f32 = 60.;

enum Packet {
    Now(Vec<u8>),
    /// Lights and displays, which let notes and the clock go first.
    Later(Vec<u8>),
}
/// An open output. Copies write to the same port. The last one waits until
/// everything is out, so lights are not left on.
#[derive(Clone)]
pub struct Out {
    tx: mpsc::Sender<Packet>,
    failed: Arc<AtomicBool>,
    /// Packets that are still on their way to the port.
    #[cfg(test)]
    left: Arc<std::sync::atomic::AtomicUsize>,
    // After the sender, whose end the thread waits for.
    _thread: Arc<Thread>,
}
struct Thread(Option<std::thread::JoinHandle<()>>);
impl Drop for Thread {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            let _ = t.join();
        }
    }
}
impl Out {
    pub fn start(port: impl Write + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let gone = failed.clone();
        #[cfg(test)]
        let left = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        #[cfg(test)]
        let port = Counted(port, left.clone());
        let thread = std::thread::Builder::new().name("midi-output".into());
        let thread = thread.spawn(move || {
            if write(port, &rx).is_err() {
                gone.store(true, Relaxed);
            }
        })?;
        Ok(Self {
            tx,
            failed,
            #[cfg(test)]
            left,
            _thread: Arc::new(Thread(Some(thread))),
        })
    }
    pub fn now(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            #[cfg(test)]
            self.left.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.tx.send(Packet::Now(bytes));
        }
    }
    pub fn later(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            #[cfg(test)]
            self.left.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.tx.send(Packet::Later(bytes));
        }
    }
    /// Whether the port has all that it was sent so far.
    #[cfg(test)]
    pub fn written(&self) -> bool {
        self.failed() || self.left.load(std::sync::atomic::Ordering::SeqCst) == 0
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Relaxed)
    }
}
/// Tells tests when a packet is out, which is when the port is flushed.
#[cfg(test)]
struct Counted<T>(T, Arc<std::sync::atomic::AtomicUsize>);
#[cfg(test)]
impl<T: Write> Write for Counted<T> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()?;
        self.1.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}
impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.failed() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        self.now(bytes.to_vec());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// Write until everyone has let go of the port. Whole packets only, so that no
/// message is torn.
fn write(mut port: impl Write, rx: &mpsc::Receiver<Packet>) -> std::io::Result<()> {
    let mut put = |mut bytes: &[u8]| -> std::io::Result<()> {
        let began = Instant::now();
        while !bytes.is_empty() {
            match port.write(bytes) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                // The cable takes a third of a millisecond for each byte.
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if began.elapsed() > Duration::from_secs(2) {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        port.flush()
    };
    let mut waiting = VecDeque::new();
    loop {
        let next = match waiting.is_empty() {
            true => rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected),
            false => rx.try_recv(),
        };
        match next {
            Ok(Packet::Now(bytes)) => put(&bytes)?,
            Ok(Packet::Later(bytes)) => waiting.push_back(bytes),
            Err(mpsc::TryRecvError::Empty) => {
                if let Some(bytes) = waiting.pop_front() {
                    put(&bytes)?;
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                return waiting.iter().try_for_each(|bytes| put(bytes));
            }
        }
    }
}

/// A port in use.
struct Open {
    id: String,
    name: String,
    input: Option<MidiInput>,
    out: Option<Out>,
    resolver: Resolver,
    /// The way of its notes past the windows.
    direct: Direct,
    /// Why it could not be opened, and when to try again.
    trouble: Option<(String, Instant)>,
}
/// A message with everything there is to know about where it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub at: Instant,
    /// Position among the open ports, for `Ports::id_of`.
    pub slot: usize,
    pub message: LiveMidi,
    /// Tracks play it already.
    pub struck: bool,
}
/// What happened to a port.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Joined {
        id: String,
        name: String,
    },
    Left {
        name: String,
        notes: bool,
    },
    /// It is there but could not be opened. It is tried again.
    Refused(String),
}

/// Settings of all ports, as the user's settings folder keeps them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub ports: BTreeMap<String, Setup>,
    /// Mappings that work in every project.
    pub mappings: Vec<Mapping>,
}

pub struct Ports {
    backend: Arc<dyn Backend>,
    /// Lists from the thread that looks for ports.
    lists: Option<mpsc::Receiver<Vec<Port>>>,
    pub known: Vec<Port>,
    pub setups: BTreeMap<String, Setup>,
    /// In a lasting order: channels of notes are counted by position.
    open: Vec<Option<Open>>,
    lost: bool,
    /// Ports that scripts read and write, whatever their roles.
    pub scripted: BTreeMap<String, (bool, bool)>,
}
impl Default for Ports {
    fn default() -> Self {
        Self::new(Arc::new(Alsa::default()))
    }
}
impl Ports {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self {
            backend,
            lists: None,
            known: vec![],
            setups: BTreeMap::new(),
            open: vec![],
            lost: false,
            scripted: BTreeMap::new(),
        }
    }
    /// Look for ports from now on, away from the interface.
    pub fn watch(&mut self) {
        if self.lists.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let backend = self.backend.clone();
        let run = move || loop {
            // Ends once nobody waits for the list any more.
            if tx.send(backend.list()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(700));
        };
        let thread = std::thread::Builder::new().name("midi-ports".into());
        if thread.spawn(run).is_ok() {
            self.lists = Some(rx);
        }
    }
    /// Look right now, for whoever has just asked.
    pub fn refresh(&mut self) {
        self.known = self.backend.list();
    }
    pub fn setup(&self, id: &str) -> Setup {
        self.setups.get(id).cloned().unwrap_or_default()
    }
    pub fn setup_mut(&mut self, id: &str) -> &mut Setup {
        self.setups.entry(id.into()).or_default()
    }
    /// Whether a port was there at the last look.
    pub fn present(&self, id: &str) -> bool {
        self.known.iter().any(|p| p.id == id)
    }
    /// Every port that is here or has settings, with whether it is here.
    pub fn all(&self) -> Vec<(String, String, bool)> {
        let mut all: Vec<_> = self
            .known
            .iter()
            .map(|p| (p.id.clone(), p.name.clone(), true))
            .collect();
        for (id, s) in self.setups.iter().filter(|(_, s)| s.roles.any()) {
            if !all.iter().any(|p| p.0 == *id) {
                let name = if s.name.is_empty() { id } else { &s.name };
                let here = self.at(id).is_some();
                all.push((id.clone(), name.clone(), here));
            }
        }
        all.sort();
        all
    }
    fn at(&self, id: &str) -> Option<&Open> {
        self.open.iter().flatten().find(|o| o.id == id)
    }
    /// What is wrong with a port that should be open.
    pub fn trouble(&self, id: &str) -> Option<&str> {
        self.at(id)?.trouble.as_ref().map(|t| t.0.as_str())
    }
    pub fn id_of(&self, slot: usize) -> &str {
        let open = self.open.get(slot).and_then(Option::as_ref);
        open.map_or("", |o| &o.id)
    }
    /// The open output of a port.
    pub fn out(&self, id: &str) -> Option<Out> {
        self.at(id)?.out.clone()
    }
    /// Whether every port has all that it was sent so far.
    #[cfg(test)]
    pub fn written(&self) -> bool {
        let outs = self.open.iter().flatten().filter_map(|o| o.out.as_ref());
        outs.into_iter().all(Out::written)
    }
    /// Whether anybody takes in what this port says.
    #[cfg(test)]
    pub fn reads(&self, id: &str) -> bool {
        let input = self.at(id).and_then(|o| o.input.as_ref());
        input.is_some_and(MidiInput::connected)
    }
    pub fn with_role(&self, role: fn(&Roles) -> bool) -> Vec<String> {
        let open = self.open.iter().flatten();
        let mine = |o: &&Open| role(&self.setup(&o.id).roles) && o.trouble.is_none();
        open.filter(mine).map(|o| o.id.clone()).collect()
    }
    /// The name of the first port that notes come from.
    pub fn listening(&self) -> Option<String> {
        let open = self.open.iter().flatten().filter(|o| o.input.is_some());
        let mut notes = open.filter(|o| self.setup(&o.id).roles.notes);
        notes.next().map(|o| o.name.clone())
    }
    /// Messages may arrive.
    pub fn active(&self) -> bool {
        self.open.iter().flatten().any(|o| o.input.is_some())
    }
    /// Zones as a device has them now.
    pub fn zones(&self, id: &str) -> Zones {
        self.at(id)
            .map_or_else(|| self.setup(id).zones, |o| o.resolver.zones)
    }
    pub fn set_zones(&mut self, id: &str, zones: Zones) {
        self.setup_mut(id).zones = zones;
        let open = self.open.iter_mut().flatten().find(|o| o.id == id);
        if let Some(o) = open {
            o.resolver = Resolver::new(zones);
            o.direct.zones(zones);
        }
    }

    /// Bring what is open in line with what is there and what it is used for.
    /// Returns what came and went.
    pub fn sync(&mut self) -> Vec<Change> {
        if let Some(list) = self.lists.as_ref().and_then(|l| l.try_iter().last()) {
            self.known = list;
        }
        let mut changes = vec![];
        for slot in &mut self.open {
            let Some(o) = slot else { continue };
            let roles = self.setups.get(&o.id).map(|s| s.roles).unwrap_or_default();
            let read = o.input.as_ref().is_none_or(MidiInput::connected);
            let written = o.out.as_ref().is_none_or(|o| !o.failed());
            if o.trouble.is_none() && !(read && written) {
                changes.push(Change::Left {
                    name: o.name.clone(),
                    notes: roles.notes,
                });
                // The list may still have it for a moment.
                o.trouble = Some((say("Disconnected").into(), Instant::now()));
                (o.input, o.out) = (None, None);
            }
            let own = self.scripted.get(&o.id).copied().unwrap_or_default();
            let (reads, writes) = (roles.reads() || own.0, roles.writes() || own.1);
            if !reads && !writes {
                *slot = None;
                continue;
            }
            if !reads {
                o.input = None;
            }
            if !writes {
                o.out = None;
            }
        }
        for p in self.known.clone() {
            let setup = self.setup(&p.id);
            let roles = setup.roles;
            let own = self.scripted.get(&p.id).copied().unwrap_or_default();
            let (reads, writes) = (roles.reads() || own.0, roles.writes() || own.1);
            let want = (reads && p.input, writes && p.output);
            if want == (false, false) {
                continue;
            }
            let i = match self.open.iter().position(|o| {
                let same = |o: &Open| o.id == p.id;
                o.as_ref().is_some_and(same)
            }) {
                Some(i) => i,
                None => {
                    let i = self.open.iter().position(Option::is_none);
                    let i = i.unwrap_or(self.open.len());
                    if i >= MOST {
                        continue;
                    }
                    self.open.resize_with(self.open.len().max(i + 1), || None);
                    self.open[i] = Some(Open {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        input: None,
                        out: None,
                        resolver: Resolver::new(setup.zones),
                        direct: Direct::new(&p.id, i, setup.zones),
                        trouble: None,
                    });
                    i
                }
            };
            let Some(o) = &mut self.open[i] else { continue };
            let have = (o.input.is_some() || !want.0, o.out.is_some() || !want.1);
            if have == (true, true) {
                continue;
            }
            let recent = |t: &(String, Instant)| t.1.elapsed() < Duration::from_millis(900);
            if o.trouble.as_ref().is_some_and(recent) {
                continue;
            }
            let fresh = o.trouble.take().is_none_or(|t| t.0 == say("Disconnected"));
            let opened = (|| -> Result<()> {
                if !have.0 {
                    let port = self.backend.input(&p)?;
                    let direct = o.direct.clone();
                    o.input = Some(MidiInput::heard(port, move |at, m| direct.hear(at, m))?);
                }
                if !have.1 {
                    o.out = Some(Out::start(self.backend.output(&p)?)?);
                }
                Ok(())
            })();
            match opened {
                Ok(()) => {
                    o.name = p.name.clone();
                    self.setups.entry(p.id.clone()).or_default().name = p.name.clone();
                    changes.push(Change::Joined {
                        id: p.id,
                        name: p.name,
                    });
                }
                Err(e) => {
                    o.trouble = Some((told!("{e:#}", e), Instant::now()));
                    if fresh {
                        changes.push(Change::Refused(told!("{e:#}", e)));
                    }
                }
            }
        }
        changes
    }
    /// Messages since the last call in the order they came, as they were sent.
    pub fn drain(&mut self) -> Vec<Heard> {
        let mut all = vec![];
        for (slot, o) in self.open.iter().enumerate() {
            let Some(input) = o.as_ref().and_then(|o| o.input.as_ref()) else {
                continue;
            };
            self.lost |= input.overflowed();
            all.extend(
                input
                    .drain()
                    .into_iter()
                    .map(|(at, message, struck)| Heard {
                        at,
                        slot,
                        message,
                        struck,
                    }),
            );
        }
        all.sort_by_key(|h| h.at);
        all
    }
    /// The places of the ports, whether something is there or not.
    pub fn slots(&self) -> std::ops::Range<usize> {
        0..self.open.len()
    }
    /// Exclusive messages of one port.
    pub fn system(&self, slot: usize) -> Vec<Vec<u8>> {
        let open = self.open.get(slot).and_then(Option::as_ref);
        let input = open.and_then(|o| o.input.as_ref());
        input.map(MidiInput::system).unwrap_or_default()
    }
    /// Transport messages of the ports that may lead.
    pub fn beats(&self) -> Vec<(Instant, Beat)> {
        let mut out = vec![];
        for o in self.open.iter().flatten() {
            let beats = o.input.as_ref().map(MidiInput::beats).unwrap_or_default();
            // Two clocks at once are none. The first one leads.
            if out.is_empty() && self.setup(&o.id).roles.clock_in {
                out = beats;
            }
        }
        out
    }
    /// What a message means to notes: read with the port's zones, on channels
    /// that belong to this port alone.
    pub fn notes(&mut self, h: &Heard, mut sink: impl FnMut(LiveMidi)) {
        let Some(Some(o)) = self.open.get_mut(h.slot) else {
            return;
        };
        let base = (h.slot * 16) as u8;
        o.resolver
            .feed(h.message, |m| sink(m.on_channel(base + m.channel() % 16)));
        if std::mem::take(&mut o.resolver.announced) {
            let zones = o.resolver.zones;
            self.setups.entry(o.id.clone()).or_default().zones = zones;
        }
    }
    /// What goes past the windows from now on.
    pub fn direct(&mut self, slot: usize, board: &Board, wall: Wall, open: bool) {
        if let Some(Some(o)) = self.open.get(slot) {
            o.direct.set(board, wall, open, &o.resolver);
        }
    }
    pub fn slot_of(&self, id: &str) -> Option<usize> {
        let same = |o: &Option<Open>| o.as_ref().is_some_and(|o| o.id == id);
        self.open.iter().position(same)
    }
    pub fn role(&self, slot: usize) -> Roles {
        self.setup(self.id_of(slot)).roles
    }
    /// True once after messages were dropped.
    pub fn overflowed(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }
    /// An input that something else has opened. It may do everything.
    #[cfg(test)]
    pub fn adopt(&mut self, input: MidiInput) {
        let id = "Test".to_string();
        self.setup_mut(&id).roles = Roles {
            notes: true,
            surface: true,
            clock_in: true,
            ..Roles::default()
        };
        self.open.retain(|o| o.as_ref().is_none_or(|o| o.id != id));
        self.open.push(Some(Open {
            name: id.clone(),
            id,
            input: Some(input),
            out: None,
            resolver: Resolver::new(Zones::default()),
            direct: Direct::new("Test", 0, Zones::default()),
            trouble: None,
        }));
    }
    pub fn setups_valid(settings: &Settings) -> bool {
        settings.ports.len() <= 256
            && settings.ports.values().all(Setup::valid)
            && crate::session::control::valid(&settings.mappings)
    }
}

/// Ports in memory, for tests: what a device sends and what it is sent.
#[cfg(test)]
pub mod memory {
    use super::*;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Device {
        here: bool,
        name: String,
        /// Bytes on their way in, and packets that came out.
        sent: VecDeque<u8>,
        received: Vec<(Instant, Vec<u8>)>,
        /// Counts how often it was plugged in. Old cables stay dead.
        plugged: usize,
        /// Whoever reads has come back for more since the last bytes, and found
        /// none. By then it is done with them.
        done: bool,
        /// How long a reader is kept after it has taken bytes, as on a machine
        /// that is busy with other things.
        slow: Duration,
    }
    /// The far ends of all cables.
    #[derive(Clone, Default)]
    pub struct Studio(Arc<Mutex<BTreeMap<String, Device>>>);
    struct End(Studio, String, usize);
    impl End {
        fn with<T>(&self, f: impl FnOnce(&mut Device) -> T) -> std::io::Result<T> {
            let mut all = self.0 .0.lock().unwrap();
            let d = all.get_mut(&self.1);
            let d = d.filter(|d| d.here && d.plugged == self.2);
            d.map(f).ok_or(ErrorKind::NotConnected.into())
        }
    }
    impl Read for End {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let (n, slow) = self.with(|d| {
                let n = buf.len().min(d.sent.len());
                for (to, from) in buf.iter_mut().zip(d.sent.drain(..n)) {
                    *to = from;
                }
                d.done |= n == 0;
                (n, d.slow)
            })?;
            if n > 0 && !slow.is_zero() {
                std::thread::sleep(slow);
            }
            Ok(n)
        }
    }
    impl Write for End {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.with(|d| d.received.push((Instant::now(), buf.to_vec())))?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Studio {
        pub fn plug(&self, id: &str, name: &str) {
            let mut all = self.0.lock().unwrap();
            let d = all.entry(id.into()).or_default();
            (d.here, d.name) = (true, name.into());
            d.sent.clear();
            d.plugged += 1;
        }
        pub fn unplug(&self, id: &str) {
            self.0.lock().unwrap().get_mut(id).unwrap().here = false;
        }
        pub fn send(&self, id: &str, bytes: &[u8]) {
            let mut all = self.0.lock().unwrap();
            let d = all.get_mut(id).unwrap();
            d.sent.extend(bytes);
            d.done = false;
        }
        /// Whether whoever reads has taken every byte and handed on what they
        /// mean. A cable that nobody reads is never done.
        pub fn done(&self, id: &str) -> bool {
            self.0.lock().unwrap()[id].done
        }
        pub fn slow(&self, id: &str, by: Duration) {
            self.0.lock().unwrap().get_mut(id).unwrap().slow = by;
        }
        /// Every byte the device has been sent since the last call.
        pub fn take(&self, id: &str) -> Vec<u8> {
            self.packets(id).into_iter().flat_map(|p| p.1).collect()
        }
        pub fn packets(&self, id: &str) -> Vec<(Instant, Vec<u8>)> {
            let mut all = self.0.lock().unwrap();
            std::mem::take(&mut all.get_mut(id).unwrap().received)
        }
    }
    impl Backend for Studio {
        fn list(&self) -> Vec<Port> {
            let all = self.0.lock().unwrap();
            all.iter()
                .filter(|(_, d)| d.here)
                .map(|(id, d)| Port {
                    id: id.clone(),
                    name: d.name.clone(),
                    input: true,
                    output: true,
                    path: PathBuf::new(),
                })
                .collect()
        }
        fn input(&self, p: &Port) -> Result<Box<dyn Read + Send>> {
            let n = self.0.lock().unwrap()[&p.id].plugged;
            Ok(Box::new(End(self.clone(), p.id.clone(), n)))
        }
        fn output(&self, p: &Port) -> Result<Box<dyn Write + Send>> {
            let n = self.0.lock().unwrap()[&p.id].plugged;
            Ok(Box::new(End(self.clone(), p.id.clone(), n)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{memory::Studio as Desk, *};
    use std::sync::Mutex;

    /// Wait for something that another thread does.
    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(5), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn roles(f: impl FnOnce(&mut Roles)) -> Roles {
        let mut r = Roles::default();
        f(&mut r);
        r
    }

    #[test]
    fn several_ports_work_at_once_and_come_back_after_they_left() {
        let desk = Desk::default();
        desk.plug("keys", "Keys");
        desk.plug("pads", "Pads");
        let mut p = Ports::new(Arc::new(desk.clone()));
        p.refresh();
        assert!(p.sync().is_empty(), "nothing opens by itself");
        p.setup_mut("keys").roles = roles(|r| r.notes = true);
        p.setup_mut("pads").roles = roles(|r| (r.notes, r.surface) = (true, true));
        let joined = |n: &str| Change::Joined {
            id: n.to_lowercase(),
            name: n.into(),
        };
        assert_eq!(p.sync(), [joined("Keys"), joined("Pads")]);
        assert_eq!(p.listening().as_deref(), Some("Keys"));
        assert!(p.out("keys").is_none() && p.out("pads").is_some());
        // The same key on the same channel of both stays two notes.
        desk.send("keys", &[0x90, 60, 100]);
        desk.send("pads", &[0x90, 60, 50, 0x80, 60, 0]);
        let mut heard = vec![];
        until("three messages", || {
            heard.extend(p.drain());
            heard.len() == 3
        });
        let mut notes = vec![];
        for h in &heard {
            p.notes(h, |m| notes.push((p_id(h.slot), m.channel())));
        }
        fn p_id(slot: usize) -> usize {
            slot
        }
        notes.sort();
        assert_eq!(notes, [(0, 0), (1, 16), (1, 16)]);
        p.out("pads").unwrap().now(vec![0xb0, 1, 2]);
        until("feedback", || desk.take("pads") == [0xb0, 1, 2]);

        // Out goes the first one. The other keeps its place.
        desk.unplug("keys");
        until("the loss", || {
            p.refresh();
            let left = Change::Left {
                name: "Keys".into(),
                notes: true,
            };
            p.sync() == [left]
        });
        assert_eq!(p.listening().as_deref(), Some("Pads"));
        assert!(p.all().contains(&("keys".into(), "Keys".into(), true)));
        desk.plug("keys", "Keys");
        p.refresh();
        until("the return", || p.sync() == [joined("Keys")]);
        desk.send("keys", &[0xb0, 7, 9]);
        until("messages again", || {
            p.drain().iter().any(|h| p.id_of(h.slot) == "keys")
        });
        // Without a use it is closed.
        p.setup_mut("keys").roles = Roles::default();
        p.sync();
        assert!(p.at("keys").is_none() && p.at("pads").is_some());
    }

    #[test]
    fn notes_overtake_lights_but_no_message_is_torn() {
        /// Takes a few bytes at a time, and often none. The first ones have to
        /// wait until all there is has been handed over.
        #[derive(Clone, Default)]
        struct Slow(Arc<Mutex<Vec<u8>>>, usize, Arc<AtomicBool>);
        impl Write for Slow {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.1 += 1;
                if !self.1.is_multiple_of(3) || !self.2.load(Relaxed) {
                    return Err(ErrorKind::WouldBlock.into());
                }
                let n = buf.len().min(5);
                self.0.lock().unwrap().extend(&buf[..n]);
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let slow = Slow::default();
        let out = Out::start(slow.clone()).unwrap();
        let text = |c: u8| [&[0xf0][..], &[c; 20], &[0xf7]].concat();
        for c in 0..3 {
            out.later(text(c));
        }
        out.now(vec![0x90, 60, 100]);
        slow.2.store(true, Relaxed);
        until("all of it", || slow.0.lock().unwrap().len() == 69);
        let got = slow.0.lock().unwrap().clone();
        let at = got.windows(3).position(|w| w == [0x90, 60, 100]).unwrap();
        // At most the one that was being written went first.
        assert!(at == 0 || at == 22, "{at}");
        let rest = [&got[..at], &got[at + 3..]].concat();
        assert_eq!(rest, [text(0), text(1), text(2)].concat());
    }

    #[test]
    fn kernel_ports_have_names_that_last() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (dev, proc) = (dir.path().join("dev"), dir.path().join("proc"));
        std::fs::create_dir_all(&dev)?;
        for (card, id, text) in [
            (
                1,
                "X",
                "X Controller\n\nOutput 0\n  Tx bytes     : 0\nInput 0\n",
            ),
            (4, "Out", "Interface\n\nOutput 0\n"),
        ] {
            let folder = proc.join(format!("card{card}"));
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join("id"), format!("{id}\n"))?;
            std::fs::write(folder.join("midi0"), text)?;
            std::fs::write(dev.join(format!("midiC{card}D0")), "")?;
        }
        std::fs::write(dev.join("midiC9D2"), "")?;
        std::fs::write(dev.join("pcmC1D0p"), "")?;
        let alsa = Alsa { dev, proc };
        let list = alsa.list();
        let brief: Vec<_> = list
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str(), p.input, p.output))
            .collect();
        let want = [
            ("Out:0", "Interface", false, true),
            ("X:0", "X Controller", true, true),
            ("card9:2", "card9", true, true),
        ];
        assert_eq!(brief, want);
        // Only devices are opened.
        assert!(alsa.input(&list[1]).is_err());
        Ok(())
    }

    /// A terminal pair stands in for the cable, so real files are read and
    /// written without blocking. Runs where the system has one.
    #[test]
    fn a_loop_through_the_kernel_keeps_every_byte() -> Result<()> {
        use std::{ffi::CStr, os::fd::AsRawFd};
        extern "C" {
            fn grantpt(fd: i32) -> i32;
            fn unlockpt(fd: i32) -> i32;
            fn ptsname(fd: i32) -> *const std::ffi::c_char;
        }
        let master = std::fs::File::options()
            .read(true)
            .write(true)
            .open("/dev/ptmx");
        let Ok(mut master) = master else {
            return Ok(());
        };
        let fd = master.as_raw_fd();
        // SAFETY: the descriptor is open, and the name is copied at once.
        let name = unsafe {
            if grantpt(fd) != 0 || unlockpt(fd) != 0 {
                return Ok(());
            }
            CStr::from_ptr(ptsname(fd)).to_str()?.to_string()
        };
        let raw = std::process::Command::new("stty")
            .args(["-F", &name, "raw", "-echo"])
            .status();
        if !raw.is_ok_and(|s| s.success()) {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        std::os::unix::fs::symlink(&name, dir.path().join("midiC0D0"))?;
        let mut p = Ports::new(Arc::new(Alsa {
            dev: dir.path().into(),
            proc: dir.path().join("none"),
        }));
        p.refresh();
        p.setup_mut("card0:0").roles = roles(|r| (r.notes, r.instrument) = (true, true));
        assert_eq!(p.sync().len(), 1, "{:?}", p.trouble("card0:0"));
        master.write_all(&[0x90, 60, 100, 0xf8, 64, 90, 0xe0, 1, 2])?;
        let mut got = vec![];
        until("three messages", || {
            got.extend(p.drain());
            got.len() == 3
        });
        p.out("card0:0")
            .unwrap()
            .now((0..=127).chain([13, 10]).collect());
        let mut back: Vec<u8> = vec![];
        while back.len() < 130 {
            let mut buf = [0; 64];
            let n = master.read(&mut buf)?;
            back.extend(&buf[..n]);
        }
        assert_eq!(back, (0..=127).chain([13, 10]).collect::<Vec<u8>>());
        Ok(())
    }
}
