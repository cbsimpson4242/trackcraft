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
    cells::{Cell, Chart},
    pieces::{shares, Piece, Tape},
    similar::{self, Finder},
    tracker::{Mark, Voice},
    *,
};
use crate::audio::exact::Exact;

/// Every size of this mode, from the rate alone. In frames.
struct Sizes {
    before: f64,
    after: f64,
    lead: f64,
    /// What a period reaches at least.
    room: f64,
    pub least: u64,
}
fn sizes(rate: u32) -> Sizes {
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

/// A piece of the source laid down in the part. Times are frames of the part.
#[derive(Clone, Copy, Debug)]
struct Grain {
    /// This source frame of the part sounds at this time.
    source: f64,
    at: f64,
    /// Source frames per frame.
    rate: f64,
    /// It comes in over the first pair and goes over the second.
    rise: (f64, f64),
    fall: (f64, f64),
    /// How alike it is to what it replaces, and to what replaces it.
    like: (f32, f32),
    gain: f32,
}
impl Grain {
    fn weight(&self, t: f64) -> f32 {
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
    fn place(&self, t: f64) -> f64 {
        self.source + (t - self.at) * self.rate
    }
}

/// What to do between two starts.
struct Planner<'a> {
    recipe: &'a Recipe,
    chart: &'a Chart,
    zero: f64,
    /// Resonances are moved somewhere in this cell.
    shaped: bool,
    room: f64,
    out: Vec<Grain>,
}
impl Planner<'_> {
    fn ratio(&self, s: f64) -> f64 {
        2f64.xpowf(self.recipe.cents_at(self.zero + s) / 1200.)
    }
    /// The time at which a source frame sounds.
    fn when(&self, s: f64) -> f64 {
        let map = &self.chart.map;
        let i = map.partition_point(|p| p.1 <= s).clamp(1, map.len() - 1);
        let (a, b) = (map[i - 1], map[i]);
        a.0 + (s - a.1) * (b.0 - a.0) / (b.1 - a.1)
    }
    /// Lay down the periods of a voiced run whose marks lie between two times.
    /// Nothing may sound from the source before `least` or beyond `most`.
    fn sing(&mut self, marks: &[Mark], (t0, t1): (f64, f64), (least, most): (f64, f64)) {
        // Whole sixty-fourths, so that the same sound elsewhere is the same.
        let fine = |x: f64| (x * 64.).round() / 64.;
        let near = |t: f64| {
            let s = self.chart.source(t);
            let i = marks.partition_point(|m| m.at < s).min(marks.len() - 1);
            match i.checked_sub(1).map(|i| marks[i]) {
                Some(a) if s - a.at <= marks[i].at - s => (s, a),
                _ => (s, marks[i]),
            }
        };
        let step = |t: f64| {
            let (s, mark) = near(t);
            mark.period / self.ratio(s)
        };
        // From the start on. Backwards it is the end that has to be in place.
        let mut times = vec![];
        if self.recipe.mirror.is_none() {
            let mut t = fine(t0);
            while t <= t1 + 1e-6 {
                times.push(t);
                t = fine(t + step(t));
            }
        } else {
            let mut t = fine(t1);
            while t >= t0 - 1e-6 {
                times.push(t);
                t = fine(t - step(t));
            }
            times.reverse();
        }
        let mut last: Option<f64> = None;
        let mut sung = vec![];
        for (i, &t) in times.iter().enumerate() {
            let (s, near) = near(t);
            let step = times.get(i + 1).map_or_else(|| step(t), |next| next - t);
            let rate = match self.shaped {
                true => self.recipe.shape_at(self.zero + s),
                false => 1.,
            };
            // How far the period reaches either way, at the speed it is read.
            let far = near.period / rate.min(1.);
            let back = last.map_or(far, |l| t - l).min(far);
            let back = back.min((near.at - least).max(self.room) / rate);
            let on = step.min(far).min((most - near.at).max(self.room) / rate);
            sung.push(Grain {
                source: near.at,
                at: t,
                rate,
                rise: (t - back, t),
                fall: (t, t + on),
                like: (1., 1.),
                // Periods further apart are fewer: keep the loudness.
                gain: ((step / far) as f32).max(1.).sqrt(),
            });
            last = Some(t);
        }
        let own = self.out.len();
        self.out.extend(sung);
        // Neighbours share one blend.
        for i in own + 1..self.out.len() {
            let from = self.out[i - 1].fall;
            let to = &mut self.out[i];
            if from.1 >= to.at - 1e-6 {
                to.rise = (from.0.max(to.rise.0), to.at);
                self.out[i - 1].fall = self.out[i].rise;
            }
        }
    }
}

