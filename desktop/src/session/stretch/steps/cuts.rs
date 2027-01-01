// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts that read their source straight on: as it is, faster or slower, and
//! the two modes that move slices. Any frame can be made without those before.
use super::{super::pieces::shares, *};
use hits::After;

/// A part and how far it has come.
#[derive(Clone, Copy, Default)]
struct Way {
    t: u64,
    len: u64,
    /// Source frame of its start.
    zero: i64,
}
impl Way {
    /// Places are counted anew with every `CHUNK`, so it has to begin on one.
    fn of(part: &Part, from: u64) -> Self {
        let from = from.min(part.len());
        Self {
            t: from - from % CHUNK as u64,
            len: part.len(),
            zero: part.s.0 as i64,
        }
    }
    /// Frames for one step. None if something else comes first.
    fn next(&self, out: &Out) -> Result<u64, Done> {
        let n = (self.len - self.t).min(LAY as u64);
        match n {
            0 => Err(Done::All),
            n if out.free() < n as usize => Err(Done::Full),
            n => Ok(n),
        }
    }
    fn on(&mut self, n: u64) -> Done {
        self.t += n;
        match self.t == self.len {
            true => Done::All,
            false => Done::More,
        }
    }
    fn fresh(&self) -> bool {
        self.t.is_multiple_of(CHUNK as u64)
    }
}
fn zero() -> Slide {
    Slide::new(LAY)
}

/// The source as it is.
pub struct Plain {
    way: Way,
    data: Vec<f32>,
}
impl Default for Plain {
    fn default() -> Self {
        Self {
            way: Way::default(),
            data: vec![0.; LAY * 2],
        }
    }
}
impl Work for Plain {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        self.way = Way::of(&score.parts[i], from);
        self.way.t
    }
    fn step(&mut self, _: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let n = match self.way.next(out) {
            Ok(n) => n,
            Err(done) => return Ok(done),
        };
        let data = &mut self.data[..n as usize * 2];
        feed.read(self.way.zero + self.way.t as i64, data)?;
        data.as_chunks::<2>().0.iter().for_each(|f| out.push(*f));
        Ok(self.way.on(n))
    }
    fn owed(&self, to: u64) -> u64 {
        laying(self.way.t, to)
    }
}

/// Speed changes pitch.
pub struct Raw {
    way: Way,
    speed: f64,
    from: i64,
    slide: Slide,
}
fn speed(part: &Part) -> f64 {
    part.span() as f64 / part.len() as f64
}
impl Raw {
    pub fn new<'a>(all: impl Iterator<Item = (&'a Score, usize)>) -> Self {
        all.for_each(|(s, i)| ready(kernel(speed(&s.parts[i]))));
        Self {
            way: Way::default(),
            speed: 1.,
            from: 0,
            slide: zero(),
        }
    }
}
impl Work for Raw {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        self.way = Way::of(&score.parts[i], from);
        self.speed = speed(&score.parts[i]);
        self.slide.clear();
        self.way.t
    }
    fn step(&mut self, _: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let n = match self.way.next(out) {
            Ok(n) => n,
            Err(done) => return Ok(done),
        };
        let sinc = kernel(self.speed);
        if self.way.fresh() {
            self.from = (self.way.t as f64 * self.speed) as i64 - sinc.half;
        }
        for t in self.way.t..self.way.t + n {
            let x = t as f64 * self.speed - self.from as f64;
            out.push(self.slide.at(feed, sinc, self.way.zero + self.from, x)?);
        }
        Ok(self.way.on(n))
    }
    fn owed(&self, to: u64) -> u64 {
        laying(self.way.t, to)
    }
}

