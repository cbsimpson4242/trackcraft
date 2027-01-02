// SPDX-License-Identifier: GPL-3.0-or-later
//! Child process: loads one plugin and serves requests on descriptor 0 until the
//! parent closes the connection.
use super::{
    editor::{self, Editor, View},
    long::Long,
    offers::{Deed, Item, Offers, Purpose, Tell},
    room::Room,
    sides::{Sides, MAX_SIDES},
    *,
};
use crate::session::rate::Rate;
use std::sync::atomic::Ordering::SeqCst;
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, RawFd},
        unix::ffi::OsStrExt,
    },
};
pub use wire::{Midi, Nudge, Opened, Output, Wanted};

pub const SCAN: u8 = 1;
pub const OPEN: u8 = 2;
pub const PROCESS: u8 = 3;
pub const SET: u8 = 4;
pub const LOCATE: u8 = 5;
pub const SNAPSHOT: u8 = 6;
/// Opens the editor window, titled by the request's text.
pub const EDIT: u8 = 7;
/// Replies once the user closes the window, however long that takes.
pub const RUN: u8 = 8;
/// Destroys the editor.
pub const DETACH: u8 = 9;
/// As `PROCESS`, after parameter changes within the block.
pub const AUTOMATE: u8 = 10;
/// What held notes do within the block, ahead of one of the two above.
pub const EXPRESS: u8 = 11;
/// Frame, key, lane and value.
pub const TOUCH: usize = 8;
/// Everything else a block may come with, ahead of one of those three. The
/// reply then ends with what the plugin gave besides its sound; see `wire.rs`.
pub const ALSO: u8 = 12;
/// Which further buses are in use, as `Wanted`.
pub const ARRANGE: u8 = 13;
/// Goes on with a thread for audio, and serves the rest on another connection.
pub const LIVE: u8 = 14;
/// The parameters alone, and one value of one of them in the plugin's words.
pub const PARAMS: u8 = 15;
pub const SHOW: u8 = 16;
/// The value behind such words.
pub const READ: u8 = 17;
/// Takes over another state.
pub const LOAD: u8 = 18;
pub const PRESETS: u8 = 19;
pub const PRESET: u8 = 20;
/// What the plugin is and has, as `Opened`.
pub const DESCRIBE: u8 = 21;
/// Opens this process to several plugins, which come over this connection from
/// now on; see `house.rs`.
pub const SHARE: u8 = 22;
/// Numbers the notes of the next block, and says how far parameters are moved
/// for single notes in it. It goes ahead of all else that belongs to a block.
pub const VOICED: u8 = 23;
/// Exclusive messages ahead of `ALSO`. The reply begins with the size of what
/// comes back for that, and ends with the messages of the plugin.
pub const MORE: u8 = 24;
/// What it offers besides, as `Offers`.
pub const OFFERS: u8 = 25;
/// Something to know or to do, as `Tell`.
pub const TELL: u8 = 26;
/// The plugin's entries for the menu of a parameter, or its own.
pub const MENU: u8 = 27;
/// One exclusive message for the next block, whenever that is.
pub const MESSAGE: u8 = 28;
/// The state for a purpose, and a state that was made for one.
pub const KEEP: u8 = 29;
pub const TAKE: u8 = 30;
/// Whether it has an editor that fits a window here. One is made and thrown away.
pub const WINDOW: u8 = 31;
/// The number of the other connection, for `LIVE`.
pub const SECOND: &str = "TRACKCRAFT_PLUGIN_SOCKET";

extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn _exit(status: c_int) -> !;
}

/// What a plugin tells on its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum News {
    /// A hand on a parameter, its new value, and the hand off again.
    Begin(u32),
    Set(u32, f64),
    End(u32),
    /// Frames of delay, now that they are others.
    Latency(u32),
    /// All values may have changed, or the list of parameters itself.
    Values,
    Rescan,
    /// The state changed in some other way.
    Dirty,
    /// It cannot go on, and why.
    Failed(String),
    /// The editor is gone, and where its window was.
    Closed(Option<(i32, i32)>),
    /// It offers something else than before, or has other ports.
    Offers,
    Shape,
    /// The words for values are others now.
    Texts,
    /// Nothing is to move this parameter any more.
    Clear(u32),
    /// Another page of its remote controls suits what is done.
    Page(u32),
    /// Frames that it rings on for.
    Tail(u32),
    /// How bad it is, and what the plugin says.
    Said(i32, String),
    /// Something for a parameter that was chosen in the plugin's own menu, and
    /// a menu that the program is to show for it.
    Do(u32, Deed),
    Menu(Option<u32>),
    /// Exclusive messages that came while nothing played, and how many did not.
    Exclusive(Vec<Vec<u8>>, u32),
    /// A chord of the program was pressed in the editor, by its place in the
    /// list.
    Key(u32),
    /// The size of the editor as it was closed.
    Sized(u32, u32),
}

