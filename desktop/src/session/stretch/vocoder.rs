// SPDX-License-Identifier: GPL-3.0-or-later
//! Mix: for whole mixes and other sound of many voices.
//!
//! Three phase vocoders share the work: long windows tell low notes apart,
//! short ones follow what is quick and high. Around every spectral peak the
//! phases stay locked to each other and between the channels. What starts is
//! found in each register and each partial for itself: a partial that rises
//! begins in the phases of the source, one that sounds on is carried across.
//! Windows end at an attack, so nothing of it is heard before or twice.
use super::{
    cells::{Cell, Chart},
    *,
};
use crate::audio::exact::Exact;

/// Every size of this mode, from the rate alone.
pub(super) struct Sizes {
    rate: Rate,
    /// Longest window. The others are a half and a quarter of it.
    long: usize,
    /// Frames between two looks of the long and the middle windows.
    hop: i64,
    /// Where one register gives way to the next, in hertz.
    cross: [(f64, f64); 2],
    /// Frames before and after a start that stay as they are.
    pub before: f64,
    pub after: f64,
    /// Frames of an attack that later windows leave out, and the fade there.
    guard: i64,
    fade: f64,
    /// Frames over which phases turn to meet the end of a cell.
    meet: i64,
    /// Shortest cell worth such windows.
    pub least: u64,
}
pub(super) fn sizes(rate: Rate) -> Sizes {
    let ms = |x: f64| x * rate.f64() / 1000.;
    // 171 ms at 48 kHz.
    let long = (ms(120.) as usize).next_power_of_two();
    Sizes {
        rate,
        long,
        hop: long as i64 / 8,
        cross: [(380., 640.), (2800., 4200.)],
        before: ms(1.),
        after: ms(40.),
        guard: ms(8.) as i64,
        fade: ms(1.5),
        meet: ms(1400.) as i64,
        least: long as u64 * 3 / 2,
    }
}

/// How many times the power a partial must gain to start afresh. One that was
/// heard before keeps its phase, or it would meet itself turned around: a bass
/// must not break off just before a kick that has the same note in it.
const RISE: f32 = 12.;
/// The same for a whole register, whose windows then end there.
const BURST: f32 = 1.5;

/// Bins of one look, from the first bin a register needs.
type Looks = Bins;

/// Where a window has to end on either side, in source frames of the cell.
type Limits = (i64, i64);
const FREE: Limits = (i64::MIN / 4, i64::MAX / 4);

/// Rotations of the partials near the top of a register, for the next one.
#[derive(Default)]
struct Lead {
    /// Rotation at every bin of every look: while going on, and in the end.
    turns: Vec<Vec<[[f32; 2]; 2]>>,
}

struct Register {
    n: usize,
    fft: Fft,
    window: Vec<f32>,
    /// Share of every bin in the sound, for bins `from..`.
    share: Vec<f32>,
    from: usize,
    /// Below this bin the register before leads.
    led: usize,
    /// Looks per step of the longest register.
    pace: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    /// The window cut off at its limits.
    now: Vec<f32>,
    power: Vec<f32>,
    peaks: Vec<u32>,
}
struct Frame {
    x: Looks,
    before: Looks,
    owner: Vec<u32>,
    turn: Vec<[f32; 2]>,
    fresh: Vec<bool>,
    limits: Limits,
    u: i64,
    a: i64,
    /// The look of the longest register it goes with.
    index: Option<usize>,
}

pub(super) struct Mix {
    size: Sizes,
    registers: Vec<Register>,
    /// Resonances are read from the middle windows.
    throat: Box<Vocoder>,
}

/// A start: its pitched frame, its source frame in the cell, and how far
/// before and after it both go on together.
#[derive(Clone, Copy)]
struct Hit {
    u: i64,
    s: i64,
    before: i64,
    after: i64,
}
impl Hit {
    fn holds(&self, u: i64) -> bool {
        (self.u - self.before..=self.u + self.after).contains(&u)
    }
}

