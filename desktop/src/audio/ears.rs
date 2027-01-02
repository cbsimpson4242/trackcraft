// SPDX-License-Identifier: GPL-3.0-or-later
//! Loudness and true peak of single strips, for the tall meters of the mixer.
//!
//! Peaks and averages are measured of every strip all the time. These two cost
//! more, so only strips that some window shows with a tall meter are listened to.
//! The renderer leaves what they play in rings, which costs less than one of
//! the averages, and has no other part in it. A thread of its own listens to
//! the rings, and so does whoever reads the meters, so that nothing is missed
//! while a window has other things to do.
use super::BLOCK;
use crate::session::Rate;
use std::sync::{
    atomic::{
        AtomicBool, AtomicU32, AtomicUsize,
        Ordering::{Acquire, Relaxed, Release},
    },
    Arc, Mutex, Once, OnceLock,
};
use trackcraft_native::ear::Ear;

/// Strips that can be heard at once.
pub const EARS: usize = 64;

/// A strip, by its place in the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Track(usize),
    Bus(usize),
}
impl At {
    fn code(self) -> u32 {
        match self {
            Self::Track(i) => 2 * i as u32 + 2,
            Self::Bus(i) => 2 * i as u32 + 3,
        }
    }
    fn of(code: u32) -> Option<Self> {
        let i = code.checked_sub(2)? as usize / 2;
        Some(match code % 2 {
            0 => Self::Track(i),
            _ => Self::Bus(i),
        })
    }
}
/// Frames that a ring holds: a third of a second.
const RING: usize = 1 << 14;
/// How often the thread listens.
const REST: std::time::Duration = std::time::Duration::from_millis(20);