impl Renderer {
    pub(super) fn voice(
        &mut self,
        recipe: &Recipe,
        cell: &Cell,
        voice: &Voice,
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let size = sizes(recipe.rate.hz());
        let part = cell.part();
        let (span, zero) = (part.span() as f64, part.s.0 as f64);
        // Pitch does not change how fast the source goes by.
        let clock = Clock {
            table: vec![],
            len: part.len(),
            steady: Some(1.),
        };
        let chart = Chart::with(clock, recipe, cell, size.before, size.after);
        let runs = seen(voice, recipe.mirror, (zero, zero + span));
        let shaped = recipe.shaped(&part);
        let fastest = match shaped {
            true => 2f64.xpowf((recipe.formant as f64 / 1200.).max(0.) + 1.),
            false => 1.,
        };
        let sinc = self.sincs.get(fastest);
        let mut tape = Tape::new(&mut self.feed, &part, sinc);
        let light = similar::sizes(recipe.rate.hz());
        let mut finder = Finder::new(&chart, light);

        let mut plan = Planner {
            recipe,
            chart: &chart,
            zero,
            shaped,
            room: size.room,
            out: vec![],
        };
        let lead = size.lead;
        let starts: Vec<(f64, f64)> = chart
            .pins
            .iter()
            .enumerate()
            .filter(|(i, p)| p.2 || *i == 0 || i + 1 == chart.pins.len())
            .map(|(_, p)| (p.0, p.1 as f64))
            .collect();
        for w in starts.windows(2) {
            ensure!(!progress.cancelled(), "Cancelled. Nothing changed");
            let ((t0, s0), (t1, s1)) = (w[0], w[1]);
            // The copy that everything between voiced runs goes on from.
            let mut now = Piece {
                from: t0 - lead,
                to: t0,
                shift: s0 - t0,
                like: 1.,
            };
            let mut like = join(&mut tape, plan.out.last(), &now)?;
            // Take over from what sounded before this start.
            if let Some(g) = plan.out.last_mut() {
                g.fall = (t0 - lead, t0);
                g.like.1 = like;
            }
            let mut begun = false;
            // The last period goes on as a copy, which has to find its way out
            // before the next start.
            let last_mark = s1 - lead * 2.;
            // Backwards the loud end of what was before lies just behind.
            let (first_mark, least) = match recipe.mirror {
                None => (s0, f64::MIN),
                Some(_) => (s0 + lead * 2., s0 + lead * 1.4),
            };
            for run in &runs {
                let inside: Vec<Mark> = run
                    .iter()
                    .filter(|m| m.at >= first_mark && m.at < last_mark)
                    .copied()
                    .collect();
                if inside.len() < 3 {
                    continue;
                }
                let (first, last) = (inside[0], inside[inside.len() - 1]);
                let (a, b) = (plan.when(first.at), plan.when(last.at));
                // Copies up to the first period.
                let enter = (a - first.period).max(now.to.max(t0)).min(a - 1.);
                copies(
                    &mut plan.out,
                    &mut tape,
                    &mut finder,
                    &mut now,
                    like,
                    enter,
                    begun,
                )?;
                let i = plan.out.len();
                plan.sing(&inside, (a, b), (least, s1 - lead * 1.4));
                if plan.out.len() == i {
                    continue;
                }
                let g = &mut plan.out[i];
                g.rise = (enter, g.at);
                let known = if (g.source - g.at - now.shift).abs() < 0.02 {
                    1.
                } else {
                    alike(&mut tape, enter + now.shift, g.place(enter), g.at - enter)?
                };
                g.like.0 = known;
                if let Some(before) = plan.out[..i].last_mut() {
                    before.fall = (enter, a);
                    before.like.1 = known;
                }
                // The last period plays on as a copy.
                let g = plan.out.len() - 1;
                let end = plan.out[g];
                begun = end.rate == 1.;
                if begun {
                    plan.out[g].gain = end.gain.min(1.);
                }
                now = Piece {
                    from: end.at,
                    to: if begun { end.at } else { end.fall.1 },
                    shift: end.source - end.at,
                    like: 1.,
                };
                like = 1.;
            }
            copies(
                &mut plan.out,
                &mut tape,
                &mut finder,
                &mut now,
                like,
                t1,
                begun,
            )?;
        }
        let grains = plan.out;

        // Put them down.
        let mut out = vec![0f32; CHUNK * 2];
        let mut first = 0;
        for t in (0..part.len()).step_by(CHUNK) {
            let n = (part.len() - t).min(CHUNK as u64) as usize;
            let (a, b) = (t as f64, (t + n as u64) as f64);
            out[..n * 2].fill(0.);
            while grains.get(first).is_some_and(|g| g.fall.1 <= a) {
                first += 1;
            }
            for g in &grains[first..] {
                if g.rise.0 >= b {
                    break;
                }
                let (x, y) = (g.rise.0.max(a), g.fall.1.min(b));
                if x >= y {
                    continue;
                }
                let (i, j) = ((x - a).ceil() as usize, ((y - a).ceil() as usize).min(n));
                let half = tape.half();
                let from = g.place(a + i as f64).floor() as i64 - half;
                let to = g.place(a + j as f64).floor() as i64 + half + 2;
                tape.load(from, to)?;
                let data = tape.get(from, to - from);
                let whole = g.rate == 1. && (g.source - g.at).fract() == 0.;
                for k in i..j {
                    let t = a + k as f64;
                    let x = g.place(t);
                    let v = if whole {
                        let i = (x.round() as i64 - from) as usize * 2;
                        [data[i], data[i + 1]]
                    } else {
                        tape.read(data, from, x)
                    };
                    let w = g.weight(t);
                    out[k * 2] += v[0] * w;
                    out[k * 2 + 1] += v[1] * w;
                }
            }
            emit(&out[..n * 2])?;
        }
        Ok(())
    }
}

