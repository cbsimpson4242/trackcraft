// SPDX-License-Identifier: GPL-3.0-or-later
//! How the frames of a clip's source go round where something in it repeats.
//!
//! Frames count on through the repeats, but what a clip has for each place of
//! its content is there once: its notes, its events, and the curves of its own
//! automation. Those have their points in the first round. What lies behind the
//! end of the loop is hidden and kept.
use super::{laid::Path, *};
use crate::audio::automation::{dice::Pass, Curve, Point};
use crate::session::events::Turn;

/// The way of one clip.
pub(crate) enum Cycle<'a> {
    /// Nothing repeats.
    Once,
    Notes(Path<'a>, u8),
    Events(Turn),
}
/// A stretch of a clip without a jump, in frames of its source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Round {
    /// Where it is, with repeats counted on.
    pub at: u64,
    pub to: u64,
    /// The first and the last frame that it plays, in the first round.
    pub from: u64,
    pub last: u64,
    number: u64,
}

impl Lane {
    /// How a clip of this lane goes round.
    pub(crate) fn cycle<'a>(&self, c: &'a Clip) -> Cycle<'a> {
        if let Some(t) = c.reel.as_ref().and_then(|r| r.repeat) {
            return Cycle::Events(t);
        }
        match &self.sequence {
            Some(seq) if c.repeat().is_some() => {
                Cycle::Notes(Path::of(seq, self.swing, c), self.swing)
            }
            _ => Cycle::Once,
        }
    }
    /// Some clip repeats and has curves of its own.
    pub(in crate::session) fn rounds_curves(&self) -> bool {
        let drawn = |c: &Clip| c.curves.iter().any(|x| !x.points.is_empty());
        let mut all = self.clips.iter();
        all.any(|c| c.loops() && drawn(c) && self.cycle(c).repeats())
    }
    /// The clip with the curves of its automation written out through its
    /// repeats.
    pub(crate) fn written_out(&self, c: &Clip) -> Clip {
        let mut out = c.clone();
        let cycle = self.cycle(c);
        if !cycle.repeats() {
            return out;
        }
        for curve in out.curves.iter_mut().filter(|x| !x.points.is_empty()) {
            curve.points = cycle.lay(c, &curve.points);
        }
        out
    }
}
impl Cycle<'_> {
    pub fn repeats(&self) -> bool {
        match self {
            Self::Once => false,
            Self::Notes(path, _) => path.turn.is_some(),
            Self::Events(_) => true,
        }
    }
    /// The place in the first round that a frame of the source plays.
    pub fn fold(&self, x: u64) -> u64 {
        match self {
            Self::Once => x,
            Self::Notes(path, swing) => match path.fold(path.axis.whole(x, *swing)) {
                (_, 0) => x,
                (tick, _) => path.axis.frame(tick),
            },
            Self::Events(t) => match t.round(x) {
                0 => x.min(t.end() - 1),
                n => (x - (t.begins(n) - t.from)).min(t.end() - 1),
            },
        }
    }
    /// The round that a frame of the source is in.
    pub fn number(&self, x: u64) -> u64 {
        match self {
            Self::Once => 0,
            Self::Notes(path, swing) => path.fold(path.axis.whole(x, *swing)).1,
            Self::Events(t) => t.round(x),
        }
    }
    /// Where a frame of the first round is in another one.
    fn place(&self, round: &Round, x: u64) -> u64 {
        let at = match self {
            _ if round.number == 0 => x,
            Self::Once => x,
            Self::Notes(path, swing) => {
                let len = path.turn.map_or(0., |t| t.1);
                let tick = path.axis.whole(x, *swing) + round.number as f64 * len;
                path.axis.frame(tick)
            }
            Self::Events(t) => x + t.begins(round.number) - t.from,
        };
        at.clamp(round.at, round.to - 1)
    }
    /// Everything that a clip plays, round by round.
    pub fn rounds(&self, c: &Clip) -> Vec<Round> {
        let (first, end) = (c.offset, c.offset + c.len.max(1));
        let whole = Round {
            at: first,
            to: end,
            from: first,
            last: end - 1,
            number: 0,
        };
        match self {
            Self::Notes(path, _) if path.turn.is_some() => {
                let source = |tick: f64| match tick {
                    t if t == path.last => end,
                    t if t == path.first => first,
                    t => path.axis.frame(t),
                };
                let round = |run: laid::Run| {
                    let (at, to) = (source(run.at), source(run.to));
                    let from = match run.round {
                        0 => at,
                        _ => path.axis.frame(run.from),
                    };
                    let over = path.axis.frame(run.from + run.to - run.at);
                    (at < to).then_some(Round {
                        at,
                        to,
                        from,
                        last: over.max(from + 1) - 1,
                        number: run.round,
                    })
                };
                path.runs().filter_map(round).collect()
            }
            Self::Events(t) => {
                let mut out = vec![];
                let (mut at, mut number) = (first, t.round(first));
                while at < end {
                    let by = t.begins(number) - t.from;
                    let to = t.begins(number + 1).min(end);
                    let from = (at - by).min(t.end() - 1);
                    out.push(Round {
                        at,
                        to,
                        from,
                        // The odd frame of a round repeats the one before it.
                        last: (to - 1 - by).clamp(from, t.end().max(from + 1) - 1),
                        number,
                    });
                    (at, number) = (to, number + 1);
                }
                out
            }
            _ => vec![whole],
        }
    }
    /// The rounds in which each place of a clip is shown for the first time.
    /// There are two if it starts somewhere inside of its loop.
    pub fn window(&self, c: &Clip) -> Vec<Round> {
        if !self.repeats() {
            return self.rounds(c);
        }
        let mut all = self.rounds(c).into_iter();
        let Some(first) = all.next() else {
            return vec![];
        };
        let (from, end) = match self {
            Self::Notes(path, _) => {
                let (from, len) = path.turn.unwrap_or_default();
                (path.axis.frame(from), path.axis.frame(from + len))
            }
            Self::Events(t) => (t.from, t.end()),
            Self::Once => return vec![first],
        };
        let mut out = vec![first];
        // What comes before the loop is there once, so the first of them is
        // whole if it holds the start of the loop.
        if first.from > from && first.last + 1 >= end {
            if let Some(mut next) = all.next() {
                let last = next.last.min(first.from - 1);
                if last >= next.from {
                    next.to = next.to.min(self.place(&next, last) + 1);
                    next.last = last;
                    out.push(next);
                }
            }
        }
        out
    }
    /// Where the first round shows what a clip plays at a frame of its source.
    pub fn home(&self, c: &Clip, x: u64) -> u64 {
        if !self.repeats() {
            return x;
        }
        let first = self.fold(x);
        let window = self.window(c);
        let holds = |r: &&Round| (r.at..r.to).contains(&x);
        if window.iter().any(|r| holds(&r)) {
            return x;
        }
        let there = |r: &&Round| (r.from..=r.last).contains(&first);
        let round = window.iter().find(there);
        round.map_or(first, |r| self.place(r, first))
    }
    /// The points of a curve as a clip goes through them, with repeats counted
    /// on. Every round has a point at both ends.
    pub fn lay(&self, c: &Clip, points: &[Point]) -> Vec<Point> {
        self.through(&self.rounds(c), points)
    }
    pub fn through(&self, rounds: &[Round], points: &[Point]) -> Vec<Point> {
        let mut out: Vec<Point> = vec![];
        // Most rounds are alike.
        let mut known: Option<((u64, u64), Vec<Point>)> = None;
        for r in rounds {
            let span = (r.from, r.last);
            if known.as_ref().is_none_or(|k| k.0 != span) {
                known = Some((span, auto::within(points, span)));
            }
            let Some((_, part)) = &known else { continue };
            let mut inner = part.clone();
            for p in &mut inner {
                p.at = self.place(r, p.at);
            }
            auto::dice::on_pass(&mut inner, Pass::round(r.number));
            // The last value of a round is there to its end.
            if let Some(p) = inner.last_mut().filter(|p| p.at + 1 < r.to) {
                let held = Point { at: r.to - 1, ..*p };
                p.shape = auto::Shape::Linear;
                inner.push(held);
            }
            auto::keep_last(&mut inner);
            auto::join(&mut out, &inner);
            out.extend(inner);
        }
        out
    }
    /// Points at frames of the source brought back to the first round. Of two
    /// at the same place the later one counts.
    pub fn back(&self, points: &mut Vec<Point>) {
        if !self.repeats() {
            return;
        }
        for p in points.iter_mut() {
            *p = p.on(Pass::round(self.number(p.at)).less());
            p.at = self.fold(p.at);
        }
        points.sort_by_key(|p| p.at);
        auto::keep_last(points);
    }
    /// Curves in the first round, for a clip whose source is laid out anew:
    /// `f` gives the new place of a frame.
    pub fn moved(curves: &mut [Curve], f: impl Fn(u64) -> u64) {
        for c in curves {
            c.points.iter_mut().for_each(|p| p.at = f(p.at));
            auto::unmet(&mut c.points);
        }
    }
}
