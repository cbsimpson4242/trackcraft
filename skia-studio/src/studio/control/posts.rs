// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages of devices in the chains on their way to a port. The devices write
//! down everything that may have to be sent; what the gear was told last is
//! only known here. See `midiout::letters`.
use super::ports::Out;
use crate::{
    audio::{
        midiout::letters::{Bytes, Letter, Seat, Why},
        sound::midi_out::Rest,
    },
    session::RATE,
};
use std::collections::VecDeque;

/// Where the messages of one device go.
#[derive(Clone)]
pub struct Route {
    pub seat: Seat,
    pub port: String,
    /// What it says while nothing plays.
    pub rest: Vec<Rest>,
    /// Changes when the port was opened again.
    pub serial: u64,
    pub out: Out,
    /// Milliseconds, as in `ports::Setup::latency`.
    pub latency: f32,
}
/// One device with what waits to be sent.
pub struct Post {
    pub route: Route,
    waiting: VecDeque<Letter>,
    /// What each of its values was last, and which of them the song that plays
    /// has begun with.
    last: Vec<(u8, Bytes)>,
    begun: Vec<u8>,
    /// The receiver runs, and was told to.
    running: bool,
    started: bool,
    tick: i64,
}
impl Post {
    pub fn new(route: Route) -> Self {
        let mut own = Self {
            waiting: VecDeque::new(),
            last: vec![],
            begun: vec![],
            running: false,
            started: false,
            tick: i64::MIN,
            route,
        };
        let mut out = vec![];
        for r in own.route.rest.clone().iter().filter(|r| r.load) {
            own.know(r.slot, r.bytes);
            out.extend(r.bytes.get());
        }
        own.route.out.now(out);
        own
    }
    /// Go on with another route for the same device and port.
    pub fn turn(&mut self, route: Route, playing: bool) {
        let old = std::mem::replace(&mut self.route, route);
        if playing {
            // The song has it as well, and on time.
            return;
        }
        let mut out = vec![];
        for r in self.route.rest.clone().iter().filter(|r| r.change) {
            if !old
                .rest
                .iter()
                .any(|x| (x.slot, x.bytes) == (r.slot, r.bytes))
            {
                self.know(r.slot, r.bytes);
                out.extend(r.bytes.get());
            }
        }
        self.route.out.now(out);
    }
    fn know(&mut self, slot: u8, bytes: Bytes) -> Option<Bytes> {
        match self.last.iter_mut().find(|x| x.0 == slot) {
            Some(x) => Some(std::mem::replace(&mut x.1, bytes)),
            None => {
                self.last.push((slot, bytes));
                None
            }
        }
    }
    /// A song begins.
    pub fn play(&mut self) {
        self.stop();
        self.begun.clear();
        self.tick = i64::MIN;
    }
    /// It ended, or the device is no longer there.
    pub fn stop(&mut self) {
        self.waiting.clear();
        if std::mem::take(&mut self.running) && self.started {
            self.route.out.now(vec![0xfc]);
        }
    }
    /// Frames between a letter and the moment it has to be sent.
    fn lead(&self) -> f64 {
        self.route.latency as f64 * RATE as f64 / 1000.
    }
    pub fn push(&mut self, l: Letter) {
        let at = self
            .waiting
            .partition_point(|x| (x.at, x.rank) <= (l.at, l.rank));
        self.waiting.insert(at, l);
    }
    /// The frame at which the next one is due, and its rank.
    pub fn next(&self) -> Option<(f64, u8)> {
        let l = self.waiting.front()?;
        Some((l.at as f64 - self.lead(), l.rank))
    }
    /// Send the next one, or find that there is no need to.
    pub fn act(&mut self, out: &mut Vec<u8>) {
        let Some(l) = self.waiting.pop_front() else {
            return;
        };
        let send = match l.why {
            Why::State {
                slot,
                first,
                start,
                change,
            } => {
                // After an edit a device says everything again.
                let fresh = first && !self.begun.contains(&slot);
                if fresh {
                    self.begun.push(slot);
                }
                let was = self.know(slot, l.bytes);
                match fresh {
                    true => start || change && was.is_some_and(|was| was != l.bytes),
                    false => change && was != Some(l.bytes),
                }
            }
            Why::Halt => std::mem::take(&mut self.running),
            Why::Begin { first } => {
                let send = !(first && self.running);
                if send {
                    (self.running, self.started) = (true, !l.bytes.get().is_empty());
                }
                send
            }
            Why::Tick { loose } => {
                let send = l.at > self.tick && (self.running || !loose);
                if send {
                    self.tick = l.at;
                }
                send
            }
        };
        if send {
            out.extend(l.bytes.get());
        }
    }
}