/// The marks of a voice in a cell, as its clip sees them.
fn seen(voice: &Voice, mirror: Option<u64>, (a, b): (f64, f64)) -> Vec<Vec<Mark>> {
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
fn alike(tape: &mut Tape, a: f64, b: f64, n: f64) -> Result<f32> {
    match n as i64 / 4 * 4 {
        0..8 => Ok(1.),
        n => tape.alike(a.round() as i64, b.round() as i64, n),
    }
}
/// How alike a piece is to the grain it takes over from.
fn join(tape: &mut Tape, last: Option<&Grain>, to: &Piece) -> Result<f32> {
    match last {
        Some(g) => alike(tape, g.place(to.from), to.from + to.shift, to.to - to.from),
        None => Ok(1.),
    }
}
/// Lay down copies from `now` on, until just before `until`.
#[allow(clippy::too_many_arguments)]
fn copies(
    out: &mut Vec<Grain>,
    tape: &mut Tape,
    finder: &mut Finder,
    now: &mut Piece,
    like: f32,
    until: f64,
    begun: bool,
) -> Result<()> {
    // The grain that plays on after a voiced run is there already.
    if !(begun && now.from == now.to) {
        out.push(Grain {
            source: now.to + now.shift,
            at: now.to,
            rate: 1.,
            rise: (now.from, now.to),
            fall: (until, until),
            like: (like, 1.),
            gain: 1.,
        });
    } else if let Some(g) = out.last_mut() {
        g.fall = (until, until);
    }
    while let Some(p) = finder.next(tape, now)? {
        if p.to >= until - 1. {
            break;
        }
        if let Some(g) = out.last_mut() {
            g.fall = (p.from, p.to);
            g.like.1 = p.like;
        }
        out.push(Grain {
            source: p.to + p.shift,
            at: p.to,
            rate: 1.,
            rise: (p.from, p.to),
            fall: (until, until),
            like: (p.like, 1.),
            gain: 1.,
        });
        *now = p;
    }
    Ok(())
}
