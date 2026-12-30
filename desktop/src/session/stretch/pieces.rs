// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing a sound as pieces of its source, each at the source's own speed in
//! the pitched signal, one blended into the next.
use super::*;

/// Source that is played from `from` on, once it has replaced the piece before
/// at `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    /// Pitched frames of the blend.
    pub from: f64,
    pub to: f64,
    /// Source frame of the part less pitched frame.
    pub shift: f64,
    /// How alike the two are over the blend, from -1 to 1.
    pub like: f32,
}
/// Shares of what comes and of what goes, `w` into a blend. They keep the
/// level even whether the two are alike or strangers to each other.
pub(super) fn shares(w: f32, like: f32) -> (f32, f32) {
    let v = 1. - w;
    let g = 1. / (w * w + v * v + 2. * like * w * v).max(0.3).sqrt();
    (w * g, v * g)
}

/// The source of one part, and how to read it.
pub(super) struct Tape<'a> {
    source: Source<'a>,
    zero: i64,
    sinc: &'a Sinc,
}
impl<'a> Tape<'a> {
    pub fn new(feed: &'a mut Feed, part: &Part, sinc: &'a Sinc) -> Self {
        let zero = part.s.0 as i64;
        Self {
            source: Source {
                feed,
                base: zero,
                data: vec![],
            },
            zero,
            sinc,
        }
    }
    /// Have the frames of the part from `a` to `b` at hand.
    pub fn load(&mut self, a: i64, b: i64) -> Result<()> {
        self.source.load(self.zero + a, self.zero + b)
    }
    pub fn get(&self, from: i64, n: i64) -> &[f32] {
        self.source.get(self.zero + from, n)
    }
    /// How alike `n` frames at two places are, from -1 to 1.
    pub fn alike(&mut self, a: i64, b: i64, n: i64) -> Result<f32> {
        self.load(a.min(b), a.max(b) + n)?;
        let (x, y) = (self.get(a, n), self.get(b, n));
        let own = similarity(x, x);
        Ok((similarity(x, y) / own.max(1e-9)).clamp(-1., 1.))
    }
    /// Frames `from..from + n` of the part at `x`, which may lie between two.
    pub fn read(&self, data: &[f32], base: i64, x: f64) -> [f32; 2] {
        self.sinc.at(data, x - base as f64)
    }
    pub fn half(&self) -> i64 {
        self.sinc.half
    }
}

/// Play `first` and then whatever `next` says comes after a piece.
pub(super) fn play(
    tape: &mut Tape,
    clock: &Clock,
    len: u64,
    first: Piece,
    mut next: impl FnMut(&mut Tape, &Piece) -> Result<Option<Piece>>,
    mut emit: impl FnMut(&[f32]) -> Result<()>,
) -> Result<()> {
    let mut now = first;
    let mut then = next(tape, &now)?;
    let exact = clock.steady == Some(1.);
    let mut out: Vec<f32> = Vec::with_capacity(CHUNK * 2);
    let mut t = 0;
    while t < len {
        let u = clock.at(t as f64);
        while let Some(p) = then.filter(|p| u >= p.to) {
            now = p;
            then = next(tape, &now)?;
        }
        // Frames until something changes.
        let room = (CHUNK - out.len() / 2) as u64;
        let until = |u: f64| {
            let at = if exact { u } else { clock.when(u) };
            (at.ceil().max(0.) as u64).clamp(t + 1, len) - t
        };
        let coming = then.filter(|p| u >= p.from);
        let n = match (then, coming) {
            (_, Some(p)) => until(p.to),
            (Some(p), None) => until(p.from),
            _ => len - t,
        }
        .min(room);
        let last = clock.at((t + n - 1) as f64);
        // Both must be whole numbers for a plain copy.
        let whole = |p: &Piece| exact && p.shift.fract() == 0.;
        let (half, copy) = (tape.half(), whole(&now) && coming.is_none_or(|p| whole(&p)));
        let ends = |p: &Piece| {
            (
                (u + p.shift).floor() as i64 - half,
                (last + p.shift).floor() as i64 + half + 2,
            )
        };
        let (a, b) = ends(&now);
        let (c, d) = coming.map_or((a, b), |p| ends(&p));
        tape.load(a.min(c), b.max(d))?;
        let from = tape.get(a, b - a);
        match coming {
            None if copy => {
                let i = half as usize * 2;
                out.extend_from_slice(&from[i..i + n as usize * 2]);
            }
            None => {
                for i in 0..n {
                    let u = clock.at((t + i) as f64);
                    out.extend(tape.read(from, a, u + now.shift));
                }
            }
            Some(p) => {
                let to = tape.get(c, d - c);
                for i in 0..n {
                    let u = clock.at((t + i) as f64);
                    let (x, y) = if copy {
                        let k = (half + i as i64) as usize * 2;
                        ([from[k], from[k + 1]], [to[k], to[k + 1]])
                    } else {
                        (
                            tape.read(from, a, u + now.shift),
                            tape.read(to, c, u + p.shift),
                        )
                    };
                    let (v, w) = shares(ease(u, p.from, p.to), p.like);
                    out.extend([x[0] * w + y[0] * v, x[1] * w + y[1] * v]);
                }
            }
        }
        t += n;
        if out.len() == CHUNK * 2 || t == len {
            emit(&out)?;
            out.clear();
        }
    }
    Ok(())
}
