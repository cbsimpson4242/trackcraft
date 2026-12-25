// SPDX-License-Identifier: GPL-3.0-or-later
//! Instrument settings that move along the timeline, and a player for them.
//!
//! `Moving` holds the settings. `Tone` reads them for whoever plays the notes:
//! `Live` below for notes just as they are written, or the engine's own notes
//! for tracks with note effects, operators or groove.
//!
//! `Live` plays a sequence as the arrangement reaches it. The rendered audio
//! cannot follow moving settings, as one bar of it may stand in many places.
//! Everything else is the same sound: with settings that stand still this
//! gives what is in the rendered file. Prepared before playback, it does not
//! allocate while it runs.
use super::*;
use crate::audio::automation::{tone, Line, Tone as Setting, Visit, TICK};

/// Longest span played at once.
const SPAN: usize = 256;
/// Most voices whose second oscillator is carried from span to span. Others
/// are worked out anew each time.
const CARRIED: usize = 256;

fn frames_of(ms: f32) -> u64 {
    (ms * RATE as f32 / 1000.).round() as u64
}

/// Phase of a second oscillator whose interval moves.
#[derive(Clone, Copy)]
pub(crate) struct Second {
    /// Next frame of the note, counted as its attack is.
    pub next: u64,
    /// Phase at the start of the current tick, for the main phase `from`.
    pub base: f64,
    pub from: f64,
    pub rate: f64,
}
impl Second {
    /// Take up a new rate where a tick of the timeline begins.
    #[inline(always)]
    pub fn turn(&mut self, frame: i64, rate: f64, phase: impl FnOnce() -> f64) {
        if frame.rem_euclid(TICK as i64) == 0 {
            let now = phase();
            self.base += (now - self.from) * self.rate;
            (self.from, self.rate) = (now, rate);
        }
    }
}

/// The settings of a built-in instrument as curves on the timeline.
pub(crate) struct Moving {
    /// In the order of `Setting`.
    tones: [Line; 5],
    /// Second sine and phase modulation on each frame from `start`.
    values: [[f32; 2]; SPAN],
    /// Interval ratio on each frame.
    rates: [f64; SPAN],
    start: u64,
}
impl Moving {
    /// Longest release a curve can ask for, in frames.
    pub const RELEASE: u64 = RATE as u64 * 5;
    pub fn new(tones: [Line; 5]) -> Self {
        Self {
            tones,
            values: [[0.; 2]; SPAN],
            rates: [1.; SPAN],
            start: 0,
        }
    }
    pub fn visit(&mut self, f: Visit) {
        self.tones.iter_mut().for_each(f);
    }
    fn plain(&self, t: Setting, frame: i64) -> f32 {
        tone(t, self.tones[t as usize].aim(frame.max(0) as u64)) as f32
    }
    fn ratio(&self, frame: i64) -> f64 {
        let frame = frame.max(0) as u64 | (TICK - 1);
        let line = &self.tones[Setting::Interval as usize];
        (tone(Setting::Interval, line.aim(frame)) / 12.).exp2()
    }
    /// Attack in frames and the decay of drums for a note struck here.
    pub fn onset(&self, frame: i64) -> (f32, f32) {
        let attack = frames_of(self.plain(Setting::Attack, frame)).max(48);
        let stretch = self.plain(Setting::Release, frame) / 40.;
        (attack as f32, stretch.clamp(0.25, 4.))
    }
    /// Release in frames for a key that comes up here.
    pub fn release(&self, frame: i64) -> u64 {
        frames_of(self.plain(Setting::Release, frame)).max(240)
    }
    /// The interval moves, so the second oscillator has to be followed.
    pub fn turning(&self) -> bool {
        !self.tones[Setting::Interval as usize].still()
    }
    /// Second sine and phase modulation, and the interval's ratio, at one of
    /// the frames given to `begin`.
    #[inline(always)]
    pub fn here(&self, frame: i64) -> ([f32; 2], f64) {
        let i = (frame - self.start as i64) as usize;
        (self.values[i], self.rates[i])
    }
    /// Read the settings for the next frames of the timeline.
    pub fn begin(&mut self, start: u64, frames: usize) {
        self.start = start;
        let mut last = None;
        for i in 0..frames.min(SPAN) {
            let frame = start + i as u64;
            let [mix, fm] = [Setting::SecondSine, Setting::PhaseMod]
                .map(|t| tone(t, self.tones[t as usize].at(frame)) as f32);
            self.values[i] = [mix, fm * 100.];
            let tick = frame | (TICK - 1);
            let rate = match last {
                Some((t, rate)) if t == tick => rate,
                _ => {
                    let v = self.tones[Setting::Interval as usize].at(tick);
                    (tone(Setting::Interval, v) / 12.).exp2()
                }
            };
            last = Some((tick, rate));
            self.rates[i] = rate;
        }
    }
    /// Phase of the second oscillator where a note is first met. `place` is
    /// the timeline frame that notes count from.
    pub(super) fn enter(&self, s: &Strike, pitch: &Pitch, place: i64, at: u64) -> Second {
        let onset = place + s.start as i64;
        let mut out = Second {
            next: at,
            base: 0.,
            from: 0.,
            rate: self.ratio(onset),
        };
        // The same ticks that playing up to here would have gone through.
        let mut here = onset;
        loop {
            here = (here.div_euclid(TICK as i64) + 1) * TICK as i64;
            let from = here - place;
            if from >= at as i64 {
                return out;
            }
            let phase = || pitch.time(from as u64 - s.start).1 * pitch.delta;
            out.turn(here, self.ratio(here), phase);
        }
    }
}

