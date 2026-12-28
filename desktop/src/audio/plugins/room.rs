// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to one plugin alone on the side that runs it: what it told,
//! what it asked its main thread for, and what its editor registered. Several
//! plugins can live in one process, so nothing of this is a plain static.
use super::{editor::Requests, helper::News, long::Long, offers::Track, pool::Pool, *};
use std::{
    cell::Cell,
    ffi::c_void,
    sync::{
        atomic::{
            AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicU8, Ordering::SeqCst,
        },
        OnceLock,
    },
};

/// News kept while nobody asks for them, as in a process that is not live.
const MOST: usize = 1 << 16;
/// Room made ahead, so that the thread for audio finds some.
const READY: usize = 1024;

thread_local! {
    /// This thread mixes, and only lends itself to a plugin for one block. It
    /// may neither allocate nor call the system.
    static MIXING: Cell<bool> = const { Cell::new(false) };
    /// Which guest of a shared process this thread is working for.
    static WHO: Cell<u64> = const { Cell::new(0) };
}
/// Runs a block of a plugin that is inside of the program.
pub fn mixing<T>(work: impl FnOnce() -> T) -> T {
    let before = MIXING.replace(true);
    let done = work();
    MIXING.set(before);
    done
}
pub fn is_mixing() -> bool {
    MIXING.get()
}
/// From now on this thread works for that guest.
pub fn working_for(who: u64) {
    WHO.set(who);
}
/// Safe to ask from within a signal handler.
pub fn who() -> u64 {
    WHO.get()
}

/// Written to when the main thread has something to do.
static WAKE: AtomicI32 = AtomicI32::new(-1);
pub fn listen(fd: std::os::fd::RawFd) {
    WAKE.store(fd, SeqCst);
}
pub fn wake() {
    extern "C" {
        fn write(fd: i32, data: *const std::ffi::c_void, size: usize) -> isize;
    }
    let fd = WAKE.load(SeqCst);
    // A mixing thread leaves it to the next look, which is never far.
    if fd >= 0 && !MIXING.get() {
        // A full pipe wakes just as well.
        unsafe { write(fd, [1u8].as_ptr().cast(), 1) };
    }
}

