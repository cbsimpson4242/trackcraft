// SPDX-License-Identifier: GPL-3.0-or-later
//! Sending clock, transport and time code to several ports, each with choices
//! and an offset of its own.
//!
//! `Sender` decides what is due and when. It knows nothing about threads or
//! about what time it is, so tests can run it on made-up time. The thread
//! below only wakes it up. A wake-up that comes late delays what is due by so
//! much and nothing that follows, because every moment comes from the audio
//! clock and none from the moment before it.
use super::{
    code::{Reel, Stamp, Tape},
    rail::Rail,
    *,
};
use serde::{Deserialize, Serialize};

/// Most milliseconds that a port can be ahead or behind.
pub(crate) const FAR: f32 = 250.;

/// What goes to a port, or is taken from it, and how much later.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Way {
    pub clock: bool,
    /// Start, stop, continue and song position.
    pub transport: bool,
    pub code: bool,
    /// Milliseconds after the sound of the same beat is at the speakers. Below
    /// zero is before it.
    pub offset: f32,
    /// The clock goes on while the transport is stopped.
    pub keep: bool,
}
impl Default for Way {
    fn default() -> Self {
        Self {
            clock: true,
            transport: true,
            code: false,
            offset: 0.,
            keep: false,
        }
    }
}
impl Way {
    pub fn later(&self, at: Instant) -> Instant {
        let by = Duration::from_secs_f64(self.offset.abs() as f64 / 1e3);
        match self.offset < 0. {
            true => at.checked_sub(by).unwrap_or(at),
            false => at + by,
        }
    }
}

pub(super) enum Order {
    Play(Clock),
    /// The song goes on with this clock, once that is heard.
    GoOn(Clock),
    Stop,
    /// The playhead was moved while nothing plays: beats and frames.
    Locate(f64, f64),
    /// The tempo at the playhead, for clocks that never stop.
    Tempo(f64),
    /// Other choices for the same ports.
    Ways(Vec<Way>, Tape),
    /// Tell when all orders before this one are carried out.
    Settle(mpsc::Sender<()>),
    /// Tell when all is sent that is due so many frames after the last block.
    #[cfg(test)]
    Reach(f64, mpsc::Sender<()>),
}

/// Where in the song a frame of a performance is.
fn place(c: &Clock, count: f64) -> f64 {
    let whole = count.max(0.) as u64;
    c.timeline(whole) as f64 + count.max(0.).fract()
}
/// Whether a playback that takes over goes on where the one before it is, as
/// near as a clock can tell. `was` and `at` are performance frames of both by
/// then.
pub(super) fn stays(old: &Clock, was: f64, new: &Clock, at: f64) -> bool {
    let beat = |c: &Clock, count| beats(&c.sections, place(c, count));
    (beat(new, at) - beat(old, was)).abs() < 0.9 / PPQN
}

