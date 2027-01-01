// SPDX-License-Identifier: GPL-3.0-or-later
//! Grain: the first mode of all. Windows of the source are laid over each
//! other where they are alike, at even distances in a signal that is as many
//! times too long as the pitch is higher, and that is then read faster.
//!
//! The whole map is one part. Near a marker the place of a window is given by
//! that alone, so the work can begin at any of them with the same result.
use super::*;

/// The map of a whole clip, with the intermediate signal in place of time.
pub(in super::super) struct Course {
    pitch: f64,
    /// None where the signal is the sound.
    sinc: Option<Sinc>,
    /// (intermediate frame, source frame)
    map: Vec<(f64, f64)>,
    pins: Vec<(i64, i64)>,
}
impl Course {
    pub fn new(anchors: &[(u64, u64)], cents: i32) -> Self {
        let pitch = 2f64.xpowf(cents as f64 / 1200.);
        let map: Vec<_> = anchors
            .iter()
            .map(|a| (a.1 as f64 * pitch, a.0 as f64))
            .collect();
        Self {
            pitch,
            // Raising pitch also lowers the cutoff.
            sinc: (cents != 0).then(|| Sinc::new(pitch)),
            pins: map
                .iter()
                .map(|p| (p.0.round() as i64, p.1 as i64))
                .collect(),
            map,
        }
    }
    /// The source frame at a frame of the clip.
    pub fn source(&self, t: f64) -> f64 {
        at(&self.map, t * self.pitch)
    }
    /// Both windows over an anchor use its exact position, so a transient
    /// under the anchor lands on its frame without a ghost.
    fn pinned(&self, centre: i64, hop: i64) -> Option<i64> {
        let i = self.pins.partition_point(|p| p.0 < centre);
        self.pins[i.saturating_sub(1)..(i + 1).min(self.pins.len())]
            .iter()
            .min_by_key(|p| (p.0 - centre).abs())
            .filter(|p| (p.0 - centre).abs() < hop)
            .map(|p| p.1 + centre - p.0)
    }
    /// The last window up to an intermediate frame whose place is given.
    fn entry(&self, to: i64, hop: i64) -> (i64, i64) {
        let last = self.pins.partition_point(|p| p.0 <= to + hop);
        for p in self.pins[..last].iter().rev() {
            for c in [p.0.div_euclid(hop) * hop + hop, p.0.div_euclid(hop) * hop] {
                if c > 0 && c <= to {
                    if let Some(from) = self.pinned(c, hop) {
                        return (c, from);
                    }
                }
            }
        }
        (0, self.pins[0].1)
    }
}

