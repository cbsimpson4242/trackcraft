// SPDX-License-Identifier: GPL-3.0-or-later
//! Light: the economical mode, for many clips at once.
//!
//! Long pieces of the source are copied as they are. Where the next one has to
//! come from somewhere else, its place is moved by a few milliseconds to where
//! the waveform is most like the one that ends. A thinned copy finds it
//! roughly, the source exactly. Pieces begin anew at every start, so attacks
//! are copies and stay in place.
use super::{
    cells::{Cell, Chart},
    pieces::{play, Piece, Tape},
    *,
};

/// Every size of this mode, from the rate alone. In frames.
#[derive(Clone, Copy)]
pub(super) struct Sizes {
    /// Between two chances to change the piece.
    hop: f64,
    /// Length of a blend, and how far a piece may be moved for it.
    blend: i64,
    search: i64,
    /// How far a piece may drift before it is replaced.
    drift: f64,
    /// Frames per frame of the thinned copy.
    thin: i64,
    pub before: f64,
    pub after: f64,
    /// Blend that leads into a start, and how much of one is not repeated.
    pub lead: f64,
    guard: f64,
    /// Shortest blend.
    short: f64,
    pub least: u64,
}
pub(super) fn sizes(rate: u32) -> Sizes {
    let ms = |x: f64| (x * rate as f64 / 1000.).round();
    Sizes {
        hop: ms(48.),
        blend: ms(12.) as i64,
        search: ms(11.) as i64,
        drift: ms(3.),
        thin: (rate / 8000).max(1) as i64,
        before: ms(1.),
        after: ms(25.),
        lead: ms(1.),
        guard: ms(12.),
        short: ms(1. / 3.),
        least: ms(50.) as u64,
    }
}