/// Puts a list that is nearly in order into it. What is equal stays as it was,
/// and nothing is allocated for it.
pub fn in_order<T, K: PartialOrd>(list: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..list.len() {
        if key(&list[i]) < key(&list[i - 1]) {
            let to = list[..i].partition_point(|x| key(x) <= key(&list[i]));
            list[to..=i].rotate_right(1);
        }
    }
}

/// Beats and seconds.
pub type Moment = (f64, f64);
/// Musical position of the current block.
pub struct Clock {
    pub playing: bool,
    pub recording: bool,
    /// What repeats.
    pub cycle: Option<(Moment, Moment)>,
    pub meter: u8,
    pub start: u64,
    pub offset: f64,
    pub first_bar: u64,
    pub frame: u64,
    pub bpm: f64,
    /// Note value of a beat of the meter.
    pub under: u8,
    /// Quarter notes before the bar numbered `first_bar`.
    pub zero: f64,
    /// Tempo that every further frame adds.
    pub rise: f64,
    /// Never jumps, unlike `frame`.
    pub steady: i64,
    /// The engine's rate, whatever the audio device runs at.
    pub rate: Rate,
}
impl Default for Clock {
    fn default() -> Self {
        Self {
            playing: true,
            recording: false,
            cycle: None,
            meter: 4,
            start: 0,
            offset: 0.,
            first_bar: 0,
            frame: 0,
            bpm: 120.,
            under: 4,
            zero: 0.,
            rise: 0.,
            steady: 0,
            rate: Rate::default(),
        }
    }
}
impl Clock {
    pub fn advance(&mut self, frames: u64) {
        self.frame = self.frame.saturating_add(frames);
        self.steady += frames as i64;
    }
    pub fn beats(&self) -> f64 {
        self.offset + (self.frame - self.start) as f64 * self.bpm / (60. * self.rate.f64())
    }
    pub fn bar(&self) -> f64 {
        ((self.beats() - self.zero) / self.measure()).floor()
    }
    pub fn bar_start(&self) -> f64 {
        self.zero + self.bar() * self.measure()
    }
    /// Quarter notes in a bar.
    fn measure(&self) -> f64 {
        self.meter as f64 * 4. / self.under.max(1) as f64
    }
}

/// A key pressed, or released when the velocity is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub at: u16,
    pub key: u8,
    pub velocity: u8,
    /// Tells it apart from others on its key. None if it is below zero, and a
    /// key that comes up then ends all of them.
    pub id: i32,
}

/// One block of audio with everything around it.
pub struct Block<'a> {
    /// The main input, and the main output afterwards.
    pub pcm: &'a mut [f32],
    /// In time order, and only for instruments.
    pub notes: &'a [Note],
    /// Controllers and the like, in time order.
    pub midi: &'a [Midi],
    /// What its side inputs hear.
    pub sides: Sides<'a>,
    /// The first of the further outputs, stereo and one after another.
    pub outs: &'a mut Vec<f32>,
    pub wanted: usize,
    /// Notes and controllers from the plugin.
    pub heard: &'a mut Vec<Midi>,
    /// Numbers of notes that have fallen silent.
    pub ended: &'a mut Vec<i32>,
    /// Exclusive messages to it and from it.
    pub long: &'a Long,
    pub said: &'a mut Long,
}
impl Block<'_> {
    pub fn collect(&mut self, buses: &[Bus]) {
        match buses.first() {
            Some(main) => main.store(self.pcm),
            None => self.pcm.fill(0.),
        }
        self.outs.clear();
        let size = self.pcm.len();
        for i in 0..self.wanted {
            let at = self.outs.len();
            self.outs.resize(at + size, 0.);
            if let Some(bus) = buses.get(i + 1).filter(|b| !b.data.is_empty()) {
                bus.store(&mut self.outs[at..]);
            }
        }
    }
}