/// What one strip plays, from the renderer to the listener.
struct Ring {
    pcm: Box<[[AtomicU32; 2]]>,
    /// Frames ever written, by whom since, and from which on.
    head: AtomicUsize,
    of: AtomicU32,
    from: AtomicUsize,
}
impl Ring {
    fn new() -> Self {
        Self {
            pcm: (0..RING).map(|_| Default::default()).collect(),
            head: Default::default(),
            of: Default::default(),
            from: Default::default(),
        }
    }
    fn write(&self, frames: impl Iterator<Item = [f32; 2]>) {
        let mut head = self.head.load(Relaxed);
        for f in frames {
            let to = &self.pcm[head % RING];
            to[0].store(f[0].to_bits(), Relaxed);
            to[1].store(f[1].to_bits(), Relaxed);
            head = head.wrapping_add(1);
        }
        self.head.store(head, Release);
    }
}
#[derive(Default)]
struct Cell {
    /// Who is listened to, or zero.
    at: AtomicU32,
    /// Whose readings these are.
    of: AtomicU32,
    short: AtomicU32,
    peak: AtomicU32,
    /// Begin the true peak again.
    again: AtomicBool,
}
/// The one who listens to a ring: whom it hears, since when, and how far it is.
struct Listener {
    ear: Ear,
    of: (u32, usize),
    at: usize,
}
struct Room {
    cells: [Cell; EARS],
    /// Made as soon as somebody wants to hear anything.
    rings: OnceLock<Vec<Ring>>,
    listeners: Mutex<Vec<Listener>>,
}
impl Room {
    /// Hear all that is there.
    fn listen(&self) {
        let Some(rings) = self.rings.get() else {
            return;
        };
        let mut all = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
        for ((c, ring), l) in self.cells.iter().zip(rings).zip(&mut *all) {
            let of = ring.of.load(Acquire);
            if of == 0 {
                continue;
            }
            let of = (of, ring.from.load(Relaxed));
            if l.of != of {
                l.ear.clear();
                (l.of, l.at) = (of, of.1);
            }
            if c.again.swap(false, Relaxed) {
                l.ear.forget();
            }
            let head = ring.head.load(Acquire);
            // Only a computer that has stood still for so long misses anything.
            if head.wrapping_sub(l.at) > RING - 2 * BLOCK {
                l.at = head.wrapping_sub(RING / 2);
            }
            let mut buf = [0f32; BLOCK * 2];
            while l.at != head {
                let n = head.wrapping_sub(l.at).min(BLOCK);
                for (k, y) in buf[..n * 2].chunks_exact_mut(2).enumerate() {
                    let x = &ring.pcm[l.at.wrapping_add(k) % RING];
                    y[0] = f32::from_bits(x[0].load(Relaxed));
                    y[1] = f32::from_bits(x[1].load(Relaxed));
                }
                l.ear.push(&buf[..n * 2]);
                l.at = l.at.wrapping_add(n);
            }
            c.short.store((l.ear.short() as f32).to_bits(), Relaxed);
            c.peak.store((l.ear.highest() as f32).to_bits(), Relaxed);
            c.of.store(of.0, Relaxed);
        }
    }
}
/// What windows see of them.
pub struct Ears {
    rate: Rate,
    room: Arc<Room>,
    begun: Once,
}
impl Ears {
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            room: Arc::new(Room {
                cells: std::array::from_fn(|_| Cell::default()),
                rings: OnceLock::new(),
                listeners: Mutex::new(vec![]),
            }),
            begun: Once::new(),
        }
    }
}
/// Loudness over three seconds in LUFS, and the highest true peak as linear gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub short: f32,
    pub peak: f32,
}
impl Ears {
    /// Listen to these and to no others. Who was heard already goes on. What
    /// there is no ear left for is not heard.
    pub fn want(&self, all: &[At]) {
        let all = &all[..all.len().min(EARS)];
        if !all.is_empty() {
            self.begun.call_once(|| self.begin());
        }
        let kept = |code: u32| all.iter().any(|a| a.code() == code);
        for c in &self.room.cells {
            let now = c.at.load(Relaxed);
            if now != 0 && !kept(now) {
                c.at.store(0, Relaxed);
            }
        }
        for a in all {
            if self.find(*a).is_none() {
                if let Some(c) = self.room.cells.iter().find(|c| c.at.load(Relaxed) == 0) {
                    c.at.store(a.code(), Relaxed);
                }
            }
        }
    }
    fn find(&self, a: At) -> Option<&Cell> {
        self.room
            .cells
            .iter()
            .find(|c| c.at.load(Relaxed) == a.code())
    }
    /// What is heard of a strip, if somebody listens to it.
    pub fn told(&self, a: At) -> Option<Told> {
        let c = self.find(a).filter(|c| c.of.load(Relaxed) == a.code())?;
        let read = |c: &AtomicU32| f32::from_bits(c.load(Relaxed));
        Some(Told {
            short: read(&c.short),
            peak: read(&c.peak),
        })
    }
    /// Begin the true peaks again.
    pub fn again(&self) {
        let cells = self.room.cells.iter();
        cells.for_each(|c| c.again.store(true, Relaxed));
    }
    /// Make the rings and somebody who listens to them for as long as these are
    /// there.
    fn begin(&self) {
        let new = || Listener {
            ear: Ear::new(self.rate.hz()),
            of: (0, 0),
            at: 0,
        };
        if let Ok(mut all) = self.room.listeners.lock() {
            all.extend((0..EARS).map(|_| new()));
        }
        let rings = (0..EARS).map(|_| Ring::new()).collect();
        let _ = self.room.rings.set(rings);
        let room = Arc::downgrade(&self.room);
        let thread = std::thread::Builder::new().name("meters".into());
        // Without it the windows still listen themselves.
        let _ = thread.spawn(move || {
            while let Some(room) = room.upgrade() {
                room.listen();
                drop(room);
                std::thread::sleep(REST);
            }
        });
    }
    /// Hear what has been played since the last time.
    pub fn listen(&self) {
        self.room.listen();
    }
}

