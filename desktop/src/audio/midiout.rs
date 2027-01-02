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
use session::{control::Output, expression::Lane, rig::Way};

pub mod letters;

/// Frames between two looks at a controller that moves, at the rate of files.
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
    /// Performance frame, as launches have it. Before the start for hardware
    /// instruments, which have to begin earlier.
    pub frame: i64,
    pub track: usize,
    /// Zero for the track's own output, or one more than the address of the
    /// hardware instrument among its devices.
    pub device: u32,
    /// The way to the chain with that instrument, inside containers.
    pub way: Way,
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
    device: u32,
    pub way: Way,
    /// Frames that the notes have to leave earlier.
    pub early: i64,
    look: u64,
    dials: Vec<Dial>,
    out: Vec<Pulse>,
    /// Played in this block, and in the one before. A muted track is not.
    pulled: bool,
    silent: bool,
    /// Goes on from another graph of the same tracks.
    pub adopted: bool,
}
impl Tap {
    pub fn new(track: usize, o: &Output, mut lines: Vec<Line>, rate: Rate) -> Self {
        let dials = o.controls.iter().map(|&(cc, value)| {
            let param = Param::Control(cc);
            let at = lines.iter().position(|l| l.param == param);
            let rest = value as f32 / 127.;
            Dial {
                cc,
                line: at.map_or_else(
                    || Line::fixed(param, rest, rate),
                    |i| lines.swap_remove(i),
                ),
                last: None,
            }
        });
        Self {
            dials: dials.collect(),
            track,
            device: 0,
            way: Way::default(),
            early: 0,
            look: rate.long(LOOK),
            out: Vec::with_capacity(1024),
            pulled: false,
            silent: true,
            adopted: false,
        }
    }
    /// One for each hardware instrument among the devices of a track.
    pub fn outboard(track: usize, t: &session::Track, rate: Rate) -> Vec<Self> {
        if t.sequence().is_err() {
            return vec![];
        }
        // Each chain of a container has its own, and is told its way later.
        let way = Way::default();
        let all = io::bay::within(automation::Owner::Track(track), way, &t.lane.sound, rate);
        let all = all.into_iter().filter(|s| s.notes.is_some());
        all.map(|spot| Self {
            device: spot.module as u32 + 1,
            ..Self::new(track, &Output::default(), vec![], rate)
        })
        .collect()
    }
    /// The hardware instrument that it plays.
    pub fn module(&self) -> u16 {
        self.device.saturating_sub(1) as u16
    }
    pub fn visit(&mut self, f: Visit) {
        self.dials.iter_mut().for_each(|d| f(&mut d.line));
    }
    #[cfg(test)]
    pub fn empty(&mut self) {
        self.out.clear();
    }
    fn push(&mut self, frame: u64, what: What) {
        if self.out.len() < MOST {
            self.out.push(Pulse {
                frame: frame as i64 - self.early,
                track: self.track,
                device: self.device,
                way: self.way,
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
            at = (at / self.look + 1) * self.look;
        }
        // Those of a note patch come on top.
        for &(at, cc, value) in &notes.controls {
            self.push(base + at as u64, What::Control { cc, value });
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
impl Graph {
    /// What the last block has for instruments outside.
    pub(super) fn pulses(&mut self, f: &mut dyn FnMut(Pulse)) {
        let now = self.now;
        for s in &mut self.sources {
            s.all(&mut |s| {
                for tap in s.external.iter_mut().chain(&mut s.outboard) {
                    tap.close(now);
                    tap.out.drain(..).for_each(&mut *f);
                }
            });
        }
    }
}
impl performance::Board {
    /// A message at its frame of the project.
    pub(super) fn told_pulse(&self, mut pulse: Pulse) -> Pulse {
        pulse.frame = self.gauge().early(pulse.frame);
        pulse
    }
    /// Pass on what the tracks have sent in the last block.
    pub(super) fn collect(&self, graph: &mut Graph) {
        let mut all = None;
        graph.pulses(&mut |pulse| {
            let all = all.get_or_insert_with(|| self.midi.lock());
            if let Ok(all) = all {
                if all.len() < MOST * 4 {
                    all.push_back(self.told_pulse(pulse));
                }
            }
        });
        drop(all);
        self.collect_letters(graph);
    }
    /// Notes for the one thread that sends them.
    pub fn pulses(&self) -> Vec<Pulse> {
        let all = self.midi.lock();
        all.map(|mut m| m.drain(..).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::modular::Patch;
    use session::{
        notefx::{Chain, Device, Kind, Program},
        sequence::Sequence,
    };

    /// A note patch in front of an instrument outside: its notes, controllers
    /// and movements leave on the frames it gives them.
    #[test]
    fn note_patches_reach_instruments_outside() -> Result<()> {
        let mut q = Sequence::new(120, 1);
        q.notes = vec![session::Note {
            tick: 0,
            key: 60,
            len: 960,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        }];
        let moving = Device {
            // Controller 74 and the timbre of every note follow a slow wave.
            patch: Some(Program::new(Patch::preset(40))?),
            ..Device::new(Kind::Patch)
        };
        q.fx = Chain(vec![moving]);
        let mut t = session::sequence_track("Out".into(), q, session::Voice::Sine, 0, &[])?;
        t.lane.midi.output = Some(Output::default());
        let s = Session {
            master: 1.,
            tracks: vec![t],
            ..Session::default()
        };
        let mut g = Graph::new(&s, 0, false)?;
        let mut buf = [[0.; 2]; BLOCK];
        let mut all = vec![];
        for _ in 0..80_000 / BLOCK {
            g.block(&mut buf)?;
            let tap = g.sources[0].external.as_mut().context("No tap")?;
            all.append(&mut tap.out);
        }
        let on = all
            .iter()
            .find(|p| matches!(p.what, What::On { key: 60, .. }));
        assert_eq!(on.context("No note")?.frame, 0);
        let off = all.iter().find(|p| p.what == What::Off { key: 60 });
        assert_eq!(off.context("No release")?.frame, 48_000);
        let values: Vec<u8> = all
            .iter()
            .filter_map(|p| match p.what {
                What::Control { cc: 74, value } => Some(value),
                _ => None,
            })
            .collect();
        let (low, high) = (values.iter().min(), values.iter().max());
        assert!(low < Some(&10) && high > Some(&117), "{values:?}");
        let lane = |p: &&Pulse| {
            let timbre = Lane::Timbre;
            matches!(p.what, What::Touch { key: 60, lane, .. } if lane == timbre)
        };
        assert!(all.iter().filter(lane).count() > 50);
        Ok(())
    }
}