/// Everything one port has still to be sent for a playback.
struct Part {
    score: Score,
    reel: Option<Reel>,
}
impl Part {
    fn new(clock: &Clock, from: f64, code: Option<Tape>) -> Self {
        Self {
            score: Score::new(clock.sections.clone(), clock.lap, from),
            reel: code.map(|tape| Reel::new(tape, clock.lap, from)),
        }
    }
    /// The same for a playback that takes over at a moment. `was` and `new`
    /// are the performance frames of both by then.
    fn follow(&self, old: &Clock, was: f64, new: &Clock, at: f64) -> Self {
        let near = stays(old, was, new, at);
        let (was, to) = (place(old, was), place(new, at));
        let mut next = Self::new(new, at, self.reel.as_ref().map(|r| r.tape));
        let score = &mut next.score;
        let beat = beats(&new.sections, to);
        if near && self.score.located {
            // Nothing happened to the beat. The ticks go on counting.
            let on = (beat * PPQN - 0.5).ceil().max(0.) as u64;
            score.tick = match on.abs_diff(self.score.tick) {
                0..=2 => self.score.tick,
                _ => on,
            };
            score.located = true;
        } else {
            score.again = self.score.located;
        }
        score.playing.clone_from(&self.score.playing);
        score.lit = self.score.lit;
        if let (Some(reel), Some(old)) = (&mut next.reel, &self.reel) {
            reel.follow(old, was, to);
        }
        next
    }
}
struct Line {
    /// None once it is gone.
    port: Option<Box<dyn Write + Send>>,
    way: Way,
    part: Option<Part>,
    /// The last tick while nothing plays.
    idle: Option<Instant>,
}
impl Line {
    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let Some(port) = &mut self.port else {
            return Ok(());
        };
        port.write_all(bytes).and_then(|()| port.flush())
    }
    /// Only what this port wants.
    fn wanted(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        let mut from = 0;
        while let Some(&kind) = bytes.get(from) {
            let len = match kind {
                0xf2 | 0xbf => 3,
                _ => 1,
            };
            let yes = match kind {
                0xf8 => self.way.clock,
                0xf2 | 0xfa..=0xfc => self.way.transport,
                _ => true,
            };
            let part = &bytes[from..bytes.len().min(from + len)];
            if yes {
                out.extend(part);
            }
            from += len;
        }
        out
    }
    /// The next message of this port and when it is due.
    fn next(&mut self, glide: &Rail) -> Option<(Instant, Next)> {
        let part = self.part.as_mut()?;
        let due = part.score.next();
        let at = self.way.later(glide.when(due.0));
        if let Some(reel) = &mut part.reel {
            let (frame, bytes) = reel.next();
            let then = self.way.later(glide.when(frame));
            // At the same moment the beat goes first.
            if then < at {
                return Some((then, Next::Code(bytes)));
            }
        }
        Some((at, Next::Score(due)))
    }
}
enum Next {
    Score(Due),
    Code(Vec<u8>),
}
/// A playback, and its clock once the device has told it.
struct Run {
    clock: Clock,
    glide: Option<Rail>,
    /// Of the one before it on the same device.
    before: Option<Rail>,
}
impl Run {
    fn new(clock: Clock) -> Self {
        Self {
            clock,
            glide: None,
            before: None,
        }
    }
    /// Take in what the device tells. True once there is something.
    fn look(&mut self) -> bool {
        if let Some(heard) = self.clock.heard() {
            let before = self.before.take();
            let glide = self.glide.get_or_insert_with(|| {
                // What is known about the device stays true.
                before.unwrap_or_else(|| Rail::new(heard))
            });
            glide.update(heard);
        }
        self.glide.is_some()
    }
}

