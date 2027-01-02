// SPDX-License-Identifier: GPL-3.0-or-later
//! Who hears what somebody plays.
//!
//! Keys come from threads that read ports as well as from the windows, so all
//! of them go through this board. It knows for every track that is played live
//! what it listens to, and remembers who got a key, so that it comes up for
//! the same tracks, whatever has been chosen by then. From here a key goes
//! straight to the callback of the device (see `front`).
use super::{front::Keys, inputs::Order};
use crate::session::{
    control::Input,
    key::{Key, Pull},
    LiveMidi, Session,
};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// What a track is called here. One that nothing in the project has asked for
/// yet has no lasting number, and gets one by its place.
pub fn number(s: &Session, track: usize) -> u16 {
    let id = s.tracks.get(track).map_or(0, |t| t.lane.routing.id);
    if id != 0 { id } else { u16::MAX - track as u16 }
}
pub(in crate::audio) fn numbers(s: &Session, tracks: &[usize]) -> Vec<u16> {
    tracks.iter().map(|i| number(s, *i)).collect()
}

/// The way to the callback. A playback that goes on in place of another one
/// has the same.
#[derive(Clone, Default)]
pub struct Line(Arc<Mutex<Option<Keys>>>);
impl Line {
    fn get(&self) -> MutexGuard<'_, Option<Keys>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Something is played live at the other end.
    pub(in crate::audio) fn open(&self) -> bool {
        self.get().is_some()
    }
    pub(in crate::audio) fn set(&self, keys: Keys) {
        *self.get() = Some(keys);
    }
    /// The same end of the same way.
    pub(in crate::audio) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    /// Something about inputs. False if nothing is played live there.
    pub(in crate::audio) fn listen(&self, order: Order) -> bool {
        self.get().as_mut().is_some_and(|k| k.inputs.push(order).is_ok())
    }
    /// A note or a movement for a track by its number in the project, at the
    /// moment at which it came. False if nothing is played live there.
    pub(in crate::audio) fn strike(&self, track: u16, message: LiveMidi, at: Instant) -> bool {
        let mut keys = self.get();
        keys.as_mut().map(|k| k.play(track, message, at)).is_some()
    }
}

