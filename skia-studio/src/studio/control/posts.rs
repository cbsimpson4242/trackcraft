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
    pub may: May,
}
/// What the port takes from this device of all that has one source only: the
/// ticks of a clock, and start, stop, continue and song position. The device
/// writes them in any case. See `studio::clocks`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    pub ticks: bool,
    pub transport: bool,
}
impl May {
    /// Whether it has something that it did not have before.
    pub fn gains(self, old: Self) -> bool {
        self.ticks && !old.ticks || self.transport && !old.transport
    }
}
/// Frames within which there are never two ticks.
const BESIDE: i64 = 8;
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
        let now = route.may;
        if self.route.may.transport && !now.transport {
            // Somebody else starts the receiver from now on.
            self.halt();
        }
        if now.gains(self.route.may) {
            // The receiver was not told by this one so far. The device is made
            // again and says where the song is.
            (self.running, self.tick) = (false, i64::MIN);
        }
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
        self.halt();
    }
    fn halt(&mut self) {
        let told = self.started && self.route.may.transport;
        if std::mem::take(&mut self.running) && told {
            self.route.out.now(vec![0xfc]);
        }
    }
    /// Another playback of the same song goes on from the same place. Its
    /// frames are `shift` more than those of the one before it, and it has all
    /// from frame `start` on. The receiver does not notice.
    pub fn go_on(&mut self, shift: i64, start: i64) {
        self.waiting.iter_mut().for_each(|l| l.at += shift);
        self.waiting.retain(|l| l.at < start);
        self.tick = self.tick.saturating_add(shift);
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
            Why::Halt => {
                let was = std::mem::take(&mut self.running);
                was && self.route.may.transport
            }
            Why::Begin { first } => {
                let send = !(first && self.running);
                if send {
                    (self.running, self.started) = (true, !l.bytes.get().is_empty());
                }
                send && self.route.may.transport
            }
            Why::Tick { loose } => {
                // Where one playback goes on in place of another, the same tick
                // may lie on the frame beside it.
                let new = l.at > self.tick.saturating_add(BESIDE);
                let send = new && (self.running || !loose);
                if send {
                    self.tick = l.at;
                }
                send && self.route.may.ticks
            }
        };
        if send {
            out.extend(l.bytes.get());
        }
    }
}
