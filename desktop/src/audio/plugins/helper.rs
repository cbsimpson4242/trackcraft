// SPDX-License-Identifier: GPL-3.0-or-later
//! Child process: loads one plugin and serves requests on descriptor 0 until the
//! parent closes the connection.
use super::{
    editor::{Editor, View},
    *,
};
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    os::{
        fd::{AsFd, AsRawFd, RawFd},
        unix::ffi::OsStrExt,
    },
};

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

extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn _exit(status: c_int) -> !;
}

/// Editor services are offered only to a plugin that is opened for editing.
pub static EDITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Musical position of the current block.
pub struct Clock {
    pub meter: u8,
    pub start: u64,
    pub offset: f64,
    pub first_bar: u64,
    pub frame: u64,
    pub bpm: f64,
    /// Never jumps, unlike `frame`.
    pub steady: i64,
}
impl Clock {
    pub fn advance(&mut self, frames: u64) {
        self.frame = self.frame.saturating_add(frames);
        self.steady += frames as i64;
    }
    pub fn beats(&self) -> f64 {
        self.offset + (self.frame - self.start) as f64 * self.bpm / (60. * 48000.)
    }
    pub fn bar(&self) -> f64 {
        ((self.beats() - self.offset) / self.meter as f64).floor()
    }
    pub fn bar_start(&self) -> f64 {
        self.offset + self.bar() * self.meter as f64
    }
}

/// A key pressed, or released when the velocity is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub at: u16,
    pub key: u8,
    pub velocity: u8,
}

pub trait Effect: View {
    /// What held notes do within the next block, in time order. What a note
    /// starts with comes on the frame of its attack.
    fn express(&mut self, touches: &[Touch]);
    /// Notes are in time order and only sent to instruments.
    fn process(&mut self, pcm: &mut [f32], notes: &[Note], clock: &Clock) -> Result<()>;
    fn instrument(&self) -> bool;
    fn set(&mut self, id: u32, value: f64);
    /// Changes a parameter at a frame of the next block. Called in time order,
    /// after any `set`.
    fn change(&mut self, at: u16, id: u32, value: f64);
    fn reset(&mut self) -> Result<()>;
    fn latency(&mut self) -> u32;
    fn params(&mut self) -> Result<Vec<Param>>;
    fn save(&mut self) -> Result<Vec<u8>>;
}