/// Everything the registers have in common for one cell.
struct Job<'a> {
    data: &'a [f32],
    pad: i64,
    chart: &'a Chart,
    hits: Vec<Hit>,
    span: i64,
    len: i64,
    slip: f64,
    backwards: bool,
    /// Pitched frames of the looks of the longest register.
    looks: Vec<i64>,
    /// Gains of the resonances at every one of them, at every `COARSE`th bin
    /// of the middle windows.
    gains: Vec<Vec<f32>>,
    progress: &'a Progress,
}
const COARSE: usize = 4;

impl Job<'_> {
    fn place(&self, u: i64) -> i64 {
        let i = self.hits.partition_point(|h| h.u <= u);
        let near = &self.hits[i.saturating_sub(1)..(i + 1).min(self.hits.len())];
        if let Some(h) = near.iter().find(|h| h.holds(u)) {
            return (h.s + u - h.u).clamp(0, self.span);
        }
        let s = self.chart.source(u as f64).round() as i64;
        s.clamp(0, self.span)
    }
}

impl Register {
    fn new(size: &Sizes, which: usize) -> Self {
        let n = size.long >> which;
        let bin = size.rate.f64() / n as f64;
        // How much of a frequency the registers up to this one take.
        let below = |i: usize, hz: f64| match size.cross.get(i) {
            Some(c) => 1. - ease(hz, c.0, c.1),
            None => 1.,
        };
        let share: Vec<f32> = (0..=n / 2)
            .map(|k| {
                let hz = k as f64 * bin;
                let under = match which.checked_sub(1) {
                    Some(i) => below(i, hz),
                    None => 0.,
                };
                below(which, hz) - under
            })
            .collect();
        // A few bins more, for partials that lie at the edge.
        let from = share.iter().position(|s| *s > 0.).unwrap_or(0);
        let to = share.iter().rposition(|s| *s > 0.).unwrap_or(n / 2);
        let (from, to) = (from.saturating_sub(8), (to + 8).min(n / 2));
        let led = which
            .checked_sub(1)
            .map_or(0, |i| (size.cross[i].1 / bin).ceil() as usize - from);
        Self {
            n,
            fft: Fft::new(n),
            window: (0..n)
                .map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).xcos()) as f32)
                .collect(),
            share: share[from..=to].to_vec(),
            from,
            led,
            pace: if which == 2 { 2 } else { 1 },
            re: vec![0.; n],
            im: vec![0.; n],
            now: vec![0.; n],
            power: vec![],
            peaks: vec![],
        }
    }
    /// Cut the window centred at source frame `a` at its limits.
    fn cut(&mut self, a: i64, limits: Limits, fade: f64) {
        let n = self.n as i64;
        self.now.copy_from_slice(&self.window);
        let first = a - n / 2;
        if limits.0 > first {
            for i in 0..n {
                let x = (first + i - limits.0) as f64;
                if x >= fade {
                    break;
                }
                self.now[i as usize] *= ease(x, 0., fade);
            }
        }
        if limits.1 < first + n {
            for i in (0..n).rev() {
                let x = (limits.1 - first - i) as f64;
                if x >= fade {
                    break;
                }
                self.now[i as usize] *= ease(x, 0., fade);
            }
        }
    }
    /// Spectrum of the source around frame `a` of the cell.
    fn look(&mut self, job: &Job, a: i64, limits: Limits, fade: f64) -> Looks {
        let n = self.n;
        self.cut(a, limits, fade);
        let start = (job.pad + a - n as i64 / 2) as usize * 2;
        let source = &job.data[start..start + 2 * n];
        let (from, bins) = (self.from, self.share.len());
        let mut out = Bins(std::array::from_fn(|_| Vec::with_capacity(bins)));
        if source.iter().all(|x| *x == 0.) {
            out.0.iter_mut().for_each(|v| v.resize(bins, 0.));
            return out;
        }
        for (((re, im), w), x) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(&self.now)
            .zip(source.chunks_exact(2))
        {
            (*re, *im) = (x[0] * w, x[1] * w);
        }
        self.fft.run(&mut self.re, &mut self.im);
        for k in from..from + bins {
            let j = (n - k) & (n - 1);
            let (a, b, c, d) = (self.re[k], self.im[k], self.re[j], self.im[j]);
            for (v, x) in out.0.iter_mut().zip([a + c, b - d, b + d, c - a]) {
                v.push(x * 0.5);
            }
        }
        out
    }
    /// Give every bin to the strongest partial around it.
    fn regions(&mut self, x: &Looks) -> Vec<u32> {
        let bins = self.share.len();
        self.power.clear();
        self.power.extend((0..bins).map(|k| x.power(k)));
        let p = &self.power;
        self.peaks.clear();
        let mut k = 0;
        while k < bins {
            let near = k.saturating_sub(2)..(k + 3).min(bins);
            if p[k] > 0. && near.clone().all(|j| p[j] < p[k] || j >= k && p[j] <= p[k]) {
                self.peaks.push(k as u32);
                k += 2;
            }
            k += 1;
        }
        let mut owner = vec![0; bins];
        let mut from = 0;
        for (i, &peak) in self.peaks.iter().enumerate() {
            let end = match self.peaks.get(i + 1) {
                Some(&next) => (peak..next)
                    .min_by(|a, b| p[*a as usize].total_cmp(&p[*b as usize]))
                    .map_or(peak as usize + 1, |k| k as usize + 1),
                None => bins,
            };
            owner[from..end].fill(peak);
            from = end;
        }
        owner
    }
    /// Add a look, turned by `turn`, at pitched frame `u`. The window must be
    /// the one it was seen through.
    fn put(
        &mut self,
        f: (&Looks, &[[f32; 2]], &[u32]),
        gains: Option<&[f32]>,
        u: i64,
        out: &mut [f32],
        sum: &mut [f32],
    ) {
        let (x, turn, owner) = f;
        let (n, half) = (self.n, self.n / 2);
        self.re.fill(0.);
        self.im.fill(0.);
        for (i, share) in self.share.iter().enumerate() {
            if *share == 0. {
                continue;
            }
            let k = self.from + i;
            let mut g = *share;
            if let Some(all) = gains {
                let at = k as f32 * all.len().saturating_sub(1) as f32 / half as f32;
                let j = (at as usize).min(all.len() - 2);
                g *= (all[j] + (all[j + 1] - all[j]) * (at - j as f32)).xexp();
            }
            let t = turn[owner[i] as usize];
            let t = [t[0] * g, t[1] * g];
            let l = times([x.0[0][i], x.0[1][i]], t);
            let r = times([x.0[2][i], x.0[3][i]], t);
            let j = (n - k) & (n - 1);
            // Left in the real part, right in the imaginary.
            if j == k {
                (self.re[k], self.im[k]) = (l[0], r[0]);
            } else {
                (self.re[j], self.im[j]) = (l[0] + r[1], r[0] - l[1]);
                (self.re[k], self.im[k]) = (l[0] - r[1], l[1] + r[0]);
            }
        }
        self.fft.run(&mut self.im, &mut self.re);
        let scale = 1. / n as f32;
        let from = u as usize;
        for i in 0..n {
            let w = self.now[i] * scale;
            out[(from + i) * 2] += self.re[i] * w;
            out[(from + i) * 2 + 1] += self.im[i] * w;
            sum[from + i] += self.now[i] * self.now[i];
        }
    }
    fn energy(&self, x: &Looks, keep: impl Fn(usize) -> bool) -> f32 {
        let own = |k: &usize| self.share[*k] > 0. && keep(*k);
        (0..self.share.len())
            .filter(own)
            .map(|k| x.power(k) * self.share[k])
            .sum()
    }

    /// This register of the whole cell, half a window longer at either end.
    fn run(&mut self, size: &Sizes, job: &Job, lead: &Lead) -> Result<(Vec<f32>, Lead)> {
        let half = self.n as i64 / 2;
        let frames = (job.len + 2 * half) as usize;
        let mut out = vec![0.; frames * 2];
        let mut sum = vec![0.; frames];
        let fade = size.fade;
        // A window that begins at a start is whole there.
        let edge = fade.ceil() as i64;
        // Which starts matter here: those that make this register louder.
        let mut attacks: Vec<Hit> = vec![];
        for h in &job.hits {
            let s = h.s;
            let pre = self.look(job, s, (FREE.0, s), fade);
            let post = self.look(job, s, (s - edge, FREE.1), fade);
            let (a, b) = (self.energy(&pre, |_| true), self.energy(&post, |_| true));
            let (a, b) = if job.backwards { (b, a) } else { (a, b) };
            if b > a * BURST {
                attacks.push(*h);
            }
        }
        // The loud side of a start may be seen from near it only, where its
        // place is the right one.
        let limits = |u: i64, a: i64| -> Limits {
            let i = attacks.partition_point(|h| h.s <= a);
            let (mut lo, mut hi) = FREE;
            if job.backwards {
                if let Some(h) = i.checked_sub(1).map(|i| attacks[i]) {
                    lo = h.s;
                }
                if let Some(h) = attacks[i..].iter().find(|h| !h.holds(u)) {
                    hi = h.s - size.guard;
                }
            } else {
                if let Some(h) = attacks[..i].iter().rev().find(|h| !h.holds(u)) {
                    lo = h.s + size.guard;
                }
                if let Some(h) = attacks.get(i) {
                    hi = h.s;
                }
            }
            // A window needs a little room whatever happens.
            (lo.min(a - size.guard), hi.max(a + 1))
        };
        // Every look, with the index of the one of the register that leads.
        let mut spots: Vec<(i64, Option<usize>)> = vec![];
        for (i, w) in job.looks.windows(2).enumerate() {
            spots.push((w[0], Some(i)));
            for k in 1..self.pace as i64 {
                let u = w[0] + (w[1] - w[0]) * k / self.pace as i64;
                if u > w[0] {
                    spots.push((u, None));
                }
            }
        }
        let meet = spots
            .iter()
            .filter(|s| s.0 > job.len - size.meet)
            .count()
            .min(spots.len() - 1);
        let bins = self.share.len();
        let mut told = Lead {
            turns: vec![vec![]; job.looks.len()],
        };
        let mut late: Vec<Frame> = vec![];
        let mut y = Bins::default();
        let mut was: (i64, i64, Limits) = (0, 0, FREE);
        let mut last: Option<(i64, Limits, Looks)> = None;
        for (m, &(u, index)) in spots.iter().enumerate() {
            ensure!(!job.progress.cancelled(), "Cancelled. Nothing changed");
            let a = job.place(u);
            let limits = limits(u, a);
            let x = self.look(job, a, limits, fade);
            let owner = self.regions(&x);
            let peaks = std::mem::take(&mut self.peaks);
            let mut turn = vec![[1., 0.]; bins];
            let mut fresh = vec![m == 0; bins];
            let mut before = Bins::default();
            if m > 0 {
                let step = u - was.0;
                let by = a - step - was.1;
                // Seen through the same window as the look it goes on from.
                let same = |x: i64, sign: i64| {
                    if x.abs() < FREE.1 {
                        x + if by * sign > 0 { 0 } else { by }
                    } else {
                        x
                    }
                };
                let through = (same(was.2 .0, -1), same(was.2 .1, 1));
                before = match last.take() {
                    Some((at, l, x)) if at == a - step && l == through => x,
                    _ => self.look(job, a - step, through, fade),
                };
                let start = job.hits.iter().any(|h| h.u == u) && !job.backwards;
                let rises = start.then(|| {
                    let pre = self.look(job, a, (FREE.0, a), fade);
                    let post = self.look(job, a, (a - edge, FREE.1), fade);
                    (pre, post)
                });
                for &p in &peaks {
                    let p = p as usize;
                    if let Some(l) = index
                        .filter(|_| p < self.led)
                        .and_then(|i| lead.turns[i].get(self.from + p))
                    {
                        turn[p] = l[0];
                        continue;
                    }
                    if let Some((pre, post)) = &rises {
                        let own = |x: &Looks| -> f32 {
                            let near = p.saturating_sub(2)..(p + 3).min(bins);
                            near.filter(|k| owner[*k] as usize == p)
                                .map(|k| x.power(k))
                                .sum()
                        };
                        if own(post) > own(pre) * RISE {
                            fresh[p] = true;
                            continue;
                        }
                    }
                    turn[p] = Vocoder::onward(&y, &before, p);
                }
            }
            last = Some((a, limits, x.clone()));
            was = (u, a, limits);
            y = Vocoder::turned(&x, &owner, |p| turn[p]);
            if m >= spots.len() - meet {
                late.push(Frame {
                    x,
                    before,
                    owner,
                    turn,
                    fresh,
                    limits,
                    u,
                    a,
                    index,
                });
                continue;
            }
            if let Some(i) = index {
                told.turns[i] = self.tell(&owner, |p| [turn[p], turn[p]]);
            }
            self.cut(a, limits, fade);
            let gains = Self::gains(job, u);
            self.put((&x, &turn, &owner), gains, u, &mut out, &mut sum);
        }

        // The right end, in its own phases.
        let ends = limits(job.len, job.span);
        let free = match job.backwards {
            false => (ends.0, FREE.1),
            true => ends,
        };
        let mut end = self.look(job, job.span, free, fade);
        for k in 0..bins {
            let a = TAU * (self.from + k) as f64 / self.n as f64 * job.slip;
            let t = [a.xcos() as f32, a.xsin() as f32];
            for c in [0, 2] {
                let v = times([end.0[c][k], end.0[c + 1][k]], t);
                (end.0[c][k], end.0[c + 1][k]) = (v[0], v[1]);
            }
        }
        // Follow the partials back from it, then share the difference in phase
        // between the looks on the way.
        let mut wanted = vec![];
        let mut y = end.clone();
        for (i, l) in late.iter().enumerate().rev() {
            let next = late.get(i + 1).map_or(job.len, |n| n.u) - l.u;
            let other;
            let was = i.checked_sub(1).map(|i| late[i].u);
            let before = if was.is_some_and(|w| l.u - w == next) {
                &l.before
            } else {
                other = self.look(job, l.a - next, l.limits, fade);
                &other
            };
            let mut turn = vec![[1., 0.]; bins];
            let mut last = u32::MAX;
            for &p in &l.owner {
                if p != last {
                    turn[p as usize] = Vocoder::back(&y, &l.x, before, p as usize);
                    last = p;
                }
            }
            y = Vocoder::turned(&l.x, &l.owner, |p| turn[p]);
            wanted.push(turn);
        }
        wanted.reverse();
        let total = late.len() as f64;
        let mut apart = vec![0f32; bins];
        // Where each bin last began in the phases of the source.
        let mut since = vec![-1f64; bins];
        for (i, (l, want)) in late.into_iter().zip(wanted).enumerate() {
            let mut next = apart.clone();
            let mut from = since.clone();
            let mut turn = vec![[1., 0.]; bins];
            let mut last = u32::MAX;
            let mut value = 0f32;
            for (k, &p) in l.owner.iter().enumerate() {
                let q = p as usize;
                if p != last {
                    last = p;
                    let (a, b) = (want[q], l.turn[q]);
                    let d = times(a, [b[0], -b[1]]);
                    value = d[1].xatan2(d[0]);
                    if l.fresh[q] && i > 0 {
                        since[q] = i as f64;
                    } else if i > 0 {
                        // Stay on the same side as the look before.
                        let turns = (apart[q] - value) / std::f32::consts::TAU;
                        value += turns.round() * std::f32::consts::TAU;
                    }
                    let share = ease(i as f64, since[q], total);
                    let (s, c) = (value * share).xsin_cos();
                    turn[q] = times(l.turn[q], [c, s]);
                    if let Some(t) = l
                        .index
                        .filter(|_| q < self.led)
                        .and_then(|i| lead.turns[i].get(self.from + q))
                    {
                        turn[q] = t[1];
                    }
                }
                next[k] = value;
                from[k] = since[q];
            }
            apart = next;
            since = from;
            if let Some(j) = l.index {
                told.turns[j] = self.tell(&l.owner, |p| [l.turn[p], turn[p]]);
            }
            self.cut(l.a, l.limits, fade);
            let gains = Self::gains(job, l.u);
            self.put((&l.x, &turn, &l.owner), gains, l.u, &mut out, &mut sum);
        }
        self.cut(job.span, free, fade);
        let still = vec![[1., 0.]; bins];
        let own: Vec<u32> = (0..bins as u32).collect();
        let gains = Self::gains(job, job.len);
        self.put((&end, &still, &own), gains, job.len, &mut out, &mut sum);
        Vocoder::even(&mut out, &sum);
        Ok((out, told))
    }
    /// The rotation at every bin, counted as the next register does.
    fn tell(&self, owner: &[u32], turn: impl Fn(usize) -> [[f32; 2]; 2]) -> Vec<[[f32; 2]; 2]> {
        (0..=(self.from + owner.len() - 1) / 2)
            .map(|k| {
                let i = (k * 2).max(self.from) - self.from;
                turn(owner[i.min(owner.len() - 1)] as usize)
            })
            .collect()
    }
    fn gains<'a>(job: &'a Job, u: i64) -> Option<&'a [f32]> {
        if job.gains.is_empty() {
            return None;
        }
        let i = job.looks.partition_point(|l| *l <= u).max(1) - 1;
        Some(&job.gains[i])
    }
}