/// The plugin, for two threads: one processes, and one does all the rest.
pub trait Effect: View + Send + Sync {
    /// What it told and asked for.
    fn room(&self) -> &Arc<Room>;
    fn describe(&self) -> Opened;
    /// What held notes do within the next block, in time order. What a note
    /// starts with comes on the frame of its attack.
    fn express(&self, touches: &[Touch]);
    /// How far parameters are moved for single notes within the next block, in
    /// time order. Only for what it says can be moved like that.
    fn nudge(&self, _nudges: &[Nudge]) {}
    fn process(&self, block: &mut Block<'_>, clock: &Clock) -> Result<()>;
    fn instrument(&self) -> bool;
    fn set(&self, id: u32, value: f64);
    /// Changes a parameter at a frame of the next block. Called in time order,
    /// after any `set`.
    fn change(&self, at: u16, id: u32, value: f64);
    fn reset(&self) -> Result<()>;
    /// The main thread's share: calls the plugin asked for, and a restart.
    fn tend(&self) -> Result<()>;
    /// Has something that only the next block takes in.
    fn restless(&self) -> bool;
    /// The buses in use, and whether time matters.
    fn arrange(&self, wanted: Wanted) -> Result<()>;
    fn latency(&self) -> u32;
    fn tail(&self) -> u32;
    fn params(&self) -> Result<Vec<Param>>;
    fn show(&self, id: u32, value: f64) -> Option<String>;
    fn read(&self, id: u32, words: &str) -> Option<f64>;
    fn save(&self) -> Result<Vec<u8>>;
    fn load(&self, state: &[u8]) -> Result<()>;
    fn presets(&self) -> Result<Vec<presets::Preset>>;
    fn preset(&self, preset: &presets::Preset) -> Result<()>;
    fn offers(&self) -> Offers;
    fn told(&self, what: &Tell) -> Result<()>;
    fn menu(&self, param: Option<u32>) -> Result<Vec<Item>>;
    fn save_for(&self, what: Purpose) -> Result<Vec<u8>>;
    fn load_for(&self, what: Purpose, state: &[u8]) -> Result<()>;
}

/// Never unloaded: the process exits right after its only plugin.
pub struct Library(*mut c_void);
impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        const RTLD_NOW: c_int = 2;
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            bail!("Cannot load the plugin: {what}", what = unsafe { text(dlerror()) });
        }
        Ok(Self(handle))
    }
    pub fn handle(&self) -> *mut c_void {
        self.0
    }
    pub fn symbol(&self, name: &CStr) -> Result<*mut c_void> {
        let p = unsafe { dlsym(self.0, name.as_ptr()) };
        ensure!(!p.is_null(), "The file lacks {name}", name = name.to_string_lossy().into_owned());
        Ok(p)
    }
}

/// Copies a possibly null C string.
pub unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Large samplers declare dozens of outputs.
pub const MAX_BUSES: usize = 64;
pub const LAYOUT: &str = "Choose an instrument, or an effect with an audio input and output";
/// Most channels of one bus.
const WIDEST: usize = 64;
/// Whether the main bus suits the kind of plugin.
pub fn fits(instrument: bool, input: bool, channels: usize) -> bool {
    instrument && input || (1..=WIDEST).contains(&channels)
}
/// How loud a channel of a bus is on the left and on the right. One channel is
/// heard on both sides, and two are what they are. Of wider ones the first two
/// are the front, at full level. The centre goes to both sides 3 dB lower, the
/// low-frequency channel of a bus with six or more is left out, and the others
/// go to their own side 3 dB lower: the usual fold of surround sound.
pub fn fold(channel: usize, channels: usize) -> [f32; 2] {
    const LESS: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let centre = channels != 4;
    match channel {
        _ if channels == 1 => [1.; 2],
        0 => [1., 0.],
        1 => [0., 1.],
        2 if centre => [LESS; 2],
        3 if channels >= 6 => [0.; 2],
        // Pairs begin behind the front, the centre and the low channel.
        n => {
            let first = 2 + usize::from(centre) + usize::from(channels >= 6);
            let last = n + 1 == channels && (n - first).is_multiple_of(2);
            match (n - first) % 2 {
                // One without a partner stands in the middle.
                0 if last => [0.5; 2],
                0 => [LESS, 0.],
                _ => [0., LESS],
            }
        }
    }
}

