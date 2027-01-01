// SPDX-License-Identifier: GPL-3.0-or-later
//! Light and Cycle: pieces of the source at its own speed in the pitched
//! signal, one blended into the next.
use super::{
    super::{
        cyclic,
        pieces::{shares, Piece, Tape},
        similar::{self, Finder},
    },
    *,
};

/// Frames until something changes, all read in one way.
#[derive(Clone, Copy)]
struct Stretch {
    to: u64,
    /// The first source frames that the two places need, which places are
    /// counted from.
    from: [i64; 2],
    coming: Option<Piece>,
    /// Both are whole numbers, so nothing lies between two frames.
    copy: bool,
}
pub struct Laid {
    part: usize,
    sinc: &'static Sinc,
    /// For the search, and for the two places that are read.
    look: [Slide; 2],
    slides: [Slide; 2],
    finder: Finder,
    now: Piece,
    then: Option<Piece>,
    begun: bool,
    t: u64,
    /// The frame that is wanted first. Pieces before it are only looked for.
    first: u64,
    len: u64,
    zero: i64,
    run: Option<Stretch>,
}
/// The most source frames that a search compares.
fn widest(s: &Score, i: usize) -> usize {
    let hz = s.recipe.rate.hz();
    let search = similar::sizes(hz).widest();
    match s.recipe.style.mode {
        Mode::Cycle => search.max(cyclic::widest(&s.recipe, &s.parts[i])),
        _ => search,
    }
}
impl Laid {
    pub fn new<'a>(all: impl Iterator<Item = (&'a Score, usize)> + Clone) -> Self {
        let clocks = all.clone().filter_map(|(s, i)| s.aids[i].chart.as_ref());
        clocks.for_each(|c| ready(kernel(c.clock.fastest())));
        let most = all.clone().map(|(s, i)| widest(s, i)).max().unwrap_or(0);
        let hz = all.map(|(s, _)| s.recipe.rate.hz()).max().unwrap_or(0);
        Self {
            part: 0,
            sinc: kernel(1.),
            look: [Slide::new(most), Slide::new(most)],
            slides: [Slide::new(LAY), Slide::new(LAY)],
            finder: Finder::new(similar::sizes(hz)),
            now: Piece::default(),
            then: None,
            begun: false,
            t: 0,
            first: 0,
            len: 0,
            zero: 0,
            run: None,
        }
    }
    fn find(&mut self, score: &Score, feed: &mut Feed) -> Result<()> {
        let Some(chart) = &score.aids[self.part].chart else {
            bail!("Missing cell");
        };
        let mut tape = Tape::new(feed, &mut self.look, self.zero);
        self.then = match score.recipe.style.mode {
            Mode::Cycle => {
                let part = &score.parts[self.part];
                cyclic::next((&score.recipe, part, chart), &mut tape, &self.now)?
            }
            _ => self.finder.next(chart, &mut tape, &self.now)?,
        };
        Ok(())
    }
}
impl Work for Laid {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let part = &score.parts[i];
        self.part = i;
        self.len = part.len();
        self.zero = part.s.0 as i64;
        let from = from.min(self.len);
        self.first = from - from % CHUNK as u64;
        self.t = self.first;
        if let Some(c) = &score.aids[i].chart {
            self.sinc = kernel(c.clock.fastest());
        }
        self.finder.again(similar::sizes(score.recipe.rate.hz()));
        self.look.iter_mut().for_each(Slide::clear);
        self.slides.iter_mut().for_each(Slide::clear);
        self.now = Piece::default();
        (self.then, self.run, self.begun) = (None, None, false);
        self.first
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        if self.t == self.len {
            return Ok(Done::All);
        }
        if !self.begun {
            self.begun = true;
            self.find(score, feed)?;
            return Ok(Done::More);
        }
        let Some(chart) = &score.aids[self.part].chart else {
            bail!("Missing cell");
        };
        let clock = &chart.clock;
        let exact = clock.steady == Some(1.);
        let run = match self.run {
            Some(run) => run,
            None => {
                let t = self.t;
                let u = clock.at(t as f64);
                if let Some(p) = self.then.filter(|p| u >= p.to) {
                    self.now = p;
                    self.find(score, feed)?;
                    return Ok(Done::More);
                }
                let room = CHUNK as u64 - t % CHUNK as u64;
                let until = |u: f64| {
                    let at = if exact { u } else { clock.when(u) };
                    (at.ceil().max(0.) as u64).clamp(t + 1, self.len) - t
                };
                let coming = self.then.filter(|p| u >= p.from);
                let n = match (self.then, coming) {
                    (_, Some(p)) => until(p.to),
                    (Some(p), None) => until(p.from),
                    _ => self.len - t,
                };
                let whole = |p: &Piece| exact && p.shift.fract() == 0.;
                let from = |p: &Piece| (u + p.shift).floor() as i64 - self.sinc.half;
                let run = Stretch {
                    to: t + n.min(room),
                    from: [from(&self.now), coming.map_or(0, |p| from(&p))],
                    coming,
                    copy: whole(&self.now) && coming.is_none_or(|p| whole(&p)),
                };
                self.run = Some(run);
                run
            }
        };
        let n = (run.to - self.t).min(LAY as u64);
        if out.free() < n as usize {
            return Ok(Done::Full);
        }
        let (sinc, zero, now) = (self.sinc, self.zero, self.now);
        let [one, two] = &mut self.slides;
        let mut read = |slide: &mut Slide, from: i64, x: f64| match run.copy {
            true => {
                let at = zero + x as i64;
                slide.load(feed, at, at + 1)?;
                let f = slide.get(at, 1);
                Ok([f[0], f[1]])
            }
            false => slide.at(feed, sinc, zero + from, x - from as f64),
        };
        for t in self.t..self.t + n {
            let u = clock.at(t as f64);
            let x = read(one, run.from[0], u + now.shift)?;
            let y = match run.coming {
                None => x,
                Some(p) => {
                    let y = read(two, run.from[1], u + p.shift)?;
                    let (v, w) = shares(ease(u, p.from, p.to), p.like);
                    [x[0] * w + y[0] * v, x[1] * w + y[1] * v]
                }
            };
            out.push(y);
        }
        self.t += n;
        if self.t == run.to {
            self.run = None;
        }
        Ok(match self.t == self.len {
            true => Done::All,
            false => Done::More,
        })
    }
    fn owed(&self, to: u64) -> u64 {
        // What is looked for before the first frame counts as well.
        let quiet = match self.t == self.first {
            true => self.first / 2048,
            false => 0,
        };
        laying(self.t, to) * 9 / 8 + quiet + u64::from(!self.begun)
    }
}
