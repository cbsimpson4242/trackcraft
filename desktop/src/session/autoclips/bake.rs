// SPDX-License-Identifier: GPL-3.0-or-later
//! What a lane with blocks sounds like, and how a change of that finds its way
//! back into them.
use super::*;
use auto::{cut, dice::Pass, join};

/// The beats of the timeline from the left edge of a block on, in parts of a
/// quarter note.
pub(super) struct Rule<'a> {
    map: &'a [Section],
    zero: f64,
}
impl<'a> Rule<'a> {
    pub fn new(map: &'a [Section], at: u64) -> Self {
        Self {
            map,
            zero: tempo::snapped(map, at as i64),
        }
    }
    pub fn unit(&self, frame: u64) -> f64 {
        ((tempo::beat(self.map, frame as f64) - self.zero) * QUARTER as f64).round()
    }
    pub fn frame(&self, unit: f64) -> u64 {
        tempo::frame(self.map, self.zero + unit / QUARTER as f64)
    }
}
/// Room ahead of the timeline for content that begins before its block.
const BEFORE: u64 = 1 << 44;

/// A stretch of a block without a jump in its content.
pub(super) struct Round {
    /// First frame, and the one after the last.
    pub from: u64,
    pub to: u64,
    /// The place in the content, and in time, that it begins at.
    pub(super) content: f64,
    time: f64,
    pace: f64,
    /// Which one it is, for the dice of its points.
    pub number: u32,
    pass: Pass,
}
impl Round {
    /// The content at a frame.
    pub fn place(&self, rule: &Rule<'_>, frame: u64) -> u64 {
        let far = (rule.unit(frame) - self.time) * self.pace;
        (self.content + far).round().max(0.) as u64
    }
    pub fn frame(&self, rule: &Rule<'_>, place: u64) -> u64 {
        rule.frame(self.time + (place as f64 - self.content) / self.pace)
    }
    /// The same counted from `BEFORE`, for places outside of the timeline too.
    fn far(&self, rule: &Rule<'_>, place: u64) -> u64 {
        let unit = self.time + (place as f64 - self.content) / self.pace;
        let at = tempo::place(rule.map, rule.zero + unit / QUARTER as f64);
        (at + BEFORE as f64).round().max(0.) as u64
    }
}
impl Block {
    fn speed(&self) -> f64 {
        self.pace as f64 / EVEN as f64
    }
    /// Its content from left to right.
    pub(super) fn rounds(&self, rule: &Rule<'_>) -> Vec<Round> {
        let pace = self.speed();
        let one = |number: u32, content: f64, time: f64, end: Option<f64>| Round {
            from: rule.frame(time).max(self.at),
            to: end.map_or(self.end(), |t| rule.frame(t).min(self.end())),
            content,
            time,
            pace,
            number: self.turn.saturating_add(number),
            pass: Pass::round(self.turn.saturating_add(number) as u64),
        };
        let begin = self.offset as f64;
        let Some((a, b)) = self.cycle.filter(|c| self.offset < c.1) else {
            return vec![one(0, begin, 0., None)];
        };
        let (first, long) = ((b as f64 - begin) / pace, (b - a) as f64 / pace);
        let mut out = vec![one(0, begin, 0., Some(first))];
        // Counted from the first one, so that no error adds up.
        for k in 0..MOST_POINTS {
            let time = first + k as f64 * long;
            let next = one(k as u32 + 1, a as f64, time, Some(time + long));
            if next.from >= self.end() {
                break;
            }
            out.push(next);
        }
        out.retain(|r| r.from < r.to);
        out
    }
    /// Where it begins again. Nothing if there are more than so many.
    pub fn turns(&self, map: &[Section], most: usize) -> Vec<u64> {
        if self.cycle.is_none() {
            return vec![];
        }
        let all = self.rounds(&Rule::new(map, self.at));
        match all.len() <= most.max(1) {
            true => all.iter().skip(1).map(|r| r.from).collect(),
            false => vec![],
        }
    }
    /// What it does, as points in frames, with one at either end.
    pub fn heard(&self, map: &[Section]) -> Vec<Point> {
        let rule = Rule::new(map, self.at);
        let mut out: Vec<Point> = vec![];
        for r in self.rounds(&rule) {
            let (a, b) = (r.place(&rule, r.from), r.place(&rule, r.to - 1));
            // Cut on the timeline, where a line is straight in time also if the
            // next point of the content is beyond the edge.
            let mut inner = with_ends(&self.points, (a, b.max(a))).to_vec();
            for p in &mut inner {
                p.at = r.far(&rule, p.at);
            }
            auto::keep_last(&mut inner);
            let mut inner = auto::within(&inner, (BEFORE + r.from, BEFORE + r.to - 1));
            for p in &mut inner {
                p.at -= BEFORE;
            }
            if let Some(p) = inner.first().copied().filter(|p| p.at > r.from) {
                let (at, shape) = (r.from, Shape::Linear);
                inner.insert(0, Point { at, shape, ..p });
            }
            if let Some(p) = inner.last().copied().filter(|p| p.at + 1 < r.to) {
                let (at, shape) = (r.to - 1, Shape::Linear);
                inner.push(Point { at, shape, ..p });
            }
            auto::dice::on_pass(&mut inner, r.pass);
            join(&mut out, &inner);
            out.extend(inner);
        }
        out
    }
    /// Take what a curve does over a round into the content.
    fn write(&mut self, rule: &Rule<'_>, r: &Round, new: &[Point]) {
        let (a, b) = (r.place(rule, r.from), r.place(rule, r.to - 1));
        let old = std::mem::take(&mut self.points);
        let mut inner: Vec<Point> = vec![];
        for p in new {
            // A point that stayed keeps its exact place on the beat.
            let same = |q: &&Point| (a..=b).contains(&q.at) && r.frame(rule, q.at) == p.at;
            let near = old.partition_point(|q| q.at < r.place(rule, p.at.max(r.from + 1) - 1));
            let known = old[near..].iter().take(3).find(same);
            let at = known.map_or_else(|| r.place(rule, p.at), |q| q.at);
            inner.push(Point { at, ..p.on(r.pass.less()) });
        }
        auto::keep_last(&mut inner);
        let ends = (inner.first().map(|p| p.at), inner.last().map(|p| p.at));
        let (Some(first), Some(last)) = ends else {
            self.points = old;
            return;
        };
        let head = old.iter().filter(|p| p.at < a.min(first));
        let tail = old.iter().filter(|p| p.at > b.max(last));
        self.points = head.chain(&inner).chain(tail).copied().collect();
    }
}
/// A curve between two places, both included, with a point at either end.
pub(super) fn slice(points: &[Point], (from, to): (u64, u64)) -> Vec<Point> {
    auto::within(with_ends(points, (from, to)), (from, to))
}
/// The points between two places, and the one that leads to each of them.
fn with_ends(points: &[Point], (from, to): (u64, u64)) -> &[Point] {
    let first = points.partition_point(|p| p.at <= from).max(1) - 1;
    let last = points.partition_point(|p| p.at < to);
    &points[first.min(points.len())..(last + 1).min(points.len())]
}
/// Points in the place of what a curve does over some frames.
pub(super) fn splice(out: &mut Vec<Point>, (from, end): (u64, u64), mut inner: Vec<Point>) {
    if out.is_empty() {
        *out = inner;
        return;
    }
    let head = from.checked_sub(1).and_then(|at| cut(out, at));
    let after = cut(out, end).unwrap_or(out.len());
    let tail = out.split_off(after);
    out.truncate(head.map_or(0, |i| i + 1));
    join(out, &inner);
    join(&mut inner, &tail);
    out.extend(inner);
    out.extend(tail);
}
impl Held {
    /// The curve that all of it comes to.
    pub fn heard(&self, ground: &Ground) -> Result<Vec<Point>> {
        let mut out = self.under.clone();
        let mut all = self.blocks.iter().filter(|b| !b.muted).peekable();
        if out.is_empty() && all.peek().is_some() {
            out.extend(ground.neutral.map(|v| Point::new(0, v, Shape::Linear)));
        }
        // Without anything between them, one holds until the next.
        let alone = out.is_empty();
        let mut points = 0;
        for b in all {
            let inner = b.heard(&ground.map);
            points += inner.len();
            ensure!(
                points <= MOST_POINTS,
                "These are more repeats than fit into a lane"
            );
            match alone {
                true => {
                    join(&mut out, &inner);
                    out.extend(inner);
                }
                false => splice(&mut out, (b.at, b.end()), inner),
            }
        }
        Ok(out)
    }
    /// Take over what somebody changed in the curve, from `old` to `new`.
    pub(super) fn absorb(&mut self, old: &[Point], new: &[Point], ground: &Ground) {
        let differ = |span| slice(old, span) != slice(new, span);
        let (mut free, mut from) = (vec![], 0);
        for b in self.blocks.iter_mut().filter(|b| !b.muted) {
            if from < b.at {
                free.push((from, b.at - 1));
            }
            from = b.end();
            let rule = Rule::new(&ground.map, b.at);
            for r in b.rounds(&rule) {
                let span = (r.from, r.to - 1);
                if differ(span) {
                    b.write(&rule, &r, &slice(new, span));
                }
            }
        }
        free.push((from, MAX_FRAMES));
        for span in free.into_iter().filter(|s| differ(*s)) {
            if self.under.is_empty() {
                // From now on there is a curve between the blocks: what was
                // heard there until now.
                self.under = old.to_vec();
                if self.under.is_empty() {
                    self.under = new.to_vec();
                }
            }
            // Points that are only there to end the stretch say nothing.
            let mut inner = slice(new, span);
            let real = |at: u64| new.binary_search_by_key(&at, |p| p.at).is_ok();
            if span.1 == MAX_FRAMES && inner.len() > 1 && !real(span.1) {
                inner.pop();
            }
            if span.0 == 0 && inner.len() > 1 && !real(0) {
                inner.remove(0);
            }
            let head = self.under.partition_point(|p| p.at < span.0);
            let mut out = self.under.clone();
            if span.0 > 0 {
                cut(&mut out, span.0 - 1);
            }
            let cut_at = (span.1 < MAX_FRAMES).then(|| cut(&mut out, span.1 + 1));
            let tail = match cut_at.flatten() {
                Some(i) => out.split_off(i),
                None => vec![],
            };
            out.retain(|p| p.at < span.0);
            debug_assert!(out.len() >= head);
            join(&mut out, &inner);
            join(&mut inner, &tail);
            out.extend(inner);
            out.extend(tail);
            self.under = out;
        }
    }
}
