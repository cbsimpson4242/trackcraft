// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that send MIDI messages to gear. What goes through the chain passes
//! them unchanged. They write letters, see `midiout::letters`; which port those
//! go to, and when, is not known here. Nobody collects them in an export.
use super::{
    super::midiout::letters::{rank, Bytes, Letter, Why},
    link::Song,
    volts::pulses::Pace,
    *,
};

pub mod clock;
pub mod control;
pub mod program;

/// Letters that a device keeps until the end of a block. More than that are
/// lost, which only happens where nobody ever collects them.
const ROOM: usize = 4096;

static CHANNELS: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "",
};
/// A whole number, as MIDI counts its programs and channels.
const fn count(name: &'static str, min: f32, max: f32, default: f32) -> Spec {
    lin(name, min, max, default, Unit::Steps(&CHANNELS))
}
const OFF_ON: &[&str] = &["Off", "On"];

/// Whether a device sends messages of its own.
pub fn sends(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::MidiControl | Kind::MidiProgram | Kind::MidiSong | Kind::MidiClock
    )
}
/// Position of the setting that lets a device start and stop its gear.
pub fn transport(kind: Kind) -> Option<usize> {
    let find = || kind.specs().iter().position(|s| s.name == "Transport");
    sends(kind).then(find).flatten()
}
pub(super) fn latency(p: &[f32], rate: Rate) -> usize {
    let late = super::super::io::volts::frames(p[clock::OFFSET_AT], rate);
    kit::whole((-late).max(0) as usize)
}

/// What a device says at rest, for while nothing plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    pub slot: u8,
    pub bytes: Bytes,
    /// To be sent as soon as there is a port, and when it changes.
    pub load: bool,
    pub change: bool,
}
pub fn rest(m: &Module) -> Vec<Rest> {
    let p = &m.params;
    match m.kind {
        Kind::MidiControl => (0..control::SLOTS)
            .filter_map(|slot| {
                Some(Rest {
                    slot: slot as u8,
                    bytes: control::message(p, slot, p[slot])?,
                    load: false,
                    change: true,
                })
            })
            .collect(),
        Kind::MidiProgram => vec![Rest {
            slot: 0,
            bytes: program::message(p),
            load: kit::on(p[program::LOAD]),
            change: kit::on(p[program::CHANGE]),
        }],
        Kind::MidiSong => vec![Rest {
            slot: 0,
            bytes: program::song(p, None),
            load: kit::on(p[program::SONG_LOAD]),
            change: kit::on(p[program::SONG_CHANGE]),
        }],
        _ => vec![],
    }
}

/// Where letters wait for the end of the block.
struct Outbox(Vec<Letter>);
impl Outbox {
    fn new() -> Self {
        Self(Vec::with_capacity(ROOM))
    }
    fn put(&mut self, at: i64, rank: u8, why: Why, bytes: &[u8]) {
        if self.0.len() < ROOM {
            let bytes = Bytes::of(bytes);
            self.0.push(Letter {
                at,
                why,
                rank,
                bytes,
            });
        }
    }
}
/// Frames after which a curve has crossed a step.
fn settled(rate: Rate) -> i64 {
    crate::audio::automation::crossing(rate) as i64 - TICK as i64
}
/// A value that is told when it changes.
#[derive(Default)]
struct Told {
    last: Option<Bytes>,
    /// Not before this frame again.
    next: i64,
    /// Since this frame it is not what was told last.
    since: Option<i64>,
}
impl Told {
    /// Write if this is new. `apart` is the least time between two. A step of
    /// a curve is crossed quickly, and what lies on the way is not meant. So
    /// this waits for the end of it, and dates the letter back to its start.
    fn tell(
        &mut self,
        out: &mut Outbox,
        at: i64,
        (rank, slot): (u8, u8),
        now: Bytes,
        (start, change): (bool, bool),
        (rate, apart): (Rate, i64),
    ) {
        let first = self.last.is_none();
        if self.last == Some(now) {
            self.since = None;
            return;
        }
        let mut at = at;
        if !first {
            if at < self.next {
                return;
            }
            let since = *self.since.get_or_insert(at);
            if at - since < settled(rate) {
                return;
            }
            at = since;
        }
        (self.last, self.since) = (Some(now), None);
        self.next = at + apart;
        let why = Why::State {
            slot,
            first,
            start,
            change,
        };
        out.put(at, rank, why, now.get());
    }
}

