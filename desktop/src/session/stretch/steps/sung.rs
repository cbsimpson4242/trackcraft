// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice: what sounds is planned a little ahead, as grains of the source, and
//! then laid down. See `periods.rs` for what the grains are.
use super::{
    super::{
        periods::{self, Grain, Planner},
        pieces::{Piece, Tape},
        similar::{self, Finder},
        tracker::Mark,
    },
    *,
};
use std::collections::VecDeque;

/// What is planned in one step: notes of the plan that hold for a whole run.
const TURNS: usize = 128;
/// Runs that are looked through for the next one that is sung.
const SIGHT: usize = 32;
/// Grains that may still sound when a run begins.
const BEFORE: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Begin what lies between two starts.
    Open,
    /// Look for the next run of periods.
    Run,
    /// Lay down copies until a time, and go on with the run if there is one.
    Copies(f64, Option<Run>),
    Times(Run),
    Sing(Run, usize),
    Join(Run, usize),
    Enter(Run),
    Over,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// Its marks that count.
    marks: (usize, usize, usize),
    a: f64,
    b: f64,
    enter: f64,
}
pub struct Sung {
    part: usize,
    sinc: &'static Sinc,
    size: periods::Sizes,
    fastest: f64,
    shaped: bool,
    look: [Slide; 2],
    read: Slide,
    finder: Finder,
    grains: VecDeque<Grain>,
    times: Vec<f64>,
    stage: Stage,
    /// The start that it is at, and the next run.
    at: usize,
    run: usize,
    /// The copy that everything between voiced runs goes on from.
    now: Piece,
    like: f32,
    begun: bool,
    /// The copies until a time have begun.
    going: bool,
    /// Nothing changes any more before this.
    settled: f64,
    /// Where the next voiced run begins, and about how many steps it takes to
    /// plan it. Nothing behind that can be laid down before all of it is known.
    coming: Option<(u64, u64)>,
    t: u64,
    first: u64,
    len: u64,
    zero: i64,
}
/// Frames in which the last copy of so many frames turns into the source again.
fn landing(lead: f64, len: f64) -> f64 {
    (lead * 6.).min(len / 4.).max(lead)
}
/// Most grains that one run of a part can have.
fn most(s: &Score, i: usize) -> usize {
    let aid = &s.aids[i];
    let Some(chart) = &aid.chart else { return 0 };
    let fastest = Clock::new(&s.recipe, &s.parts[i]).fastest().max(0.1);
    let runs = aid.runs.iter().filter(|r| r.len() > 2).map(|r| {
        let least = r.iter().map(|m| m.period).fold(f64::MAX, f64::min);
        let long = periods::when(chart, r[r.len() - 1].at) - periods::when(chart, r[0].at);
        (long * fastest * 1.1 / least.max(1.)) as usize + 16
    });
    runs.max().unwrap_or(0)
}
impl Sung {
    /// Copies that are planned at once, and the rate.
    pub fn needs(s: &Score, i: usize) -> (usize, u32) {
        ready(kernel(periods::fastest(&s.recipe, &s.parts[i])));
        (most(s, i), s.recipe.rate.hz())
    }
    pub fn new((room, hz): (usize, u32)) -> Self {
        let near = similar::sizes(hz).widest().max(hz as usize / 20);
        Self {
            part: 0,
            sinc: kernel(1.),
            size: periods::sizes(hz),
            fastest: 1.,
            shaped: false,
            look: [Slide::new(near), Slide::new(near)],
            read: Slide::new(hz as usize / 20),
            finder: Finder::new(similar::sizes(hz)),
            grains: VecDeque::with_capacity(room + BEFORE * 2),
            times: Vec::with_capacity(room),
            stage: Stage::Over,
            at: 0,
            run: 0,
            now: Piece::default(),
            like: 1.,
            begun: false,
            going: false,
            settled: 0.,
            coming: None,
            t: 0,
            first: 0,
            len: 0,
            zero: 0,
        }
    }
    /// Look where the next run begins that is long enough to be sung.
    fn foresee(&mut self, score: &Score) {
        self.coming = None;
        let aid = &score.aids[self.part];
        let Some(chart) = &aid.chart else { return };
        let lead = self.size.lead;
        let pairs = aid.starts.windows(2).enumerate().skip(self.at);
        let all = pairs.flat_map(|(i, pair)| {
            let from = if i == self.at { self.run } else { 0 };
            aid.runs.iter().skip(from).map(move |run| (pair, run))
        });
        for (pair, run) in all.take(SIGHT) {
            let (t0, s0, s1) = (pair[0].0, pair[0].1, pair[1].1);
            let from = run.partition_point(|m| m.at < s0);
            let to = run.partition_point(|m| m.at < s1 - lead);
            if to < from + 3 {
                continue;
            }
            let (first, last) = (run[from], run[to - 1]);
            let at = (periods::when(chart, first.at) - first.period).max(t0);
            // Its pitch may be raised, which takes more of them.
            let long = periods::when(chart, last.at) - at;
            let mean = (last.at - first.at) / (to - from - 1) as f64;
            let turns = (long * self.fastest / mean.max(1.)) as u64 / TURNS as u64 + 1;
            self.coming = Some((at.max(0.) as u64, 3 * turns + 4));
            return;
        }
    }
    /// Steps that are left of planning the next run.
    fn left(&self) -> u64 {
        let all = self.coming.map_or(0, |c| c.1);
        let go = |n: usize| n.div_ceil(TURNS) as u64;
        let many = self.times.len();
        match self.stage {
            Stage::Times(_) => all.saturating_sub(go(many)).max(1),
            Stage::Sing(_, from) => go(many - from) + go(many) + 1,
            Stage::Join(_, from) => go(many.saturating_sub(from)) + 1,
            Stage::Enter(_) => 1,
            _ => all,
        }
    }
    /// Plan a little further.
    fn plan(&mut self, score: &Score, feed: &mut Feed) -> Result<()> {
        let aid = &score.aids[self.part];
        let chart = aid.chart.as_ref().context("Missing cell")?;
        let recipe = &score.recipe;
        let lead = self.size.lead;
        let planner = Planner {
            recipe,
            chart,
            zero: self.zero as f64,
            shaped: self.shaped,
            room: self.size.room,
        };
        let pair = (aid.starts.get(self.at), aid.starts.get(self.at + 1));
        let (Some(&(t0, s0)), Some(&(t1, s1))) = pair else {
            if let (true, Some(&(t, s)), None) = (score.lands, pair.0, pair.1) {
                // Be back in the source itself at the end. Nothing starts there
                // that could hide a quick change.
                let before = self.at.checked_sub(1).map_or(t, |i| aid.starts[i].0);
                let p = Piece {
                    from: t - landing(lead, t - before),
                    to: t,
                    shift: s - t,
                    like: 1.,
                };
                let mut tape = Tape::new(feed, &mut self.look, self.zero);
                let like = periods::join(&mut tape, self.grains.back(), &p)?;
                if let Some(g) = self.grains.back_mut() {
                    g.fall = (p.from, p.to);
                    g.like.1 = like;
                }
                self.grains.push_back(Grain::copy(&p, t, like));
            }
            self.stage = Stage::Over;
            self.settled = f64::MAX;
            return Ok(());
        };
        let land = match score.lands && self.at + 2 == aid.starts.len() {
            true => landing(lead, t1 - t0),
            false => lead,
        };
        let mut tape = Tape::new(feed, &mut self.look, self.zero);
        let out = &mut self.grains;
        // The last period goes on as a copy, which has to find its way out
        // before the next start. Backwards the loud end of what was before
        // lies just behind.
        let last_mark = s1 - (land - lead + lead * 2.);
        let (first_mark, least) = match recipe.mirror {
            None => (s0, f64::MIN),
            Some(_) => (s0 + lead * 2., s0 + lead * 1.4),
        };
        let marks = |r: &Run| -> &[Mark] { &aid.runs[r.marks.0][r.marks.1..r.marks.2] };
        let mut over = false;
        match self.stage {
            Stage::Open => {
                self.now = Piece {
                    from: t0 - lead,
                    to: t0,
                    shift: s0 - t0,
                    like: 1.,
                };
                self.like = periods::join(&mut tape, out.back(), &self.now)?;
                // Take over from what sounded before this start.
                if let Some(g) = out.back_mut() {
                    g.fall = (t0 - lead, t0);
                    g.like.1 = self.like;
                }
                (self.begun, self.going, self.run) = (false, false, 0);
                self.stage = Stage::Run;
            }
            Stage::Run => {
                let Some(run) = aid.runs.get(self.run) else {
                    self.stage = Stage::Copies(t1 - (land - lead), None);
                    return Ok(());
                };
                self.run += 1;
                let from = run.partition_point(|m| m.at < first_mark);
                let to = run.partition_point(|m| m.at < last_mark);
                if to < from + 3 {
                    return Ok(());
                }
                let (first, last) = (run[from], run[to - 1]);
                let (a, b) = (
                    periods::when(chart, first.at),
                    periods::when(chart, last.at),
                );
                // Copies up to the first period.
                let enter = (a - first.period).max(self.now.to.max(t0)).min(a - 1.);
                let run = Run {
                    marks: (self.run - 1, from, to),
                    a,
                    b,
                    enter,
                };
                self.stage = Stage::Copies(enter, Some(run));
            }
            Stage::Copies(until, run) => {
                let now = &mut self.now;
                if !self.going {
                    self.going = true;
                    // The grain that plays on after a voiced run is there
                    // already.
                    if !(self.begun && now.from == now.to) {
                        out.push_back(Grain::copy(now, until, self.like));
                    } else if let Some(g) = out.back_mut() {
                        g.fall = (until, until);
                    }
                }
                let next = self.finder.next(chart, &mut tape, now)?;
                match next.filter(|p| p.to < until - 1.) {
                    Some(p) => {
                        if let Some(g) = out.back_mut() {
                            g.fall = (p.from, p.to);
                            g.like.1 = p.like;
                        }
                        out.push_back(Grain::copy(&p, until, p.like));
                        *now = p;
                    }
                    None => {
                        self.going = false;
                        self.stage = match run {
                            Some(run) => {
                                self.times.clear();
                                Stage::Times(run)
                            }
                            None => {
                                (self.at, self.run) = (self.at + 1, 0);
                                over = true;
                                Stage::Open
                            }
                        };
                    }
                }
            }
            Stage::Times(run) => {
                let over = planner.times(marks(&run), (run.a, run.b), &mut self.times, TURNS);
                if over {
                    self.stage = match self.times.is_empty() {
                        true => Stage::Run,
                        false => Stage::Sing(run, 0),
                    };
                }
            }
            Stage::Sing(run, from) => {
                let to = (from + TURNS).min(self.times.len());
                let ends = (least, s1 - (land - lead + lead * 1.4));
                for i in from..to {
                    let mut g = planner.sing(marks(&run), &self.times, i, ends);
                    if i == 0 {
                        // What is laid down before all of the run is known must
                        // not hear it any sooner.
                        g.rise = (run.enter, g.at);
                    }
                    out.push_back(g);
                }
                self.stage = match to == self.times.len() {
                    true => Stage::Join(run, 1),
                    false => Stage::Sing(run, to),
                };
            }
            Stage::Join(run, from) => {
                // Neighbours share one blend.
                let own = out.len() - self.times.len();
                let to = (from + TURNS).min(self.times.len());
                for i in own + from..own + to {
                    let from = out[i - 1].fall;
                    let to = &mut out[i];
                    if from.1 >= to.at - 1e-6 {
                        to.rise = (from.0.max(to.rise.0), to.at);
                        out[i - 1].fall = out[i].rise;
                    }
                }
                self.stage = match to == self.times.len() {
                    true => Stage::Enter(run),
                    false => Stage::Join(run, to),
                };
            }
            Stage::Enter(Run { a, enter, .. }) => {
                let i = out.len() - self.times.len();
                let g = &mut out[i];
                g.rise = (enter, g.at);
                let known = if (g.source - g.at - self.now.shift).abs() < 0.02 {
                    1.
                } else {
                    let from = enter + self.now.shift;
                    periods::alike(&mut tape, from, g.place(enter), g.at - enter)?
                };
                g.like.0 = known;
                if let Some(before) = i.checked_sub(1).and_then(|i| out.get_mut(i)) {
                    before.fall = (enter, a);
                    before.like.1 = known;
                }
                // The last period plays on as a copy.
                let g = out.back_mut().context("Nothing was sung")?;
                let end = *g;
                self.begun = end.rate == 1.;
                if self.begun {
                    g.gain = end.gain.min(1.);
                }
                self.now = Piece {
                    from: end.at,
                    to: if self.begun { end.at } else { end.fall.1 },
                    shift: end.source - end.at,
                    like: 1.,
                };
                self.like = 1.;
                self.stage = Stage::Run;
                over = true;
            }
            Stage::Over => {}
        }
        self.settled = self.now.from.min(t1 - land) - 2.;
        if self.stage == Stage::Open {
            // The next start may still take over from what sounds there.
            self.settled = self.settled.max(t1 - land - 2.);
        }
        if over {
            self.foresee(score);
        }
        Ok(())
    }
    /// Frames from `t` on that nothing planned later can change.
    fn ready(&self) -> u64 {
        let to = match self.settled < self.len as f64 {
            true => self.settled.max(0.) as u64,
            false => self.len,
        };
        to.saturating_sub(self.t)
    }
    /// A run needs room for all of its grains.
    fn roomy(&self) -> bool {
        match self.stage {
            Stage::Times(_) if self.times.is_empty() => self.grains.len() <= BEFORE,
            _ => true,
        }
    }
    fn lay(&mut self, feed: &mut Feed, n: u64, out: &mut Out) -> Result<()> {
        // Places are counted from where a grain begins in each `CHUNK`.
        let chunk = self.t - self.t % CHUNK as u64;
        let frames = (self.len - chunk).min(CHUNK as u64) as usize;
        let (a, b) = (chunk as f64, (chunk + frames as u64) as f64);
        while self.grains.front().is_some_and(|g| g.fall.1 <= a) {
            self.grains.pop_front();
        }
        let (own, end) = ((self.t - chunk) as usize, (self.t - chunk + n) as usize);
        let mut sum = [[0f32; 2]; LAY];
        for g in &self.grains {
            if g.rise.0 >= b {
                break;
            }
            let (x, y) = (g.rise.0.max(a), g.fall.1.min(b));
            if x >= y {
                continue;
            }
            let (i, j) = (
                (x - a).ceil() as usize,
                ((y - a).ceil() as usize).min(frames),
            );
            if i.max(own) >= j.min(end) {
                continue;
            }
            let from = g.place(a + i as f64).floor() as i64 - self.sinc.half;
            let whole = g.rate == 1. && (g.source - g.at).fract() == 0.;
            for k in i.max(own)..j.min(end) {
                let t = a + k as f64;
                let x = g.place(t);
                let v = if whole {
                    let at = self.zero + x.round() as i64;
                    self.read.load(feed, at, at + 1)?;
                    let f = self.read.get(at, 1);
                    [f[0], f[1]]
                } else {
                    self.read
                        .at(feed, self.sinc, self.zero + from, x - from as f64)?
                };
                let w = g.weight(t);
                let y = &mut sum[k - own];
                y[0] += v[0] * w;
                y[1] += v[1] * w;
            }
        }
        sum[..n as usize].iter().for_each(|y| out.push(*y));
        self.t += n;
        Ok(())
    }
}
impl Work for Sung {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let (recipe, part) = (&score.recipe, &score.parts[i]);
        let hz = recipe.rate.hz();
        self.part = i;
        self.len = part.len();
        self.zero = part.s.0 as i64;
        self.size = periods::sizes(hz);
        self.shaped = recipe.shaped(part);
        self.fastest = periods::fastest(recipe, part).max(0.1);
        self.sinc = kernel(periods::fastest(recipe, part));
        self.finder.again(similar::sizes(hz));
        self.look.iter_mut().for_each(Slide::clear);
        self.read.clear();
        self.grains.clear();
        self.times.clear();
        self.stage = Stage::Open;
        (self.at, self.run) = (0, 0);
        (self.begun, self.going, self.settled) = (false, false, 0.);
        let from = from.min(self.len);
        self.first = from - from % CHUNK as u64;
        self.t = self.first;
        self.foresee(score);
        self.first
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        if self.t == self.len {
            return Ok(Done::All);
        }
        let n = (self.len - self.t).min(LAY as u64);
        let fits = out.free() >= n as usize;
        if fits && self.ready() >= n {
            self.lay(feed, n, out)?;
            return Ok(match self.t == self.len {
                true => Done::All,
                false => Done::More,
            });
        }
        // What lies before all that is wanted is done with.
        let gone = self.t as f64;
        if self.settled > gone || self.t == self.first {
            let until = gone.min(self.settled);
            while self.grains.len() > 2
                && self.grains[0].fall.1 <= until
                && self.grains[1].fall.1 <= until
            {
                self.grains.pop_front();
            }
        }
        if self.stage == Stage::Over {
            return Ok(Done::Full);
        }
        if !self.roomy() {
            // Only what sounds makes room, and that has to be taken first.
            ensure!(!fits || self.ready() > 0, "Too many periods at once");
            if !fits {
                return Ok(Done::Full);
            }
            let n = self.ready().min(n);
            self.lay(feed, n, out)?;
            return Ok(Done::More);
        }
        self.plan(score, feed)?;
        Ok(Done::More)
    }
    fn owed(&self, to: u64) -> u64 {
        let quiet = match self.t == self.first && self.settled < self.first as f64 {
            true => (self.first - self.settled as u64) / 2048,
            false => 0,
        };
        let run = match self.coming {
            Some((at, _)) if at < to => self.left(),
            _ => 0,
        };
        laying(self.t, to) * 3 / 2 + quiet + run
    }
    fn hurdle(&self) -> Option<u64> {
        let (at, _) = self.coming?;
        Some(at.clamp(self.t, self.len))
    }
}
