// SPDX-License-Identifier: GPL-3.0-or-later
//! Modules that reach out of the computer: sound, voltages and pitches from an
//! input of the audio device, and to an output of it.
//!
//! What a patch sends leaves together with what the mix plays at the same place
//! of the song, see `io::volts`. What comes in belongs to the mix that was heard
//! then, so it is late by what the queue to the speakers holds, see `io::bay`.
//! In a patch that no playback has connected they send nothing and hear silence.
#![allow(clippy::needless_range_loop)] // One index runs over many signals.
use super::{
    dsp::Rates,
    engine::{Buf, Io},
    *,
};
use crate::audio::exact::Exact;
use crate::audio::{
    automation::Owner,
    io::{
        bay::{Bay, Loop, Seat},
        volts::Hub,
        Jack,
    },
    sound::volts::tuning::{Scale, Tuning},
};
use crate::session::{rate::Rate, rig::Way};
use std::sync::Arc;

/// Position of the setting that says which connector it is.
pub const PORT: usize = 0;

impl Kind {
    /// Hears an input of the device.
    pub fn hears_gear(self) -> bool {
        matches!(self, Kind::GearIn | Kind::VoltsIn | Kind::PitchVoltsIn)
    }
    /// Plays to an output of the device.
    pub fn feeds_gear(self) -> bool {
        matches!(self, Kind::GearOut) || self.sends_volts()
    }
    /// What it sends there is a voltage, which nobody may hear.
    pub fn sends_volts(self) -> bool {
        matches!(self, Kind::VoltsOut | Kind::PitchVoltsOut)
    }
    pub fn gear(self) -> bool {
        self.hears_gear() || self.feeds_gear()
    }
}
impl Node {
    /// The connector that it uses, if it is on and has one.
    pub fn jack(&self) -> Option<Jack> {
        let code = self.params.first().filter(|_| self.on && self.kind.gear());
        code.and_then(|c| Jack::of_code(*c))
    }
}
impl Patch {
    /// The modules that use a connector, while the patch is on.
    pub fn connected(&self) -> impl Iterator<Item = (&Node, Jack)> {
        let all = self.nodes.iter().filter(|_| self.enabled);
        all.filter_map(|n| n.jack().map(|j| (n, j)))
    }
    /// Something is sent out of the computer, so the patch has to run even if
    /// nothing of it is heard.
    pub fn reaches(&self) -> bool {
        self.connected().any(|(n, _)| n.kind.feeds_gear())
    }
}

/// What such a module keeps.
pub(super) struct Gear {
    hub: Option<Arc<Hub>>,
    way: Option<Arc<Loop>>,
    /// The block that is worked on, and how much of it is done.
    began: u64,
    done: u64,
    /// The samples of one frame, where the patch runs at a higher rate.
    raw: [[f32; 4]; 2],
    rates: [Rates; 2],
    /// Where the voltage stands, once there is any.
    held: Option<f32>,
    tuning: Option<Tuning>,
}
impl Gear {
    pub fn of(n: &Node) -> Option<Box<Self>> {
        n.kind.gear().then(|| {
            Box::new(Self {
                hub: None,
                way: None,
                began: u64::MAX,
                done: 0,
                raw: [[0.; 4]; 2],
                rates: [Rates::new(), Rates::new()],
                held: None,
                tuning: n.tuning.clone(),
            })
        })
    }
    pub fn plug(&mut self, kind: Kind, (owner, way): (Owner, Way), id: u16, bay: &Bay) {
        if kind.hears_gear() {
            self.way = bay.find_at(owner, way, Seat::Node, id);
        } else {
            self.hub = bay.volts.find_at(owner, way, Seat::Node, id);
        }
        self.began = u64::MAX;
    }
    /// Go on from the same module of an earlier version.
    pub fn adopt(&mut self, old: &Self) {
        (self.began, self.done) = (old.began, old.done);
        (self.raw, self.held) = (old.raw, old.held);
        self.rates.clone_from(&old.rates);
    }
    pub fn reset(&mut self) {
        self.rates.iter_mut().for_each(Rates::reset);
        self.raw = [[0.; 4]; 2];
        self.held = None;
    }
    /// Some frames are about to be worked on.
    pub fn begin(&mut self) {
        let hub = self.hub.as_ref().map(|h| h.now());
        let now = hub.or(self.way.as_ref().map(|w| w.now()));
        if let Some(now) = now.filter(|n| *n != self.began) {
            (self.began, self.done) = (now, 0);
        }
    }
    pub fn end(&mut self, frames: usize) {
        self.done += frames as u64;
        if let Some(hub) = &self.hub {
            hub.written(self.began.wrapping_add(self.done));
        }
        if let Some(way) = &self.way {
            way.heard(self.began.wrapping_add(self.done));
        }
    }
    /// Move the voltage on to `x`, on the way of a filter.
    fn follow(&mut self, x: f32, by: f32) -> f32 {
        let x = if x.is_finite() { x } else { 0. };
        let now = self.held.get_or_insert(x);
        *now = if by >= 1. { x } else { *now + (x - *now) * by };
        *now
    }