fn pcm_frames(channels: usize) -> impl Iterator<Item = [f32; 2]> {
    (0..channels).map(move |c| fold(c, channels))
}
/// Planar buffers for one plugin bus.
pub struct Bus {
    pub data: Vec<Vec<f32>>,
    pointers: Vec<*mut f32>,
}
impl Bus {
    pub fn new(channels: usize) -> Result<Self> {
        ensure!(channels <= WIDEST, "Unsupported plugin bus");
        Ok(Self {
            data: vec![vec![0.; MAX_FRAMES]; channels],
            pointers: vec![std::ptr::null_mut(); channels],
        })
    }
    pub fn clear(&mut self) {
        self.data.iter_mut().for_each(|c| c.fill(0.));
    }
    /// Stereo goes to the first two channels, and to a single one as the
    /// middle of both sides.
    pub fn load(&mut self, pcm: &[f32]) {
        for (i, frame) in pcm.chunks_exact(2).enumerate() {
            match &mut self.data[..] {
                [] => {}
                [one] => one[i] = (frame[0] + frame[1]) * 0.5,
                [left, right, ..] => (left[i], right[i]) = (frame[0], frame[1]),
            }
        }
    }
    /// As stereo, with the gains of `fold`.
    pub fn store(&self, pcm: &mut [f32]) {
        let frames = || pcm_frames(self.data.len());
        match &self.data[..] {
            [one] => {
                for (frame, x) in pcm.chunks_exact_mut(2).zip(one) {
                    frame.fill(*x);
                }
            }
            [left, right] => {
                for (i, frame) in pcm.chunks_exact_mut(2).enumerate() {
                    (frame[0], frame[1]) = (left[i], right[i]);
                }
            }
            wide => {
                pcm.fill(0.);
                for (channel, [l, r]) in wide.iter().zip(frames()) {
                    for (frame, x) in pcm.chunks_exact_mut(2).zip(channel) {
                        frame[0] += x * l;
                        frame[1] += x * r;
                    }
                }
            }
        }
    }
    pub fn pointers(&mut self) -> *mut *mut f32 {
        for (p, d) in self.pointers.iter_mut().zip(&mut self.data) {
            *p = d.as_mut_ptr();
        }
        self.pointers.as_mut_ptr()
    }
}

pub fn run() {
    // Keep a private protocol descriptor and give the plugin harmless streams.
    let Ok(socket) = std::io::stdin().as_fd().try_clone_to_owned() else {
        return;
    };
    let mut socket = UnixStream::from(socket);
    if socket.peer_addr().is_err() {
        eprintln!("The plugin helper is started by TrackCraft only");
        return;
    }
    if let Ok(null) = fs::File::open("/dev/null") {
        unsafe { dup2(null.as_raw_fd(), 0) };
    }
    // A hung plugin cannot notice end of file, so watch for a lost parent.
    let parent = std::os::unix::process::parent_id();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(1));
        if std::os::unix::process::parent_id() != parent {
            unsafe { _exit(3) };
        }
    });
    let mut state = Served {
        parent: socket.as_raw_fd(),
        ..Served::default()
    };
    let mut data = vec![];
    while let Some(op) = receive(&mut socket, &mut data) {
        if op == LIVE && state.effect.is_some() {
            let second = std::env::var(SECOND).ok();
            if let Some(fd) = second.and_then(|n| n.parse::<RawFd>().ok()) {
                // Safety: the program made it for this process alone.
                let second = unsafe { UnixStream::from_raw_fd(fd) };
                house::alone(std::mem::take(&mut state), socket, second);
            }
            break;
        }
        if op == SHARE {
            if answer(&mut socket, Ok(vec![])).is_ok() {
                house::shared(socket);
            }
            break;
        }
        if answer(&mut socket, state.serve(op, &data)).is_err() {
            break;
        }
    }
    drop(state);
    // Skip exit handlers and static destructors of foreign libraries.
    unsafe { _exit(0) }
}

/// Sends a reply, or the error in its place.
pub fn answer(socket: &mut UnixStream, reply: Result<Vec<u8>>) -> std::io::Result<()> {
    let (status, reply) = match reply {
        Ok(reply) if reply.len() <= MAX_MESSAGE => (0u8, reply),
        Ok(_) => (1, b"The plugin's settings are too large".to_vec()),
        Err(e) => (1, format!("{e:#}").into_bytes()),
    };
    send(socket, status, &reply)
}
pub fn send(socket: &mut UnixStream, status: u8, reply: &[u8]) -> std::io::Result<()> {
    let mut message = Vec::with_capacity(reply.len() + 5);
    message.push(status);
    message.extend((reply.len() as u32).to_ne_bytes());
    message.extend(reply);
    socket.write_all(&message)
}
pub fn receive(socket: &mut UnixStream, data: &mut Vec<u8>) -> Option<u8> {
    let mut head = [0; 5];
    socket.read_exact(&mut head).ok()?;
    let size = u32::from_ne_bytes(head[1..].try_into().unwrap()) as usize;
    if size > MAX_MESSAGE {
        return None;
    }
    data.resize(size, 0);
    socket.read_exact(data).ok()?;
    Some(head[0])
}

/// A plugin that is asked for one thing after another.
#[derive(Default)]
pub struct Served {
    /// Dropped before the window that its editor may still be in.
    pub effect: Option<Arc<dyn Effect>>,
    /// Present in a process that was started for editing.
    editor: Option<Editor>,
    parent: RawFd,
    /// Unloaded after the reply, because some plugins crash while unloading.
    scanned: Option<Box<dyn std::any::Any>>,
    pub player: Player,
}
/// What one instance needs from block to block.
#[derive(Default)]
pub struct Player {
    pub keys: Keys,
    pub clock: Clock,
    outs: Vec<f32>,
    heard: Vec<Midi>,
    ended: Vec<i32>,
    /// Numbers of the notes in the next block, if they have any.
    ids: Vec<i32>,
    nudges: Vec<Nudge>,
    pcm: Vec<f32>,
    touches: Vec<Touch>,
    lists: wire::Lists,
    long: Long,
    said: Long,
}

