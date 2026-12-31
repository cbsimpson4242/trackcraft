// SPDX-License-Identifier: GPL-3.0-or-later
//! A voltage from outside that moves settings: an input of the audio device,
//! read as it is or by how loud it is. What comes in belongs to the mix that
//! was heard then, so it is late by what the queue to the speakers holds.
use super::*;
use crate::audio::exact::Exact;
use crate::audio::{
    io::{
        bay::{Bay, Loop},
        ports::MOST,
    },
    modular::dsp::flush,
    sound::Unit,
    BLOCK,
};
use crate::session::rate::Rate;
use std::sync::Arc;

pub(super) const SPECS: &[Spec] = &[
    lin("Input", 0., MOST as f32, 0., Unit::Jack).fixed(),
    pick("Reads", &["Voltage", "Level"], 0),
    lin("Gain", -16., 16., 1., Unit::Number),
    lin("Offset", -1., 1., 0., Unit::Percent),
    log("Smooth", 0.05, 5_000., 5., Unit::Ms),
    log("Fall", 1., 10_000., 200., Unit::Ms),
];
/// Position of the setting that says where it listens.
pub const INPUT: usize = 0;

/// Go on by the frames that were heard. `held` is where it stands.
pub(super) fn follow(p: &[f32], held: &mut f32, heard: &[f32], rate: Rate) -> f32 {
    let pole = |ms: f32| match ms < 0.0525 {
        true => 1.,
        false => 1. - (-1000. / (ms * rate.f32())).xexp(),
    };
    let (up, level) = (pole(p[4]), p[1] >= 0.5);
    let down = if level { pole(p[5]) } else { up };
    for x in heard {
        let x = if level { x.abs() } else { *x };
        let x = if x.is_finite() { x } else { 0. };
        *held = flush(*held + (x - *held) * if x > *held { up } else { down });
    }
    let low = if level { 0. } else { -1. };
    (*held * p[2] + p[3]).clamp(low, 1.)
}

/// Where one of these reads what comes in.
pub(super) struct Gauge {
    /// The modulator that it is for.
    pub id: u16,
    way: Option<Arc<Loop>>,
    began: u64,
    done: u64,
}
impl Gauge {
    pub fn new(id: u16) -> Self {
        Self {
            id,
            way: None,
            began: u64::MAX,
            done: 0,
        }
    }
    pub fn plug(&mut self, owner: Owner, chain: Way, bay: &Bay) {
        let seat = crate::audio::io::bay::Seat::Modulator;
        self.way = bay.find_at(owner, chain, seat, self.id);
        self.began = u64::MAX;
    }
    /// The next frames. Without a device there is silence.
    pub fn read(&mut self, out: &mut [f32]) {
        debug_assert!(out.len() <= BLOCK);
        let Some(way) = &self.way else {
            return out.fill(0.);
        };
        if way.now() != self.began {
            (self.began, self.done) = (way.now(), 0);
        }
        let from = self.began.wrapping_add(self.done);
        for (i, x) in out.iter_mut().enumerate() {
            *x = way.hear(from.wrapping_add(i as u64))[0];
        }
        self.done += out.len() as u64;
        way.heard(self.began.wrapping_add(self.done));
    }
}
