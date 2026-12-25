// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays a sequence as the arrangement reaches it, for instrument settings
//! that move along the timeline. The rendered audio cannot follow those, as
//! one bar of it may stand in many places. Everything else is the same sound:
//! with settings that stand still this gives what is in the rendered file.
//!
//! Prepared before playback, it does not allocate while it runs.
use super::*;
use crate::audio::automation::{tone, Line, Tone, Visit, TICK};

/// Longest span played at once.
const SPAN: usize = 256;
/// Most voices whose second oscillator is carried from span to span. Others
/// are worked out anew each time.
const CARRIED: usize = 256;

/// Phase of a second oscillator whose interval moves.
#[derive(Clone, Copy)]
struct Second {
    strike: usize,
    /// Timeline frame at which the sequence would begin.
    place: i64,
    /// Next frame of the sequence.
    next: u64,
    /// Phase at the start of the current tick, for the main phase `from`.
    base: f64,
    from: f64,
    rate: f64,
    used: bool,
}

pub struct Live {
    /// In order of attack, each with the last frame it can possibly reach.
    strikes: Vec<Strike>,
    /// The furthest frame any strike up to here can reach.
    reach: Vec<u64>,
    kind: Instrument,
    voice: Voice,
    source: Vec<f32>,
    root: u8,
    total: u64,
    /// In the order of `Tone`.
    tones: [Line; 5],
    /// Second sine, phase modulation and interval ratio on each frame.
    values: [[f32; 2]; SPAN],
    rates: [f64; SPAN],
    start: u64,
    seconds: Vec<Second>,
}
impl Live {
    pub fn new(t: &Track, tones: [Line; 5]) -> Result<Self> {
        let seq = t.sequence()?;
        let source = match seq.sample {
            Some(s) if seq.instrument == Instrument::Sampler => {
                read_frames(&t.media.path, seq.frames(), s.len)?
            }
            _ => vec![],
        };
        let total = seq.frames();
        let mut strikes: Vec<_> = seq
            .notes
            .iter()
            .map(|n| {
                let start = seq.frame(n.tick, t.lane.swing).min(total);
                let gate = seq.frame(n.tick + n.len, t.lane.swing).clamp(start, total);
                let stop = match seq.instrument {
                    Instrument::Drums => start + ringing(n.key, 4.),
                    _ => gate + RATE as u64 * 5,
                };
                Strike {
                    expression: n.expression,
                    start,
                    gate,
                    stop: stop.min(total),
                    key: n.key,
                    gain: n.velocity as f32 / 127.,
                }
            })
            .collect();
        strikes.sort_by_key(|s| s.start);
        let mut furthest = 0;
        let reach = strikes.iter().map(|s| {
            furthest = s.stop.max(furthest);
            furthest
        });
        Ok(Self {
            reach: reach.collect(),
            strikes,
            kind: seq.instrument,
            voice: t.lane.voice,
            source,
            root: seq.sample.map_or(60, |s| s.root),
            total,
            tones,
            values: [[0.; 2]; SPAN],
            rates: [1.; SPAN],
            start: 0,
            seconds: Vec::with_capacity(CARRIED),
        })
    }
    pub fn visit(&mut self, f: Visit) {
        self.tones.iter_mut().for_each(f);
    }
    fn plain(&self, t: Tone, frame: i64) -> f32 {
        tone(t, self.tones[t as usize].aim(frame.max(0) as u64)) as f32
    }
    fn ratio(&self, frame: i64) -> f64 {
        let frame = frame.max(0) as u64 | (TICK - 1);
        let semitones = tone(
            Tone::Interval,
            self.tones[Tone::Interval as usize].aim(frame),
        );
        (semitones / 12.).exp2()
    }
    /// Read the moving settings for the next frames of the timeline.
    pub fn begin(&mut self, start: u64, frames: usize) {
        self.start = start;
        self.seconds.retain_mut(|s| std::mem::take(&mut s.used));
        let mut last = None;
        for i in 0..frames.min(SPAN) {
            let frame = start + i as u64;
            let [mix, fm] = [Tone::SecondSine, Tone::PhaseMod]
                .map(|t| tone(t, self.tones[t as usize].at(frame)) as f32);
            self.values[i] = [mix, fm * 100.];
            let tick = frame | (TICK - 1);
            let rate = match last {
                Some((t, rate)) if t == tick => rate,
                _ => {
                    let v = self.tones[Tone::Interval as usize].at(tick);
                    (tone(Tone::Interval, v) / 12.).exp2()
                }
            };
            last = Some((tick, rate));
            self.rates[i] = rate;
        }
    }
    /// Phase of the second oscillator where a strike is first met.
    fn enter(&self, strike: usize, place: i64, pitch: &Pitch, at: u64) -> Second {
        let s = &self.strikes[strike];
        let phase = |at: u64| pitch.time(at - s.start).1 * pitch.delta;
        let mut out = Second {
            strike,
            place,
            next: at,
            base: 0.,
            from: 0.,
            rate: self.ratio(place + s.start as i64),
            used: true,
        };
        // The same ticks that playing up to here would have gone through.
        let mut here = place + s.start as i64;
        loop {
            here = (here.div_euclid(TICK as i64) + 1) * TICK as i64;
            let from = here - place;
            if from >= at as i64 {
                return out;
            }
            let now = phase(from as u64);
            out.base += (now - out.from) * out.rate;
            out.from = now;
            out.rate = self.ratio(here);
        }
    }
    /// Add the part of a clip that sounds from timeline frame `a` on to
    /// `dst`. False leaves it to the rendered file.
    pub fn mix(&mut self, clip: &Clip, a: u64, offset: u64, dst: &mut [f32]) -> bool {
        let frames = dst.len() / 2;
        let first = (a - self.start) as usize;
        let end = offset + frames as u64;
        if end > self.total || first + frames > SPAN {
            return false;
        }
        let place = a as i64 - offset as i64;
        let moving = !self.tones[Tone::Interval as usize].still();
        let mut out = [[0f32; 2]; SPAN];
        let mut k = self.strikes.partition_point(|s| s.start < end);
        while k > 0 && self.reach[k - 1] > offset {
            k -= 1;
            let s = &self.strikes[k];
            if s.stop <= offset {
                continue;
            }
            let onset = place + s.start as i64;
            let let_go = place + s.gate as i64;
            // Drums take their decay from where they are struck.
            let release = self.plain(
                Tone::Release,
                if self.kind == Instrument::Drums {
                    onset
                } else {
                    let_go
                },
            );
            let frames_of = |ms: f32| (ms * RATE as f32 / 1000.).round() as u64;
            let mut set = Setting {
                attack: frames_of(self.plain(Tone::Attack, onset)).max(48) as f32,
                release: frames_of(release).max(240) as f32,
                stretch: (release / 40.).clamp(0.25, 4.),
                mix: 0.,
                fm: 0.,
            };
            let pitch = Pitch::new(s, self.root);
            let stop = match self.kind {
                Instrument::Synth => s.gate + set.release as u64,
                Instrument::Drums => s.start + ringing(s.key, set.stretch),
                Instrument::Sampler => (s.gate + set.release as u64)
                    .min(s.start + ((self.source.len() / 2) as f64 / pitch.ratio).ceil() as u64),
            }
            .min(self.total);
            let (from, to) = (s.start.max(offset), stop.min(end));
            if from >= to {
                continue;
            }
            let carried = self
                .seconds
                .iter()
                .position(|x| (x.strike, x.place, x.next) == (k, place, from));
            let mut second = match carried {
                _ if !moving || self.kind != Instrument::Synth => None,
                Some(i) => Some(self.seconds[i]),
                None => Some(self.enter(k, place, &pitch, from)),
            };
            for at in from..to {
                let i = (at - offset) as usize;
                [set.mix, set.fm] = self.values[first + i];
                let rate = self.rates[first + i];
                if let Some(x) = &mut second {
                    if at > s.start && (place + at as i64).rem_euclid(TICK as i64) == 0 {
                        let now = pitch.time(at - s.start).1 * pitch.delta;
                        x.base += (now - x.from) * x.rate;
                        x.from = now;
                        x.rate = rate;
                    }
                }
                let turn = |phase: f64| match second {
                    Some(x) => x.base + (phase - x.from) * x.rate,
                    None => phase * rate,
                };
                let y = sound(
                    self.kind,
                    self.voice,
                    &self.source,
                    s,
                    stop,
                    &pitch,
                    set,
                    at,
                    turn,
                );
                out[i][0] += y[0];
                out[i][1] += y[1];
            }
            if let Some(mut x) = second {
                (x.next, x.used) = (to, true);
                match carried {
                    Some(i) => self.seconds[i] = x,
                    None if self.seconds.len() < CARRIED => self.seconds.push(x),
                    None => {}
                }
            }
        }
        for (i, (pair, y)) in dst.chunks_exact_mut(2).zip(&out).enumerate() {
            let at = offset + i as u64;
            let gain = tail(self.total, at) * clip.gain(at);
            pair[0] += y[0].tanh() * gain;
            pair[1] += y[1].tanh() * gain;
        }
        true
    }
}