pub struct Grain {
    /// Frames between windows, how far they are moved, and the frames per
    /// frame of a thinned copy.
    hop: i64,
    search: i64,
    step: i64,
    /// Centre of the current window: intermediate and source.
    centre: i64,
    from: i64,
    fade: Vec<f32>,
    slides: [Slide; 2],
    /// Thinned copies.
    target: Vec<f32>,
    wide: Vec<f32>,
    /// The intermediate signal from frame `base` on.
    mid: Vec<f32>,
    base: i64,
    room: usize,
    pitch: f64,
    t: u64,
    len: u64,
}
/// Source frames that a pass over every fourth frame takes.
fn thin(x: &[f32], step: usize, out: &mut Vec<f32>) {
    out.clear();
    out.extend(x.chunks_exact(2).step_by(step).flatten());
}
fn course(score: &Score) -> Result<&Course> {
    score.course.as_ref().context("Missing map")
}
/// Where the signal had been read from its first frame on without a break, the
/// last bit of a place was another.
const WHOLE: i64 = 1 << 14;
impl Grain {
    pub fn new<'a>(all: impl Iterator<Item = (&'a Score, usize)> + Clone) -> Self {
        let fold = all
            .clone()
            .map(|(s, _)| s.recipe.rate.fold())
            .max()
            .unwrap_or(1);
        let hop = HOP as usize * fold;
        let near = (HOP + 2 * SEARCH) as usize * fold + 4 * fold;
        let taps = |s: &Score| {
            let c = s.course.as_ref();
            c.map_or(0, |c| {
                (LAY as f64 * c.pitch) as usize + c.sinc.as_ref().map_or(0, |s| s.taps)
            })
        };
        let room = (all.map(|(s, _)| taps(s)).max().unwrap_or(0) + hop) * 2 + CHUNK;
        Self {
            hop: 0,
            search: 0,
            step: 1,
            centre: 0,
            from: 0,
            fade: Vec::with_capacity(hop),
            slides: [Slide::new(near), Slide::new(near)],
            target: Vec::with_capacity(near),
            wide: Vec::with_capacity(near),
            mid: Vec::with_capacity(room * 2),
            base: 0,
            room,
            pitch: 1.,
            t: 0,
            len: 0,
        }
    }
    /// Choose the source position of the window centred at `centre`.
    fn pick(&mut self, course: &Course, feed: &mut Feed, centre: i64) -> Result<i64> {
        let (hop, search, step) = (self.hop, self.search, self.step);
        if let Some(from) = course.pinned(centre, hop) {
            return Ok(from);
        }
        let (lo, hi) = feed.region;
        let (lo, hi) = (lo + hop, hi - hop);
        let natural = self.from + hop;
        let mut ideal = at(&course.map, centre as f64).round() as i64;
        if lo > hi {
            return Ok(ideal);
        }
        ideal = ideal.clamp(lo, hi);
        if (natural - ideal).abs() <= 1 {
            return Ok(natural);
        }
        let (a, b) = ((ideal - search).max(lo), (ideal + search).min(hi));
        let [one, two] = &mut self.slides;
        // Coarse pass on every fourth position and frame, then a full one near
        // it.
        let first = ideal - (ideal - a) / step * step;
        one.load(feed, natural - hop, natural)?;
        two.load(feed, (first - hop).min(a - hop), b.max(ideal))?;
        let target = one.get(natural - hop, hop);
        thin(target, step as usize, &mut self.target);
        thin(
            two.get(first - hop, b - first + hop),
            step as usize,
            &mut self.wide,
        );
        let (coarse, wide) = (&self.target, &self.wide);
        let rough = |at: i64| {
            let i = (at - first) as usize / step as usize * 2;
            similarity(coarse, &wide[i..i + coarse.len()])
        };
        let score = |at: i64| similarity(target, two.get(at - hop, hop));
        let mut best = (rough(ideal), ideal);
        for at in (first..=b).step_by(step as usize) {
            let s = rough(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        let near = best.1;
        best.0 = score(near);
        for at in (near - step + 1).max(a)..=(near + step - 1).min(b) {
            let s = score(at);
            if s > best.0 {
                best = (s, at);
            }
        }
        Ok(best.1)
    }
    /// Append the frames between this window's centre and the next.
    fn advance(&mut self, course: &Course, feed: &mut Feed) -> Result<()> {
        let hop = self.hop;
        let centre = self.centre + hop;
        let to = self.pick(course, feed, centre)?;
        let [one, two] = &mut self.slides;
        one.load(feed, self.from, self.from + hop)?;
        let a = one.get(self.from, hop);
        if self.from == to - hop {
            self.mid.extend_from_slice(a);
        } else {
            two.load(feed, to - hop, to)?;
            let b = two.get(to - hop, hop);
            for (i, (x, y)) in a.chunks_exact(2).zip(b.chunks_exact(2)).enumerate() {
                let w = self.fade[i];
                self.mid.push(x[0] + (y[0] - x[0]) * w);
                self.mid.push(x[1] + (y[1] - x[1]) * w);
            }
        }
        self.centre = centre;
        self.from = to;
        Ok(())
    }
}
impl Work for Grain {
    fn begin(&mut self, score: &Score, i: usize, from: u64) -> u64 {
        let fold = score.recipe.rate.fold() as i64;
        (self.hop, self.search, self.step) = (HOP * fold, SEARCH * fold, 4 * fold);
        let hop = self.hop;
        if self.fade.len() != hop as usize {
            self.fade.clear();
            let all =
                (0..hop).map(|i| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / hop as f32).xcos());
            self.fade.extend(all);
        }
        self.slides.iter_mut().for_each(Slide::clear);
        self.len = score.parts[i].len();
        self.t = from.min(self.len);
        self.mid.clear();
        let Some(course) = &score.course else {
            return self.t;
        };
        self.pitch = course.pitch;
        let half = course.sinc.as_ref().map_or(0, |s| s.half);
        let need = (self.t as f64 * course.pitch) as i64 - half;
        (self.centre, self.from) = course.entry(need, hop);
        self.base = self.centre;
        if self.centre == 0 {
            // Silence before the first frame, so every output has a full set
            // of taps.
            self.base = -half;
            self.mid.resize(half as usize * 2, 0.);
        }
        self.t
    }
    fn step(&mut self, score: &Score, feed: &mut Feed, out: &mut Out) -> Result<Done> {
        let n = (self.len - self.t).min(LAY as u64);
        if n == 0 {
            return Ok(Done::All);
        }
        let course = course(score)?;
        let end = self.base + self.mid.len() as i64 / 2;
        let half = course.sinc.as_ref().map_or(0, |s| s.half);
        let first = (self.t as f64 * course.pitch) as i64 - half;
        let last = ((self.t + n - 1) as f64 * course.pitch) as i64 + half;
        if last >= end {
            // What nobody needs any more makes room.
            if self.mid.len() / 2 + self.hop as usize > self.room {
                let gone = (first.min(end) - self.base).max(0) as usize;
                self.mid.copy_within(gone * 2.., 0);
                self.mid.truncate(self.mid.len() - gone * 2);
                self.base += gone as i64;
            }
            self.advance(course, feed)?;
            return Ok(Done::More);
        }
        if out.free() < n as usize {
            return Ok(Done::Full);
        }
        for t in self.t..self.t + n {
            let x = t as f64 * course.pitch;
            let i = x as i64;
            let Some(sinc) = &course.sinc else {
                let i = (i - self.base) as usize * 2;
                out.push([self.mid[i], self.mid[i + 1]]);
                continue;
            };
            let from = if i < WHOLE { -half } else { self.base.max(0) };
            let y = x - from as f64;
            let whole = y.floor();
            let k = (from + whole as i64 - half + 1 - self.base) as usize * 2;
            out.push(sinc.mix(&self.mid[k..k + sinc.taps * 2], y - whole));
        }
        self.t += n;
        Ok(match self.t == self.len {
            true => Done::All,
            false => Done::More,
        })
    }
    fn owed(&self, to: u64) -> u64 {
        // Windows that come before the first frame are made too.
        let ahead = self.base + self.mid.len() as i64 / 2;
        let wants = (to as f64 * self.pitch) as i64 + self.hop;
        laying(self.t, to) + ((wants - ahead).max(0) / self.hop.max(1)) as u64
    }
}