/// The end of a slice, which leads into the next one.
struct Close {
    /// Frames over which the sound of the slice goes.
    from: f64,
    to: f64,
    /// It fills its time exactly, so there is nothing to close.
    whole: bool,
    ahead: i64,
    lead: Vec<f32>,
}
impl Close {
    fn new(ahead: impl Iterator<Item = i64>) -> Self {
        let most = ahead.max().unwrap_or(0);
        Self {
            from: 0.,
            to: 0.,
            whole: true,
            ahead: 0,
            lead: Vec::with_capacity(most as usize * 2),
        }
    }
    fn shape(&self, t: i64, len: i64, y: [f32; 2]) -> [f32; 2] {
        if self.whole {
            return y;
        }
        let w = 1. - ease(t as f64, self.from, self.to);
        let y = [y[0] * w, y[1] * w];
        let left = len - t;
        if left > self.ahead {
            return y;
        }
        // The next slice starts at full level.
        let i = (self.ahead - left) as usize * 2;
        let w = ease((self.ahead - left) as f64, 0., self.ahead as f64);
        [y[0] + self.lead[i] * w, y[1] + self.lead[i + 1] * w]
    }
    fn read(&mut self, feed: &mut Feed, end: u64) -> Result<()> {
        self.lead.clear();
        self.lead.resize(self.ahead as usize * 2, 0.);
        feed.read(end as i64 - self.ahead, &mut self.lead)
    }
}

/// Slices that play at their own speed.
pub struct Slice {
    way: Way,
    part: usize,
    end: u64,
    sinc: &'static Sinc,
    set: Style,
    span: f64,
    cross: f64,
    close: Close,
    /// Source places of this chunk, and the second ones of a loop.
    spots: Vec<Spot>,
    from: [i64; 2],
    slides: [Slide; 2],
    begun: bool,
}
type Spot = (f64, Option<(f64, f32)>);
impl Slice {
    pub fn new<'a>(all: impl Iterator<Item = (&'a Score, usize)> + Clone) -> Self {
        all.clone()
            .for_each(|(s, i)| ready(kernel(s.aids[i].clock.fastest())));
        Self {
            way: Way::default(),
            part: 0,
            end: 0,
            sinc: kernel(1.),
            set: Style::default(),
            span: 0.,
            cross: 0.,
            close: Close::new(all.map(|(s, _)| ahead(s.recipe.rate))),
            spots: Vec::with_capacity(CHUNK),
            from: [0; 2],
            slides: [zero(), zero()],
            begun: false,
        }
    }
    /// Source place at a frame, and a second one with its share while looping.
    fn place(&self, clock: &Clock, t: u64) -> Spot {
        let u = clock.at(t as f64);
        let (span, cross) = (self.span, self.cross);
        if u < span - cross || self.set.tail == Tail::Silent {
            return (u.min(span), None);
        }
        // The repeated part.
        let back = span * 0.5;
        if self.set.tail == Tail::PingPong {
            let lap = span - 1. - back;
            let x = (u - back) % (2. * lap);
            return (back + if x <= lap { x } else { 2. * lap - x }, None);
        }
        // Each lap starts `cross` before the last one ends.
        let lap = back - cross;
        let x = (u - (span - cross)) % lap;
        if x < cross {
            (span - cross + x, Some((back + x, ease(x, 0., cross))))
        } else {
            (back + x, None)
        }
    }
}
/// Frames of the next slice that lead into it.
fn ahead(rate: Rate) -> i64 {
    rate.of(LEAD as usize) as i64
}
impl Work for Slice {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let (recipe, part, clock) = (&score.recipe, &score.parts[i], &score.aids[i].clock);
        let rate = recipe.rate;
        (self.part, self.end) = (i, part.s.1);
        self.way = Way::of(part, from);
        self.sinc = kernel(clock.fastest());
        self.set = recipe.style_at(part.s.0 as f64);
        let (len, span) = (part.len() as f64, part.span() as f64);
        self.span = span;
        self.cross = (span * 0.5 * 0.25).min(rate.of(480) as f64);
        // Where the slice runs out, and where its sound must have ended.
        let out_at = match clock.end() <= span {
            true => len,
            false => clock.when(span),
        };
        let close = match self.set.tail {
            Tail::Silent => out_at,
            _ => len,
        };
        let fade = self.set.fade as f64 * rate.f64() / 1000.;
        let fade = fade.clamp(rate.of(48) as f64, close);
        self.close.from = close - fade;
        self.close.to = close - 1.;
        self.close.whole = clock.end() == span;
        self.close.ahead = ahead(rate);
        self.begun = false;
        self.slides.iter_mut().for_each(Slide::clear);
        self.way.t
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let n = match self.way.next(out) {
            Ok(n) => n,
            Err(done) => return Ok(done),
        };
        let (len, zero) = (self.way.len, self.way.zero);
        if !self.begun {
            self.begun = true;
            self.close.read(feed, self.end)?;
        }
        if self.way.fresh() {
            let clock = &score.aids[self.part].clock;
            let chunk = self.way.t..(self.way.t + CHUNK as u64).min(len);
            self.spots.clear();
            for t in chunk {
                let spot = self.place(clock, t);
                self.spots.push(spot);
            }
            let least = |all: &mut dyn Iterator<Item = f64>| match all.fold(f64::MAX, f64::min) {
                f64::MAX => 0,
                a => a as i64,
            };
            self.from = [
                least(&mut self.spots.iter().map(|s| s.0)) - self.sinc.half,
                least(&mut self.spots.iter().filter_map(|s| s.1.map(|x| x.0))) - self.sinc.half,
            ];
        }
        let [main, more] = &mut self.slides;
        for t in self.way.t..self.way.t + n {
            let (x, second) = self.spots[t as usize % CHUNK];
            let mut y = main.at(
                feed,
                self.sinc,
                zero + self.from[0],
                x - self.from[0] as f64,
            )?;
            if let Some((x, w)) = second {
                let x = x - self.from[1] as f64;
                y = blend(y, more.at(feed, self.sinc, zero + self.from[1], x)?, w);
            }
            out.push(self.close.shape(t as i64, len as i64, y));
        }
        Ok(self.way.on(n))
    }
    fn owed(&self, to: u64) -> u64 {
        laying(self.way.t, to)
    }
}