/// A track that is played live.
#[derive(Clone, Debug, PartialEq)]
pub struct Ear {
    /// Its number in the project.
    pub track: u16,
    pub from: Input,
    /// The scale that its notes are brought into.
    pub fit: Option<(Key, Pull)>,
}
impl Ear {
    /// `port` is None for keys of the program itself, which every track hears.
    fn hears(&self, port: Option<&str>, m: LiveMidi) -> bool {
        self.from.hears(port, m)
    }
}
/// A key that is down, and the one that a track got for it.
#[derive(Clone, Copy)]
struct Down {
    channel: u8,
    key: u8,
    track: u16,
    played: u8,
}
#[derive(Default)]
struct Inner {
    line: Line,
    ears: Vec<Ear>,
    /// The tracks that answer, also those that hear no keys now.
    live: Vec<u16>,
    down: Vec<Down>,
    /// Channels whose pedal is down, and for whom.
    pedals: Vec<(u8, u16)>,
}
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<Inner>>);
impl Board {
    fn get(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Keys go to this playback from now on, and to nobody else any more.
    pub fn connect(&self, line: Line) {
        let mut all = self.get();
        if !Arc::ptr_eq(&all.line.0, &line.0) {
            all.hush(None);
            all.line = line;
        }
    }
    /// The tracks that are played from now on. Keys that are down stay with
    /// those that have them.
    /// `live` are all that would answer.
    pub fn listen(&self, ears: Vec<Ear>, live: Vec<u16>) {
        let mut all = self.get();
        (all.ears, all.live) = (ears, live);
    }
    /// A note for one track, whoever hears the keys: something in the project is
    /// listened to. False if that track is not played live.
    pub fn sample(&self, track: u16, message: LiveMidi, at: Instant) -> bool {
        self.get().sample(track, message, at)
    }
    /// Tracks that have to go on because of something that is held.
    pub fn held(&self) -> Vec<u16> {
        let all = self.get();
        let mut out: Vec<u16> = all.down.iter().map(|d| d.track).collect();
        out.extend(all.pedals.iter().map(|p| p.1));
        out.sort_unstable();
        out.dedup();
        out
    }
    /// How many keys are down.
    pub fn down(&self) -> usize {
        self.get().down.len()
    }
    /// Something came from a port, or from the program itself. False if nobody
    /// here plays it.
    pub fn play(&self, port: Option<&str>, message: LiveMidi, at: Instant) -> bool {
        self.get().play(port, message, at)
    }
    /// Everything comes up at once.
    pub fn silence(&self) {
        self.get().hush(Some(Instant::now()));
    }
}
impl Inner {
    fn sample(&mut self, track: u16, message: LiveMidi, at: Instant) -> bool {
        use LiveMidi::*;
        match message {
            On { key, channel, velocity: 1.. } => {
                self.play(None, Off { channel, key }, at);
                if !self.line.open() || !self.live.contains(&track) {
                    return false;
                }
                self.line.strike(track, message, at);
                self.down.push(Down {
                    channel,
                    key,
                    track,
                    played: key,
                });
                true
            }
            // It comes up where it went down.
            m => self.play(None, m, at),
        }
    }
    fn play(&mut self, port: Option<&str>, message: LiveMidi, at: Instant) -> bool {
        use LiveMidi::*;
        if !self.line.open() {
            return false;
        }
        match message {
            On {
                channel,
                key,
                velocity: 0,
            } => self.play(port, Off { channel, key }, at),
            On {
                channel,
                key,
                velocity,
            } => {
                // It cannot go down twice without coming up.
                self.play(port, Off { channel, key }, at);
                let hears = |e: &&Ear| e.hears(port, message);
                for e in self.ears.iter().filter(hears) {
                    let played = e.fit.map_or(key, |(of, pull)| of.snap(key, pull));
                    let on = On {
                        channel,
                        key: played,
                        velocity,
                    };
                    self.line.strike(e.track, on, at);
                    self.down.push(Down {
                        channel,
                        key,
                        track: e.track,
                        played,
                    });
                }
                self.ears.iter().any(|e| e.hears(port, message))
            }
            Off { channel, key } => {
                let Self { down, line, .. } = self;
                let before = down.len();
                down.retain(|d| {
                    let mine = (d.channel, d.key) == (channel, key);
                    if mine {
                        let key = d.played;
                        line.strike(d.track, Off { channel, key }, at);
                    }
                    !mine
                });
                down.len() < before
            }
            Lift { channel, key, .. }
            | Express { channel, key, .. }
            | Pressure {
                channel,
                key: Some(key),
                ..
            } => {
                let mine = |d: &&Down| (d.channel, d.key) == (channel, key);
                let mut any = false;
                for d in self.down.iter().filter(mine) {
                    any = true;
                    self.line.strike(d.track, on_key(message, d.played), at);
                }
                any
            }
            Bend { channel, .. } | Pressure { channel, .. } | Control { channel, .. } => {
                let mut to: Vec<u16> = vec![];
                let ears = self.ears.iter().filter(|e| e.hears(port, message));
                to.extend(ears.map(|e| e.track));
                let down = self.down.iter().filter(|d| d.channel == channel);
                to.extend(down.map(|d| d.track));
                let pedals = self.pedals.iter().filter(|p| p.0 == channel);
                to.extend(pedals.map(|p| p.1));
                to.sort_unstable();
                to.dedup();
                for &track in &to {
                    self.line.strike(track, message, at);
                }
                match message {
                    Control {
                        control: 64, value, ..
                    } => {
                        self.pedals.retain(|p| p.0 != channel);
                        if value >= 64 {
                            self.pedals.extend(to.iter().map(|t| (channel, *t)));
                        }
                    }
                    Control {
                        control: 120 | 123, ..
                    } => self.down.retain(|d| d.channel != channel),
                    _ => {}
                }
                !to.is_empty()
            }
        }
    }
    /// Forget what is held, and let go of it if there is a moment for that.
    fn hush(&mut self, at: Option<Instant>) {
        let (down, pedals) = (std::mem::take(&mut self.down), std::mem::take(&mut self.pedals));
        let Some(at) = at else { return };
        for (channel, track) in pedals {
            let up = LiveMidi::Control {
                channel,
                control: 64,
                value: 0,
            };
            self.line.strike(track, up, at);
        }
        for d in down {
            let (channel, key) = (d.channel, d.played);
            self.line.strike(d.track, LiveMidi::Off { channel, key }, at);
        }
    }
}
/// A message about one key for another one.
fn on_key(mut m: LiveMidi, to: u8) -> LiveMidi {
    match &mut m {
        LiveMidi::Lift { key, .. } | LiveMidi::Express { key, .. } => *key = to,
        LiveMidi::Pressure { key: Some(key), .. } => *key = to,
        _ => {}
    }
    m
}