    /// Frames `io.a..io.b`. They may be single samples of a frame.
    pub fn run(&mut self, kind: Kind, p: &[f32], io: &Io, out: &mut [Buf]) {
        let (times, rate) = (io.now.times() as usize, io.now.rate);
        let from = self.began.wrapping_add(self.done);
        for i in io.a..io.b {
            let (at, part) = (from.wrapping_add((i / times) as u64), i % times);
            let last = part + 1 == times;
            match kind {
                Kind::GearIn => {
                    if part == 0 {
                        let x = self.way.as_ref().map_or([0.; 2], |w| w.hear(at));
                        for (ch, x) in x.into_iter().enumerate() {
                            match times {
                                1 => self.raw[ch][0] = x,
                                n => self.rates[ch].up(x, &mut self.raw[ch][..n]),
                            }
                        }
                    }
                    for ch in 0..io.chans {
                        out[ch][i] = self.raw[ch][part] * p[1];
                    }
                }
                Kind::GearOut => {
                    for ch in 0..2 {
                        let side = ch.min(io.chans - 1);
                        self.raw[ch][part] = io.x[0][side][i] * io.x[1][side][i] * p[1];
                    }
                    let Some(hub) = self.hub.as_ref().filter(|_| last) else {
                        continue;
                    };
                    for ch in 0..2 {
                        let x = match times {
                            1 => self.raw[ch][0],
                            n => self.rates[ch].down(&self.raw[ch][..n]),
                        };
                        hub.send(ch, at, x);
                    }
                }
                Kind::VoltsIn | Kind::PitchVoltsIn => {
                    if part == 0 {
                        let x = self.way.as_ref().map_or(0., |w| w.hear(at)[0]);
                        let by = pole(p[SMOOTH_IN[usize::from(kind == Kind::PitchVoltsIn)]], times, rate);
                        let x = self.follow(x, by);
                        self.raw[0][0] = match kind {
                            Kind::VoltsIn => x * p[1] + p[2],
                            // Without a voltage there is no pitch to go to.
                            _ if self.way.is_none() => 0.,
                            _ => (scale(p, 1.).key(x * p[2]) - 60.) / 12.,
                        };
                    }
                    out[0][i] = self.raw[0][0];
                }
                Kind::VoltsOut if last => {
                    let x = (io.x[0][0][i] * p[2] + p[3]).clamp(-1., 1.);
                    let x = self.follow(x, pole(p[4], times, rate));
                    if let Some(hub) = &self.hub {
                        hub.send(0, at, x);
                    }
                }
                Kind::PitchVoltsOut if last => {
                    // Once no voice is left, the pitch stays for what fades out
                    // there.
                    if io.x[1][0][i] > 0. || self.held.is_none() {
                        let volts = scale(p, p[5]).volts(io.x[0][0][i] * 12. + 60.);
                        let volts = self.tuning.as_ref().map_or(volts, |t| t.correct(volts));
                        self.held = Some((volts / p[2]).clamp(-1., 1.));
                    }
                    if let (Some(hub), Some(x)) = (&self.hub, self.held) {
                        hub.send(0, at, x);
                    }
                }
                _ => {}
            }
        }
    }
}
/// How much of the way a voltage goes on every frame, for a time in samples.
fn pole(samples: f32, times: usize, rate: Rate) -> f32 {
    let frames = samples / times as f32;
    // The shortest time is none at all, also where it was rounded.
    match rate.step(frames) < 2.5 {
        true => 1.,
        false => 1. - (-1. / frames).xexp(),
    }
}
/// Where the voltage inputs have their smoothing.
const SMOOTH_IN: [usize; 2] = [3, 5];
/// The scale of both pitch modules: after the port come the choice, the full
/// range in volts, the key and the tuning.
fn scale(p: &[f32], stretch: f32) -> Scale {
    Scale {
        hertz: p[1] >= 0.5,
        base: p[3],
        cents: p[4],
        stretch,
    }
}

/// The hardware of a whole patch, for versions of it that come later.
#[derive(Clone)]
pub(super) struct Place {
    pub seat: (Owner, Way),
    pub bay: Arc<Bay>,
}
impl Engine {
    /// Connect the modules that reach out of the computer. The mix is `lead`
    /// frames behind the song, and what comes into the patch is `late`.
    pub(in crate::audio) fn plug(
        &mut self,
        owner: Owner,
        way: Way,
        bay: &Arc<Bay>,
        lead: usize,
        late: usize,
    ) {
        for id in self.geared() {
            if let Some(hub) = bay.volts.find_at(owner, way, Seat::Node, id) {
                hub.hold(lead, late);
            }
            if let Some(way) = bay.find_at(owner, way, Seat::Node, id) {
                way.hold(late);
            }
        }
        self.settle_in(Some(Place {
            seat: (owner, way),
            bay: bay.clone(),
        }));
    }
}