pub struct Room {
    news: Mutex<Vec<News>>,
    /// Editor services are offered only to a plugin that is opened for editing.
    pub editing: AtomicBool,
    /// Calls that the plugin asked for.
    pub restart: AtomicBool,
    pub callback: AtomicBool,
    pub flush: AtomicBool,
    pub relook: AtomicBool,
    pub mapped: AtomicBool,
    /// Silence is to be processed while no blocks come.
    pub idle: AtomicBool,
    pub requests: Mutex<Requests>,
    /// The mix is in a block, or the main thread keeps it out.
    playing: AtomicBool,
    changing: AtomicBool,
    /// Fades the plugin's sound out ahead of a break, and in again behind it.
    pub veil: Veil,
    /// The channel that it is on.
    pub track: Mutex<Option<Track>>,
    /// What is around its editor.
    pub desk: Mutex<super::window::Desk>,
    /// Exclusive messages that were sent by hand, for the next block.
    pub long: Mutex<Long>,
    pub longs: AtomicBool,
    /// Threads for the plugin's own work, and the plugin that they call.
    pub pool: OnceLock<Pool>,
    pub fx: AtomicPtr<c_void>,
}
/// Frames of a fade.
const FADE: u32 = 256;
const OPEN: u8 = 0;
const CLOSING: u8 = 1;
const CLOSED: u8 = 2;
const OPENING: u8 = 3;
/// A plugin that starts again loses what it holds: its sound breaks off, and
/// begins anew somewhere behind its latency. Both would be heard as a click.
#[derive(Default)]
pub struct Veil {
    state: AtomicU8,
    /// Frames of silence before it opens, and frames since the plugin started.
    hold: AtomicU32,
    gone: AtomicU32,
    /// When the last block came, in milliseconds.
    last: AtomicU64,
}
fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
impl Veil {
    /// Over one block of the plugin, on the thread for audio.
    pub fn draw(&self, buses: [&mut [f32]; 2], frames: usize) {
        self.last.store(now(), SeqCst);
        let gain = |i: u32| match self.state.load(SeqCst) {
            CLOSING => 1. - (i + 1) as f32 / frames as f32,
            CLOSED => 0.,
            _ => {
                let past = (self.gone.load(SeqCst) + i).checked_sub(self.hold.load(SeqCst));
                past.map_or(0., |n| (n as f32 / FADE as f32).min(1.))
            }
        };
        let state = self.state.load(SeqCst);
        if state == OPEN {
            return;
        }
        for bus in buses
            .into_iter()
            .flat_map(|b| b.chunks_exact_mut(frames * 2))
        {
            for (i, frame) in bus.chunks_exact_mut(2).enumerate() {
                let g = gain(i as u32);
                frame.iter_mut().for_each(|x| *x *= g);
            }
        }
        if state == CLOSING {
            let _ = self.state.compare_exchange(CLOSING, CLOSED, SeqCst, SeqCst);
        } else if state == OPENING {
            let gone = self.gone.fetch_add(frames as u32, SeqCst) + frames as u32;
            if gone >= self.hold.load(SeqCst).saturating_add(FADE) {
                let _ = self.state.compare_exchange(OPENING, OPEN, SeqCst, SeqCst);
            }
        }
    }
    /// Waits for the fade while blocks come. True if there was one.
    fn close(&self) -> bool {
        let coming = || now().saturating_sub(self.last.load(SeqCst)) < 60;
        if self.last.load(SeqCst) == 0 || !coming() {
            return false;
        }
        self.state.store(CLOSING, SeqCst);
        let end = Instant::now() + Duration::from_millis(200);
        while self.state.load(SeqCst) == CLOSING && coming() && Instant::now() < end {
            thread::sleep(Duration::from_micros(200));
        }
        self.state.store(CLOSED, SeqCst);
        true
    }
    /// The plugin has begun anew, and is heard `latency` frames later.
    pub fn open(&self, latency: u32) {
        if self.state.load(SeqCst) == OPEN {
            return;
        }
        self.hold.store(latency, SeqCst);
        self.gone.store(0, SeqCst);
        self.state.store(OPENING, SeqCst);
    }
}
pub struct Playing<'a>(&'a AtomicBool);
impl Drop for Playing<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}
impl Default for Room {
    fn default() -> Self {
        let off = || AtomicBool::new(false);
        Self {
            news: Mutex::new(Vec::with_capacity(READY)),
            editing: off(),
            restart: off(),
            callback: off(),
            flush: off(),
            relook: off(),
            mapped: off(),
            idle: off(),
            requests: Mutex::default(),
            playing: off(),
            changing: off(),
            veil: Veil::default(),
            track: Mutex::default(),
            desk: Mutex::default(),
            long: Mutex::default(),
            longs: off(),
            pool: OnceLock::new(),
            fx: AtomicPtr::default(),
        }
    }
}
impl Room {
    pub fn requests(&self) -> MutexGuard<'_, Requests> {
        locked(&self.requests)
    }
    /// The mix calls the plugin itself for as long as this lives. None while the
    /// plugin is being changed, which nobody has to wait for.
    pub fn play(&self) -> Option<Playing<'_>> {
        self.playing.store(true, SeqCst);
        let playing = Playing(&self.playing);
        (!self.changing.load(SeqCst)).then_some(playing)
    }
    /// Keeps a mix that calls the plugin itself out for as long as this lives.
    /// Blocks that have a thread of their own wait at the plugin's lock.
    pub fn change(&self) -> Playing<'_> {
        if self.editing.load(SeqCst) {
            self.veil.close();
        }
        self.changing.store(true, SeqCst);
        while self.playing.load(SeqCst) {
            thread::sleep(Duration::from_micros(50));
        }
        Playing(&self.changing)
    }
    /// Note a wish, and let the main thread look.
    pub fn ask(&self, what: &AtomicBool) {
        what.store(true, SeqCst);
        wake();
    }
    pub fn tell(&self, news: News) {
        let mut all = locked(&self.news);
        let most = if MIXING.get() { all.capacity() } else { MOST };
        let room = all.len() < most;
        match (&news, all.last_mut()) {
            // Only the last of many values in a row is of interest.
            (News::Set(id, value), Some(News::Set(last, old))) if last == id => *old = *value,
            _ if room => all.push(news),
            _ => {}
        }
        drop(all);
        wake();
    }
    pub fn news(&self) -> Vec<News> {
        let mut all = locked(&self.news);
        if all.is_empty() {
            return vec![];
        }
        // The list itself stays, with its room.
        all.drain(..).collect()
    }
}
