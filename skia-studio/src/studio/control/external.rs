// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing instruments outside of the computer. One thread sends the notes of
//! all tracks. The mixing thread hands them over with the frame they belong
//! to; this one keeps an estimate of the audio clock, as the MIDI clock does,
//! and lets each go when the device has played that far. A port whose
//! instrument is late gets its notes so much earlier. Messages of devices in
//! the chains take the same way, and what is due for one frame goes out in one
//! order, which `midiout::letters::rank` states.
use super::{
    ports::Out,
    posts::{self, Post},
    *,
};
use crate::{
    audio::{
        midiout::{
            letters::{rank_of, Letter, Seat},
            Pulse, What,
        },
        performance::Clock,
    },
    session::{
        control::Output,
        expression::Lane,
        mpe::{Channels, Spreader, Zone},
        LiveMidi,
    },
};
use std::{
    collections::VecDeque,
    sync::mpsc,
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How a track's notes leave.
#[derive(Clone)]
pub struct Route {
    pub track: usize,
    /// Which of its instruments, as in `Pulse::device`.
    pub device: u32,
    /// The way to the chain with that instrument.
    pub way: session::rig::Way,
    /// What the thread compares, to leave alone what has not changed.
    pub output: Output,
    /// Changes when the port was opened again.
    pub serial: u64,
    pub out: Out,
    /// Milliseconds, as in `ports::Setup::latency`.
    pub latency: f32,
}
impl Route {
    /// Which instrument it is, as the pulses for it have that.
    fn seat(&self) -> (usize, session::rig::Way, u32) {
        (self.track, self.way, self.device)
    }
}
enum Order {
    Play(Clock),
    /// The song goes on with this clock in place of the one before it.
    GoOn(Clock, Turn),
    /// Tell when all orders before this one are carried out.
    Settle(mpsc::Sender<()>),
    /// Tell when all is sent that is due so many frames after the last block.
    #[cfg(test)]
    Reach(f64, mpsc::Sender<()>),
    Stop,
    Routes(Vec<Route>, Vec<posts::Route>),
    /// A key played by hand, on the track it is heard with.
    Thru(usize, LiveMidi),
    Panic,
}

/// How a playback that takes over is placed against the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Its performance frames less those of the one before it.
    pub shift: i64,
    /// Its first frame.
    pub start: i64,
    /// The song goes on where it was, so receivers have to hear nothing of it.
    pub same: bool,
}