/// Never unloaded: the process exits right after its only plugin.
pub struct Library(*mut c_void);
impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        const RTLD_NOW: c_int = 2;
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            bail!("Cannot load the plugin: {}", unsafe { text(dlerror()) });
        }
        Ok(Self(handle))
    }
    pub fn handle(&self) -> *mut c_void {
        self.0
    }
    pub fn symbol(&self, name: &CStr) -> Result<*mut c_void> {
        let p = unsafe { dlsym(self.0, name.as_ptr()) };
        ensure!(!p.is_null(), "The file lacks {}", name.to_string_lossy());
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
pub const LAYOUT: &str = "Choose an instrument, or an effect with stereo input and output";
/// Whether the main bus suits the kind of plugin.
pub fn fits(instrument: bool, input: bool, channels: usize) -> bool {
    match (instrument, input) {
        (true, true) => true,
        (true, false) => matches!(channels, 1 | 2),
        (false, _) => channels == 2,
    }
}

/// Planar buffers for one plugin bus.
pub struct Bus {
    pub data: Vec<Vec<f32>>,
    pointers: Vec<*mut f32>,
}
impl Bus {
    pub fn new(channels: usize) -> Result<Self> {
        ensure!(channels <= 64, "Unsupported plugin bus");
        Ok(Self {
            data: vec![vec![0.; MAX_FRAMES]; channels],
            pointers: vec![std::ptr::null_mut(); channels],
        })
    }
    pub fn clear(&mut self) {
        self.data.iter_mut().for_each(|c| c.fill(0.));
    }
    /// Only a stereo bus takes the track's audio; others stay silent.
    pub fn load(&mut self, pcm: &[f32]) {
        if self.data.len() != 2 {
            return;
        }
        for (i, frame) in pcm.chunks_exact(2).enumerate() {
            self.data[0][i] = frame[0];
            self.data[1][i] = frame[1];
        }
    }
    /// A mono bus is heard on both sides.
    pub fn store(&self, pcm: &mut [f32]) {
        let (left, right) = (&self.data[0], &self.data[self.data.len() - 1]);
        for (i, frame) in pcm.chunks_exact_mut(2).enumerate() {
            frame[0] = left[i];
            frame[1] = right[i];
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
    let mut state = State {
        effect: None,
        editor: None,
        parent: socket.as_raw_fd(),
        scanned: None,
        keys: Keys::default(),
        clock: Clock {
            meter: 4,
            start: 0,
            offset: 0.,
            first_bar: 0,
            frame: 0,
            bpm: 120.,
            steady: 0,
        },
    };
    let mut data = vec![];
    while let Some(op) = receive(&mut socket, &mut data) {
        let (status, reply) = match state.serve(op, &data) {
            Ok(reply) if reply.len() <= MAX_MESSAGE => (0u8, reply),
            Ok(_) => (1, b"The plugin's settings are too large".to_vec()),
            Err(e) => (1, format!("{e:#}").into_bytes()),
        };
        let mut message = Vec::with_capacity(reply.len() + 5);
        message.push(status);
        message.extend((reply.len() as u32).to_ne_bytes());
        message.extend(reply);
        if socket.write_all(&message).is_err() {
            break;
        }
    }
    drop(state);
    // Skip exit handlers and static destructors of foreign libraries.
    unsafe { _exit(0) }
}

fn receive(socket: &mut UnixStream, data: &mut Vec<u8>) -> Option<u8> {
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

struct State {
    /// Dropped before the window that its editor may still be in.
    effect: Option<Box<dyn Effect>>,
    /// Present in a process that was started for editing.
    editor: Option<Editor>,
    parent: RawFd,
    /// Unloaded after the reply, because some plugins crash while unloading.
    scanned: Option<Box<dyn std::any::Any>>,
    keys: Keys,
    clock: Clock,
}

/// Keys the plugin still holds. Not every plugin silences its voices when it is
/// reset, so a seek also releases them at the start of the next block.
#[derive(Default)]
struct Keys {
    held: u128,
    notes: Vec<Note>,
}
impl Keys {
    fn release(&mut self) {
        let held = std::mem::take(&mut self.held);
        self.notes
            .extend((0..128).filter(|k| held >> k & 1 != 0).map(|key| Note {
                at: 0,
                key,
                velocity: 0,
            }));
    }
    fn read(&mut self, data: &[u8], frames: usize) -> Result<()> {
        let mut last = 0;
        for e in data.chunks_exact(4) {
            let note = Note {
                at: u16::from_ne_bytes([e[0], e[1]]),
                key: e[2],
                velocity: e[3],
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
impl State {
    fn serve(&mut self, op: u8, data: &[u8]) -> Result<Vec<u8>> {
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
            let request: OpenRequest = serde_json::from_slice(data)?;
            verify(&request.mark)?;
            let saved = decode(&request.state)?;
            if request.editor {
                self.editor = Some(Editor::connect()?);
                EDITING.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            let mut effect: Box<dyn Effect> = if kind(&request.mark.path) == Some("clap") {
                Box::new(clap::Clap::open(
                    &request.mark,
                    &request.id,
                    &saved,
                    &request.changes,
                )?)
            } else {
                Box::new(vst3::Vst3::open(
                    &request.mark,
                    &request.id,
                    &saved,
                    &request.changes,
                )?)
            };
            let mut reply = effect.latency().to_ne_bytes().to_vec();
            reply.push(effect.instrument().into());
            self.effect = Some(effect);
            return Ok(reply);
        }
        let effect = self.effect.as_mut().context("No plugin is open")?;
        if op == EXPRESS {
            let (count, rest) = data.split_at_checked(4).context("Invalid plugin block")?;
            let count = u32::from_ne_bytes(count.try_into()?) as usize;
            ensure!(count <= MAX_TOUCHES, "Invalid note expression");
            let (touches, rest) = rest
                .split_at_checked(count * TOUCH)
                .context("Invalid note expression")?;
            let touches = touches
                .chunks_exact(TOUCH)
                .map(|t| {
                    let lane = Lane::ALL.get(t[3] as usize);
                    let value = f32::from_ne_bytes(t[4..].try_into()?);
                    ensure!(t[2] < 128 && value.is_finite(), "Invalid note expression");
                    Ok(Touch {
                        at: u16::from_ne_bytes([t[0], t[1]]),
                        key: t[2],
                        lane: *lane.context("Invalid note expression")?,
                        value,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                touches.is_sorted_by_key(|t| t.at) && effect.instrument(),
                "Invalid note expression"
            );
            effect.express(&touches);
            let (&op, rest) = rest.split_first().context("Invalid plugin block")?;
            ensure!(matches!(op, PROCESS | AUTOMATE), "Invalid plugin block");
            return self.serve(op, rest);
        }
        match op {
            PROCESS | AUTOMATE => {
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
                let mut pcm: Vec<f32> = data
                    .chunks_exact(4)
                    .map(|b| f32::from_ne_bytes(b.try_into().unwrap()))
                    .collect();
                ensure!(
                    data.len().is_multiple_of(8) && (1..=MAX_FRAMES).contains(&(pcm.len() / 2)),
                    "Invalid plugin block"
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
                self.keys.read(notes, pcm.len() / 2)?;
                effect.process(&mut pcm, &self.keys.notes, &self.clock)?;
                self.keys.notes.clear();
                ensure!(
                    pcm.iter().all(|x| x.is_finite()),
                    "The plugin produced invalid audio"
                );
                self.clock.advance(pcm.len() as u64 / 2);
                Ok(pcm.iter().flat_map(|x| x.to_ne_bytes()).collect())
            }
            SET => {
                ensure!(data.len() == 12, "Invalid plugin parameter");
                effect.set(
                    u32::from_ne_bytes(data[..4].try_into()?),
                    f64::from_ne_bytes(data[4..].try_into()?),
                );
                Ok(vec![])
            }
            LOCATE => {
                ensure!(matches!(data.len(), 16 | 42), "Invalid plugin position");
                self.clock.frame = u64::from_ne_bytes(data[..8].try_into()?);
                self.clock.bpm = f64::from_ne_bytes(data[8..16].try_into()?);
                let (start, offset, bar, meter, reset) = if data.len() == 42 {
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
                ensure!(meter > 0 && self.clock.frame >= start, "Invalid clock");
                self.clock.meter = meter;
                self.clock.offset = offset;
                self.clock.start = start;
                self.clock.first_bar = bar;
                if reset {
                    effect.reset()?;
                    self.keys.release();
                }
                Ok(vec![])
            }
            SNAPSHOT => {
                let state = effect.save()?;
                ensure!(
                    state.len() <= MAX_STATE,
                    "The plugin's state exceeds one mebibyte"
                );
                Ok(serde_json::to_vec(&Snapshot {
                    params: effect.params()?,
                    state: encode(&state),
                })?)
            }
            EDIT => {
                let editor = self.editor.as_mut().context("Not started for editing")?;
                editor.show(&String::from_utf8_lossy(data), effect.as_mut())?;
                Ok(vec![])
            }
            RUN => {
                let editor = self.editor.as_mut().context("Not started for editing")?;
                editor.run(effect.as_mut(), &mut self.clock, self.parent)?;
                Ok(vec![])
            }
            DETACH => {
                effect.detach();
                self.editor = None;
                Ok(vec![])
            }
            _ => bail!("Unknown plugin request"),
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