/// Follows the song and says where a receiver has to start and stop.
struct Carrier {
    /// Places where it may start, in quarter notes. Positions are told in
    /// sixteenths, and a clock has a tick there.
    grid: Pace,
    expect: Option<i64>,
    section: Section,
    begun: bool,
    /// Nothing went before the start that is due.
    first: bool,
    /// The place it starts at next, and its frame.
    start: Option<(i64, i64)>,
    /// The frame from which the receiver runs, once that is known.
    open: i64,
}
impl Carrier {
    fn new(sixteenths: u32) -> Self {
        Self {
            grid: plain((sixteenths, 4)),
            expect: None,
            section: Section::default(),
            begun: false,
            first: false,
            start: None,
            open: i64::MAX,
        }
    }
    /// Go on by `n` frames from `song`, the first of which belongs to
    /// performance frame `at`. True if they do not follow the last ones, or the
    /// tempo is another one.
    fn go(&mut self, song: &Song, n: usize, at: i64, says: bool, out: &mut Outbox) -> bool {
        let first = song.begun && !std::mem::replace(&mut self.begun, song.begun);
        let jumped = self.expect != Some(song.frame);
        self.expect = Some(song.frame + n as i64);
        let turned = jumped || self.section != *song.section;
        self.section = *song.section;
        if !song.begun {
            return turned;
        }
        if first || jumped {
            if !first {
                out.put(at, rank::HALT, Why::Halt, if says { &[0xfc] } else { &[] });
            }
            let place = self.grid.next(&self.section, song.frame);
            self.start = Some((place, 0));
            self.first = first;
        }
        if let Some((place, frame)) = &mut self.start {
            if first || turned {
                // The tempo may turn on the way there.
                *frame = self.grid.frame(&self.section, *place);
                self.open = *frame;
            }
            let (place, k) = (*place, *frame - song.frame);
            if k < n as i64 {
                self.start = None;
                let why = Why::Begin { first: self.first };
                let step = (place * self.grid.step.0 as i64).min(16383);
                let place = [0xf2, (step & 127) as u8, (step >> 7) as u8, 0xfb];
                let bytes: &[u8] = match () {
                    _ if !says => &[],
                    _ if step == 0 && self.first => &[0xfa],
                    _ => &place,
                };
                out.put(at + k.max(0), rank::BEGIN, why, bytes);
            }
        }
        turned
    }
}
fn plain(step: (u32, u32)) -> Pace {
    Pace {
        step,
        swing: 0.5,
        half: 0.25,
    }
}

impl Rack {
    /// The first frame that comes in next is this one of the performance.
    pub(in crate::audio) fn stamp(&mut self, now: u64) {
        self.past.shift = now as i64 - self.past.pos as i64;
    }
    /// The scene that was launched last, and the performance frame of that.
    pub(in crate::audio) fn scene(&mut self, scene: Option<(i64, u16)>) {
        self.past.scene = scene;
    }
    /// Take what its devices wrote.
    pub(in crate::audio) fn letters(&mut self, f: &mut dyn FnMut(u16, Letter)) {
        if !self.writes {
            return;
        }
        for p in &mut self.modules {
            p.each(&mut |p| {
                if let Dsp::Device(d) = &mut p.dsp {
                    let all = d.letters().into_iter().flat_map(|all| all.drain(..));
                    all.for_each(|l| f(p.id, l));
                }
            });
        }
    }
}
/// Whether a sound has any device that writes.
pub(super) fn any(patch: &Patch) -> bool {
    fn within(list: &[Module]) -> bool {
        let own = |m: &Module| sends(m.kind) || m.chains.iter().any(|c| within(c));
        list.iter().any(|m| m.on && own(m))
    }
    patch.enabled && within(&patch.modules)
}