/// One track's notes on their way.
pub(super) struct Line {
    route: Route,
    spread: Spreader,
    waiting: VecDeque<Pulse>,
    /// Keys that are down and may not be in the notes that go on.
    doubt: Vec<u8>,
    /// The frame at which that was asked.
    since: i64,
    down: Vec<u8>,
}
impl Line {
    pub(super) fn new(route: Route) -> Self {
        let o = &route.output;
        let channels = match o.members {
            0 => Channels::One {
                channel: o.channel,
                bend: o.bend,
            },
            members => Channels::Spread {
                // The master is the first channel of the lower zone or the
                // last of the upper one.
                upper: o.channel >= 8,
                zone: Zone {
                    members,
                    bend: o.bend,
                    ..Zone::default()
                },
            },
        };
        let mut line = Self {
            spread: Spreader::new(channels),
            route,
            waiting: VecDeque::new(),
            doubt: vec![],
            since: 0,
            down: vec![],
        };
        line.hello();
        line
    }
    /// The channel for whatever is not a note.
    fn channel(&self) -> u8 {
        match self.spread.channels {
            Channels::One { channel, .. } => channel & 15,
            Channels::Spread { upper: false, .. } => 0,
            Channels::Spread { .. } => 15,
        }
    }
    fn hello(&mut self) {
        let mut bytes = vec![];
        self.spread.setup(&mut bytes);
        let ch = self.channel();
        let o = &self.route.output;
        if let Some(bank) = o.bank {
            let (high, low) = ((bank >> 7) as u8, (bank & 127) as u8);
            bytes.extend([0xb0 | ch, 0, high, 0xb0 | ch, 32, low]);
        }
        if let Some(program) = o.program {
            bytes.extend([0xc0 | ch, program]);
        }
        self.route.out.now(bytes);
    }
    fn quiet(&mut self) {
        let mut bytes = vec![];
        self.spread.quiet(&mut bytes);
        self.route.out.now(bytes);
        self.waiting.clear();
        self.doubt.clear();
        self.down.clear();
    }
    /// Frames between a pulse and the moment it has to be sent.
    fn lead(&self) -> f64 {
        self.route.latency as f64 * RATE as f64 / 1000.
    }
    /// Keys that nothing has claimed since the notes changed.
    fn settle(&mut self, out: &mut Vec<u8>) {
        for key in std::mem::take(&mut self.doubt) {
            self.spread.off(key, out);
            self.down.retain(|k| *k != key);
        }
    }
    fn act(&mut self, out: &mut Vec<u8>, p: Pulse) {
        if !self.doubt.is_empty() && p.frame > self.since {
            self.settle(out);
        }
        match p.what {
            What::Reset { keep: true } => {
                self.doubt = self.down.clone();
                self.since = p.frame;
            }
            What::Reset { keep: false } => {
                self.spread.quiet(out);
                self.down.clear();
                self.doubt.clear();
            }
            What::On {
                key,
                velocity,
                carried,
            } => {
                let held = self.doubt.iter().position(|k| *k == key);
                if let Some(i) = held {
                    self.doubt.remove(i);
                    if carried {
                        return;
                    }
                }
                // What it starts with has to be there before the attack.
                self.down.retain(|k| *k != key);
                self.down.push(key);
                let start: Vec<(Lane, i16)> = self
                    .waiting
                    .iter()
                    .take_while(|n| n.frame == p.frame)
                    .filter_map(|n| match n.what {
                        What::Touch {
                            key: k,
                            lane,
                            value,
                        } if k == key => Some((lane, value)),
                        _ => None,
                    })
                    .collect();
                self.spread.on(key, velocity, &start, out);
            }
            What::Off { key } => {
                self.down.retain(|k| *k != key);
                self.spread.off(key, out);
            }
            What::Touch { key, lane, value } => self.spread.express(key, lane, value, out),
            What::Control { cc, value } => out.extend([0xb0 | self.channel(), cc, value]),
        }
    }
    /// Controllers of a block are written ahead of its notes.
    pub(super) fn push(&mut self, p: Pulse) {
        let at = self.waiting.partition_point(|x| x.frame <= p.frame);
        self.waiting.insert(at, p);
    }
    /// The frame at which the next pulse is due, and its rank.
    fn next(&self) -> Option<(f64, u8)> {
        let p = self.waiting.front()?;
        Some((p.frame as f64 - self.lead(), rank_of(&p.what)))
    }
    /// Everything up to a frame is sent.
    fn close(&mut self, until: f64) {
        let mut out = vec![];
        if !self.doubt.is_empty() && self.since as f64 + 1. < until {
            self.settle(&mut out);
        }
        self.route.out.now(out);
    }
    fn thru(&mut self, m: LiveMidi) {
        let mut out = vec![];
        match m {
            LiveMidi::On {
                key, velocity: 1.., ..
            } => {
                let LiveMidi::On { velocity, .. } = m else {
                    return;
                };
                self.spread.on(key, velocity, &[], &mut out);
            }
            LiveMidi::On { key, .. } | LiveMidi::Off { key, .. } => self.spread.off(key, &mut out),
            LiveMidi::Lift { .. } => {}
            LiveMidi::Express {
                key, lane, value, ..
            } => self.spread.express(key, lane, value, &mut out),
            // Wheels and pedals are for the whole part.
            LiveMidi::Bend { value, .. } => {
                let raw = (value as i32 + 8192).clamp(0, 16383);
                out.extend([0xe0 | self.channel(), (raw & 127) as u8, (raw >> 7) as u8]);
            }
            LiveMidi::Pressure {
                key: None, value, ..
            } => out.extend([0xd0 | self.channel(), value]),
            LiveMidi::Pressure {
                key: Some(key),
                value,
                ..
            } => out.extend([0xa0 | self.channel(), key, value]),
            LiveMidi::Control { control, value, .. } => {
                out.extend([0xb0 | self.channel(), control, value])
            }
        }
        self.route.out.now(out);
    }
}

