// SPDX-License-Identifier: GPL-3.0-or-later
//! The notes of tracks that an instrument outside of the computer plays.
//!
//! The mixing thread makes them together with the audio, a little ahead of
//! what is heard. Each comes with the frame it belongs to, and whoever sends
//! them waits until the device has played that far. Nothing here touches a
//! port, and an export has nobody to collect them.
use super::{
    automation::{Line, Param, Visit},
    notes::{Notes, Touch},
    *,
};
use session::{control::Output, expression::Lane};

/// Frames between two looks at a controller that moves.
const LOOK: u64 = 240;
/// Pulses kept for a track that nobody collects from.
const MOST: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// The notes jump, and all keys come up. After an edit, keys that the new
    /// notes hold as well stay down.
    Reset {
        keep: bool,
    },
    On {
        key: u8,
        velocity: u8,
        /// The note began before this frame.
        carried: bool,
    },
    Off {
        key: u8,
    },
    /// In the unit of the lane.
    Touch {
        key: u8,
        lane: Lane,
        value: i16,
    },
    Control {
        cc: u8,
        value: u8,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    /// Performance frame, as launches have it.
    pub frame: u64,
    pub track: usize,
    pub what: What,
}

struct Dial {
    cc: u8,
    /// Its curve, or the resting value, which a hand may still move.
    line: Line,
    last: Option<u8>,
}
/// What one track sends.
pub(super) struct Tap {
    track: usize,
    dials: Vec<Dial>,
    out: Vec<Pulse>,
    /// Played in this block, and in the one before. A muted track is not.
    pulled: bool,
    silent: bool,
    /// Goes on from another graph of the same tracks.
    pub adopted: bool,
}
impl Tap {
    pub fn new(track: usize, o: &Output, mut lines: Vec<Line>) -> Self {
        let dials = o.controls.iter().map(|&(cc, value)| {
            let param = Param::Control(cc);
            let at = lines.iter().position(|l| l.param == param);
            let rest = value as f32 / 127.;
            Dial {
                cc,
                line: at.map_or_else(|| Line::fixed(param, rest), |i| lines.swap_remove(i)),
                last: None,
            }
        });
        Self {
            dials: dials.collect(),
            track,
            out: vec![],
            pulled: false,
            silent: true,
            adopted: false,
        }
    }
    pub fn visit(&mut self, f: Visit) {
        self.dials.iter_mut().for_each(|d| f(&mut d.line));
    }
    fn push(&mut self, frame: u64, what: What) {
        if self.out.len() < MOST {
            self.out.push(Pulse {
                frame,
                track: self.track,
                what,
            });
        }
    }
    /// The next frames do not follow the last ones.
    pub fn jump(&mut self, frame: u64) {
        let keep = std::mem::take(&mut self.adopted);
        self.push(frame, What::Reset { keep });
        self.dials.iter_mut().for_each(|d| d.last = None);
    }
    /// Take the notes of a block from performance frame `base` to `end`, which
    /// is `shift` ahead of the timeline.
    pub fn take(&mut self, base: u64, end: u64, shift: u64, notes: &Notes) {
        (self.pulled, self.silent) = (true, false);
        let mut at = base;
        while at < end {
            for i in 0..self.dials.len() {
                let d = &mut self.dials[i];
                let x = d.line.at(at - shift);
                let value = (x.clamp(0., 1.) * 127.).round() as u8;
                if d.last.replace(value) != Some(value) {
                    let cc = d.cc;
                    self.push(at, What::Control { cc, value });
                }
            }
            at = (at / LOOK + 1) * LOOK;
        }
        let mut touches = notes.touches.iter().peekable();
        let touch = |t: &Touch| {
            let unit = if t.lane == Lane::Pitch { 100. } else { 1000. };
            What::Touch {
                key: t.key,
                lane: t.lane,
                value: t.lane.fit(t.value * unit),
            }
        };
        for &(at, key, velocity) in &notes.events {
            while let Some(t) = touches.next_if(|t| t.at < at) {
                self.push(base + t.at as u64, touch(t));
            }
            let what = match velocity {
                0 => What::Off { key },
                _ => What::On {
                    key,
                    velocity,
                    carried: notes.carried.contains(&(at, key)),
                },
            };
            self.push(base + at as u64, what);
        }
        for t in touches {
            self.push(base + t.at as u64, touch(t));
        }
    }
    /// The block is done, at performance frame `now`.
    fn close(&mut self, now: u64) {
        if !std::mem::take(&mut self.pulled) && !std::mem::replace(&mut self.silent, true) {
            self.push(now, What::Reset { keep: false });
        }
    }
}
impl performance::Board {
    /// Pass on what the tracks have sent in the last block.
    pub(super) fn collect(&self, graph: &mut Graph) {
        let now = graph.now;
        let taps = graph.sources.iter_mut().filter_map(|s| s.external.as_mut());
        let mut all = None;
        for tap in taps {
            tap.close(now);
            if !tap.out.is_empty() {
                let all = all.get_or_insert_with(|| self.midi.lock());
                match all {
                    Ok(all) if all.len() < MOST * 4 => all.extend(tap.out.drain(..)),
                    _ => tap.out.clear(),
                }
            }
        }
    }
    /// Notes for the one thread that sends them.
    pub fn pulses(&self) -> Vec<Pulse> {
        let all = self.midi.lock();
        all.map(|mut m| m.drain(..).collect()).unwrap_or_default()
    }
}