/// Plays the notes of a track as they are written.
pub struct Live {
    /// In order of attack.
    strikes: Vec<Strike>,
    /// The furthest frame any strike up to here can reach.
    reach: Vec<u64>,
    /// Without its notes.
    seq: Sequence,
    voice: Voice,
    source: Vec<f32>,
    total: u64,
    moving: Moving,
    /// Strike, place and phase of voices being carried, and whether they were
    /// heard in this span.
    seconds: Vec<(usize, i64, Second, bool)>,
}
impl Live {
    pub fn new(t: &Track, tones: [Line; 5]) -> Result<Self> {
        let mut seq = t.sequence()?;
        let source = match seq.sample {
            Some(s) => t.media.samples(seq.frames(), s.len)?,
            None => vec![],
        };
        let total = seq.frames();
        let strikes = strikes(&seq, t.lane.voice, t.lane.swing, &source)?;
        seq.notes.clear();
        let mut furthest = 0;
        let reach = strikes.iter().map(|s| {
            let stop = match seq.instrument {
                Instrument::Drums => s.start + ringing(s.key, 4.),
                _ => s.gate + Moving::RELEASE,
            };
            furthest = stop.min(total).max(furthest);
            furthest
        });
        Ok(Self {
            reach: reach.collect(),
            strikes,
            seq,
            voice: t.lane.voice,
            source,
            total,
            moving: Moving::new(tones),
            seconds: Vec::with_capacity(CARRIED),
        })
    }
    pub fn visit(&mut self, f: Visit) {
        self.moving.visit(f);
    }
    /// Read the moving settings for the next frames of the timeline.
    pub fn begin(&mut self, start: u64, frames: usize) {
        self.moving.begin(start, frames);
        self.seconds.retain_mut(|s| std::mem::take(&mut s.3));
    }
    /// Add the part of a clip that sounds from timeline frame `a` on to
    /// `dst`. False leaves it to the rendered file.
    pub fn mix(&mut self, clip: &Clip, a: u64, offset: u64, dst: &mut [f32]) -> bool {
        let frames = dst.len() / 2;
        let end = offset + frames as u64;
        if end > self.total || (a - self.moving.start) as usize + frames > SPAN {
            return false;
        }
        let place = a as i64 - offset as i64;
        let tone = Tone::new(&self.seq, self.voice, &self.source);
        let tone = tone.moving(Some(&self.moving), place);
        let mut out = [[0f32; 2]; SPAN];
        let out = &mut out[..frames];
        let mut k = self.strikes.partition_point(|s| s.start < end);
        while k > 0 && self.reach[k - 1] > offset {
            k -= 1;
            let mut s = self.strikes[k];
            tone.onset(&mut s);
            tone.gate(&mut s);
            s.stop = s.stop.min(self.total);
            let carried = self.seconds.iter().position(|x| (x.0, x.1) == (k, place));
            let mut second = carried.map(|i| self.seconds[i].2);
            tone.carry(&s, offset, out, &mut second);
            // Only a voice that sounded here has come this far.
            if let Some(x) = second.filter(|x| x.next > offset) {
                match carried {
                    Some(i) => self.seconds[i] = (k, place, x, true),
                    None if self.seconds.len() < CARRIED => {
                        self.seconds.push((k, place, x, true));
                    }
                    None => {}
                }
            }
        }
        let [left, right] = clip.level.sides();
        for (i, (pair, y)) in dst.chunks_exact_mut(2).zip(out).enumerate() {
            let at = offset + i as u64;
            let gain = tail(&self.seq, at) * clip.gain(at);
            pair[0] += tone.bound(y[0]) * (gain * left);
            pair[1] += tone.bound(y[1]) * (gain * right);
        }
        true
    }
}