/// Finds the pieces of one cell, one after another.
pub(super) struct Finder<'a> {
    pub chart: &'a Chart,
    pub size: Sizes,
    /// The next pin where something starts.
    pin: usize,
    /// Thinned copies: of what ends, and of where it may go on.
    ends: Vec<f32>,
    goes: Vec<f32>,
}
impl<'a> Finder<'a> {
    pub fn new(chart: &'a Chart, size: Sizes) -> Self {
        Self {
            chart,
            size,
            pin: 0,
            ends: vec![],
            goes: vec![],
        }
    }
    /// The start before and the start after a pitched frame. The end of the
    /// cell always counts as one.
    fn around(&mut self, u: f64) -> ((f64, f64), (f64, f64)) {
        let pins = &self.chart.pins;
        let hit = |i: usize| i == 0 || i + 1 == pins.len() || pins[i].2;
        while self.pin + 1 < pins.len() {
            let next = (self.pin + 1..pins.len()).find(|i| hit(*i));
            match next.filter(|i| pins[*i].0 <= u && *i + 1 < pins.len()) {
                Some(i) => self.pin = i,
                None => break,
            }
        }
        let next = (self.pin + 1..pins.len()).find(|i| hit(*i));
        let place = |i: usize| (pins[i].0, pins[i].1 as f64);
        (place(self.pin), place(next.unwrap_or(pins.len() - 1)))
    }
    /// What follows `now`, no later than at the next start.
    pub fn next(&mut self, tape: &mut Tape, now: &Piece) -> Result<Option<Piece>> {
        let Sizes {
            hop, blend, lead, ..
        } = self.size;
        let half = blend as f64 / 2.;
        let (was, pin) = self.around(now.to + 1e-6);
        if now.to >= self.chart.end() {
            return Ok(None);
        }
        // By here the piece has come to the next start, which may be early.
        let far = pin.1 - lead - now.shift;
        let mut u = now.to + hop;
        loop {
            // In place already it comes there just in time.
            let forced = far < pin.0 - lead - 0.5 && u + half > far;
            let (from, to) = match forced {
                true => (far - (far - now.to).min(blend as f64), far),
                false => (u - half, u + half),
            };
            // The last change before a start leaves its blend some room.
            if to - from < self.size.short || !forced && to + lead * 2. >= pin.0 {
                break;
            }
            let ideal = self.chart.source(to) - to;
            if forced || (ideal - now.shift).abs() > self.size.drift {
                // Nothing of the next start may sound before it, nor of the
                // last one again.
                let most = pin.1 - lead - (to + hop).min(pin.0);
                let least = was.1 + self.size.guard - from;
                let found = self.pick(tape, (from, to), now.shift, ideal, (least, most))?;
                return Ok(Some(found));
            }
            u += hop;
        }
        let shift = pin.1 - pin.0;
        let from = (pin.0 - lead).max(now.to);
        let like = match shift == now.shift {
            true => 1.,
            false => {
                let at = |s: f64| (from + s).round() as i64;
                tape.alike(at(now.shift), at(shift), (lead as i64).max(8))?
            }
        };
        Ok(Some(Piece {
            from,
            to: pin.0,
            shift,
            like,
        }))
    }
    /// The piece near `ideal` that goes on best from one at `shift`, blended
    /// between two pitched frames.
    fn pick(
        &mut self,
        tape: &mut Tape,
        (from, to): (f64, f64),
        shift: f64,
        ideal: f64,
        (least, most): (f64, f64),
    ) -> Result<Piece> {
        let Sizes { search, thin, .. } = self.size;
        // Enough of both for a comparison, though the blend may be shorter.
        let blend = self.size.blend;
        // Whole frames away from the piece before, so copies stay copies.
        let offset = |s: f64| (s - shift).round() as i64;
        let middle = offset(ideal.clamp(least.min(most), most));
        let (lo, hi) = (
            (middle - search).max(offset(least.min(most))),
            (middle + search).min(offset(most)),
        );
        let hi = hi.max(lo);
        let zero = (from + shift).floor() as i64;
        tape.load(zero + lo.min(0) - thin, zero + hi.max(0) + blend + 2 * thin)?;
        let sum = |out: &mut Vec<f32>, x: &[f32]| {
            out.clear();
            for x in x.chunks_exact(thin as usize * 2) {
                let (mut a, mut b) = (0., 0.);
                for f in x.chunks_exact(2) {
                    a += f[0];
                    b += f[1];
                }
                out.extend([a, b]);
            }
        };
        sum(&mut self.ends, tape.get(zero, blend / thin * thin));
        let steps = (hi - lo) / thin;
        sum(
            &mut self.goes,
            tape.get(zero + lo, (blend / thin + steps + 1) * thin),
        );
        let mut best = (f32::MIN, middle.clamp(lo, hi));
        for i in 0..=steps {
            let at = &self.goes[i as usize * 2..][..self.ends.len()];
            // Of places as good, the one nearest to where it should be.
            let off = (lo + i * thin - middle) as f32 / search as f32;
            let s = similarity(&self.ends, at) * (1. - 0.02 * off * off);
            if s > best.0 {
                best = (s, lo + i * thin);
            }
        }
        let near = best.1;
        best.0 = f32::MIN;
        let what = tape.get(zero, blend);
        for d in (near - thin).max(lo)..=(near + thin).min(hi) {
            let s = similarity(what, tape.get(zero + d, blend));
            if s > best.0 {
                best = (s, d);
            }
        }
        let own = similarity(what, what);
        Ok(Piece {
            from,
            to,
            shift: shift + best.1 as f64,
            like: (best.0 / own.max(1e-9)).clamp(-1., 1.),
        })
    }
}

impl Renderer {
    pub(super) fn light(
        &mut self,
        recipe: &Recipe,
        cell: &Cell,
        emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let size = sizes(recipe.rate.hz());
        let chart = Chart::new(recipe, cell, size.before, size.after);
        let part = cell.part();
        let sinc = self.sincs.get(chart.clock.fastest());
        let mut tape = Tape::new(&mut self.feed, &part, sinc);
        let mut finder = Finder::new(&chart, size);
        let first = Piece {
            from: 0.,
            to: 0.,
            shift: 0.,
            like: 1.,
        };
        play(
            &mut tape,
            &chart.clock,
            part.len(),
            first,
            |tape, now| finder.next(tape, now),
            emit,
        )
    }
}
