// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that are played by hand, on their way into the tracks that hear them.
//!
//! A track that is played has, on each of its levels, a pass of its note
//! effects that never ends and has no notes of its own. What a hand plays is
//! given to that one, as the notes of another track are to a receiver. From
//! there on nothing tells it from a note of a clip.
//!
//! Which note a key begins, how long the pedal holds it and how far a wheel
//! bends it follows the same rules as a recording does (`session::Recorder`),
//! so that what is heard is what will be played back.
use crate::{
    audio::Source,
    session::{
        expression::Lane,
        notefx::{hash, Told},
        sequence::Expression,
        LiveMidi::{self, *},
        CHANNELS,
    },
};
use std::cell::Cell;

thread_local! {
    /// Sources that are being made on this thread are played by hand.
    static OPEN: Cell<bool> = const { Cell::new(false) };
}
/// While this lives, sources made on this thread take notes from a hand.
pub(in crate::audio) struct Open(bool);
impl Open {
    pub fn enter(on: bool) -> Self {
        Self(OPEN.replace(on))
    }
    pub fn now() -> bool {
        OPEN.get()
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        OPEN.set(self.0);
    }
}

/// A movement by hand, for the notes of a channel or for one key of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::audio) struct Moved {
    /// As in `Told`.
    pub frame: u64,
    pub channel: u8,
    pub key: Option<u8>,
    pub what: Move,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::audio) enum Move {
    Lane(Lane, i16),
    /// How fast the key is about to come up.
    Lift(u8),
    /// A controller that means nothing to a note.
    Control(u8, u8),
}
/// Movements that one track may be told within a block.
pub(in crate::audio) const MOVES: usize = 1024;
/// Keys that can be held on one track.
pub(in crate::audio) const KEYS: usize = 256;
/// How many notes a source takes at a time, which are more with a hand on it.
pub(in crate::audio) fn room(usual: usize) -> usize {
    if Open::now() { usual + 2 * KEYS } else { usual }
}
/// The lanes that a channel moves.
pub(in crate::audio) const LANES: [Lane; 3] = [Lane::Pitch, Lane::Pressure, Lane::Timbre];

