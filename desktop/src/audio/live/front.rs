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
    inputs::{Feeds, Inputs, Order},
    log::Struck,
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
        plugins,
        rest::Turning,
        Frame, Graph, Update, BLOCK,
    },
    session::{LiveMidi, Session},
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed},
        Arc,
    },
    time::{Duration, Instant},
};

/// Something played by hand, for a track by its number in the project.
#[derive(Clone, Copy, Debug)]
pub(in crate::audio) struct Key {
    pub track: u16,
    pub message: LiveMidi,
    pub at: Instant,
}
/// What the thread behind tells the callback.
#[allow(clippy::large_enum_variant)] // A box would be given back in the callback.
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
    Struck(Struck),
    Fault(anyhow::Error),
}
/// What the callback is done with.
#[allow(dead_code)] // Only kept to be dropped elsewhere.
pub(in crate::audio) enum Spent {
    Front(Box<Front>),
    Graph(Box<Graph>),
    Media(Arc<Session>),
    Inputs(Box<Inputs>),
    Feeds(Box<Feeds>),
}
/// What both sides can look at.
#[derive(Default)]
pub(in crate::audio) struct Bond {
    /// The song is over.
    pub over: AtomicBool,
    /// Something is launched in the live part, or waits to be.
    pub busy: AtomicBool,
    /// How many parcels there are.
    pub parcels: AtomicUsize,
    /// Up to where the rest is wanted by now.
    pub at: AtomicI64,
}
/// The ends of all queues that the callback has.
pub(in crate::audio) struct Ends {
    pub full: Consumer<Parcel>,
    pub empty: Producer<Parcel>,
    pub news: Consumer<News>,
    pub sheets: Consumer<Sheet>,
    pub words: Producer<Word>,
    pub used: Producer<Spent>,
    pub door: Door,
    pub bond: Arc<Bond>,
}
/// Where everything comes in that somebody does.
pub(in crate::audio) struct Door {
    keys: Consumer<Key>,
    inputs: Consumer<Order>,
}
/// Callbacks whose lengths are remembered.
const CALLS: usize = 8;
/// Keys that wait for their moment.
const WAITING: usize = 1024;
/// A key that waits, and the frame of the device that it is for. That is so much
/// later than it was meant, since its track was not there.
#[derive(Clone, Copy)]
pub(super) struct Waits {
    due: u64,
    late: u64,
    /// Frames of the device from the key to where it is due. None for one that
    /// came too late for that.
    block: Option<u64>,
    key: Key,
}
/// Keys on their way to the callback.
const KEYS: usize = 1024;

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
    /// What comes in from the device.
    inputs: Option<Box<Inputs>>,
    /// Keys, and the frame of the device at which they are heard.
    waiting: VecDeque<Waits>,
    calls: [usize; CALLS],
    call: usize,
    /// Frames of the engine for one of the device.
    ratio: f64,
    /// Frames of the device for which a key waits for a track that is only now
    /// made ready to be played. They last half a second.
    patience: u64,
    /// When this callback has to be done.
    due_by: Instant,
    /// Entries in the queue that a step takes at most.
    room: usize,
    /// What is left of the count-in, and how much of it is heard.
    counting: u64,
    intro: u64,
    /// It has begun within the count-in, as its hardware has to.
    early: bool,
    /// Put in the place of the queue once the song is over.
    dead: Option<Producer<Frame>>,
    over: bool,
    /// Somebody else mixes along. Without, there is silence in its place.
    fed: bool,
    /// What plays until this one begins, and hands its sound on to it.
    before: Option<Box<Front>>,
    /// The blocks that are late in it are only run once it begins.
    cold: bool,
    joins: bool,
    /// So many frames of the song are still to be heard.
    left: Option<usize>,
    /// How loud this block and the last one are.
    loud: [f32; 2],
}
impl Front {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mut graph: Graph,
        media: Arc<Session>,
        tail: Tail,
        ends: Ends,
        report: Report,
        (rate, [counting, intro]): (u32, [u64; 2]),
        hands: Vec<(usize, Hand)>,
        turned: Option<Turning>,
        fed: bool,
    ) -> Self {
        let (ratio, room) = (tail.ears.own.f64() / f64::from(rate), tail.block());
        graph.costs = Some(tail.hand.costs.clone());
        graph.mixer.time();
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
            inputs: None,
            waiting: VecDeque::with_capacity(WAITING),
            calls: [0; CALLS],
            call: 0,
            ratio,
            patience: u64::from(rate) / 2,
            due_by: Instant::now(),
            room,
            counting,
            intro,
            early: false,
            dead: Some(RingBuffer::new(1).0),
            over: false,
            fed,
            before: None,
            cold: false,
            joins: false,
            left: None,
            loud: [0.; 2],
        }
    }
    /// Steps that are only there to get what is late in time, before anything
    /// is heard. Not for the callback. False as long as the rest is not there.
    pub fn warm(&mut self) -> bool {
        let _own = Aside::enter();
        let mut buf = [[0.; 2]; BLOCK];
        // Nobody hears it, so no hardware does.
        let crane = self.graph.crane.take();
        let now = crane.as_ref().map(|c| c.pause());
        while !self.over && self.graph.ahead_empty() {
            self.parcels();
            if !self.there(BLOCK) {
                break;
            }
            self.turn(BLOCK, &mut buf);
        }
        if let Some((crane, now)) = crane.as_ref().zip(now) {
            crane.resume(now);
        }
        (self.graph.crane, self.graph.unsent) = (crane, 0);
        self.parcels();
        !self.graph.ahead_empty() && self.there(BLOCK)
    }
    /// The device asks for so many frames, of which the first is its frame
    /// `sat`, at this moment.
    pub fn call(&mut self, frames: usize, sat: u64, at: Instant) {
        let _own = Aside::enter();
        super::urgent::hurry();
        let lasts = frames as f64 * self.ratio / self.tail.ears.own.f64();
        let lasts = Duration::from_secs_f64(lasts);
        self.due_by = Instant::now() + lasts;
        self.tail.hand.next(lasts);
        self.calls[self.call % CALLS] = frames;
        self.call += 1;
        // A device that asks for less at times still plays as late as ever.
        self.listen(frames);
        let block = self.calls.iter().copied().max().unwrap_or(frames) as f64;
        let rate = self.tail.ears.own.f64() / self.ratio;
        while !self.ends.door.keys.is_empty() && self.waiting.len() < WAITING {
            let Ok(key) = self.ends.door.keys.pop() else { break };
            let since = at.saturating_duration_since(key.at).as_secs_f64();
            let left = (block - since * rate).round();
            let wait = left.max(0.) as u64;
            // What a track gets stays in order.
            let before = self.waiting.iter().rfind(|w| w.key.track == key.track);
            let (last, late) = before.map_or((0, 0), |w| (w.due, w.late));
            let due = last.max(sat + wait + late);
            self.waiting.push_back(Waits {
                due,
                late,
                block: (left >= 0. && due == sat + wait).then_some(block as u64),
                key,
            });
        }
    }
    /// Hear what came in for the next frames.
    fn listen(&mut self, frames: usize) {
        while let Ok(order) = self.ends.door.inputs.pop() {
            let spent = match order {
                Order::Open(new) => self.inputs.replace(new).map(Spent::Inputs),
                Order::Close => self.inputs.take().map(Spent::Inputs),
                Order::Feeds(new) => Some(Spent::Feeds(match &mut self.inputs {
                    Some(inputs) => inputs.follow(new),
                    None => new,
                })),
            };
            if let Some(spent) = spent {
                let _ = self.ends.used.push(spent);
            }
        }
        if let Some(inputs) = &mut self.inputs {
            // The filter may take a frame or two more at times.
            let more = if self.tail.convert.is_some() { 2 } else { 0 };
            inputs.call((frames as f64 * self.ratio).ceil() as usize + more);
        }
    }
    /// Work out something for the next `left` frames of the device, of which
    /// the first is its frame `sat`. False if nothing can be.
    pub fn make(&mut self, left: usize, sat: u64) -> bool {
        if self.over || self.tail.tx.slots() < self.room {
            return false;
        }
        let _own = Aside::enter();
        let _due = plugins::live::Due::by(self.due_by);
        let wanted = match self.tail.convert {
            Some(_) => (left as f64 * self.ratio).ceil() as usize + 1,
            None => left,
        };
        let wanted = wanted.clamp(1, BLOCK);
        let mut buf = [[0.; 2]; BLOCK];
        let began = Instant::now();
        let done = match self.counting {
            0 => self.step(wanted, sat, &mut buf),
            _ => self.count(wanted, sat, &mut buf),
        };
        self.tail.hand.add(began);
        done
    }
    /// A part of the count-in.
    fn count(&mut self, wanted: usize, sat: u64, buf: &mut [Frame; BLOCK]) -> bool {
        let lead = self.graph.lead() as u64;
        let mut most = (self.counting as usize).min(wanted);
        if self.graph.crane.is_some() && !self.early {
            // What goes through hardware first leaves before the song begins.
            if self.counting > lead {
                most = most.min((self.counting - lead) as usize);
            } else if self.counting == lead && self.before.as_ref().is_none_or(|b| !b.sounds()) {
                (self.early, self.cold) = (true, false);
                self.begin();
            }
        }
        self.parcels();
        self.mark();
        if self.early {
            let room = self.graph.joint.as_ref().map_or(BLOCK, |j| BLOCK - j.beat.at);
            most = most.min(room);
            if !self.there(most) {
                return false;
            }
        }
        let tail = &mut self.tail;
        let n = tail.click.count(tail.ears.made, self.counting, &mut buf[..most]);
        // Nobody counts yet while there is only the hardware to wait for.
        let quiet = self.counting.saturating_sub(self.intro).min(n as u64);
        buf[..quiet as usize].fill([0.; 2]);
        if let Some(joint) = &mut self.graph.joint {
            joint.leaves = lead as i64 - self.counting as i64;
        }
        self.counting -= n as u64;
        if let Some(mut before) = self.before.take() {
            let mut own = [[0.; 2]; BLOCK];
            let held = (&mut self.waiting, &mut self.inputs);
            before.along(n, sat, held, &mut own);
            let all = (&mut *self.graph, &mut *before.graph);
            self.tail.lead_in(all.0, all.1, &own[..n], &mut buf[..n]);
            self.before = Some(before);
        } else {
            if self.early {
                self.strike(n, sat);
                let mut inputs = self.inputs.take();
                self.hear(&mut inputs, n);
                self.inputs = inputs;
                self.aim(n, sat);
                self.turn(n, &mut [[0.; 2]; BLOCK]);
            }
            self.tail.count(&mut self.graph, &mut buf[..n]);
        }
        self.tail.send(&buf[..n]);
        true
    }
    /// The next step is for `n` frames from frame `sat` of the device on.
    fn aim(&mut self, n: usize, sat: u64) {
        if let Some(crane) = &mut self.graph.crane {
            crane.next(sat, self.ratio, n);
        }
    }
    /// Tell the thread behind how far the rest is wanted.
    fn mark(&self) {
        let Some(joint) = &self.graph.joint else {
            return;
        };
        self.ends.bond.at.store(self.place() + joint.spans().1, Relaxed);
    }
    /// Where the next frame for the device is in this performance. In a count-in
    /// that is ahead of its first one.
    fn place(&self) -> i64 {
        match self.counting {
            0 => self.graph.now as i64,
            left => self.graph.lead() as i64 - left as i64,
        }
    }
    /// The same once the song has begun.
    fn step(&mut self, wanted: usize, sat: u64, buf: &mut [Frame; BLOCK]) -> bool {
        self.begin();
        self.news();
        self.parcels();
        self.mark();
        let n = self.graph.joint.as_ref().map_or(BLOCK, |j| BLOCK - j.beat.at);
        let n = n.min(wanted).min(self.until_end());
        if !self.there(n) {
            return false;
        }
        self.strike(n, sat);
        let mut inputs = self.inputs.take();
        self.hear(&mut inputs, n);
        self.inputs = inputs;
        self.aim(n, sat);
        let now = self.graph.now as i64;
        if let Some(joint) = &mut self.graph.joint {
            joint.leaves = now;
        }
        let (stepped, valid) = self.turn(n, buf);
        let Some(valid) = valid else {
            return true;
        };
        self.tail.hear(&mut self.graph, &mut buf[..valid]);
        self.tail.send(&buf[..valid]);
        if let Some(left) = self.left.as_mut().filter(|l| **l > 0) {
            *left = left.saturating_sub(valid);
            if *left == 0 {
                // The song is over, and whoever plays goes on.
                self.graph.settle();
                self.ends.bond.over.store(true, Relaxed);
            }
        }
        if valid < stepped || stepped == 0 {
            self.end();
        }
        true
    }
    /// How far the next step may go, which ends where the song does.
    fn until_end(&mut self) -> usize {
        let begins = self.graph.joint.as_ref().is_some_and(|j| j.beat.begins());
        if self.left.is_none() && begins {
            self.left = self.graph.ending().map(|n| n.max(1));
        }
        self.left.filter(|l| *l > 0).unwrap_or(BLOCK)
    }
    /// The song was played to its end.
    pub fn ended(&self) -> bool {
        self.over || self.left == Some(0)
    }
    /// The song stops here, and what is played goes on.
    fn rest(&mut self) {
        if self.left != Some(0) {
            self.left = Some(0);
            self.graph.settle();
        }
    }
    /// Play on before another one that is not there yet, whose keys these are.
    fn along(
        &mut self,
        n: usize,
        sat: u64,
        (keys, inputs): (&mut VecDeque<Waits>, &mut Option<Box<Inputs>>),
        out: &mut [Frame; BLOCK],
    ) {
        let (mut done, mut buf) = (0, [[0.; 2]; BLOCK]);
        let now = self.graph.now as i64;
        if let Some(joint) = &mut self.graph.joint {
            joint.leaves = now;
        }
        while done < n && !self.over {
            let room = self.graph.joint.as_ref().map_or(BLOCK, |j| BLOCK - j.beat.at);
            let step = (n - done).min(room);
            let sat = sat + (done as f64 / self.ratio) as u64;
            std::mem::swap(&mut self.waiting, keys);
            self.strike(step, sat);
            std::mem::swap(&mut self.waiting, keys);
            self.hear(inputs, step);
            self.aim(step, sat);
            let (stepped, valid) = self.turn(step, &mut buf);
            let valid = valid.unwrap_or(0);
            out[done..done + valid].copy_from_slice(&buf[..valid]);
            if stepped == 0 {
                break;
            }
            done += stepped;
        }
    }
    /// The first frame of the song is next: go on with what played until now.
    fn begin(&mut self) {
        let Some(mut before) = self.before.take() else {
            return self.heat();
        };
        for (i, hand) in &mut self.hands {
            let mut all = before.hands.iter_mut();
            if let Some((_, old)) = all.find(|h| h.0 == *i) {
                hand.follow(old, true);
                hand.anew();
            }
        }
        // What is on its way through hardware goes on.
        if let Some((new, old)) = self.graph.crane.as_mut().zip(before.graph.crane.as_mut()) {
            new.take_over(old);
        }
        if before.sounds() {
            self.graph.carry(&mut before.graph);
            self.cold = false;
        } else {
            self.graph.take_wheels(&mut before.graph);
            self.heat();
        }
        let at = (before.graph.now, self.graph.now);
        let joints = self.graph.joint.as_mut().zip(before.graph.joint.as_mut());
        if let Some((new, old)) = joints.filter(|_| before.fed) {
            new.haunt(old, at);
        }
        let _ = self.ends.used.push(Spent::Front(before));
    }
    fn heat(&mut self) {
        if std::mem::take(&mut self.cold) {
            self.warm();
        }
    }
    /// Whether anything of it can be heard, or is held by a hand.
    fn sounds(&self) -> bool {
        self.loud.iter().any(|x| *x > super::carry::FAINT)
            || self.hands.iter().any(|h| !h.1.idle())
            || self.graph.held_by_hand()
    }
    /// This one takes the place of another one on the same device, whose queue
    /// is at `rx`, from the next frame on.
    pub fn follow(&mut self, mut old: Box<Front>, rx: &mut Consumer<Frame>) {
        // Keys come in where they always did.
        std::mem::swap(&mut self.ends.door, &mut old.ends.door);
        std::mem::swap(&mut self.inputs, &mut old.inputs);
        std::mem::swap(&mut self.waiting, &mut old.waiting);
        (self.calls, self.call) = (old.calls, old.call);
        // So does what the filter still holds.
        if self.ratio == old.ratio {
            std::mem::swap(&mut self.tail.convert, &mut old.tail.convert);
        }
        while let Ok(frame) = rx.pop() {
            let _ = self.tail.tx.push(frame);
        }
        old.parcels();
        if let Some(older) = old.before.take() {
            // That one had not even begun.
            let _ = self.ends.used.push(Spent::Front(old));
            old = older;
        }
        self.before = Some(old);
    }
    /// It is made while another one plays with the same plug-ins.
    pub fn wait(&mut self) {
        (self.cold, self.joins) = (true, true);
    }
    /// It has hardware, which is not there before the device plays. What is late
    /// is run then.
    pub fn wired(&mut self, stands: bool) -> bool {
        let rest = self.graph.joint.as_ref().is_some_and(|j| j.wired());
        let any = !stands && (rest || self.graph.crane.is_some());
        self.cold |= any;
        any
    }
    /// It takes the place of the one before it, instead of fading in over it.
    pub fn joins(&self) -> bool {
        self.joins
    }
    /// One step of so many frames at most. Returns how far it got, and how much
    /// of that belongs to the song.
    fn turn(&mut self, n: usize, buf: &mut [Frame; BLOCK]) -> (usize, Option<usize>) {
        let graph = &mut *self.graph;
        let at = graph.joint.as_ref().map_or(0, |j| j.beat.at);
        let n = graph.ahead.room(n);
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
        if let Some(costs) = &graph.costs {
            let here = graph.sources.iter().enumerate().filter(|s| !s.1.away);
            here.for_each(|(i, _)| costs.count(i, graph.mixer.spent(i)));
        }
        let stepped = graph.stepped;
        let valid = graph.due(now);
        if at == 0 {
            self.loud = [0., self.loud[0]];
        }
        let all = buf[..stepped].as_flattened().iter();
        self.loud[0] = all.fold(self.loud[0], |m, x| m.max(x.abs()));
        if at + stepped >= BLOCK {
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
        if joint.window.silent(self.graph.now) {
            return true;
        }
        let need = self.graph.now as i64 + joint.spans().1 + frames as i64;
        joint.window.end().is_some_and(|e| e as i64 >= need)
    }
    /// Take what has come from the rest, and give back what nobody reads any
    /// more.
    fn parcels(&mut self) {
        let now = (self.graph.now as i64).min(self.place());
        while let Ok(sheet) = self.ends.sheets.pop() {
            self.shelf.put(sheet);
        }
        self.shelf.clear(now.max(0) as u64);
        let Some(joint) = &mut self.graph.joint else {
            return;
        };
        let back = now + joint.spans().0;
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
                News::Now(Update::Rest) => self.rest(),
                News::Now(other) => self.heed(other),
                News::At(at, mut due) => {
                    if let Due::Turn(next) = &mut due {
                        let joints = self.graph.joint.as_mut().zip(next.graph.joint.as_mut());
                        joints.into_iter().for_each(|(own, next)| own.widen(next));
                    }
                    self.due.push_back((at, due));
                }
            }
        }
        let now = self.graph.now;
        // Another part begins with a block, and the one before it ends with one.
        if self.graph.joint.as_ref().is_some_and(|j| !j.beat.begins()) {
            return;
        }
        while self.due.front().is_some_and(|d| d.0 <= now) {
            match self.due.pop_front().map(|d| d.1) {
                Some(Due::Command(command)) => self.graph.command(command, &self.report),
                Some(Due::Turn(mut next)) => {
                    self.graph.finish(&mut next.graph);
                    self.next = Some(next);
                    break;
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
    /// What came in for the next `n` frames of the engine.
    fn hear(&mut self, inputs: &mut Option<Box<Inputs>>, n: usize) {
        if let Some(inputs) = inputs {
            inputs.feed(n, &self.hands, &mut self.graph.sources);
        }
    }
    /// Keys for the next `n` frames of the engine.
    fn strike(&mut self, n: usize, sat: u64) {
        let now = self.graph.now;
        let mut next = 0;
        while let Some(Waits {
            due,
            late,
            block,
            key,
        }) = self.waiting.get(next).copied()
        {
            let at = (due.saturating_sub(sat) as f64 * self.ratio).round() as usize;
            if at >= n && due > sat {
                next += 1;
                continue;
            }
            if self.hands.iter().all(|h| h.1.track != key.track) && due + self.patience > sat {
                // The part with this track is still on its way.
                next += 1;
                continue;
            }
            self.waiting.remove(next);
            if due < sat {
                // A track that was waited for plays it late, and what has come
                // for it since then goes on waiting, or a short note would end
                // where it begins.
                let more = self.waiting.iter_mut().filter(|w| w.key.track == key.track);
                more.for_each(|w| {
                    (w.due, w.late) = (w.due + sat - due, w.late + sat - due);
                });
            }
            if let Some(block) = block.filter(|_| late == 0 && due >= sat) {
                let heard = self.place() + at as i64 - self.graph.lead() as i64;
                let frame = heard - (block as f64 * self.ratio).round() as i64;
                let _ = self.ends.words.push(Word::Struck(Struck {
                    track: key.track,
                    at: key.at,
                    frame,
                }));
            }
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
pub(in crate::audio) struct Keys {
    keys: Producer<Key>,
    pub inputs: Producer<Order>,
}
impl Keys {
    /// Both ends.
    pub fn new() -> (Self, Door) {
        let (keys, struck) = RingBuffer::new(KEYS);
        let (inputs, orders) = RingBuffer::new(16);
        let door = Door {
            keys: struck,
            inputs: orders,
        };
        (Self { keys, inputs }, door)
    }
    pub fn play(&mut self, track: u16, message: LiveMidi, at: Instant) {
        let _ = self.keys.push(Key { track, message, at });
    }
}
impl crate::audio::Playback {
    /// A note or a movement by hand, for a track by its number in the project,
    /// at the moment at which it came. False if nothing is played live here.
    #[cfg(test)]
    pub fn strike(&self, track: u16, message: LiveMidi, at: Instant) -> bool {
        self.keys.strike(track, message, at)
    }
    /// Where keys go in, for `board::Board`.
    pub fn keys(&self) -> super::board::Line {
        self.keys.clone()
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
        self.ends.full.is_abandoned() || there >= self.graph.now as usize + joint.spans().1 as usize + wanted
    }
    /// What was told of other tracks has come, and these are played.
    pub fn plays(&self, tracks: &[u16]) -> bool {
        let quiet = self.next.is_none() && self.due.is_empty() && self.ends.news.is_empty();
        quiet && self.hands.iter().map(|h| h.1.track).eq(tracks.iter().copied())
    }
    /// These are played, or the next callback finds something to do about it.
    pub fn told(&self, tracks: &[u16]) -> bool {
        let comes = self.next.is_some() || !self.due.is_empty() || !self.ends.news.is_empty();
        comes || tracks.iter().all(|t| self.hands.iter().any(|h| h.1.track == *t))
    }
    /// A live part with so many tracks is there, or begins in time.
    pub fn joined(&self, tracks: usize) -> bool {
        let turns = |d: &(u64, Due)| matches!(d.1, Due::Take(_));
        // Its two messages, of which the first may have been read.
        let comes = self.ends.news.slots() + usize::from(self.next.is_some()) > 1;
        let comes = comes || self.due.iter().any(turns);
        comes || self.hands.len() >= tracks
    }
    /// Something was passed on to it that it has not read.
    pub fn unread(&self) -> bool {
        self.ends.news.slots() > 0
    }
    /// Whether the thread behind has nothing to do.
    pub fn settled(&self) -> bool {
        let held = self.graph.joint.as_ref().map_or(0, |j| j.window.len());
        let all = self.ends.bond.parcels.load(Relaxed);
        self.over || self.ends.full.is_abandoned() || !self.fed || self.ends.full.slots() + held >= all
    }
}