/// Slices with a tail of their own. Every slice plays unstretched for as long
/// as it is kept. What is left of its time is filled by the tail.
pub struct Hits {
    way: Way,
    part: usize,
    sinc: &'static Sinc,
    after: After,
    fills: bool,
    tail: hits::Tail,
    close: Close,
    end: u64,
    from: i64,
    main: Slide,
    /// For the two places that a tail blends.
    tails: [Slide; 2],
    /// What has been compared of the tail. The first step counts as one more.
    heard: usize,
}
impl Hits {
    pub fn new<'a>(all: impl Iterator<Item = (&'a Score, usize)> + Clone) -> Self {
        all.clone()
            .for_each(|(s, i)| ready(kernel(s.aids[i].clock.fastest())));
        let hz = |s: &Score| s.recipe.rate.hz();
        let most = all.clone().map(|(s, _)| hits::sizes(hz(s)).grain as usize);
        let most = most.max().unwrap_or(0).max(LAY);
        Self {
            way: Way::default(),
            part: 0,
            sinc: kernel(1.),
            after: After::Fade,
            fills: false,
            tail: hits::Tail::default(),
            close: Close::new(all.map(|(s, _)| hits::sizes(hz(s)).lead)),
            end: 0,
            from: 0,
            main: zero(),
            tails: [Slide::new(most), Slide::new(most)],
            heard: 0,
        }
    }
    /// How alike the sounds are that one blend of the tail joins.
    fn listen(&mut self, feed: &mut Feed, i: usize) -> Result<()> {
        let Some((a, b, n)) = self.tail.blend(self.after, i) else {
            return Ok(());
        };
        let n = n as i64 / 4 * 4;
        let (a, b) = (self.way.zero + a as i64, self.way.zero + b as i64);
        let [one, two] = &mut self.tails;
        one.load(feed, a, a + n)?;
        two.load(feed, b, b + n)?;
        let (x, y) = (one.get(a, n), two.get(b, n));
        let own = similarity(x, x).max(1e-9);
        self.tail.likes[i] = (similarity(x, y) / own).clamp(-1., 1.);
        Ok(())
    }
}
impl Work for Hits {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let (recipe, part, clock) = (&score.recipe, &score.parts[i], &score.aids[i].clock);
        let size = hits::sizes(recipe.rate.hz());
        let style = recipe.style_at(part.s.0 as f64);
        let set = style.cutting;
        self.part = i;
        self.way = Way::of(part, from);
        self.sinc = kernel(clock.fastest());
        let (len, span, end) = (part.len() as f64, part.span() as f64, clock.end());
        // Pitched frames that are kept.
        let kept = (span * set.keep as f64 / 100.).max(size.least.min(span));
        self.after = set.after;
        self.fills = set.after != After::Fade && kept < end;
        let fade = style.fade as f64 * recipe.rate.f64() / 1000.;
        let fade = fade.max(size.lead as f64 * 2.);
        // Frames of the output over which the sound goes.
        let (from, to) = if set.after == After::Fade {
            // The slice itself has to have ended where its source does.
            let to = clock.when((kept + fade).min(span).min(end));
            let from = clock.when(kept.min(end)).min(to - fade);
            (from.max(0.), to)
        } else {
            ((len - fade).max(0.), len)
        };
        self.close.from = from;
        self.close.to = to - 1.;
        self.close.whole = end == span && kept >= span;
        self.close.ahead = size.lead;
        self.end = part.s.1;
        self.tail = hits::Tail {
            base: (kept * 0.5) as i64 - self.sinc.half - 2,
            kept,
            seam: size.seam.min(kept * 0.125).floor(),
            grain: size.grain.min(kept * 0.4).floor(),
            likes: [1.; hits::TURNS.len()],
        };
        self.heard = 0;
        self.main.clear();
        self.tails.iter_mut().for_each(Slide::clear);
        self.way.t
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let n = match self.way.next(out) {
            Ok(n) => n,
            Err(done) => return Ok(done),
        };
        if self.heard == 0 {
            self.close.read(feed, self.end)?;
            self.heard = 1;
            return Ok(Done::More);
        }
        if self.fills && self.heard <= hits::TURNS.len() {
            self.listen(feed, self.heard - 1)?;
            self.heard += 1;
            return Ok(Done::More);
        }
        let clock = &score.aids[self.part].clock;
        if self.way.fresh() {
            self.from = clock.at(self.way.t as f64) as i64 - self.sinc.half;
        }
        let (sinc, zero, len) = (self.sinc, self.way.zero, self.way.len as i64);
        let begin = self.tail.kept - self.tail.overlap(self.after);
        for t in self.way.t..self.way.t + n {
            let u = clock.at(t as f64);
            let y = if self.fills && u >= begin {
                let (x, second) = self.tail.place(self.after, u);
                let base = self.tail.base;
                let [one, two] = &mut self.tails;
                let a = one.at(feed, sinc, zero + base, x - base as f64)?;
                match second {
                    None => a,
                    Some((x, w, like)) => {
                        let b = two.at(feed, sinc, zero + base, x - base as f64)?;
                        let (v, w) = shares(w, like);
                        [a[0] * w + b[0] * v, a[1] * w + b[1] * v]
                    }
                }
            } else {
                self.main
                    .at(feed, sinc, zero + self.from, u - self.from as f64)?
            };
            out.push(self.close.shape(t as i64, len, y));
        }
        Ok(self.way.on(n))
    }
    fn owed(&self, to: u64) -> u64 {
        let listening = match self.fills {
            true => (hits::TURNS.len() + 1).saturating_sub(self.heard),
            false => 1usize.saturating_sub(self.heard),
        };
        laying(self.way.t, to) + listening as u64
    }
}
