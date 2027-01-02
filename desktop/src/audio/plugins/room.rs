// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to one plugin alone on the side that runs it: what it told,
//! what it asked its main thread for, and what its editor registered. Several
//! plugins can live in one process, so nothing of this is a plain static.
use super::{
    editor::Requests,
    helper::{self, News},
    long::Long,
    offers::Track,
    pool::Pool,
    *,
};
use crate::session::rate::Rate;
use std::{
    cell::Cell,
    ffi::c_void,
    sync::{
        atomic::{
            AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicU8,
            Ordering::{Relaxed, SeqCst},
        },
        OnceLock,
    },
};
use trackcraft_native::glide::rounded;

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
/// Frames of a fade at the rate of files.
const FADE: usize = 256;
const OPEN: u8 = 0;
const CLOSING: u8 = 1;
const CLOSED: u8 = 2;
const OPENING: u8 = 3;
/// Without blocks for so many milliseconds, playback has ended.
const PAUSE: u64 = 250;
/// Nothing went through it out of turn.
const NONE: u32 = u32::MAX;
/// Samples of one frame of everything that a plugin puts out.
const WIDTH: usize = 2 * (helper::MAX_BUSES + 1);
/// A plugin that starts again loses what it holds: its sound breaks off, and
/// begins anew somewhere behind its latency. Both would be heard as a click.
pub struct Veil {
    state: AtomicU8,
    /// Frames of silence before it opens, and frames since the plugin started. A
    /// break that comes right behind another one goes on from there.
    hold: AtomicU32,
    gone: AtomicU32,
    /// When the last block came, in milliseconds.
    last: AtomicU64,
    /// It started again, and no block has come since.
    fresh: AtomicBool,
    /// Silence went through it while no block came, and this is its latency.
    /// Whether the song was over or only held up is known with the next block.
    lull: AtomicU32,
    /// The last frame that was heard, and the one before the plugin started
    /// again: where no block came in time to fade out, it dies away from there.
    /// Both belong to the thread for audio.
    end: [AtomicU32; WIDTH],
    rest: [AtomicU32; WIDTH],
    /// Where both were on their way to, for each frame. A wave that stood still
    /// at once would have a corner there.
    slope: [AtomicU32; WIDTH],
    lean: [AtomicU32; WIDTH],
}
/// How far something goes on that was on its way, for each of its steps, until
/// it has come back.
fn carried(n: u32, fade: u32) -> f32 {
    let over = fade as f32 / 4.;
    let left = (1. - n as f32 / over).max(0.);
    n as f32 * left * left
}
/// The steepest way that is gone on with. What is steeper is bright enough to
/// cover a corner, and would swing far.
const STEEP: f32 = 0.02;
impl Default for Veil {
    fn default() -> Self {
        Self {
            state: AtomicU8::new(OPEN),
            hold: AtomicU32::default(),
            gone: AtomicU32::new(u32::MAX),
            last: AtomicU64::default(),
            fresh: AtomicBool::default(),
            lull: AtomicU32::new(NONE),
            end: [const { AtomicU32::new(0) }; WIDTH],
            rest: [const { AtomicU32::new(0) }; WIDTH],
            slope: [const { AtomicU32::new(0) }; WIDTH],
            lean: [const { AtomicU32::new(0) }; WIDTH],
        }
    }
}
fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
impl Veil {
    /// Over one block of the plugin, on the thread for audio.
    pub fn draw(&self, buses: [&mut [f32]; 2], frames: usize, rate: Rate) {
        let fade = rate.of(FADE) as u32;
        let lull = self.lull.swap(NONE, SeqCst);
        if lull != NONE {
            // The song goes on, with a hole in what the plugin holds.
            self.open(lull);
        }
        self.last.store(now().max(1), SeqCst);
        let state = self.state.load(SeqCst);
        let gone = self.gone.load(SeqCst);
        let hold = self.hold.load(SeqCst);
        if self.fresh.swap(false, SeqCst) {
            for (rest, end) in self.rest.iter().zip(&self.end) {
                rest.store(end.load(Relaxed), Relaxed);
            }
            for (lean, slope) in self.lean.iter().zip(&self.slope) {
                lean.store(slope.load(Relaxed), Relaxed);
            }
        }
        // How much there is on a frame of this block of the plugin and of what
        // dies away, and how far that goes on.
        let opening = |i: usize| {
            let past = gone.saturating_add(i as u32);
            let part = |n: u32| rounded((n as f32 / fade as f32).min(1.));
            let gain = past.checked_sub(hold).map_or(0., part);
            let next = past.saturating_add(1);
            (gain, 1. - part(next), carried(next, fade))
        };
        let part = |i: usize| match state {
            OPEN => (1., 0., 0.),
            CLOSING => {
                // This may come in the middle of an opening, which goes on
                // below it.
                let rest = 1. - rounded((i + 1) as f32 / frames as f32);
                let (gain, left, on) = opening(i);
                (gain * rest, left * rest, on * rest)
            }
            CLOSED => (0., 0., 0.),
            _ => opening(i),
        };
        let buses = buses.into_iter();
        let buses = buses.flat_map(|b| b.chunks_exact_mut(frames * 2));
        let places = self.rest.chunks_exact(2).zip(self.end.chunks_exact(2));
        let ways = self.lean.chunks_exact(2).zip(self.slope.chunks_exact(2));
        for (bus, ((rest, end), (lean, slope))) in buses.zip(places.zip(ways)) {
            let rest = [0, 1].map(|c| f32::from_bits(rest[c].load(Relaxed)));
            let lean = [0, 1].map(|c| f32::from_bits(lean[c].load(Relaxed)));
            for (i, frame) in bus.chunks_exact_mut(2).enumerate() {
                if state == OPEN {
                    break;
                }
                let (gain, left, on) = part(i);
                for (x, (rest, lean)) in frame.iter_mut().zip(rest.into_iter().zip(lean)) {
                    *x = *x * gain + rest * left + lean * on;
                }
            }
            for (c, slope) in slope.iter().enumerate() {
                let last = bus[frames * 2 - 2 + c];
                let before = match frames {
                    1 => f32::from_bits(end[c].load(Relaxed)),
                    _ => bus[frames * 2 - 4 + c],
                };
                slope.store((last - before).clamp(-STEEP, STEEP).to_bits(), Relaxed);
            }
            for (end, x) in end.iter().zip(&bus[frames * 2 - 2..]) {
                end.store(x.to_bits(), Relaxed);
            }
        }
        if state == CLOSING {
            // Another break from here on begins with silence.
            self.hold.store(u32::MAX, SeqCst);
            self.gone.store(fade, SeqCst);
            let _ = self.state.compare_exchange(CLOSING, CLOSED, SeqCst, SeqCst);
        } else if state == OPENING {
            let gone = gone.saturating_add(frames as u32);
            self.gone.store(gone, SeqCst);
            if gone >= hold.saturating_add(fade) {
                let _ = self.state.compare_exchange(OPENING, OPEN, SeqCst, SeqCst);
            }
        }
    }
    /// All of what was heard last dies away from here on.
    fn renew(&self) {
        self.gone.store(0, SeqCst);
        self.fresh.store(true, SeqCst);
    }
    /// Waits for the fade while blocks come. A device that asks for many frames
    /// at once does so only every tenth of a second.
    fn close(&self) {
        let coming = || now().saturating_sub(self.last.load(SeqCst)) < PAUSE;
        if self.last.load(SeqCst) == 0 || !coming() {
            return;
        }
        self.state.store(CLOSING, SeqCst);
        let end = Instant::now() + Duration::from_millis(200);
        while self.state.load(SeqCst) == CLOSING && coming() && Instant::now() < end {
            thread::sleep(Duration::from_micros(200));
        }
    }
    /// The plugin has begun anew, and is heard `latency` frames later. No block
    /// is under way.
    fn open(&self, latency: u32) {
        if self.last.load(SeqCst) == 0 {
            return;
        }
        self.hold.store(latency, SeqCst);
        self.renew();
        self.state.store(OPENING, SeqCst);
    }
    /// What the plugin holds is forgotten. Where that is the beginning of a
    /// playback there is nothing to go on from.
    pub fn anew(&self) {
        // What went through it meanwhile is forgotten as well.
        self.lull.store(NONE, SeqCst);
        if now().saturating_sub(self.last.load(SeqCst)) > PAUSE {
            self.state.store(OPEN, SeqCst);
            self.hold.store(0, SeqCst);
            self.gone.store(u32::MAX, SeqCst);
            self.fresh.store(false, SeqCst);
            for x in self.end.iter().chain(&self.slope).chain(&self.lean) {
                x.store(0, Relaxed);
            }
        } else if self.state.load(SeqCst) == OPENING {
            self.renew();
        }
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
    /// The same for a thread that has nothing else to do, and waits.
    pub fn turn(&self) -> Playing<'_> {
        loop {
            if let Some(playing) = self.play() {
                return playing;
            }
            thread::sleep(Duration::from_micros(50));
        }
    }
    /// Keeps all blocks out for as long as this lives, wherever they come from:
    /// none of them finds the plugin half changed.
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
    /// The plugin has started again, and is not under way yet.
    pub fn reopen(&self, latency: u32) {
        if self.editing.load(SeqCst) {
            self.veil.open(latency);
        }
    }
    /// A block of silence has gone through the plugin while none came from a
    /// song. Under a busy computer that can be in the middle of one.
    pub fn lull(&self, latency: u32) {
        if self.editing.load(SeqCst) {
            self.veil.lull.store(latency.min(NONE - 1), SeqCst);
        }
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

#[cfg(test)]
mod veil_tests {
    use super::*;

    /// A steady sound through the veil, block by block, with something done
    /// ahead of some of them.
    fn drawn(v: &Veil, blocks: usize, mut ahead: impl FnMut(&Veil, usize)) -> Vec<f32> {
        let mut all = vec![];
        for n in 0..blocks {
            ahead(v, n);
            let mut pcm = [0.5; 512];
            v.draw([&mut pcm, &mut []], 256, Rate::FILE);
            all.extend(pcm.iter().step_by(2));
        }
        all
    }
    fn step(x: &[f32]) -> f32 {
        let all = x.windows(2).map(|w| (w[1] - w[0]).abs());
        all.fold(0., f32::max)
    }
    /// The sharpest corner in it.
    fn corner(x: &[f32]) -> f32 {
        let all = x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs());
        all.fold(0., f32::max)
    }
    /// While no block comes, silence goes through a plugin that has an edit to
    /// take in. What it holds has a hole then, and where the song was only held
    /// up that is no corner, wherever in a wave it comes.
    #[test]
    fn silence_between_two_late_blocks_has_no_corner() {
        for place in 0..8 {
            let room = Room::default();
            room.editing.store(true, SeqCst);
            const LATE: usize = 300;
            let mut holds = std::collections::VecDeque::from(vec![0f32; LATE]);
            let mut through = |x: f32| {
                holds.push_back(x);
                holds.pop_front().unwrap_or(0.)
            };
            let (mut all, mut at) = (vec![], 0);
            for n in 0..24 {
                // Twice in a row as well, with the first one still on its way in.
                if matches!(n, 6 | 7 | 14) {
                    (0..256).for_each(|_| _ = through(0.));
                    room.lull(LATE as u32);
                }
                let mut pcm = [0.; 512];
                for f in pcm.chunks_exact_mut(2) {
                    f.fill(through(0.2 * (at as f32 * 0.03 + place as f32 * 0.8).sin()));
                    at += 1;
                }
                room.veil.draw([&mut pcm, &mut []], 256, Rate::FILE);
                all.extend(pcm.iter().step_by(2));
            }
            let all = &all[512..];
            assert!(corner(all) < 0.0015, "{place}: {}", corner(all));
            let loud = all[all.len() - 512..].iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(loud > 0.19, "{place}: {loud}");
        }
        // What is forgotten has no hole, and nobody fades for an export.
        let room = Room::default();
        room.lull(300);
        assert_eq!(room.veil.lull.load(SeqCst), NONE);
        room.editing.store(true, SeqCst);
        room.lull(300);
        room.veil.anew();
        assert_eq!(room.veil.lull.load(SeqCst), NONE);
    }
    /// The blocks of a device may be far apart, and a break waits for the next.
    #[test]
    fn a_break_waits_for_a_block_of_a_slow_device() {
        let v = Veil::default();
        drawn(&v, 1, |_, _| {});
        thread::scope(|all| {
            let closing = all.spawn(|| {
                v.last.store(now().saturating_sub(100).max(1), SeqCst);
                v.close();
            });
            while v.state.load(SeqCst) == OPEN && !closing.is_finished() {
                thread::sleep(Duration::from_micros(50));
            }
            assert_eq!(drawn(&v, 1, |_, _| {})[255], 0.);
        });
    }
    /// One break behind the other, at any distance, is no louder in between than
    /// it can be without a leap.
    #[test]
    fn a_break_right_behind_another_one_does_not_leap() {
        for apart in 0..4 {
            for latency in [0, 100, 700] {
                let v = Veil::default();
                let all = drawn(&v, 16, |v, n| {
                    // As `close` leaves it for the next block, and `open`.
                    if n == 3 || n == 4 + apart {
                        if n > 3 && apart == 0 {
                            v.open(latency);
                        }
                        v.state.store(CLOSING, SeqCst);
                    }
                    if n == 4 && apart > 0 || n == 5 + apart {
                        v.open(latency);
                    }
                });
                assert!(step(&all) < 0.0041, "{apart} {latency}: {}", step(&all));
                // Nor does the end of one add its corner to that of the other.
                assert!(corner(&all) < 0.0021, "{apart} {latency}: {}", corner(&all));
                assert_eq!(all[all.len() - 1], 0.5);
                assert_eq!(all[256 * 4 - 1], 0.);
            }
        }
    }
}
