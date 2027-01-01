// SPDX-License-Identifier: GPL-3.0-or-later
//! The live part of a playback, in the callback of the device.
//!
//! The callback asks for as many frames as it has to fill and is missing, and
//! the live part is worked out for just those. What the rest has made is taken
//! from a queue of parcels, and where the next one is not there yet the whole
//! playback has a gap, as it always had when a mix was not ready in time.
//!
//! A key is heard exactly one block of the device after it was struck. One that
//! was struck early in the block before is heard early in this one, so what is
//! played is not pressed into a grid of blocks. Where a device runs at another
//! rate than the project, the filter between the two comes on top.
//!
//! Nothing here asks the system for memory (see `memory`), and whatever is too
//! large to be taken apart here goes back to the thread that mixes the rest.
use super::{
    hands::Hand,
    memory::Aside,
    pages::{Reading, Sheet, Shelf},
    parcel::Parcel,
    report::Report,
    tail::Tail,
};
use crate::{
    audio::{
        hosted::Sent,
        midiout::{
            letters::{Letter, Seat},
            Pulse,
        },
        performance::Command,
        rest::Turning,
        Frame, Graph, Update, BLOCK,
    },
    session::{LiveMidi, Session},
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
    time::Instant,
};

/// Something played by hand, for a track by its number in the project.
#[derive(Clone, Copy, Debug)]
pub(in crate::audio) struct Key {
    pub track: u16,
    pub message: LiveMidi,
    pub at: Instant,
}
/// What the thread behind tells the callback.
pub(in crate::audio) enum News {
    /// At once, to everything that is there.
    Now(Update),
    /// At a frame at which the rest has done it as well.
    At(u64, Due),
}
/// Something for a frame that the live part has not got to yet.
pub(in crate::audio) enum Due {
    Command(Command),
    /// The last block before another live part.
    Turn(Box<Next>),
    /// It begins, and goes on with what this graph of the rest had, too.
    Take(Box<Graph>),
}
/// The live part that comes next.
pub(in crate::audio) struct Next {
    pub graph: Box<Graph>,
    pub media: Arc<Session>,
    pub hands: Vec<(usize, Hand)>,
    /// Where it differs from the one before.
    pub turning: Turning,
}
/// What the callback tells the thread behind.
pub(in crate::audio) enum Word {
    Pulse(Pulse),
    Letter(Seat, Letter),
    Sent(Sent),
    Fault(anyhow::Error),
}
/// What the callback is done with.
#[allow(dead_code)] // Only kept to be dropped elsewhere.
pub(in crate::audio) enum Spent {
    Graph(Box<Graph>),
    Media(Arc<Session>),
}
/// What both sides can look at.
#[derive(Default)]
pub(in crate::audio) struct Bond {
    /// The song is over.
    pub over: AtomicBool,
    /// Something is launched in the live part, or waits to be.
    pub busy: AtomicBool,
}
/// The ends of all queues that the callback has.
pub(in crate::audio) struct Ends {
    pub full: Consumer<Box<Parcel>>,
    pub empty: Producer<Box<Parcel>>,
    pub news: Consumer<News>,
    pub sheets: Consumer<Sheet>,
    pub words: Producer<Word>,
    pub used: Producer<Spent>,
    pub keys: Consumer<Key>,
    pub bond: Arc<Bond>,
}
/// Callbacks whose lengths are remembered.
const CALLS: usize = 8;
/// Keys that wait for their moment.
const WAITING: usize = 1024;
/// Keys on their way to the callback.
pub(in crate::audio) const KEYS: usize = 1024;