#[derive(Default)]
pub struct External {
    orders: Option<mpsc::Sender<Order>>,
    worker: Option<JoinHandle<()>>,
}
impl External {
    fn send(&mut self, order: Order) {
        if self.orders.is_none() {
            let (tx, rx) = mpsc::channel();
            let thread = std::thread::Builder::new().name("midi-instruments".into());
            if let Ok(worker) = thread.spawn(move || run(&rx)) {
                (self.orders, self.worker) = (Some(tx), Some(worker));
            }
        }
        if let Some(tx) = &self.orders {
            let _ = tx.send(order);
        }
    }
    pub fn running(&self) -> bool {
        self.orders.is_some()
    }
    pub fn play(&mut self, clock: Clock) {
        if self.running() {
            self.send(Order::Play(clock));
        }
    }
    pub fn go_on(&mut self, clock: Clock, turn: Turn) {
        if self.running() {
            self.send(Order::GoOn(clock, turn));
        }
    }
    /// Wait until everything that was ordered so far has been done, so that
    /// another thread can go on at the same ports.
    pub fn settle(&mut self) {
        if self.running() {
            let (tx, rx) = mpsc::channel();
            self.send(Order::Settle(tx));
            let _ = rx.recv_timeout(Duration::from_millis(500));
        }
    }
    /// Wait until the thread has gone round after this moment, so that it has
    /// sent all that was due by now.
    #[cfg(test)]
    pub fn caught_up(&mut self) {
        // The first answer can come before it has looked, the second one not.
        for _ in 0..2 {
            if self.running() {
                let (tx, rx) = mpsc::channel();
                self.send(Order::Settle(tx));
                rx.recv_timeout(Duration::from_secs(20)).expect("it hangs");
            }
        }
    }
    /// Wait until the thread has sent all that belongs to the last block, which
    /// has so many frames. It goes by the clock on the wall.
    #[cfg(test)]
    pub fn played(&mut self, block: usize) {
        if self.running() {
            let (tx, rx) = mpsc::channel();
            self.send(Order::Reach(block as f64, tx));
            rx.recv_timeout(Duration::from_secs(20)).expect("it hangs");
        }
    }
    pub fn stop(&mut self) {
        if self.running() {
            self.send(Order::Stop);
        }
    }
    pub fn routes(&mut self, all: Vec<Route>, posts: Vec<posts::Route>) {
        if self.running() || !all.is_empty() || !posts.is_empty() {
            self.send(Order::Routes(all, posts));
        }
    }
    pub fn thru(&mut self, track: usize, m: LiveMidi) {
        if self.running() {
            self.send(Order::Thru(track, m));
        }
    }
    pub fn panic(&mut self) {
        if self.running() {
            self.send(Order::Panic);
        }
    }
}
impl Drop for External {
    fn drop(&mut self) {
        // The thread lets go of all keys before it ends.
        self.orders = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// Send everything that is due by a frame, for all ports in one order: by the
/// frame, then by its rank, then devices in the chains before instruments, and
/// each of those as they are in the project.
pub(super) fn sweep(lines: &mut [Line], posts: &mut [Post], here: f64) {
    let mut batch: Option<(String, Out, Vec<u8>)> = None;
    loop {
        let own = posts.iter().map(Post::next).enumerate();
        let notes = lines.iter().map(Line::next).enumerate();
        let own = own.filter_map(|(i, x)| Some((x?, (0, i))));
        let all = own.chain(notes.filter_map(|(i, x)| Some((x?, (1, i)))));
        let first =
            all.min_by(|((a, r), i), ((b, s), j)| a.total_cmp(b).then(r.cmp(s)).then(i.cmp(j)));
        let Some((_, (kind, i))) = first.filter(|((due, _), _)| *due <= here) else {
            break;
        };
        let (port, out) = match kind {
            0 => (&posts[i].route.port, &posts[i].route.out),
            _ => (&lines[i].route.output.port, &lines[i].route.out),
        };
        if batch.as_ref().is_none_or(|b| b.0 != *port) {
            let next = (port.clone(), out.clone(), vec![]);
            if let Some((_, out, bytes)) = batch.replace(next) {
                out.now(bytes);
            }
        }
        let Some((.., bytes)) = &mut batch else { break };
        match kind {
            0 => posts[i].act(bytes),
            _ => {
                if let Some(p) = lines[i].waiting.pop_front() {
                    lines[i].act(bytes, p);
                }
            }
        }
    }
    if let Some((_, out, bytes)) = batch {
        out.now(bytes);
    }
    for l in lines {
        l.close(here + l.lead());
    }
}

fn run(orders: &mpsc::Receiver<Order>) {
    /// How often to look for new notes while playing.
    const POLL: Duration = Duration::from_millis(1);
    let mut lines: Vec<Line> = vec![];
    let mut posts: Vec<Post> = vec![];
    let mut now: Option<(Clock, Option<sync::Glide>)> = None;
    // Letters of devices that are not known here yet. The order that names them
    // may be waiting behind them.
    let mut early: Vec<(Seat, Letter)> = vec![];
    #[cfg(test)]
    let mut reach: Option<(f64, mpsc::Sender<()>)> = None;
    loop {
        early.clear();
        let order = match &mut now {
            None => match orders.recv() {
                Ok(order) => Some(order),
                Err(_) => break,
            },
            Some((clock, glide)) => {
                for p in clock.board.pulses() {
                    if let Some(l) = lines
                        .iter_mut()
                        .find(|l| l.route.seat() == (p.track, p.way, p.device))
                    {
                        l.push(p);
                    }
                }
                for (seat, letter) in clock.board.letters() {
                    match posts.iter_mut().find(|p| p.route.seat == seat) {
                        Some(p) => p.push(letter),
                        None => early.push((seat, letter)),
                    }
                }
                let mut wait = POLL;
                if let Some((frame, at)) = clock.read() {
                    let glide = glide.get_or_insert_with(|| sync::Glide::new(frame, at));
                    glide.update(frame, at);
                    let moment = Instant::now();
                    if glide.alive(moment) {
                        let here = glide.frame_at(moment);
                        sweep(&mut lines, &mut posts, here);
                        let next = lines.iter().filter_map(Line::next);
                        let next = next.chain(posts.iter().filter_map(Post::next));
                        let next = next.map(|n| n.0).fold(f64::INFINITY, f64::min);
                        if next.is_finite() {
                            let due = glide.when(next);
                            wait = wait.min(due.saturating_duration_since(moment));
                        }
                    }
                    // Nothing more comes from a device that has stopped.
                    #[cfg(test)]
                    if let Some((_, done)) = reach.take_if(|(frame, _)| {
                        glide.frame_at(moment) >= *frame || !glide.alive(moment)
                    }) {
                        let _ = done.send(());
                    }
                }
                match orders.recv_timeout(wait) {
                    Ok(order) => Some(order),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(_) => break,
                }
            }
        };
        match order {
            None => {}
            Some(Order::Play(clock)) => {
                lines.iter_mut().for_each(Line::quiet);
                posts.iter_mut().for_each(Post::play);
                now = Some((clock, None));
            }
            Some(Order::GoOn(clock, turn)) => {
                lines.iter_mut().for_each(Line::quiet);
                for p in &mut posts {
                    match turn.same && now.is_some() {
                        true => p.go_on(turn.shift, turn.start),
                        false => p.play(),
                    }
                }
                now = Some((clock, None));
            }
            Some(Order::Settle(done)) => {
                let _ = done.send(());
            }
            #[cfg(test)]
            Some(Order::Reach(more, done)) => {
                match now.as_ref().and_then(|(clock, _)| clock.read()) {
                    Some((frame, _)) => reach = Some((frame + more, done)),
                    // Nothing is under way.
                    None => drop(done.send(())),
                }
            }
            Some(Order::Stop) => {
                now = None;
                lines.iter_mut().for_each(Line::quiet);
                posts.iter_mut().for_each(Post::stop);
            }
            Some(Order::Routes(all, devices)) => {
                let mut old = std::mem::take(&mut posts);
                for route in devices {
                    let same = |p: &Post| {
                        let r = &p.route;
                        (r.seat, &r.port, r.serial) == (route.seat, &route.port, route.serial)
                    };
                    match old.iter().position(same) {
                        Some(i) => {
                            let mut post = old.remove(i);
                            post.turn(route, now.is_some());
                            posts.push(post);
                        }
                        None => posts.push(Post::new(route)),
                    }
                }
                old.iter_mut().for_each(Post::stop);
                for (seat, letter) in early.drain(..) {
                    if let Some(p) = posts.iter_mut().find(|p| p.route.seat == seat) {
                        p.push(letter);
                    }
                }
                let same = |a: &Route, b: &Route| {
                    let plain = |o: &Output| Output {
                        controls: vec![],
                        audio: None,
                        remotes: Default::default(),
                        ..o.clone()
                    };
                    (a.seat(), a.serial) == (b.seat(), b.serial)
                        && plain(&a.output) == plain(&b.output)
                };
                let mut old = std::mem::take(&mut lines);
                for route in all {
                    match old.iter().position(|l| same(&l.route, &route)) {
                        Some(i) => {
                            let mut line = old.swap_remove(i);
                            line.route = route;
                            lines.push(line);
                        }
                        None => lines.push(Line::new(route)),
                    }
                }
                old.iter_mut().for_each(Line::quiet);
            }
            Some(Order::Thru(track, m)) => {
                for l in lines.iter_mut().filter(|l| l.route.track == track) {
                    l.thru(m);
                }
            }
            Some(Order::Panic) => {
                for l in &mut lines {
                    l.quiet();
                    let mut bytes = vec![];
                    l.spread.panic(&mut bytes);
                    l.route.out.now(bytes);
                }
            }
        }
    }
    lines.iter_mut().for_each(Line::quiet);
    posts.iter_mut().for_each(Post::stop);
}