/// Keys the plugin still holds. Not every plugin silences its voices when it is
/// reset, so a seek also releases them at the start of the next block.
#[derive(Default)]
pub struct Keys {
    held: u128,
    notes: Vec<Note>,
}
impl Keys {
    pub fn release(&mut self) {
        let held = std::mem::take(&mut self.held);
        self.notes
            .extend((0..128).filter(|k| held >> k & 1 != 0).map(|key| Note {
                at: 0,
                key,
                velocity: 0,
                id: -1,
            }));
    }
    fn read(&mut self, data: &[u8], frames: usize, ids: &[i32]) -> Result<()> {
        let mut last = 0;
        for (i, e) in data.chunks_exact(4).enumerate() {
            let note = Note {
                at: u16::from_ne_bytes([e[0], e[1]]),
                key: e[2],
                velocity: e[3],
                id: ids.get(i).copied().unwrap_or(-1),
            };
            ensure!(
                note.at >= last
                    && usize::from(note.at) < frames
                    && note.key < 128
                    && note.velocity < 128,
                "Invalid plugin note"
            );
            last = note.at;
            let bit = 1 << note.key;
            if note.velocity > 0 {
                self.held |= bit;
            } else {
                self.held &= !bit;
            }
            self.notes.push(note);
        }
        Ok(())
    }
}
impl Player {
    /// Makes room for all that a block usually brings, for a thread that may
    /// not do it when the block is there.
    pub fn prepare(&mut self) {
        self.keys.notes.reserve(1024);
        self.outs.reserve(2 * MAX_FRAMES * 8);
        self.heard.reserve(MAX_NOTES);
        self.pcm.reserve(2 * MAX_FRAMES);
        self.touches.reserve(1024);
        self.ids.reserve(1024);
        self.nudges.reserve(4096);
        self.ended.reserve(MAX_NOTES);
        self.lists.sets.reserve(256);
        self.lists.midi.reserve(MAX_NOTES);
        self.lists.side.reserve(2 * MAX_FRAMES * MAX_SIDES);
    }
    /// One block, with whatever comes ahead of it.
    pub fn play(
        &mut self,
        effect: &dyn Effect,
        op: u8,
        data: &[u8],
        reply: &mut Vec<u8>,
    ) -> Result<()> {
        reply.clear();
        self.long.clear();
        self.said.clear();
        let (more, op, data) = if op == MORE {
            let rest = self.long.read(data)?;
            let (&op, rest) = rest.split_first().context("Invalid plugin block")?;
            ensure!(op == ALSO, "Invalid plugin block");
            reply.extend([0; 4]);
            (true, op, rest)
        } else {
            (false, op, data)
        };
        self.by_hand(effect.room());
        let mut lists = std::mem::take(&mut self.lists);
        let done = self.played(effect, op, data, &mut lists, reply);
        self.lists = lists;
        done?;
        if more {
            let size = reply.len() as u32 - 4;
            reply[..4].copy_from_slice(&size.to_ne_bytes());
            self.said.write(reply);
        }
        Ok(())
    }
    /// Adds what was sent by hand since the last block.
    fn by_hand(&mut self, room: &Room) {
        if room.longs.load(SeqCst) {
            if let Ok(mut all) = room.long.try_lock() {
                room.longs.store(false, SeqCst);
                self.long.add(&all, Some(0));
                all.clear();
            }
        }
    }
    fn played(
        &mut self,
        effect: &dyn Effect,
        op: u8,
        data: &[u8],
        lists: &mut wire::Lists,
        reply: &mut Vec<u8>,
    ) -> Result<()> {
        if op != ALSO {
            lists.sets.clear();
            lists.midi.clear();
            lists.side.clear();
            lists.which = 0;
            return self.block(effect, op, data, 0, lists, reply);
        }
        let (also, op, data) = wire::Also::read(data, lists)?;
        if let Some(place) = also.locate {
            self.locate(effect, place)?;
        }
        if let Some((playing, recording, cycle)) = also.transport {
            let clock = &mut self.clock;
            (clock.playing, clock.recording, clock.cycle) = (playing, recording, cycle);
        }
        for &(id, value) in &lists.sets {
            effect.set(id, value);
        }
        let began = Instant::now();
        let numbered = op == VOICED;
        let from = reply.len();
        self.block(effect, op, data, also.outs, lists, reply)?;
        let frames = (reply.len() - from) / 8;
        let took = began.elapsed().as_secs_f64();
        let back = wire::Back {
            outs: &self.outs,
            heard: &self.heard,
            latency: effect.latency(),
            tail: effect.tail(),
            load: (took * self.clock.rate.f64() / frames.max(1) as f64) as f32,
            ended: numbered.then_some(&self.ended),
        };
        back.write(reply);
        Ok(())
    }
    fn block(
        &mut self,
        effect: &dyn Effect,
        op: u8,
        data: &[u8],
        outs: usize,
        lists: &wire::Lists,
        reply: &mut Vec<u8>,
    ) -> Result<()> {
        if op == VOICED {
            let rest = wire::nudges(data, &mut self.ids, &mut self.nudges)?;
            ensure!(effect.instrument(), "Invalid plugin notes");
            effect.nudge(&self.nudges);
            let (&op, rest) = rest.split_first().context("Invalid plugin block")?;
            ensure!(op != VOICED, "Invalid plugin block");
            let done = self.block(effect, op, rest, outs, lists, reply);
            self.ids.clear();
            return done;
        }
        if op == EXPRESS {
            let (count, rest) = data.split_at_checked(4).context("Invalid plugin block")?;
            let count = u32::from_ne_bytes(count.try_into()?) as usize;
            ensure!(count <= MAX_TOUCHES, "Invalid note expression");
            let (touches, rest) = rest
                .split_at_checked(count * TOUCH)
                .context("Invalid note expression")?;
            self.touches.clear();
            for t in touches.chunks_exact(TOUCH) {
                let lane = Lane::ALL.get(t[3] as usize);
                let value = f32::from_ne_bytes(t[4..].try_into()?);
                ensure!(t[2] < 128 && value.is_finite(), "Invalid note expression");
                self.touches.push(Touch {
                    at: u16::from_ne_bytes([t[0], t[1]]),
                    key: t[2],
                    lane: *lane.context("Invalid note expression")?,
                    value,
                });
            }
            ensure!(
                self.touches.is_sorted_by_key(|t| t.at) && effect.instrument(),
                "Invalid note expression"
            );
            effect.express(&self.touches);
            let (&op, rest) = rest.split_first().context("Invalid plugin block")?;
            ensure!(matches!(op, PROCESS | AUTOMATE), "Invalid plugin block");
            return self.block(effect, op, rest, outs, lists, reply);
        }
        ensure!(matches!(op, PROCESS | AUTOMATE), "Invalid plugin block");
        let (changes, data) = if op == AUTOMATE {
            let (count, rest) = data.split_at_checked(4).context("Invalid plugin block")?;
            let count = u32::from_ne_bytes(count.try_into()?) as usize;
            ensure!(count <= MAX_CHANGES, "Invalid plugin changes");
            rest.split_at_checked(count * 14)
                .context("Invalid plugin changes")?
        } else {
            (&[][..], data)
        };
        let (count, rest) = data.split_at_checked(4).context("Invalid plugin block")?;
        let count = u32::from_ne_bytes(count.try_into()?) as usize;
        ensure!(
            count == 0 || count <= MAX_NOTES && effect.instrument(),
            "Invalid plugin notes"
        );
        let (notes, data) = rest
            .split_at_checked(count * 4)
            .context("Invalid plugin block")?;
        ensure!(
            data.len().is_multiple_of(8) && (1..=MAX_FRAMES).contains(&(data.len() / 8)),
            "Invalid plugin block"
        );
        let pcm = &mut self.pcm;
        pcm.clear();
        pcm.extend(
            data.chunks_exact(4)
                .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]])),
        );
        let mut last = 0;
        for c in changes.chunks_exact(14) {
            let at = u16::from_ne_bytes(c[..2].try_into()?);
            let value = f64::from_ne_bytes(c[6..].try_into()?);
            ensure!(
                at >= last && usize::from(at) < pcm.len() / 2 && value.is_finite(),
                "Invalid plugin changes"
            );
            last = at;
            effect.change(at, u32::from_ne_bytes(c[2..6].try_into()?), value);
        }
        let frames = pcm.len() / 2;
        ensure!(
            lists.midi.iter().all(|m| usize::from(m.at) < frames)
                && lists.sides().fits(pcm.len()),
            "Invalid plugin block"
        );
        self.keys.read(notes, frames, &self.ids)?;
        for m in &lists.midi {
            // Keys played by hand have to come up after a jump as well.
            let bit = 1 << (m.data[1] & 127);
            match (m.data[0] >> 4, m.data[2]) {
                (9, 1..) => self.keys.held |= bit,
                (8 | 9, _) => self.keys.held &= !bit,
                _ => {}
            }
        }
        self.heard.clear();
        self.ended.clear();
        effect.process(
            &mut Block {
                pcm,
                notes: &self.keys.notes,
                midi: &lists.midi,
                sides: lists.sides(),
                outs: &mut self.outs,
                wanted: outs,
                heard: &mut self.heard,
                ended: &mut self.ended,
                long: &self.long,
                said: &mut self.said,
            },
            &self.clock,
        )?;
        self.keys.notes.clear();
        ensure!(
            pcm.iter().chain(&self.outs).all(|x| x.is_finite()),
            "The plugin produced invalid audio"
        );
        effect.room().veil.draw([pcm, &mut self.outs], frames, self.clock.rate);
        self.clock.advance(frames as u64);
        for x in pcm.iter() {
            reply.extend_from_slice(&x.to_ne_bytes());
        }
        Ok(())
    }
    /// A silent block while nothing plays, which takes in edits.
    pub fn idle(&mut self, effect: &dyn Effect) -> Result<()> {
        let mut pcm = [0.; 2 * MAX_FRAMES];
        let playing = std::mem::take(&mut self.clock.playing);
        let notes = std::mem::take(&mut self.keys.notes);
        self.heard.clear();
        self.long.clear();
        self.said.clear();
        self.by_hand(effect.room());
        let done = effect.process(
            &mut Block {
                pcm: &mut pcm,
                notes: &notes,
                midi: &[],
                sides: Sides::default(),
                outs: &mut self.outs,
                wanted: 0,
                heard: &mut self.heard,
                ended: &mut self.ended,
                long: &self.long,
                said: &mut self.said,
            },
            &self.clock,
        );
        if !self.said.is_empty() {
            let all = self.said.iter().map(|m| m.1.to_vec()).collect();
            effect.room().tell(News::Exclusive(all, self.said.dropped));
        }
        self.clock.playing = playing;
        self.clock.steady += MAX_FRAMES as i64;
        effect.room().lull(effect.latency());
        done
    }
    pub fn set(&self, effect: &dyn Effect, data: &[u8]) -> Result<()> {
        ensure!(data.len() == 12, "Invalid plugin parameter");
        effect.set(
            u32::from_ne_bytes(data[..4].try_into()?),
            f64::from_ne_bytes(data[4..].try_into()?),
        );
        Ok(())
    }
    pub fn locate(&mut self, effect: &dyn Effect, data: &[u8]) -> Result<()> {
        ensure!(
            matches!(data.len(), 16 | 42 | 63),
            "Invalid plugin position"
        );
        let frame = u64::from_ne_bytes(data[..8].try_into()?);
        let (start, offset, bar, meter, reset) = if data.len() >= 42 {
            (
                u64::from_ne_bytes(data[16..24].try_into()?),
                f64::from_ne_bytes(data[24..32].try_into()?),
                u64::from_ne_bytes(data[32..40].try_into()?),
                data[40],
                data[41] != 0,
            )
        } else {
            (0, 0., 0, 4, true)
        };
        ensure!(meter > 0 && frame >= start, "Invalid clock");
        self.clock.frame = frame;
        self.clock.bpm = f64::from_ne_bytes(data[8..16].try_into()?);
        self.clock.meter = meter;
        self.clock.offset = offset;
        self.clock.start = start;
        self.clock.first_bar = bar;
        (self.clock.under, self.clock.zero, self.clock.rise) = match data.len() {
            63 => (
                data[42].max(1),
                f64::from_ne_bytes(data[43..51].try_into()?),
                f64::from_ne_bytes(data[51..59].try_into()?),
            ),
            _ => (4, offset, 0.),
        };
        if let Some(rate) = data.get(59..) {
            let rate = u32::from_ne_bytes(rate.try_into()?);
            self.clock.rate = Rate::try_from(rate).map_err(|why| anyhow!(why))?;
        }
        if reset {
            effect.room().veil.anew();
            effect.reset()?;
            self.keys.release();
        }
        Ok(())
    }
}
/// Everything that is the same whether or not the plugin plays meanwhile.
pub fn ask(effect: &dyn Effect, op: u8, data: &[u8]) -> Result<Vec<u8>> {
    let id = || -> Result<u32> {
        let id = data.get(..4).context("Invalid plugin parameter")?;
        Ok(u32::from_ne_bytes(id.try_into()?))
    };
    match op {
        SNAPSHOT => {
            let state = effect.save()?;
            ensure!(state.len() <= MAX_STATE, "The plugin's state is too large");
            wire::with_state(&effect.params()?, &state)
        }
        PARAMS => Ok(serde_json::to_vec(&effect.params()?)?),
        DESCRIBE => Ok(serde_json::to_vec(&effect.describe())?),
        ARRANGE => effect
            .arrange(serde_json::from_slice(data)?)
            .map(|_| vec![]),
        SHOW => {
            ensure!(data.len() == 12, "Invalid plugin parameter");
            let value = f64::from_ne_bytes(data[4..].try_into()?);
            Ok(effect.show(id()?, value).unwrap_or_default().into_bytes())
        }
        READ => {
            let words = String::from_utf8_lossy(&data[4..]);
            let value = effect.read(id()?, &words);
            let value = value.context("The plugin does not understand this value")?;
            Ok(value.to_ne_bytes().to_vec())
        }
        LOAD => effect.load(data).map(|_| vec![]),
        OFFERS => Ok(serde_json::to_vec(&effect.offers())?),
        TELL => effect.told(&serde_json::from_slice(data)?).map(|_| vec![]),
        MENU => Ok(serde_json::to_vec(
            &effect.menu(serde_json::from_slice(data)?)?,
        )?),
        MESSAGE => {
            let room = effect.room();
            let taken = locked(&room.long).push(0, data);
            room.longs.store(true, SeqCst);
            ensure!(taken, "The plugin has too many messages to take yet");
            Ok(vec![])
        }
        KEEP => effect.save_for(Purpose::read(data.first())?),
        TAKE => {
            let what = Purpose::read(data.first())?;
            effect.load_for(what, &data[1..]).map(|_| vec![])
        }
        PRESETS => Ok(serde_json::to_vec(&effect.presets()?)?),
        PRESET => effect
            .preset(&serde_json::from_slice(data)?)
            .map(|_| vec![]),
        _ => bail!("Unknown plugin request"),
    }
}
impl Served {
    pub fn serve(&mut self, op: u8, data: &[u8]) -> Result<Vec<u8>> {
        if op == SCAN {
            let mark: Mark = serde_json::from_slice(data)?;
            verify(&mark)?;
            let mut classes = if kind(&mark.path) == Some("clap") {
                let (list, module) = clap::scan(&mark)?;
                self.scanned = Some(Box::new(module));
                list
            } else {
                let (list, module) = vst3::scan(&mark)?;
                self.scanned = Some(Box::new(module));
                list
            };
            classes.truncate(MAX_CLASSES);
            return Ok(serde_json::to_vec(&classes)?);
        }
        if op == OPEN {
            ensure!(self.effect.is_none(), "A plugin is already open");
            let (request, saved): (OpenRequest, _) = wire::read_state(data)?;
            verify(&request.mark)?;
            let room = Arc::<Room>::default();
            if request.editor {
                self.editor = Some(Editor::connect()?);
            }
            if request.editor || request.live {
                editor::prepare_threads();
                room.editing.store(true, SeqCst);
            }
            let effect: Arc<dyn Effect> = if kind(&request.mark.path) == Some("clap") {
                Arc::new(clap::Clap::open(&request, saved, room)?)
            } else {
                Arc::new(vst3::Vst3::open(&request, saved, room)?)
            };
            effect.arrange(request.wanted)?;
            let reply = serde_json::to_vec(&effect.describe())?;
            self.effect = Some(effect);
            return Ok(reply);
        }
        let effect = self.effect.as_ref().context("No plugin is open")?;
        let effect = effect.as_ref();
        match op {
            PROCESS | AUTOMATE | EXPRESS | VOICED | ALSO | MORE => {
                effect.tend()?;
                editor::timers(effect);
                let mut reply = Vec::with_capacity(data.len() + 64);
                self.player.play(effect, op, data, &mut reply)?;
                Ok(reply)
            }
            SET => self.player.set(effect, data).map(|_| vec![]),
            LOCATE => self.player.locate(effect, data).map(|_| vec![]),
            EDIT => {
                let editor = self.editor.as_mut().context("Not started for editing")?;
                editor.show(&String::from_utf8_lossy(data), Default::default(), effect)?;
                Ok(vec![])
            }
            RUN => {
                let editor = self.editor.as_mut().context("Not started for editing")?;
                editor.run(effect, &mut self.player, self.parent)?;
                Ok(vec![])
            }
            DETACH => {
                effect.detach();
                self.editor = None;
                Ok(vec![])
            }
            WINDOW => {
                let has = effect.prepare(None).is_ok();
                effect.detach();
                Ok(vec![has.into()])
            }
            _ => ask(effect, op, data),
        }
    }
}

fn verify(mark: &Mark) -> Result<()> {
    ensure!(
        Mark::of(&mark.path)? == *mark,
        "The plugin changed while it was opening"
    );
    Ok(())
}
