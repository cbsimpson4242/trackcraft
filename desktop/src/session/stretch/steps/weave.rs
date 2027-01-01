// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretch: the phase vocoder, one look at the source at a time.
//!
//! Looks follow each other through the part. The last ones of them are kept
//! until the end of the part has been seen, and then turned so that their
//! phases meet those of the source there. So what sounds near the end of a
//! part needs all of the part before it, and there is a place, the hurdle, from
//! which on all frames wait for that. Until the first looks are laid down the
//! source itself is heard, which gives time for them.
use super::*;

/// The looks of a part that are kept.
struct Late {
    x: Bins,
    /// The source one step before `x`, where the next step is as long.
    before: Bins,
    owner: Vec<u32>,
    /// By the strongest bin of each region.
    turn: Vec<[f32; 2]>,
    wanted: Vec<[f32; 2]>,
    at: i64,
}
impl Late {
    fn new(bins: usize) -> Self {
        Self {
            x: Bins::new(bins),
            before: Bins::new(bins),
            owner: Vec::with_capacity(bins),
            turn: Vec::with_capacity(bins),
            wanted: Vec::with_capacity(bins),
            at: 0,
        }
    }
}

/// Numbers of one part. Frames are those of the pitched signal unless they are
/// of the source or said to be of the part.
#[derive(Clone, Copy, Default)]
struct Plan {
    slot: usize,
    n: i64,
    span: i64,
    parts: u64,
    len: i64,
    end: f64,
    head: i64,
    count: i64,
    step: i64,
    meet: i64,
    near: f64,
    rest: f64,
    last: i64,
    formants: bool,
    exact: bool,
    /// Where the source gives way to the looks, and they to the source.
    rise: (f64, f64),
    fall: (f64, f64),
    /// Frames of the source that are kept for either end.
    room: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Move the resonances of the source at the start, a look at a time.
    First(i64),
    Look(i64),
    Turn(i64),
    Put(i64),
    End,
    Back(i64),
    Settle(i64),
    Close,
    Last(i64),
    Over,
}
/// The most that parts ask for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    /// Frames of each window that is used, and the rate.
    windows: [Option<(usize, Rate)>; SLOTS],
    n: i64,
    mid: i64,
    /// Bins of each look that is kept.
    late: Vec<usize>,
    /// Frames of the source for either end, and for its resonances.
    ends: i64,
    still: i64,
}
impl Needs {
    pub fn add(&mut self, s: &Score, i: usize) {
        ready(kernel(s.aids[i].clock.fastest()));
        let p = Plan::of(s, i);
        self.windows[p.slot].get_or_insert((p.n as usize, s.recipe.rate));
        self.n = self.n.max(p.n);
        self.mid = self.mid.max(p.mid());
        self.looks(p.meet.max(0) as usize, |_| p.n as usize / 2 + 1);
        self.ends = self.ends.max(p.room);
        if p.formants {
            self.still = self.still.max(p.room + p.n * 3);
        }
    }
    fn looks(&mut self, count: usize, bins: impl Fn(usize) -> usize) {
        self.late.resize(self.late.len().max(count), 0);
        for (i, b) in self.late[..count].iter_mut().enumerate() {
            *b = (*b).max(bins(i));
        }
    }
    pub fn join(&mut self, o: &Self) {
        for (a, b) in self.windows.iter_mut().zip(o.windows) {
            *a = a.or(b);
        }
        self.n = self.n.max(o.n);
        self.mid = self.mid.max(o.mid);
        self.looks(o.late.len(), |i| o.late[i]);
        self.ends = self.ends.max(o.ends);
        self.still = self.still.max(o.still);
    }
}
pub struct Weave {
    vocoders: [Option<Box<Vocoder>>; SLOTS],
    sinc: &'static Sinc,
    part: usize,
    zero: i64,
    plan: Plan,
    stage: Stage,
    source: Slide,
    x: Bins,
    y: Bins,
    before: Bins,
    /// The last look, to use again when it is one step before the next.
    previous: (i64, Bins),
    /// The right end, in its own phases.
    end: Bins,
    owner: Vec<u32>,
    turn: Vec<[f32; 2]>,
    late: Vec<Late>,
    apart: Vec<f32>,
    next: Vec<f32>,
    /// The signal from frame `base` on, and the weight of what lies on it.
    /// Frames before `done` are finished.
    mid: Vec<f32>,
    sum: Vec<f32>,
    base: i64,
    done: i64,
    room: i64,
    /// Frames from `base` on that something was laid on.
    high: usize,
    /// The source at both ends.
    first: Vec<f32>,
    tail: Vec<f32>,
    /// For moving resonances there.
    still: (Vec<f32>, Vec<f32>),
    has_tail: bool,
    /// The next frame of the part, and the first that is wanted.
    t: u64,
    from: u64,
}
pub(super) const SLOTS: usize = 4;
/// Steps for one look.
const LOOK: u64 = 2;