impl Mix {
    pub fn new(rate: Rate) -> Self {
        let size = sizes(rate);
        Self {
            registers: (0..3).map(|i| Register::new(&size, i)).collect(),
            throat: Box::new(Vocoder::new(size.long / 2, rate)),
            size,
        }
    }
}

impl Renderer {
    pub(super) fn mix(
        &mut self,
        recipe: &Recipe,
        cell: &Cell,
        progress: &Progress,
        mut emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let mix = self.mix.get_or_insert_with(|| Box::new(Mix::new(recipe.rate)));
        let part = cell.part();
        let chart = Chart::new(recipe, cell, mix.size.before, mix.size.after);
        let (span, end) = (part.span() as i64, chart.end());
        let sinc = self.sincs.get(chart.clock.fastest());
        let n = mix.size.long as i64;
        let pad = n + mix.size.hop * 4 + sinc.half;
        let mut data = vec![0.; (span + 2 * pad) as usize * 2];
        self.feed.read(part.s.0 as i64 - pad, &mut data)?;
        let len = end.round().max(1.) as i64;

        let mut hits: Vec<Hit> = chart
            .pins
            .iter()
            .zip(&chart.calm)
            .filter(|(p, _)| p.2)
            .map(|(p, c)| Hit {
                u: (p.0.round() as i64).min(len),
                s: p.1,
                before: c.0 as i64,
                after: c.1 as i64,
            })
            .collect();
        hits.dedup_by_key(|h| h.u);
        // Looks at every start, evenly spread between them.
        let mut knots: Vec<i64> = hits.iter().map(|h| h.u).collect();
        knots.extend([0, len]);
        knots.sort_unstable();
        knots.dedup();
        let mut looks = vec![];
        for w in knots.windows(2) {
            let count = (w[1] - w[0]).div_ceil_(mix.size.hop);
            looks.extend((0..count).map(|i| w[0] + (w[1] - w[0]) * i / count));
        }
        looks.push(len);

        let formants = recipe.style.formants && recipe.tuned(&part) || recipe.shaped(&part);
        let source = |u: f64| part.s.0 as f64 + chart.source(u.clamp(0., end));
        // How far resonances have to move ahead of the change of pitch.
        let resonance = |u: f64| {
            let s = source(u);
            let kept = match recipe.style.formants {
                true => 2f64.xpowf(recipe.cents_at(s) / 1200.),
                false => 1.,
            };
            match recipe.shaped(&part) {
                true => kept / recipe.shape_at(s),
                false => kept,
            }
        };
        let mut job = Job {
            data: &data,
            pad,
            chart: &chart,
            hits,
            span,
            len,
            slip: len as f64 - end,
            backwards: recipe.mirror.is_some(),
            looks,
            gains: vec![],
            progress,
        };
        if formants {
            let cut = Cut { data: &data, pad };
            for &u in &job.looks {
                let x = mix.throat.look(&cut, job.place(u));
                let gains = mix.throat.resonances(&x, resonance(u as f64));
                job.gains
                    .push(gains.iter().step_by(COARSE).copied().collect());
            }
        }
        let mut middle = vec![0f32; (len + n) as usize * 2];
        let mut lead = Lead::default();
        for r in &mut mix.registers {
            let (out, told) = r.run(&mix.size, &job, &lead)?;
            lead = told;
            let skip = (n as usize - r.n) / 2 * 2;
            for (a, b) in middle[skip..].iter_mut().zip(&out) {
                *a += b;
            }
        }

        // The ends themselves come straight from the source.
        let head = mix.size.after.min((span as f64).min(end) / 3.);
        let (h1, h2) = (head * 0.25, head * 0.5);
        let (e1, e2) = ((recipe.rate.of(32) as f64).min(h1), mix.size.fade * 4.);
        let room = h2.max(e2).ceil() as i64 + sinc.half + 2;
        let (first, last);
        let (first, last) = if formants {
            let cut = Cut { data: &data, pad };
            let v = &mut mix.throat;
            first = v.still(&cut, 0, -sinc.half - 1, room, resonance(0.));
            last = v.still(&cut, span, -room, sinc.half + 2, resonance(end));
            (&first[..], &last[..])
        } else {
            let of = |a: i64, b: i64| &data[(pad + a) as usize * 2..(pad + b) as usize * 2];
            (
                of(-sinc.half - 1, room),
                of(span - room, span + sinc.half + 2),
            )
        };
        let exact = chart.clock.steady == Some(1.);
        let read = |data: &[f32], x: f64| {
            if exact {
                let i = x as usize * 2;
                [data[i], data[i + 1]]
            } else {
                sinc.at(data, x)
            }
        };
        let half = n / 2;
        let mut out = Vec::with_capacity(CHUNK * 2);
        for t in 0..part.len() {
            let u = chart.clock.at(t as f64);
            let (a, b) = (1. - ease(u, h1, h2), 1. - ease(end - u, e1, e2));
            let mut y = [0.; 2];
            if a < 1. && b < 1. {
                y = read(&middle, u + half as f64);
            }
            if b > 0. {
                y = blend(y, read(last, u - end + room as f64), b);
            }
            if a > 0. {
                y = blend(y, read(first, u + (sinc.half + 1) as f64), a);
            }
            out.extend(y);
            if out.len() == CHUNK * 2 {
                emit(&out)?;
                out.clear();
            }
        }
        if !out.is_empty() {
            emit(&out)?;
        }
        Ok(())
    }
}