pub(super) struct Sender {
    lines: Vec<Line>,
    tape: Tape,
    now: Option<Run>,
    next: Option<Run>,
    /// Beats a second while nothing plays.
    tempo: f64,
    /// What was sent, when it was due and when it went.
    #[cfg(test)]
    pub log: Option<Arc<Mutex<Vec<Sent>>>>,
    /// Who waits for which frame.
    #[cfg(test)]
    reach: Option<(f64, mpsc::Sender<()>)>,
}
#[cfg(test)]
#[derive(Clone, Debug)]
pub(super) struct Sent {
    pub due: Instant,
    pub went: Instant,
    pub line: usize,
    pub bytes: Vec<u8>,
}
/// How often to look at the audio clock between two messages.
const POLL: Duration = Duration::from_millis(2);
impl Sender {
    pub fn new(ports: Vec<(Box<dyn Write + Send>, Way)>, tape: Tape) -> Self {
        let line = |(port, way)| Line {
            port: Some(port),
            way,
            part: None,
            idle: None,
        };
        Self {
            lines: ports.into_iter().map(line).collect(),
            tape,
            now: None,
            next: None,
            tempo: 2.,
            #[cfg(test)]
            log: None,
            #[cfg(test)]
            reach: None,
        }
    }
    /// Write to one port. One that is gone does not hold up the others.
    fn put(&mut self, k: usize, due: Instant, now: Instant, bytes: &[u8]) -> Result<()> {
        #[cfg(not(test))]
        let _ = (due, now);
        #[cfg(test)]
        if let Some(log) = self.log.as_ref().filter(|_| !bytes.is_empty()) {
            log.lock().unwrap().push(Sent {
                due,
                went: now,
                line: k,
                bytes: bytes.to_vec(),
            });
        }
        if let Err(e) = self.lines[k].put(bytes) {
            // The other ones keep their places, by which they are told apart.
            (self.lines[k].port, self.lines[k].part) = (None, None);
            if self.lines.iter().all(|l| l.port.is_none()) {
                return Err(e.into());
            }
        }
        Ok(())
    }
    pub fn order(&mut self, order: Order, now: Instant) -> Result<()> {
        match order {
            Order::GoOn(clock) if self.now.is_some() => {
                let before = self.now.as_ref().and_then(|r| r.glide.clone());
                let next = Run::new(clock);
                self.next = Some(Run { before, ..next });
            }
            Order::Play(clock) | Order::GoOn(clock) => {
                self.stop(now)?;
                self.now = Some(Run::new(clock));
            }
            Order::Stop => self.stop(now)?,
            Order::Locate(beat, place) if self.now.is_none() => self.locate(beat, place, now)?,
            Order::Locate(..) => {}
            Order::Tempo(bpm) => self.tempo = bpm / 60.,
            Order::Ways(ways, tape) => self.ways(ways, tape, now)?,
            Order::Settle(done) => {
                let _ = done.send(());
            }
            #[cfg(test)]
            Order::Reach(more, done) => match self.now.as_ref().and_then(|r| r.clock.read()) {
                Some((frame, _)) => self.reach = Some((frame + more, done)),
                // Nothing is under way.
                None => drop(done.send(())),
            },
        }
        Ok(())
    }
    /// Stop the receivers and put out their lights.
    pub fn stop(&mut self, now: Instant) -> Result<()> {
        (self.now, self.next) = (None, None);
        for k in 0..self.lines.len() {
            let Some(part) = self.lines[k].part.take() else {
                continue;
            };
            let mut out = if part.score.located {
                vec![0xfc]
            } else {
                vec![]
            };
            out.extend(lights(part.score.lit, 0));
            let out = self.lines[k].wanted(&out);
            self.put(k, now, now, &out)?;
        }
        Ok(())
    }
    fn locate(&mut self, beat: f64, place: f64, now: Instant) -> Result<()> {
        let step = ((beat * PPQN / PER_STEP as f64 + 1e-6).max(0.) as u64).min(16_383);
        let stamp = Stamp::of(self.tape.rate, self.tape.at(place).round() as i64);
        for k in 0..self.lines.len() {
            let way = self.lines[k].way;
            let mut out = vec![];
            if way.transport {
                out.extend([0xf2, (step & 127) as u8, (step >> 7) as u8]);
            }
            if way.code {
                out.extend(stamp.whole(self.tape.rate));
            }
            self.put(k, now, now, &out)?;
        }
        Ok(())
    }
    fn ways(&mut self, ways: Vec<Way>, tape: Tape, now: Instant) -> Result<()> {
        let other = std::mem::replace(&mut self.tape, tape) != tape;
        let run = self.now.as_ref();
        let run = run.and_then(|r| Some((r.clock.lap, r.glide.as_ref()?.frame)));
        // Whoever is no longer told when to stop does so now.
        for (k, way) in ways.iter().enumerate().take(self.lines.len()) {
            let line = &self.lines[k];
            let runs = line.part.as_ref().is_some_and(|p| p.score.located);
            if runs && line.way.transport && !way.transport {
                self.put(k, now, now, &[0xfc])?;
            }
        }
        for (line, way) in self.lines.iter_mut().zip(ways) {
            let old = std::mem::replace(&mut line.way, way);
            let (Some(part), Some((lap, frame))) = (&mut line.part, run) else {
                continue;
            };
            if way.code && (part.reel.is_none() || other) {
                part.reel = Some(Reel::new(tape, lap, frame));
            } else if !way.code {
                part.reel = None;
            }
            // Someone who has not heard so far has to be told where it is.
            part.score.tell |= way.transport && !old.transport;
        }
        Ok(())
    }
    /// Send everything that is due by now. Tells how long nothing more is.
    pub fn step(&mut self, now: Instant) -> Result<Option<Duration>> {
        let Some(run) = &mut self.now else {
            return self.idle(now);
        };
        run.look();
        if let Some(glide) = &run.glide {
            for line in &mut self.lines {
                if line.part.is_none() && line.port.is_some() {
                    let tape = Some(self.tape).filter(|_| line.way.code);
                    line.part = Some(Part::new(&run.clock, glide.frame, tape));
                }
            }
            for e in run.clock.board.drain() {
                for part in self.lines.iter_mut().filter_map(|l| l.part.as_mut()) {
                    part.score.waiting.push(e.clone());
                }
            }
        }
        self.turn(now);
        let mut wait = POLL;
        loop {
            let Some(glide) = self.now.as_ref().and_then(|r| r.glide.as_ref()) else {
                return Ok(Some(wait));
            };
            // A device that stopped asking has stopped the music.
            if !glide.alive(now) {
                return Ok(Some(wait));
            }
            let mut first: Option<(Instant, usize, Next)> = None;
            for (k, line) in self.lines.iter_mut().enumerate() {
                if let Some((at, next)) = line.next(glide) {
                    if first.as_ref().is_none_or(|f| at < f.0) {
                        first = Some((at, k, next));
                    }
                }
            }
            let Some((at, k, next)) = first else {
                return Ok(Some(wait));
            };
            if at > now {
                wait = wait.min(at - now);
                return Ok(Some(wait));
            }
            let line = &mut self.lines[k];
            let part = line.part.as_mut().context("Missing part")?;
            let bytes = match next {
                Next::Code(bytes) => {
                    if let Some(reel) = &mut part.reel {
                        reel.done();
                    }
                    bytes
                }
                Next::Score(due) => {
                    let late = part.score.done(&due);
                    let all = if due.1.is_empty() { late } else { due.1 };
                    line.idle = Some(at);
                    line.wanted(&all)
                }
            };
            self.put(k, at, now, &bytes)?;
        }
    }
    /// Tell who waits for a frame that it is behind us, at every port.
    #[cfg(test)]
    fn reached(&mut self, now: Instant) {
        let glide = self.now.as_ref().and_then(|r| r.glide.as_ref());
        let past = |frame: f64| {
            let gone = |g: &Rail| {
                let due = |l: &Line| l.way.later(g.when(frame)) <= now;
                !g.alive(now) || self.lines.iter().all(due)
            };
            // No playback any more, or one that is not heard yet.
            glide.map_or(self.now.is_none(), gone)
        };
        if self.reach.as_ref().is_some_and(|(frame, _)| past(*frame)) {
            let _ = self.reach.take().unwrap().1.send(());
        }
    }
    /// Change over to the playback that follows, once it is heard.
    fn turn(&mut self, now: Instant) {
        let Some(next) = &mut self.next else { return };
        let Some(old) = &self.now else { return };
        if !next.look() {
            return;
        }
        let (Some(new), Some(was)) = (&next.glide, &old.glide) else {
            // The first one was never heard.
            self.now = self.next.take();
            return;
        };
        let from = next.clock.start as f64;
        let least = self.lines.iter().map(|l| l.way.offset).fold(0., f32::min);
        let early = Way {
            offset: least,
            ..Way::default()
        };
        let begins = new.when(from);
        if early.later(begins) > now + POLL {
            return;
        }
        let count = was.frame_at(begins);
        for line in &mut self.lines {
            if let Some(part) = &line.part {
                line.part = Some(part.follow(&old.clock, count, &next.clock, from));
            }
        }
        self.now = self.next.take();
    }
    /// Ticks for the ports that want them all the time.
    fn idle(&mut self, now: Instant) -> Result<Option<Duration>> {
        let period = Duration::from_secs_f64(1. / PPQN / self.tempo.max(0.1));
        let mut wait: Option<Duration> = None;
        for k in 0..self.lines.len() {
            let line = &self.lines[k];
            if !(line.way.keep && line.way.clock && line.port.is_some()) {
                continue;
            }
            let mut due = line.idle.map_or(now, |t| t + period);
            if now.saturating_duration_since(due) > period * 2 {
                // It was stopped, or the computer slept.
                due = now;
            }
            if due <= now {
                self.lines[k].idle = Some(due);
                self.put(k, due, now, &[0xf8])?;
                due += period;
            }
            let left = due.saturating_duration_since(now);
            wait = Some(wait.map_or(left, |w| w.min(left)));
        }
        Ok(wait)
    }
}
/// Wake the sender up whenever something is due, or an order comes.
pub(super) fn send(mut sender: Sender, orders: &mpsc::Receiver<Order>) -> Result<()> {
    loop {
        let now = Instant::now();
        let wait = sender.step(now)?;
        #[cfg(test)]
        sender.reached(now);
        let order = match wait {
            None => orders
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(wait) => orders.recv_timeout(wait),
        };
        match order {
            Ok(order) => sender.order(order, Instant::now())?,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return sender.stop(Instant::now()),
        }
    }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