#[derive(Clone, Copy)]
struct Down {
    channel: u8,
    key: u8,
    id: u64,
    /// The frame at which it went down.
    at: u64,
    /// Up again, but held by the pedal.
    sustained: bool,
}
#[derive(Clone, Copy)]
struct Wheels {
    lanes: [i16; 3],
    /// Semitones for a full bend, if the channel has said so, and the parameter
    /// that it is setting.
    range: Option<u8>,
    parameter: (u8, u8),
}
/// What is held and turned on one track.
pub(in crate::audio) struct Hand {
    /// By its number in the project, which stays when others come and go.
    pub track: u16,
    held: Vec<Down>,
    pedal: u128,
    wheels: [Wheels; CHANNELS],
    /// Semitones for a full bend of a channel that has not said its own.
    range: f32,
    serial: u64,
    /// The number of the last note.
    last: u64,
}
impl Hand {
    /// For a track whose instrument says how far a wheel bends it.
    pub fn of(track: u16, t: &crate::session::Track) -> Self {
        let patch = t.lane.sequence.as_ref().and_then(|q| q.patch.as_ref());
        let range = patch.and_then(|p| p.bend_range());
        Self::new(track, range.unwrap_or(2.))
    }
    pub fn new(track: u16, range: f32) -> Self {
        Self {
            track,
            held: Vec::with_capacity(KEYS),
            pedal: 0,
            wheels: [Wheels {
                lanes: [0; 3],
                range: None,
                parameter: (127, 127),
            }; CHANNELS],
            range,
            serial: 0,
            last: 0,
        }
    }
    /// No key or pedal holds a note.
    pub fn idle(&self) -> bool {
        self.held.is_empty()
    }
    /// Take on wheels and pedals from another hand on the same track, and, with
    /// `keys`, the notes that are held.
    pub fn follow(&mut self, old: &mut Self, keys: bool) {
        (self.pedal, self.wheels, self.serial) = (old.pedal, old.wheels, old.serial);
        if keys {
            std::mem::swap(&mut self.held, &mut old.held);
        }
    }
    /// The frames are counted from another one from here on.
    pub fn anew(&mut self) {
        self.held.iter_mut().for_each(|d| d.at = 0);
    }
    fn lift(&mut self, at: u64, s: &mut Source, done: impl Fn(&Down) -> bool) {
        let mut i = 0;
        while i < self.held.len() {
            if done(&self.held[i]) {
                let d = self.held.remove(i);
                s.hand(&Told {
                    // A note that ends where it begins would be taken to end
                    // before it, and hang.
                    frame: at.max(d.at + 1),
                    id: d.id,
                    on: false,
                    key: d.key,
                    velocity: 0,
                    channel: d.channel,
                    expression: Expression::default(),
                    glide: 1,
                });
            } else {
                i += 1;
            }
        }
    }
    /// Play a message at a frame that the source has not got to yet.
    pub fn play(&mut self, at: u64, s: &mut Source, message: LiveMidi) {
        let message = message.on_channel(message.channel() % CHANNELS as u8);
        let mut tell = |channel: u8, key: Option<u8>, what: Move| {
            s.move_hand(&Moved {
                frame: at,
                channel,
                key,
                what,
            });
        };
        match message {
            On {
                channel,
                key,
                velocity: 0,
            } => self.play(at, s, Off { channel, key }),
            On {
                channel,
                key,
                velocity,
            } => {
                self.lift(at, s, |d| d.sustained && (d.channel, d.key) == (channel, key));
                if self.held.len() == KEYS {
                    let oldest = self.held[0].id;
                    self.lift(at, s, |d| d.id == oldest);
                }
                self.serial += 1;
                // A note of a clip is known by its place and its key, and what
                // is random in its sound goes by that.
                let id = s.tick(at).map(|tick| hash(tick, key.into()));
                let taken = |id: &u64| *id == self.last || self.held.iter().any(|d| d.id == *id);
                let id = id.filter(|id| !taken(id));
                let id = id.unwrap_or_else(|| hash(self.serial, self.track.into()));
                self.last = id;
                self.held.push(Down {
                    channel,
                    key,
                    id,
                    at,
                    sustained: false,
                });
                let lanes = self.wheels[channel as usize].lanes;
                s.hand(&Told {
                    frame: at,
                    id,
                    on: true,
                    key,
                    velocity,
                    channel,
                    expression: Expression {
                        cents: lanes[0].clamp(-200, 200),
                        ..Default::default()
                    },
                    glide: 1,
                });
            }
            Off { channel, key } => {
                let mine = |d: &Down| (d.channel, d.key, d.sustained) == (channel, key, false);
                let Some(i) = self.held.iter().position(mine) else {
                    return;
                };
                if self.pedal & 1 << channel != 0 {
                    self.held[i].sustained = true;
                } else {
                    let id = self.held[i].id;
                    self.lift(at, s, |d| d.id == id);
                }
            }
            Lift {
                channel,
                key,
                velocity,
            } => tell(channel, Some(key), Move::Lift(velocity.clamp(1, 127))),
            Bend { channel, value } => {
                let w = &mut self.wheels[channel as usize];
                let range = w.range.map_or(self.range, f32::from);
                w.lanes[0] = Lane::Pitch.fit(value as f32 / 8192. * range * 100.);
                tell(channel, None, Move::Lane(Lane::Pitch, w.lanes[0]));
            }
            Pressure {
                channel,
                key,
                value,
            } => {
                let share = (value.min(127) as i32 * 1000 / 127) as i16;
                if key.is_none() {
                    self.wheels[channel as usize].lanes[1] = share;
                }
                tell(channel, key, Move::Lane(Lane::Pressure, share));
            }
            Express {
                channel,
                key,
                lane,
                value,
            } => tell(channel, Some(key), Move::Lane(lane, value)),
            Control {
                channel,
                control: 64,
                value,
            } => {
                if value >= 64 {
                    self.pedal |= 1 << channel;
                } else {
                    self.pedal &= !(1 << channel);
                    self.lift(at, s, |d| d.sustained && d.channel == channel);
                }
            }
            Control {
                channel,
                control: 120 | 123,
                ..
            } => self.lift(at, s, |d| d.channel == channel),
            Control {
                channel,
                control: 74,
                value,
            } => {
                let side = (value.min(127) as f32 - 64.) / 63. * 1000.;
                let side = Lane::Timbre.fit(side);
                self.wheels[channel as usize].lanes[2] = side;
                tell(channel, None, Move::Lane(Lane::Timbre, side));
            }
            Control {
                channel,
                control,
                value,
            } => {
                // Registered parameter 0 is the range of the bend.
                let w = &mut self.wheels[channel as usize];
                match control {
                    101 => w.parameter.0 = value,
                    100 => w.parameter.1 = value,
                    98 | 99 => w.parameter = (127, 127),
                    6 if w.parameter == (0, 0) => w.range = Some(value.min(96)),
                    _ => {}
                }
                tell(channel, None, Move::Control(control, value));
            }
        }
    }
}
impl Source {
    /// A note by hand, on every level of this track that plays notes. There is
    /// always room for the ends of those that were begun.
    fn hand(&mut self, t: &Told) {
        let spare = if t.on { KEYS } else { 0 };
        self.all(&mut |s| {
            if s.given.len() + spare < s.given.capacity() {
                s.given.push(*t);
            }
        });
    }
    /// Where a note at this frame would be recorded, for the first level that
    /// plays notes.
    fn tick(&mut self, at: u64) -> Option<u64> {
        let mut found = None;
        self.all(&mut |s| {
            found = found.or_else(|| s.notes.as_ref()?.tick(at));
        });
        found
    }
    fn move_hand(&mut self, m: &Moved) {
        self.all(&mut |s| {
            if s.moved.len() < s.moved.capacity() {
                s.moved.push(*m);
            }
        });
    }
}