impl Plan {
    fn of(s: &Score, i: usize) -> Self {
        let (recipe, part, clock) = (&s.recipe, &s.parts[i], &s.aids[i].clock);
        let sinc = kernel(clock.fastest());
        let (span, end) = (part.span() as i64, clock.end());
        let small = (span as f64).min(end);
        // The longest window that still tells the two ends apart.
        let long = 4096 * recipe.rate.fold() as i64;
        let slot = (0..SLOTS - 1)
            .position(|i| small >= (long >> i) as f64 * 1.5)
            .unwrap_or(SLOTS - 1);
        let n = long >> slot;
        // After an attack the source plays on at its own speed for a moment.
        let head = ((n / 2) as f64).min(small / 3.) as i64;
        let len = end.round().max(1.) as i64;
        let hop = n / 4;
        let count = len.div_ceil_(hop).max(1);
        let near = span as f64 * clock.when(head as f64) / part.len() as f64;
        // The ends themselves come straight from the source.
        let (h1, h2) = (head as f64 * 0.25, head as f64 * 0.5);
        let (e1, e2) = ((recipe.rate.of(32) as f64).min(h1), (n / 16) as f64);
        let e2 = e2.min(head as f64 * 0.5).max(e1 + 1.);
        Self {
            slot,
            n,
            span,
            parts: part.len(),
            len,
            end,
            head,
            count,
            step: len.div_ceil_(count),
            meet: (MEET as i64).min(count - 1),
            near,
            rest: (span - head) as f64 / (span as f64 - near).max(1.),
            last: (span - n / 2).max(head),
            formants: recipe.holds(part) || recipe.shaped(part),
            exact: clock.steady == Some(1.),
            rise: (h1, h2),
            fall: (e1, e2),
            room: h2.max(e2).ceil() as i64 + sinc.half + 2,
        }
    }
    /// Source frame of the look at a pitched one.
    fn place(&self, clock: &Clock, u: i64) -> i64 {
        if u <= self.head {
            return u;
        }
        let source = self.span as f64 * clock.when(u as f64) / self.parts as f64;
        let x = self.head as f64 + (source - self.near) * self.rest;
        (x.round() as i64).clamp(self.head, self.last)
    }
    /// Frames of the signal that have to be at hand at once: all that the
    /// looks at the end lie on, and some on the way there.
    fn mid(&self) -> i64 {
        (self.len + self.n).min((self.meet + AHEAD) * self.step + self.n * 2)
    }
    /// Looks of `still` from one frame to another.
    fn looks(&self, from: i64, to: i64) -> (i64, i64) {
        let (n, hop) = (self.n, self.n / 4);
        ((from - n / 2).div_euclid(hop), (to + n / 2).div_ceil_(hop))
    }
}
/// Looks that may be laid down before they are needed.
const AHEAD: i64 = 16;

/// How far resonances have to move ahead of the change of pitch.
fn resonance(s: &Score, i: usize, u: f64) -> f64 {
    let (recipe, part, clock) = (&s.recipe, &s.parts[i], &s.aids[i].clock);
    let t = clock.when(u.clamp(0., clock.end()));
    let s = part.s.0 as f64 + part.span() as f64 * t / part.len() as f64;
    let kept = recipe.held_at(s);
    match recipe.shaped(part) {
        true => kept / recipe.shape_at(s),
        false => kept,
    }
}

