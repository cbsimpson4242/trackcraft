// SPDX-License-Identifier: GPL-3.0-or-later
//! The synth, drum kit and one-sample sampler from before the collection,
//! played by the same host. The sound comes from the code that renders them
//! into a track, so a preview matches it.
use super::{
    voices::{Layer, Mods, Sound as Voice, Start},
    Program, Wave,
};
use crate::session::rate::Rate;
use crate::session::{
    self,
    notefx::Cue,
    sequence::{Instrument, Sequence, Strike, Tone},
};

#[derive(Clone)]
pub struct Set {
    seq: Sequence,
    voice: session::Voice,
    rate: Rate,
}
impl Set {
    pub fn new(seq: &Sequence, voice: session::Voice, rate: Rate) -> Self {
        let mut seq = seq.clone();
        seq.notes.clear();
        // Fades need to know where a note ends. A live one does not.
        seq.inside = false;
        Self { seq, voice, rate }
    }
    fn tone<'a>(&'a self, wave: &'a [f32]) -> Tone<'a> {
        Tone::new(&self.seq, self.voice, wave, self.rate)
    }
    pub fn tail(&self, wave: &Wave) -> u64 {
        self.tone(wave).ring()
    }
    pub fn layer(&self, wave: &Wave, key: u8) -> Layer {
        let tone = self.tone(wave);
        let once = self.seq.instrument == Instrument::Drums;
        Layer {
            once,
            most: match self.seq.instrument {
                Instrument::Synth => u64::MAX,
                _ => tone.strike(&cue(key, 127)).stop,
            },
            ring: tone.ring(),
            ..Layer::default()
        }
    }
}
fn cue(key: u8, velocity: u8) -> Cue {
    Cue {
        frame: 0,
        id: 0,
        on: true,
        key,
        velocity,
        expression: Default::default(),
        until: None,
        glide: 1,
        channel: 0,
    }
}

#[derive(Clone)]
pub struct Sound {
    strike: Strike,
    at: u64,
    level: f32,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        let velocity = (s.velocity * 127.).round() as u8;
        Self {
            strike: set.tone(&p.waves[0]).strike(&cue(s.key, velocity)),
            at: 0,
            level: 1.,
        }
    }
    fn release(&mut self, set: &Set, p: &Program) {
        set.tone(&p.waves[0]).release(&mut self.strike, self.at);
    }
    fn look(&mut self, _: &Set, _: &Program, m: &Mods) {
        self.strike.bend(self.at, m.pitch - m.key as f32);
        self.level = 1. + m.pressure;
    }
    fn render(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]]) {
        let tone = set.tone(&p.waves[0]);
        tone.add(&self.strike, self.at, out);
        if self.level != 1. {
            out.iter_mut().for_each(|y| *y = y.map(|x| x * self.level));
        }
        self.at += out.len() as u64;
    }
}
