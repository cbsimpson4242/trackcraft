// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Tuner module knows: the last stretch of what it hears, and the
//! pitch in it. The search is the one that the tuner among the effects does.
use crate::audio::exact::Exact;
use crate::{audio::sound::pitch::Finder, session::rate::Rate};

/// Frames that are looked at together, and between two looks: more of them at
/// higher rates.
const LOOK: usize = 4096;
const HOP: usize = 1024;
/// Middle C, which is pitch zero.
const C4: f32 = super::run::MIDDLE_C;
/// How much of it has to repeat for it to count.
const SURE: f32 = 0.8;

pub(super) struct Tuner {
    finder: Finder,
    past: Box<[f32]>,
    hop: usize,
    at: usize,
    wait: usize,
    /// Frames of a higher rate that wait to become one.
    sum: f32,
    part: usize,
    /// The pitch in octaves from middle C, which stays when the sound ends.
    heard: Option<f32>,
    found: bool,
}
impl Tuner {
    pub fn new(rate: Rate) -> Self {
        let (look, hop) = (LOOK * rate.fold(), HOP * rate.fold());
        Self {
            finder: Finder::new(look, rate),
            past: vec![0.; look].into(),
            hop,
            at: 0,
            wait: hop,
            sum: 0.,
            part: 0,
            heard: None,
            found: false,
        }
    }
    pub fn reset(&mut self) {
        self.past.fill(0.);
        (self.at, self.wait, self.sum, self.part) = (0, self.hop, 0., 0);
        (self.heard, self.found) = (None, false);
    }
    pub fn copy(&mut self, old: &Self) {
        self.past.copy_from_slice(&old.past);
        (self.at, self.wait) = (old.at, old.wait);
        (self.sum, self.part) = (old.sum, old.part);
        (self.heard, self.found) = (old.heard, old.found);
    }
    /// One frame, of which `times` make one at the rate of the program.
    pub fn hear(&mut self, x: f32, times: usize, lowest: f32) {
        self.sum += x;
        self.part += 1;
        if self.part < times {
            return;
        }
        self.past[self.at] = self.sum / times as f32;
        (self.sum, self.part) = (0., 0);
        let look = self.past.len();
        self.at = (self.at + 1) % look;
        self.wait -= 1;
        if self.wait > 0 {
            return;
        }
        self.wait = self.hop;
        let (past, at) = (&self.past, self.at);
        let found = self
            .finder
            .find(|i| past[(at + i) % look], lowest, 5000.)
            .filter(|f| f.sure > SURE);
        self.found = found.is_some();
        if let Some(f) = found {
            let new = (f.hz / C4).xlog2();
            // Steady while a note lasts, at once where another one begins.
            self.heard = Some(match self.heard {
                Some(old) if (new - old).abs() < 0.5 / 12. => old + (new - old) * 0.4,
                _ => new,
            });
        }
    }
    /// The pitch, how far it is from the nearest note with half a semitone as
    /// one, and whether there is any now.
    pub fn tell(&self, reference: f32) -> (f32, f32, f32) {
        let Some(pitch) = self.heard else {
            return (0., 0., 0.);
        };
        let cents = nearest(pitch, reference).1;
        (pitch, cents / 50., f32::from(u8::from(self.found)))
    }
}
/// The nearest key and how many cents a pitch is above it, where A4 has so many
/// hertz.
pub fn nearest(pitch: f32, reference: f32) -> (i32, f32) {
    let key = 60. + 12. * (pitch - (reference / 440.).xlog2());
    let near = key.round();
    (near as i32, (key - near) * 100.)
}