impl Weave {
    pub fn new(needs: &Needs) -> Self {
        let vocoder = |w: (usize, Rate)| Box::new(Vocoder::new(w.0, w.1));
        let vocoders = needs.windows.map(|w| w.map(vocoder));
        let n = needs.n as usize;
        let bins = n / 2 + 1;
        let room = needs.mid;
        // A long window and many looks need not come together.
        let late = needs.late.iter().map(|b| Late::new(*b));
        let (ends, still) = (needs.ends as usize + 200, needs.still as usize);
        Self {
            vocoders,
            sinc: kernel(1.),
            part: 0,
            zero: 0,
            plan: Plan::default(),
            stage: Stage::Over,
            source: Slide::new(n),
            x: Bins::new(bins),
            y: Bins::new(bins),
            before: Bins::new(bins),
            previous: (i64::MIN, Bins::new(bins)),
            end: Bins::new(bins),
            owner: Vec::with_capacity(bins),
            turn: Vec::with_capacity(bins),
            late: late.collect(),
            apart: Vec::with_capacity(bins),
            next: Vec::with_capacity(bins),
            mid: vec![0.; room as usize * 2],
            sum: vec![0.; room as usize],
            base: 0,
            done: 0,
            room,
            high: 0,
            first: Vec::with_capacity(ends * 2),
            tail: Vec::with_capacity(ends * 2),
            still: (Vec::with_capacity(still * 2), Vec::with_capacity(still)),
            has_tail: false,
            t: 0,
            from: 0,
        }
    }
    /// The signal is needed from here on for the next frame of the part.
    fn wanted(&self, clock: &Clock) -> i64 {
        let u = clock.at(self.t as f64) + (self.plan.n / 2) as f64;
        u as i64 - self.sinc.half
    }
    /// Have room in the signal up to frame `to`. What nobody needs any more
    /// makes room.
    fn make_room(&mut self, clock: &Clock, to: i64) -> bool {
        if to <= self.base + self.room {
            return true;
        }
        let keep = self
            .wanted(clock)
            .clamp(self.base, self.done.max(self.base));
        if to > keep + self.room {
            return false;
        }
        let high = self.high;
        let gone = ((keep - self.base) as usize).min(high);
        self.mid.copy_within(gone * 2..high * 2, 0);
        self.mid[(high - gone) * 2..high * 2].fill(0.);
        self.sum.copy_within(gone..high, 0);
        self.sum[high - gone..high].fill(0.);
        self.high = high - gone;
        self.base = keep;
        true
    }
    /// What lies before frame `to` gets no further looks.
    fn finish(&mut self, to: i64) {
        let (a, b) = (
            (self.done - self.base).max(0),
            (to - self.base).min(self.room),
        );
        if a < b {
            let (a, b) = (a as usize, b as usize);
            Vocoder::even(&mut self.mid[a * 2..b * 2], &self.sum[a..b]);
        }
        self.done = self.done.max(to);
    }
    /// The next frames of the part that are complete, up to `most`.
    fn ready(&self, clock: &Clock, most: u64) -> u64 {
        let p = &self.plan;
        let good = |t: u64| {
            let u = clock.at(t as f64);
            if u <= p.rise.0 {
                // The source, and all of it.
                return !self.first.is_empty() && (p.end - u > p.fall.1 || self.has_tail);
            }
            if p.end - u <= p.fall.1 && !self.has_tail {
                return false;
            }
            let last = (u + (p.n / 2) as f64) as i64 + self.sinc.half + 2;
            last.min(p.len + p.n) <= self.done
        };
        let to = (self.t + most).min(p.parts);
        // What is complete has no gaps.
        if to == self.t || !good(self.t) {
            return 0;
        }
        if good(to - 1) {
            return to - self.t;
        }
        let (mut a, mut b) = (self.t, to - 1);
        while b - a > 1 {
            let c = (a + b) / 2;
            match good(c) {
                true => a = c,
                false => b = c,
            }
        }
        b - self.t
    }
    fn lay(&mut self, clock: &Clock, n: u64, out: &mut Out) {
        let p = &self.plan;
        let (half, sinc, base) = ((p.n / 2) as f64, self.sinc, self.base);
        let read = |data: &[f32], x: f64| match p.exact {
            true => {
                let i = x as usize * 2;
                [data[i], data[i + 1]]
            }
            false => sinc.at(data, x),
        };
        let ((h1, h2), (e1, e2)) = (p.rise, p.fall);
        for t in self.t..self.t + n {
            let u = clock.at(t as f64);
            let a = if u > h2 { 0. } else { 1. - ease(u, h1, h2) };
            let b = if p.end - u > e2 {
                0.
            } else {
                1. - ease(p.end - u, e1, e2)
            };
            let mut y = [0.; 2];
            if a < 1. && b < 1. {
                y = read(&self.mid, u + half - base as f64);
            }
            if b > 0. {
                y = blend(y, read(&self.tail, u - p.end + p.room as f64), b);
            }
            if a > 0. {
                y = blend(y, read(&self.first, u + (sinc.half + 1) as f64), a);
            }
            out.push(y);
        }
        self.t += n;
    }
    /// The spectrum of the source around a frame of it.
    fn look(
        (v, source): (&mut Vocoder, &mut Slide),
        (feed, zero): (&mut Feed, i64),
        at: i64,
        out: &mut Bins,
    ) -> Result<()> {
        let n = v.n as i64;
        let from = zero + at - n / 2;
        source.load(feed, from, from + n)?;
        v.look_into(source.get(from, n), out);
        Ok(())
    }
    /// A look of the source at one end, with its resonances moved. The first
    /// part and the last one before it make the same frames where they meet.
    fn still(
        &mut self,
        feed: &mut Feed,
        (at, pitch): (i64, f64),
        (from, to): (i64, i64),
        i: i64,
    ) -> Result<bool> {
        let p = self.plan;
        let (hop, n) = (p.n / 4, p.n);
        let (a, b) = p.looks(from, to);
        let origin = a * hop - n / 2;
        let frames = ((b - a) * hop + n) as usize;
        let (out, sum) = (&mut self.still.0, &mut self.still.1);
        if i == 0 {
            out.clear();
            out.resize(frames * 2, 0.);
            sum.clear();
            sum.resize(frames, 0.);
        }
        let v = self.vocoders[p.slot]
            .as_deref_mut()
            .context("Missing window")?;
        let look = a + i;
        Self::look(
            (v, &mut self.source),
            (feed, self.zero),
            at + look * hop,
            &mut self.before,
        )?;
        v.hold_formants(&mut self.before, pitch);
        v.put(&self.before, (look * hop - origin) as usize, out, sum);
        if look < b {
            return Ok(false);
        }
        Vocoder::even(out, sum);
        let skip = (from - origin) as usize * 2;
        let to = skip + (to - from) as usize * 2;
        let end = if at == 0 {
            &mut self.first
        } else {
            &mut self.tail
        };
        end.clear();
        end.extend_from_slice(&out[skip..to]);
        Ok(true)
    }
    /// Whether the look at a frame is heard at all.
    fn heard(&self, clock: &Clock, u: i64) -> bool {
        let from = clock.at(self.from as f64) + (self.plan.n / 2) as f64;
        u + self.plan.n > from as i64 - self.sinc.half
    }
    fn work(&mut self, score: &Score, feed: &mut Feed) -> Result<Done> {
        let p = self.plan;
        let i = self.part;
        let clock = &score.aids[i].clock;
        let (n, half, bins) = (p.n, p.n / 2, p.n as usize / 2 + 1);
        let late = p.count - p.meet;
        match self.stage {
            Stage::First(k) => {
                let pitch = resonance(score, i, 0.);
                let (from, to) = (-self.sinc.half - 1, p.room);
                self.stage = match self.still(feed, (0, pitch), (from, to), k)? {
                    true => Stage::Look(0),
                    false => Stage::First(k + 1),
                };
            }
            Stage::Look(m) => {
                let a = p.place(clock, m * p.step);
                let v = self.vocoders[p.slot]
                    .as_deref_mut()
                    .context("Missing window")?;
                Self::look((v, &mut self.source), (feed, self.zero), a, &mut self.x)?;
                v.regions_into(&self.x, &mut self.owner);
                self.turn.clear();
                self.turn.resize(bins, [1., 0.]);
                self.stage = Stage::Turn(m);
            }
            Stage::Turn(m) => {
                let a = p.place(clock, m * p.step);
                let v = self.vocoders[p.slot]
                    .as_deref_mut()
                    .context("Missing window")?;
                if m > 0 {
                    if self.previous.0 == a - p.step {
                        std::mem::swap(&mut self.before, &mut self.previous.1);
                    } else {
                        let at = (feed, self.zero);
                        Self::look((v, &mut self.source), at, a - p.step, &mut self.before)?;
                    }
                    for &k in &v.peaks {
                        self.turn[k as usize] = Vocoder::onward(&self.y, &self.before, k as usize);
                    }
                }
                self.previous.0 = a;
                self.previous.1.copy(&self.x);
                let turn = &self.turn;
                Vocoder::turn(&self.x, &self.owner, |k| turn[k], &mut self.y);
                if m >= late {
                    let l = &mut self.late[(m - late) as usize];
                    l.x.copy(&self.x);
                    l.before.copy(&self.before);
                    copy(&mut l.owner, &self.owner);
                    copy(&mut l.turn, &self.turn);
                    l.at = m * p.step;
                    self.stage = self.after(m);
                } else if self.heard(clock, m * p.step) {
                    self.stage = Stage::Put(m);
                } else {
                    self.stage = self.after(m);
                }
            }
            Stage::Put(m) => {
                let u = m * p.step;
                if !self.make_room(clock, u + n) {
                    return Ok(Done::Full);
                }
                let v = self.vocoders[p.slot]
                    .as_deref_mut()
                    .context("Missing window")?;
                let at = (u + half - self.base) as usize;
                if p.formants {
                    v.hold_formants(&mut self.x, resonance(score, i, u as f64));
                    let turn = &self.turn;
                    Vocoder::turn(&self.x, &self.owner, |k| turn[k], &mut self.before);
                    v.put(&self.before, at, &mut self.mid, &mut self.sum);
                    self.high = self.high.max(at + half as usize);
                } else {
                    v.put(&self.y, at, &mut self.mid, &mut self.sum);
                    self.high = self.high.max(at + half as usize);
                }
                self.stage = self.after(m);
            }
            Stage::End => {
                let v = self.vocoders[p.slot]
                    .as_deref_mut()
                    .context("Missing window")?;
                Self::look(
                    (v, &mut self.source),
                    (feed, self.zero),
                    p.span,
                    &mut self.end,
                )?;
                let slip = p.len as f64 - p.end;
                for k in 0..bins {
                    let a = TAU * k as f64 / n as f64 * slip;
                    let t = [a.xcos() as f32, a.xsin() as f32];
                    for c in [0, 2] {
                        let end = &mut self.end.0;
                        let v = times([end[c][k], end[c + 1][k]], t);
                        (end[c][k], end[c + 1][k]) = (v[0], v[1]);
                    }
                }
                self.y.copy(&self.end);
                self.apart.clear();
                self.apart.resize(bins, 0.);
                self.stage = match p.meet {
                    0 => Stage::Close,
                    m => Stage::Back(m - 1),
                };
            }
            // Follow the partials back from the end, then share the difference
            // in phase between the looks on the way. Levels stay as they are.
            Stage::Back(k) => {
                let l = &mut self.late[k as usize];
                let next = match k + 1 == p.meet {
                    true => p.len - l.at,
                    false => p.step,
                };
                let before = if next == p.step {
                    &l.before
                } else {
                    let v = self.vocoders[p.slot]
                        .as_deref_mut()
                        .context("Missing window")?;
                    let at = p.place(clock, l.at) - next;
                    Self::look(
                        (v, &mut self.source),
                        (feed, self.zero),
                        at,
                        &mut self.before,
                    )?;
                    &self.before
                };
                l.wanted.clear();
                l.wanted.resize(bins, [1., 0.]);
                let mut last = u32::MAX;
                for &q in &l.owner {
                    if q != last {
                        l.wanted[q as usize] = Vocoder::back(&self.y, &l.x, before, q as usize);
                        last = q;
                    }
                }
                let wanted = &l.wanted;
                Vocoder::turn(&l.x, &l.owner, |q| wanted[q], &mut self.y);
                self.stage = match k {
                    0 => Stage::Settle(0),
                    k => Stage::Back(k - 1),
                };
            }
            Stage::Settle(k) => {
                let u = self.late[k as usize].at;
                let heard = self.heard(clock, u);
                if heard && !self.make_room(clock, u + n) {
                    return Ok(Done::Full);
                }
                let l = &mut self.late[k as usize];
                let share = ease((k + 1) as f64, 0., (p.meet + 1) as f64);
                self.next.clear();
                let mut last = (u32::MAX, 0f32);
                for &q in &l.owner {
                    if q != last.0 {
                        let (a, b) = (l.wanted[q as usize], l.turn[q as usize]);
                        let d = times(a, [b[0], -b[1]]);
                        let mut d = d[1].xatan2(d[0]);
                        if k > 0 {
                            // Stay on the same side as the look before.
                            let turns = (self.apart[q as usize] - d) / std::f32::consts::TAU;
                            d += turns.round() * std::f32::consts::TAU;
                        }
                        last = (q, d);
                        let (s, c) = (d * share).xsin_cos();
                        l.wanted[q as usize] = times(b, [c, s]);
                    }
                    self.next.push(last.1);
                }
                std::mem::swap(&mut self.apart, &mut self.next);
                if heard {
                    let v = self.vocoders[p.slot]
                        .as_deref_mut()
                        .context("Missing window")?;
                    if p.formants {
                        v.hold_formants(&mut l.x, resonance(score, i, u as f64));
                    }
                    let wanted = &l.wanted;
                    Vocoder::turn(&l.x, &l.owner, |q| wanted[q], &mut self.before);
                    let at = (u + half - self.base) as usize;
                    v.put(&self.before, at, &mut self.mid, &mut self.sum);
                    self.high = self.high.max(at + half as usize);
                }
                let next = self.late.get(k as usize + 1).filter(|_| k + 1 < p.meet);
                let next = next.map_or(p.len, |l| l.at);
                self.finish(next);
                self.stage = match k + 1 == p.meet {
                    true => Stage::Close,
                    false => Stage::Settle(k + 1),
                };
            }
            Stage::Close => {
                if !self.make_room(clock, p.len + n) {
                    return Ok(Done::Full);
                }
                let v = self.vocoders[p.slot]
                    .as_deref_mut()
                    .context("Missing window")?;
                if p.formants {
                    v.hold_formants(&mut self.end, resonance(score, i, p.len as f64));
                }
                let at = (p.len + half - self.base) as usize;
                v.put(&self.end, at, &mut self.mid, &mut self.sum);
                self.high = self.high.max(at + half as usize);
                self.finish(p.len + n);
                self.stage = match p.formants {
                    true => Stage::Last(0),
                    false => Stage::Over,
                };
            }
            Stage::Last(k) => {
                let pitch = resonance(score, i, p.end);
                let (from, to) = (-p.room, self.sinc.half + 2);
                self.stage = match self.still(feed, (p.span, pitch), (from, to), k)? {
                    true => {
                        self.has_tail = true;
                        Stage::Over
                    }
                    false => Stage::Last(k + 1),
                };
            }
            Stage::Over => return Ok(Done::Full),
        }
        Ok(Done::More)
    }
    /// What comes after look `m` has been laid down or kept.
    fn after(&mut self, m: i64) -> Stage {
        let p = self.plan;
        if m < p.count - p.meet {
            self.finish((m + 1) * p.step);
        }
        match m + 1 == p.count {
            true => Stage::End,
            false => Stage::Look(m + 1),
        }
    }
    /// Steps of the work until the signal before `to` is complete.
    fn until(&self, to: i64) -> u64 {
        let p = &self.plan;
        if to <= self.done {
            return 0;
        }
        let late = p.count - p.meet;
        // A look costs about as much as it takes to lay it down.
        let (pass, look) = (if p.formants { LOOK + 4 } else { LOOK + 1 }, LOOK as i64);
        let direct = (to.div_ceil_(p.step)).min(late);
        let (at, rest) = match self.stage {
            Stage::First(k) => (0, 8 - k.min(8)),
            Stage::Look(m) => (m, 0),
            Stage::Turn(m) => (m, -1),
            Stage::Put(m) => (m, -2),
            Stage::End => (p.count, p.meet * 2 + 2),
            Stage::Back(k) => (p.count, k + p.meet + 2),
            Stage::Settle(k) => (p.count, p.meet - k + 1),
            Stage::Close => (p.count, 1),
            Stage::Last(_) | Stage::Over => (p.count, 0),
        };
        if to <= late * p.step {
            return (((direct - at).max(0) as u64 * pass) as i64 + rest).max(1) as u64;
        }
        if at >= p.count {
            return rest.max(1) as u64;
        }
        let first = (late - at).max(0) as u64 * pass;
        let kept = (p.count - at.max(late)) * look;
        (first as i64 + kept + rest + p.meet * 2 + 2).max(1) as u64
    }
}
fn copy<T: Copy>(to: &mut Vec<T>, from: &[T]) {
    to.clear();
    to.extend_from_slice(from);
}
impl Work for Weave {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let (part, clock) = (&score.parts[i], &score.aids[i].clock);
        let p = Plan::of(score, i);
        self.part = i;
        self.zero = part.s.0 as i64;
        self.sinc = kernel(clock.fastest());
        self.plan = p;
        (self.t, self.from) = (from.min(part.len()), from.min(part.len()));
        self.source.clear();
        self.previous.0 = i64::MIN;
        let bins = p.n as usize / 2 + 1;
        let all = [
            &mut self.x,
            &mut self.y,
            &mut self.before,
            &mut self.previous.1,
            &mut self.end,
        ];
        all.into_iter().for_each(|b| b.size(bins));
        self.first.clear();
        self.tail.clear();
        self.has_tail = false;
        self.mid[..self.high * 2].fill(0.);
        self.sum[..self.high].fill(0.);
        self.high = 0;
        // Looks that end before anything is wanted are not laid down.
        self.done = 0;
        self.base = 0;
        let first = self.wanted(clock) - p.n - p.step;
        self.base = (first.max(0) / p.step) * p.step;
        self.done = self.base;
        self.stage = Stage::First(0);
        self.t
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let clock = &score.aids[self.part].clock;
        if self.t == self.plan.parts {
            return Ok(Done::All);
        }
        if self.stage == Stage::First(0) && !self.plan.formants {
            let (p, half) = (&self.plan, self.sinc.half);
            self.first.resize((half + 1 + p.room) as usize * 2, 0.);
            feed.read(self.zero - half - 1, &mut self.first)?;
            self.tail.resize((p.room + half + 2) as usize * 2, 0.);
            feed.read(self.zero + p.span - p.room, &mut self.tail)?;
            self.has_tail = true;
            self.stage = Stage::Look(0);
            return Ok(Done::More);
        }
        let n = self.ready(clock, LAY as u64);
        if n > 0 && out.free() >= n as usize {
            self.lay(clock, n, out);
            return Ok(match self.t == self.plan.parts {
                true => Done::All,
                false => Done::More,
            });
        }
        self.work(score, feed)
    }
    fn owed(&self, to: u64) -> u64 {
        // The signal runs about as fast as the part.
        let p = &self.plan;
        let u = to as f64 * p.end / p.parts.max(1) as f64;
        let looks = match u <= p.rise.0 {
            true => 0,
            false => self.until((u as i64 + p.n / 2 + self.sinc.half + 2).min(p.len + p.n)),
        };
        let more = if p.formants && !self.has_tail && p.end - u < p.fall.1 {
            8
        } else {
            0
        };
        laying(self.t, to) + looks + more
    }
    fn hurdle(&self) -> Option<u64> {
        let p = &self.plan;
        let late = (p.count - p.meet) * p.step - p.n / 2 - self.sinc.half - 2;
        if self.done >= p.len {
            return None;
        }
        let t = (late.max(0) as f64).max(p.rise.0) * p.parts as f64 / p.end.max(1.);
        Some((t as u64 + 1).clamp(self.t, p.parts))
    }
}