pub(in crate::audio) struct Front {
    graph: Box<Graph>,
    media: Arc<Session>,
    tail: Tail,
    ends: Ends,
    /// Where launches are told.
    report: Report,
    due: VecDeque<(u64, Due)>,
    /// What this block is the last one before.
    next: Option<Box<Next>>,
    /// Where the next live part has begun to differ in this block.
    turned: Option<Turning>,
    /// What it has of files.
    shelf: Shelf,
    hands: Vec<(usize, Hand)>,
    /// Keys, and the frame of the device at which they are heard.
    waiting: VecDeque<(u64, Key)>,
    calls: [usize; CALLS],
    call: usize,
    /// Frames of the engine for one of the device.
    ratio: f64,
    /// Entries in the queue that a step takes at most.
    room: usize,
    /// What is left of the count-in.
    counting: u64,
    /// Frames of this block that belong to the song.
    done: usize,
    /// Put in the place of the queue once the song is over.
    dead: Option<Producer<Frame>>,
    over: bool,
    /// Somebody else mixes along. Without, there is silence in its place.
    fed: bool,
}
impl Front {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        graph: Graph,
        media: Arc<Session>,
        tail: Tail,
        ends: Ends,
        report: Report,
        (rate, counting): (u32, u64),
        hands: Vec<(usize, Hand)>,
        turned: Option<Turning>,
        fed: bool,
    ) -> Self {
        let (ratio, room) = (tail.ears.own.f64() / f64::from(rate), tail.block());
        Self {
            graph: Box::new(graph),
            media,
            tail,
            ends,
            report,
            due: VecDeque::with_capacity(64),
            next: None,
            turned,
            shelf: Shelf::new(),
            hands,
            waiting: VecDeque::with_capacity(WAITING),
            calls: [0; CALLS],
            call: 0,
            ratio,
            room,
            counting,
            done: 0,
            dead: Some(RingBuffer::new(1).0),
            over: false,
            fed,
        }
    }
    /// Steps that are only there to get what is late in time, before anything
    /// is heard. Not for the callback. False as long as the rest is not there.
    pub fn warm(&mut self) -> bool {
        let _own = Aside::enter();
        let mut buf = [[0.; 2]; BLOCK];
        while !self.over && self.graph.ahead_empty() {
            self.parcels();
            if !self.there(BLOCK) {
                return false;
            }
            self.turn(BLOCK, &mut buf);
        }
        self.parcels();
        self.there(BLOCK)
    }
    /// The device asks for so many frames, of which the first is its frame
    /// `sat`, at this moment.
    pub fn call(&mut self, frames: usize, sat: u64, at: Instant) {
        let _own = Aside::enter();
        self.calls[self.call % CALLS] = frames;
        self.call += 1;
        // A device that asks for less at times still plays as late as ever.
        let block = self.calls.iter().copied().max().unwrap_or(frames) as f64;
        let rate = self.tail.ears.own.f64() / self.ratio;
        while !self.ends.keys.is_empty() && self.waiting.len() < WAITING {
            let Ok(key) = self.ends.keys.pop() else { break };
            let since = at.saturating_duration_since(key.at).as_secs_f64();
            let wait = (block - since * rate).round().max(0.) as u64;
            let due = self.waiting.back().map_or(0, |w| w.0).max(sat + wait);
            self.waiting.push_back((due, key));
        }
    }
    /// Work out something for the next `left` frames of the device, of which
    /// the first is its frame `sat`. False if nothing can be.
    pub fn make(&mut self, left: usize, sat: u64) -> bool {
        if self.over || self.tail.tx.slots() < self.room {
            return false;
        }
        let _own = Aside::enter();
        let wanted = match self.tail.convert {
            Some(_) => (left as f64 * self.ratio).ceil() as usize + 1,
            None => left,
        };
        let wanted = wanted.clamp(1, BLOCK);
        let mut buf = [[0.; 2]; BLOCK];
        if self.counting > 0 {
            let most = (self.counting as usize).min(wanted);
            let tail = &mut self.tail;
            let n = tail.click.count(tail.ears.made, self.counting, &mut buf[..most]);
            self.counting -= n as u64;
            tail.count(&mut self.graph, &mut buf[..n]);
            tail.send(&buf[..n]);
            return true;
        }
        self.news();
        self.parcels();
        let n = self.graph.joint.as_ref().map_or(BLOCK, |j| BLOCK - j.beat.at);
        let n = n.min(wanted);
        if !self.there(n) {
            return false;
        }
        self.strike(n, sat);
        let (stepped, valid) = self.turn(n, &mut buf);
        let Some(valid) = valid else {
            return true;
        };
        self.tail.hear(&mut self.graph, &mut buf[..valid]);
        self.tail.send(&buf[..valid]);
        if valid < stepped || stepped == 0 {
            self.end();
        }
        true
    }
    /// One step of so many frames at most. Returns how far it got, and how much
    /// of that belongs to the song.
    fn turn(&mut self, n: usize, buf: &mut [Frame; BLOCK]) -> (usize, Option<usize>) {
        let graph = &mut *self.graph;
        let at = graph.joint.as_ref().map_or(0, |j| j.beat.at);
        if let Some(j) = &mut graph.joint {
            j.beat.most = n;
        }
        let span = (at, n.min(BLOCK - at));
        if let Some(next) = &self.next {
            graph.veil_part(&next.turning, [1., 0.], span);
        } else if let Some(turning) = &self.turned {
            graph.veil_part(turning, [0., 1.], span);
        }
        let on = Reading::of(&mut self.shelf);
        let made = graph.turn(buf);
        drop(on);
        let now = match made {
            Ok(now) => now,
            Err(e) => {
                let _ = self.ends.words.push(Word::Fault(e));
                return (0, Some(0));
            }
        };
        let stepped = graph.stepped;
        let valid = graph.ahead.part(at, stepped, now);
        self.done += now;
        if at + stepped >= BLOCK {
            graph.due(std::mem::take(&mut self.done));
            self.turned = None;
            self.ends.bond.busy.store(graph.busy(), Relaxed);
        }
        let words = &mut self.ends.words;
        graph.pulses(&mut |p| drop(words.push(Word::Pulse(p))));
        graph.letters(&mut |seat, l| drop(words.push(Word::Letter(seat, l))));
        graph.sent(&mut |s| drop(words.push(Word::Sent(s))));
        (stepped, valid)
    }
    /// The song is over. What the filter still holds is heard, and then the
    /// queue ends.
    fn end(&mut self) {
        while self.tail.flush() {}
        if let Some(dead) = self.dead.take() {
            self.tail.tx = dead;
        }
        self.over = true;
        self.ends.bond.over.store(true, Relaxed);
    }
    /// Whether everything from the rest is there for so many frames.
    fn there(&self, frames: usize) -> bool {
        let Some(joint) = self.graph.joint.as_ref().filter(|_| self.fed) else {
            return true;
        };
        let need = self.graph.now as i64 + joint.reach().1 + frames as i64;
        joint.window.end().is_some_and(|e| e as i64 >= need)
    }
    /// Take what has come from the rest, and give back what nobody reads any
    /// more.
    fn parcels(&mut self) {
        let now = self.graph.now as i64;
        while let Ok(sheet) = self.ends.sheets.pop() {
            self.shelf.put(sheet);
        }
        self.shelf.clear(now as u64);
        let Some(joint) = &mut self.graph.joint else {
            return;
        };
        let back = now + joint.reach().0;
        while !self.ends.empty.is_full() {
            let Some(p) = joint.window.done(back) else {
                break;
            };
            let _ = self.ends.empty.push(p);
        }
        while !joint.window.full() {
            let Ok(p) = self.ends.full.pop() else { break };
            joint.window.push(p);
        }
    }
    /// What the window has told since.
    fn news(&mut self) {
        while let Ok(news) = self.ends.news.pop() {
            match news {
                News::Now(Update::Click(on)) => self.tail.click.on = on,
                News::Now(Update::Beat(beat)) => self.tail.heard.beat = beat,
                News::Now(Update::Dress(style)) => self.tail.click.dress(style),
                News::Now(Update::Taps(new)) => self.tail.ears.taps = new,
                News::Now(Update::Mix(new)) => self.tail.mix = new,
                News::Now(other) => self.heed(other),
                News::At(at, due) => self.due.push_back((at, due)),
            }
        }
        let now = self.graph.now;
        while self.due.front().is_some_and(|d| d.0 <= now) {
            match self.due.pop_front().map(|d| d.1) {
                Some(Due::Command(command)) => self.graph.command(command, &self.report),
                Some(Due::Turn(mut next)) => {
                    self.graph.finish(&mut next.graph);
                    self.next = Some(next);
                }
                Some(Due::Take(rest)) => self.take(rest),
                None => {}
            }
        }
    }
    /// What was told after another live part was made has to get there, too.
    fn heed(&mut self, news: Update) {
        let waiting = self.due.iter_mut().filter_map(|d| match &mut d.1 {
            Due::Turn(next) => Some(next),
            _ => None,
        });
        let mut to = self.next.iter_mut().chain(waiting).map(|n| &mut n.graph);
        let mut to = std::iter::once(&mut self.graph).chain(&mut to).peekable();
        let mut news = Some(news);
        while let Some(graph) = to.next() {
            let twin = match to.peek() {
                Some(_) => news.as_ref().and_then(Update::twin),
                None => news.take(),
            };
            if let Some(twin) = twin {
                graph.heed(twin, &self.report);
            }
        }
    }
    /// The next live part takes over from this one, and from what the rest has
    /// played so far of it.
    fn take(&mut self, mut rest: Box<Graph>) {
        let Some(next) = self.next.take() else { return };
        let Next {
            mut graph,
            media,
            mut hands,
            turning,
        } = *next;
        let old = &mut self.graph;
        if let Some((new, old)) = graph.joint.as_mut().zip(old.joint.as_mut()) {
            new.follow(old);
        }
        let done = graph.succeed(&mut rest, true).and_then(|_| graph.succeed(old, true));
        if let Err(e) = done {
            let _ = self.ends.words.push(Word::Fault(e));
        }
        graph.tell_to(&self.report);
        for (i, hand) in &mut hands {
            let mut all = self.hands.iter_mut();
            if let Some((_, old)) = all.find(|h| h.0 == *i) {
                hand.follow(old, true);
            }
        }
        self.hands = hands;
        self.turned = Some(turning).filter(|t| !t.is_empty());
        let old = std::mem::replace(&mut self.graph, graph);
        let media = std::mem::replace(&mut self.media, media);
        for spent in [Spent::Graph(old), Spent::Graph(rest), Spent::Media(media)] {
            let _ = self.ends.used.push(spent);
        }
    }
    /// Keys for the next `n` frames of the engine.
    fn strike(&mut self, n: usize, sat: u64) {
        let now = self.graph.now;
        while let Some((due, key)) = self.waiting.front().copied() {
            let at = (due.saturating_sub(sat) as f64 * self.ratio).round() as usize;
            if at >= n && due > sat {
                break;
            }
            self.waiting.pop_front();
            for (i, hand) in self.hands.iter_mut().filter(|h| h.1.track == key.track) {
                if let Some(s) = self.graph.sources.get_mut(*i) {
                    let at = now + at as u64 + s.foremost();
                    hand.play(at, s, key.message);
                }
            }
        }
    }
}
impl Graph {
    /// Blocks that are to be run ahead are missing.
    pub(super) fn ahead_empty(&self) -> bool {
        self.ahead.empty()
    }
}
/// The window's end: where keys go in.
pub(in crate::audio) struct Keys(pub Producer<Key>);
impl Keys {
    pub fn play(&mut self, track: u16, message: LiveMidi, at: Instant) {
        let _ = self.0.push(Key { track, message, at });
    }
}
impl crate::audio::Playback {
    /// A note or a movement by hand, for a track by its number in the project,
    /// at the moment at which it came. False if nothing is played live here.
    pub fn strike(&self, track: u16, message: LiveMidi, at: Instant) -> bool {
        let mut keys = self.keys.borrow_mut();
        let keys = keys.as_mut();
        keys.map(|k| k.play(track, message, at)).is_some()
    }
}
#[cfg(test)]
impl Front {
    /// How often a page of a file was not there.
    pub fn missed(&self) -> u64 {
        self.shelf.missed()
    }
    /// Whether the rest is there for so many frames of the device.
    pub fn ready(&self, frames: usize) -> bool {
        let Some(joint) = self.graph.joint.as_ref().filter(|_| self.fed && !self.over) else {
            return true;
        };
        let there = joint.window.end().unwrap_or(self.graph.now);
        let there = there as usize + self.ends.full.slots() * BLOCK;
        let wanted = (frames as f64 * self.ratio).ceil() as usize + BLOCK;
        there >= self.graph.now as usize + joint.reach().1 as usize + wanted
    }
    /// Whether the thread behind has nothing to do.
    pub fn settled(&self) -> bool {
        let held = self.graph.joint.as_ref().map_or(0, |j| j.window.len());
        let all = self.ends.full.buffer().capacity();
        self.over || !self.fed || self.ends.full.slots() + held >= all
    }
}