impl Ears {
    /// The renderer leaves a block of whoever is wanted. `stem` finds what a
    /// strip plays.
    /// Whoever is not `here` is heard by another renderer.
    pub(super) fn hear<'a>(
        &self,
        n: usize,
        here: impl Fn(At) -> bool,
        stem: impl Fn(At) -> Option<&'a [f32]>,
    ) {
        let Some(rings) = self.room.rings.get() else {
            return;
        };
        for (c, ring) in self.room.cells.iter().zip(rings) {
            let code = c.at.load(Relaxed);
            if At::of(code).is_some_and(|at| !here(at)) {
                continue;
            }
            if ring.of.load(Relaxed) != code {
                ring.from.store(ring.head.load(Relaxed), Relaxed);
                ring.of.store(code, Release);
            }
            let Some(at) = At::of(code) else { continue };
            match stem(at) {
                Some(s) => ring.write(s.chunks_exact(2).take(n).map(|f| [f[0], f[1]])),
                None => ring.write(std::iter::repeat_n([0.; 2], n)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{exact::Exact, Frame, RATE};

    impl Ears {
        /// Every strip that is wanted plays this.
        fn play(&self, mix: &[Frame]) {
            self.hear(mix.len(), |_| true, |_| Some(mix.as_flattened()));
            self.listen();
        }
    }

    fn tone(level: f32, at: &mut u32) -> Vec<Frame> {
        let wave = |n: u32| (n as f32 * 997. / RATE as f32 * std::f32::consts::TAU).xsin();
        let block = (0..BLOCK as u32)
            .map(|k| [wave(*at + k) * level; 2])
            .collect();
        *at = (*at + BLOCK as u32) % RATE;
        block
    }
    #[test]
    fn an_ear_belongs_to_one_strip_until_nobody_looks() {
        let out = Ears::new(Rate::FILE);
        let (a, b) = (At::Track(7), At::Bus(7));
        assert!(out.told(a).is_none());
        out.want(&[a]);
        // Nothing was heard yet.
        assert!(out.told(a).is_none());
        let mut at = 0;
        for _ in 0..4 * RATE as usize / BLOCK {
            out.play(&tone(0.5, &mut at));
        }
        let first = out.told(a).unwrap();
        // Two channels of a tone at half of full scale.
        assert!((first.short + 6.02).abs() < 0.1, "{first:?}");
        assert!((20. * first.peak.xlog10() + 6.02).abs() < 0.1, "{first:?}");
        // It stays as somebody else joins, and the other begins by itself.
        out.want(&[b, a]);
        out.play(&tone(0.5, &mut at));
        assert_eq!(out.told(a).unwrap().short, first.short);
        assert_eq!(out.told(b).unwrap().short, f32::NEG_INFINITY);
        out.again();
        out.play(&[[0.; 2]; BLOCK]);
        assert!(out.told(a).unwrap().peak < 0.6);
        out.play(&[[0.; 2]; BLOCK]);
        out.want(&[b]);
        assert!(out.told(a).is_none() && out.told(b).is_some());
        // Nobody is heard twice, and no more than there are ears for.
        let many: Vec<At> = (0..2 * EARS).map(At::Track).collect();
        out.want(&many);
        out.play(&tone(0.5, &mut at));
        let heard = many.iter().filter(|a| out.told(**a).is_some()).count();
        assert_eq!(heard, EARS);
        assert!(out.told(b).is_none());
    }
    /// What it costs, against the time that a block lasts. Run it with
    /// `--ignored --nocapture` in an optimized build to see the numbers.
    #[test]
    #[ignore = "measures the machine"]
    fn cost_of_the_ears() {
        let part = |seconds: f64, frames: usize| 100. * seconds * RATE as f64 / frames as f64;
        let mut at = 0;
        let blocks: Vec<_> = (0..RATE as usize / BLOCK)
            .map(|_| tone(0.5, &mut at))
            .collect();
        for count in [0, 1, 16, EARS] {
            let out = Ears::new(Rate::FILE);
            out.want(&(0..count).map(At::Track).collect::<Vec<_>>());
            let (mut made, mut heard) = (0., 0.);
            for (k, b) in blocks.iter().enumerate() {
                let begin = std::time::Instant::now();
                out.hear(b.len(), |_| true, |_| Some(b.as_flattened()));
                made += begin.elapsed().as_secs_f64();
                if k % 4 == 3 {
                    let begin = std::time::Instant::now();
                    out.listen();
                    heard += begin.elapsed().as_secs_f64();
                }
            }
            let frames = blocks.len() * BLOCK;
            println!(
                "{count} ears take {:.3}% of the renderer and {:.3}% of another thread",
                part(made, frames),
                part(heard, frames)
            );
        }
    }
}
