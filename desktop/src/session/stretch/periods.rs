// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice: for one voice, sung, spoken or played.
//!
//! Where the source has a pitch, every period of it is taken by itself, two
//! periods long and faded at both ends, and laid down again at the distance
//! that the new pitch asks for: repeated or left out for time, closer or
//! further apart for pitch. What one period sounds like stays, so resonances
//! stay too, unless they are moved by reading the periods faster or slower.
//! Breath, consonants and pauses have no periods. Long pieces of them are
//! copied and blended, as in Light, and so are the first moments of an attack.
use super::{
    cells::Chart,
    pieces::{shares, Piece, Tape},
    tracker::{Mark, Voice},
    *,
};
use crate::audio::exact::Exact;

/// Every size of this mode, from the rate alone. In frames.
#[derive(Clone, Copy)]
pub(super) struct Sizes {
    before: f64,
    after: f64,
    pub lead: f64,
    /// What a period reaches at least.
    pub room: f64,
    pub least: u64,
}
pub(super) fn sizes(rate: u32) -> Sizes {
    let ms = |x: f64| (x * rate as f64 / 1000.).round();
    Sizes {
        before: ms(1.),
        after: ms(20.),
        lead: ms(1.),
        room: ms(1. / 6.),
        least: ms(50.) as u64,
    }
}
pub(super) fn least(rate: u32) -> u64 {
    sizes(rate).least
}

/// Frames before and after a start that stay as they are.
pub(super) fn calm(rate: u32) -> (f64, f64) {
    let size = sizes(rate);
    (size.before, size.after)
}
/// The fastest that the periods of a part are read.
pub(super) fn fastest(recipe: &Recipe, part: &Part) -> f64 {
    match recipe.shaped(part) {
        true => 2f64.xpowf((recipe.formant as f64 / 1200.).max(0.) + 1.),
        false => 1.,
    }
}

/// A piece of the source laid down in the part. Times are frames of the part.
#[derive(Clone, Copy, Debug)]
pub(super) struct Grain {
    /// This source frame of the part sounds at this time.
    pub source: f64,
    pub at: f64,
    /// Source frames per frame.
    pub rate: f64,
    /// It comes in over the first pair and goes over the second.
    pub rise: (f64, f64),
    pub fall: (f64, f64),
    /// How alike it is to what it replaces, and to what replaces it.
    pub like: (f32, f32),
    pub gain: f32,
}
impl Grain {
    /// A copy that sounds from a piece on until a time.
    pub fn copy(p: &Piece, until: f64, like: f32) -> Self {
        Self {
            source: p.to + p.shift,
            at: p.to,
            rate: 1.,
            rise: (p.from, p.to),
            fall: (until, until),
            like: (like, 1.),
            gain: 1.,
        }
    }
    pub fn weight(&self, t: f64) -> f32 {
        let up = |(a, b): (f64, f64), like: f32| {
            let w = ease(t, a, b);
            // Where nothing else sounds, the plain shape.
            shares(w, like).0
        };
        if t < self.rise.1 {
            up(self.rise, self.like.0) * self.gain
        } else if t > self.fall.0 {
            let w = 1. - ease(t, self.fall.0, self.fall.1);
            shares(w, self.like.1).0 * self.gain
        } else {
            self.gain
        }
    }
    pub fn place(&self, t: f64) -> f64 {
        self.source + (t - self.at) * self.rate
    }
}

