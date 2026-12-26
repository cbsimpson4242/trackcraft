// SPDX-License-Identifier: GPL-3.0-or-later
//! What a track knows about its notes besides their keys: how many there were,
//! which place each has in the chord, and when they begin and end for others
//! that listen to them.
//!
//! The modulators of a track hear its notes ahead of the voices that play them.
//! They write each attack down in a `Log`, where a voice finds its own by key
//! and frame. The notes of another track are heard like its sound, a block
//! later, so nobody waits for anybody.
use super::{follow::Ear, kernel::Tag, kinds::SIDES};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// Notes of a track that are known at a time.
const KEPT: usize = 256;

/// The latest attacks of a track.
pub(super) struct Log {
    /// Frame, key with channel and place, and count of each.
    cells: Box<[[AtomicU32; 3]]>,
    head: AtomicUsize,
}
impl Log {
    /// Without `on` nothing is kept, as nobody asks.
    pub fn new(on: bool) -> Self {
        let cells = (0..if on { KEPT } else { 0 }).map(|_| Default::default());
        Self {
            cells: cells.collect(),
            head: AtomicUsize::new(0),
        }
    }
    pub fn put(&self, frame: i64, key: u8, tag: Tag) {
        if self.cells.is_empty() {
            return;
        }
        let head = self.head.load(Relaxed);
        let [at, what, count] = &self.cells[head % KEPT];
        at.store(frame as u32, Relaxed);
        let bits = [key, tag.channel, tag.place, 0];
        what.store(u32::from_le_bytes(bits), Relaxed);
        count.store(tag.count, Relaxed);
        self.head.store(head + 1, Relaxed);
    }
    /// The attack of a key that is nearest to a frame.
    pub fn find(&self, frame: i64, key: u8) -> Option<Tag> {
        let head = self.head.load(Relaxed);
        let mut best: Option<(u32, Tag)> = None;
        for k in (head.saturating_sub(self.cells.len())..head).rev() {
            let [at, what, count] = &self.cells[k % KEPT];
            let [own, channel, place, _] = what.load(Relaxed).to_le_bytes();
            if own != key {
                continue;
            }
            let apart = (frame as u32).wrapping_sub(at.load(Relaxed)) as i32;
            let apart = apart.unsigned_abs();
            if best.is_none_or(|b| apart < b.0) {
                let count = count.load(Relaxed);
                let tag = Tag {
                    count,
                    channel,
                    place,
                };
                best = Some((apart, tag));
            }
            if apart == 0 {
                break;
            }
        }
        best.map(|b| b.1)
    }
    /// Take over what another one knows.
    pub fn follow(&self, old: &Self) {
        if self.cells.is_empty() || old.cells.is_empty() {
            return;
        }
        for (new, old) in self.cells.iter().zip(&old.cells) {
            for (new, old) in new.iter().zip(old) {
                new.store(old.load(Relaxed), Relaxed);
            }
        }
        self.head.store(old.head.load(Relaxed), Relaxed);
    }
}

/// Counts the notes of a track and seats those that are held.
#[derive(Clone, Copy)]
pub(super) struct Roll {
    count: u32,
    /// The key in each place, or 128.
    seats: [u8; SIDES],
}
impl Roll {
    pub fn new() -> Self {
        Self {
            count: 0,
            seats: [128; SIDES],
        }
    }
    pub fn on(&mut self, key: u8, channel: u8) -> Tag {
        self.off(key);
        self.count = self.count.wrapping_add(1);
        let free = self.seats.iter().position(|k| *k == 128);
        let place = free.unwrap_or(SIDES - 1);
        self.seats[place] = key;
        Tag {
            count: self.count,
            channel,
            place: place as u8,
        }
    }
    pub fn off(&mut self, key: u8) {
        let mine = self.seats.iter_mut().find(|k| **k == key);
        mine.into_iter().for_each(|k| *k = 128);
    }
    pub fn clear(&mut self) {
        self.seats = [128; SIDES];
    }
}

/// Tells other tracks about the notes of this one: a number for every frame,
/// which is zero while no key is down and otherwise as large as the note that
/// was struck last was loud. Every attack turns its sign around.
pub struct Mouth {
    ear: Ear,
    held: u128,
    now: f32,
    up: bool,
    /// Frames that nobody was told about yet.
    fresh: usize,
    /// The next notes come from another graph, which strikes again what sounds
    /// already.
    resumed: bool,
}
impl Mouth {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            ear: Ear::new(false),
            held: 0,
            now: 0.,
            up: false,
            fresh: 0,
            resumed: false,
        }
    }
    /// Go on under another graph.
    pub fn resume(&mut self) {
        self.resumed = true;
    }
    /// The next frames, with the events on them.
    pub fn say(&mut self, events: &[(u16, u8, u8)], frames: usize, jump: bool) {
        let resumed = std::mem::take(&mut self.resumed);
        let mut known = 0;
        if jump && resumed {
            let first = events.iter().take_while(|e| e.0 == 0);
            let again = first.filter(|e| e.2 > 0);
            let again = again.fold(0, |all, e| all | 1u128 << (e.1 & 127));
            self.held &= again;
            known = self.held;
            if self.held == 0 {
                self.now = 0.;
            }
        } else if jump {
            (self.held, self.now) = (0, 0.);
        }
        let mut events = events.iter().peekable();
        for i in 0..frames {
            while let Some(&(_, key, velocity)) = events.next_if(|e| e.0 as usize <= i) {
                let bit = 1u128 << (key & 127);
                if velocity > 0 && known & bit != 0 && i == 0 {
                    known &= !bit;
                } else if velocity > 0 {
                    self.held |= bit;
                    self.up = !self.up;
                    let loud = velocity.min(127) as f32 / 127.;
                    self.now = if self.up { loud } else { -loud };
                } else {
                    self.held &= !bit;
                    if self.held == 0 {
                        self.now = 0.;
                    }
                }
            }
            self.ear.push(self.now);
        }
        self.fresh += frames;
    }
    /// Everything of this block has been passed on.
    pub fn told(&mut self) {
        self.fresh = 0;
    }
    /// What was said in the last block, oldest first.
    pub fn words(&self) -> impl Iterator<Item = f32> + '_ {
        self.ear.latest(self.fresh.min(crate::audio::BLOCK))
    }
}