/// The time at which a source frame sounds.
pub(super) fn when(chart: &Chart, s: f64) -> f64 {
    let map = &chart.map;
    let i = map.partition_point(|p| p.1 <= s).clamp(1, map.len() - 1);
    let (a, b) = (map[i - 1], map[i]);
    a.0 + (s - a.1) * (b.0 - a.0) / (b.1 - a.1)
}
/// What to do between two starts.
pub(super) struct Planner<'a> {
    pub recipe: &'a Recipe,
    pub chart: &'a Chart,
    pub zero: f64,
    /// Resonances are moved somewhere in this cell.
    pub shaped: bool,
    pub room: f64,
}
/// Whole sixty-fourths, so that the same sound elsewhere is the same.
fn fine(x: f64) -> f64 {
    (x * 64.).round() / 64.
}
impl Planner<'_> {
    fn ratio(&self, s: f64) -> f64 {
        2f64.xpowf(self.recipe.cents_at(self.zero + s) / 1200.)
    }
    /// The source frame at a time, and the period nearest to it.
    fn near(&self, marks: &[Mark], t: f64) -> (f64, Mark) {
        let s = self.chart.source(t);
        let i = marks.partition_point(|m| m.at < s).min(marks.len() - 1);
        match i.checked_sub(1).map(|i| marks[i]) {
            Some(a) if s - a.at <= marks[i].at - s => (s, a),
            _ => (s, marks[i]),
        }
    }
    fn step(&self, marks: &[Mark], t: f64) -> f64 {
        let (s, mark) = self.near(marks, t);
        mark.period / self.ratio(s)
    }
    /// The times at which the periods of a voiced run are laid down, whose
    /// marks lie between two times. Goes on where it was, by up to `most` of
    /// them, and tells whether those were the last.
    pub fn times(
        &self,
        marks: &[Mark],
        (t0, t1): (f64, f64),
        out: &mut Vec<f64>,
        most: usize,
    ) -> bool {
        // From the start on. Backwards it is the end that has to be in place.
        let ahead = self.recipe.mirror.is_none();
        for _ in 0..most {
            let t = match out.last() {
                None => fine(if ahead { t0 } else { t1 }),
                Some(&t) if ahead => fine(t + self.step(marks, t)),
                Some(&t) => fine(t - self.step(marks, t)),
            };
            let inside = match ahead {
                true => t <= t1 + 1e-6,
                false => t >= t0 - 1e-6,
            };
            if !inside {
                if !ahead {
                    out.reverse();
                }
                return true;
            }
            out.push(t);
        }
        false
    }
    /// The period at the `i`th of those times. Nothing may sound from the
    /// source before `least` or beyond `most`.
    pub fn sing(
        &self,
        marks: &[Mark],
        times: &[f64],
        i: usize,
        (least, most): (f64, f64),
    ) -> Grain {
        let t = times[i];
        let (s, near) = self.near(marks, t);
        let step = times
            .get(i + 1)
            .map_or_else(|| self.step(marks, t), |next| next - t);
        let rate = match self.shaped {
            true => self.recipe.shape_at(self.zero + s),
            false => 1.,
        };
        // How far the period reaches either way, at the speed it is read.
        let far = near.period / rate.min(1.);
        let last = i.checked_sub(1).map(|i| times[i]);
        let back = last.map_or(far, |l| t - l).min(far);
        let back = back.min((near.at - least).max(self.room) / rate);
        let on = step.min(far).min((most - near.at).max(self.room) / rate);
        Grain {
            source: near.at,
            at: t,
            rate,
            rise: (t - back, t),
            fall: (t, t + on),
            like: (1., 1.),
            // Periods further apart are fewer: keep the loudness.
            gain: ((step / far) as f32).max(1.).sqrt(),
        }
    }
}

/// The marks of a voice in a cell, as its clip sees them.
pub(super) fn seen(
    voice: &Voice,
    mirror: Option<u64>,
    (a, b): (f64, f64),
) -> Vec<Vec<Mark>> {
    let mut out: Vec<Vec<Mark>> = vec![];
    for run in &voice.runs {
        let marks: Vec<Mark> = match mirror {
            None => run.clone(),
            Some(m) => run
                .iter()
                .rev()
                .map(|k| Mark {
                    at: m as f64 - 1. - k.at,
                    period: k.period,
                })
                .collect(),
        };
        let own: Vec<Mark> = marks
            .iter()
            .filter(|k| k.at >= a && k.at < b)
            .map(|k| Mark {
                at: k.at - a,
                period: k.period,
            })
            .collect();
        if !own.is_empty() {
            out.push(own);
        }
    }
    if mirror.is_some() {
        out.reverse();
    }
    out
}
pub(super) fn alike(tape: &mut Tape, a: f64, b: f64, n: f64) -> Result<f32> {
    match n as i64 / 4 * 4 {
        0..8 => Ok(1.),
        n => tape.alike(a.round() as i64, b.round() as i64, n),
    }
}
/// How alike a piece is to the grain it takes over from.
pub(super) fn join(tape: &mut Tape, last: Option<&Grain>, to: &Piece) -> Result<f32> {
    match last {
        Some(g) => alike(tape, g.place(to.from), to.from + to.shift, to.to - to.from),
        None => Ok(1.),
    }
}
