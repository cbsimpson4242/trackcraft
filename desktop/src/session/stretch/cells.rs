// SPDX-License-Identifier: GPL-3.0-or-later
//! Cells: what the modes that carry a sound on across its attacks render.
//!
//! The older modes cut a clip at every onset. A cell reaches over many of
//! them. It is a pure function of the source around it, the pins inside it and
//! the recipe, so cells render on any thread in any order, and one whose pins
//! have only moved together is used again.
use super::*;
use crate::audio::exact::Exact;

/// A source frame that is held at a frame of the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session) struct Pin {
    pub s: u64,
    pub t: u64,
    /// Something starts here, so the sound around it keeps its own speed. The
    /// other pins are markers and tempo changes on a held sound.
    pub hit: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::session) struct Cell {
    /// Both edges and all between them, rising.
    pub pins: Vec<Pin>,
}
impl Cell {
    pub fn part(&self) -> Part {
        let (a, b) = (self.pins[0], self.pins[self.pins.len() - 1]);
        Part {
            s: (a.s, b.s),
            t: (a.t, b.t),
        }
    }
    /// The same pins, wherever on the timeline.
    pub fn like(&self, other: &Self) -> bool {
        let (a, b) = (self.pins[0].t, other.pins[0].t);
        self.pins.len() == other.pins.len()
            && self
                .pins
                .iter()
                .zip(&other.pins)
                .all(|(p, q)| p.s == q.s && p.hit == q.hit && p.t - a == q.t - b)
    }
    /// Every frame plays at its own speed.
    pub fn even(&self) -> bool {
        self.pins
            .windows(2)
            .all(|w| w[1].s - w[0].s == w[1].t - w[0].t)
    }
}

/// How a mode likes its cells.
pub(super) struct Taste {
    /// Cut a held sound too, where nothing starts for long.
    pub anywhere: bool,
    /// Cut where a marker divides changed from unchanged sound.
    pub at_markers: bool,
    /// Shortest cell, in frames.
    pub least: u64,
}

/// Source frames per place where a cell may end.
const GRID: u64 = LONGEST;

/// What is known of a map besides its anchors.
pub(super) struct Heard<'a> {
    /// Onsets that stand out at the sensitivity of the clip.
    pub strong: &'a [(u64, f32)],
    /// All that were found, which tells what a marker is meant for.
    pub any: &'a [(u64, f32)],
    /// Clip frames of anchors that only follow the tempo of the project.
    pub paced: &'a [u64],
    /// `SHORTEST` at the rate of the source.
    pub near: u64,
}

/// The pins of a whole map. With `cut` every marker counts as a start.
pub(super) fn pins(anchors: &[(u64, u64)], heard: &Heard, cut: bool) -> Vec<Pin> {
    let Heard {
        strong,
        any,
        paced,
        near: least,
    } = *heard;
    let paced = |a: (u64, u64)| paced.binary_search(&a.1).is_ok();
    let pin = |p: (u64, u64), hit| Pin {
        s: p.0,
        t: p.1,
        hit,
    };
    let last = anchors.len() - 1;
    let mut out = vec![pin(anchors[0], true)];
    let speed = |a: (u64, u64), b: (u64, u64)| (b.1 - a.1) as f64 / (b.0 - a.0) as f64;
    // An onset next to a marker keeps its distance from it.
    let near = |i: usize| {
        let (before, a, after) = (anchors[i - 1], anchors[i], anchors[i + 1]);
        // A change of tempo means no onset. One near it stays where the map has
        // it, and stands for the anchor.
        if paced(a) {
            let (u, v) = (speed(before, a), speed(a, after));
            let i = strong.partition_point(|o| o.0 + least < a.0);
            let close = strong[i..].iter().take_while(|o| o.0 < a.0 + least);
            let best = close.min_by_key(|o| o.0.abs_diff(a.0))?.0;
            let own = if best < a.0 { u } else { v };
            let t = a.1 as f64 + (best as f64 - a.0 as f64) * own;
            let t = t.round().max(0.) as u64;
            let inside = before.0 < best && before.1 < t && best < after.0 && t < after.1;
            return inside.then_some((best, t));
        }
        let i = any.partition_point(|o| o.0 + least < a.0);
        let close = any[i..].iter().take_while(|o| o.0 < a.0 + least);
        let best = close.min_by_key(|o| o.0.abs_diff(a.0))?.0;
        let t = (a.1 + best).checked_sub(a.0)?;
        let inside = before.0 < best && before.1 < t && best < after.0 && t < after.1;
        inside.then_some((best, t))
    };
    let clear = |p: Pin, q: (u64, u64)| p.s + least <= q.0 && p.t + least <= q.1;
    let mut next = 0;
    for (i, w) in anchors.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let speed = speed(a, b);
        // A marker takes the onset beside it along.
        let end = match (i + 1 < last).then(|| near(i + 1)).flatten() {
            Some(p) => pin(p, true),
            None => pin(b, i + 1 == last || cut && !paced(b)),
        };
        next += strong[next..].partition_point(|o| o.0 <= a.0);
        while let Some(&(s, _)) = strong.get(next).filter(|o| o.0 < b.0) {
            next += 1;
            let p = (s, a.1 + ((s - a.0) as f64 * speed).round() as u64);
            let room = p.0 + least <= end.s && p.1 + least <= end.t;
            if clear(out[out.len() - 1], p) && room {
                out.push(pin(p, true));
            }
        }
        // Markers may be as close as ten milliseconds. They all count.
        while out.len() > 1 && (out[out.len() - 1].s >= end.s || out[out.len() - 1].t >= end.t) {
            out.pop();
        }
        out.push(end);
    }
    out
}

/// One cell from every start to the next.
pub(super) fn slices(pins: &[Pin]) -> Vec<Cell> {
    let mut out: Vec<Cell> = vec![];
    let mut own = vec![pins[0]];
    for p in &pins[1..] {
        own.push(*p);
        if p.hit {
            out.push(Cell { pins: own });
            own = vec![*p];
        }
    }
    out
}

/// Divide the pins into cells. A place depends on the source near it alone, so
/// an edit elsewhere leaves it where it is.
pub(super) fn cells(pins: &[Pin], strong: &[(u64, f32)], taste: &Taste) -> Vec<Cell> {
    let (first, last) = (pins[0], pins[pins.len() - 1]);
    // Pins that also start a cell, and new ones for held sounds.
    let mut joints: Vec<Pin> = vec![];
    if taste.at_markers {
        for w in pins.windows(3) {
            let even = |a: Pin, b: Pin| b.s - a.s == b.t - a.t;
            if even(w[0], w[1]) != even(w[1], w[2]) {
                joints.push(w[1]);
            }
        }
    }
    let marked = joints.len();
    let force = |s: u64| {
        let i = strong.partition_point(|o| o.0 < s);
        strong.get(i).filter(|o| o.0 == s).map_or(0., |o| o.1)
    };
    for g in first.s / GRID..=last.s / GRID {
        let (a, b) = (g * GRID + GRID / 8, (g + 1) * GRID - GRID / 8);
        let inside = |p: &&Pin| p.hit && p.s >= a && p.s < b && p.s > first.s && p.s < last.s;
        let best = pins
            .iter()
            .skip(pins.partition_point(|p| p.s < a))
            .take_while(|p| p.s < b)
            .filter(inside)
            // Of equals the first.
            .rev_max(|p| force(p.s));
        if let Some(p) = best {
            joints.push(p);
        } else if taste.anywhere {
            let s = g * GRID + GRID / 2;
            let i = pins.partition_point(|p| p.s <= s);
            if i == 0 || i == pins.len() {
                continue;
            }
            let (p, q) = (pins[i - 1], pins[i]);
            if p.s == s {
                joints.push(p);
                continue;
            }
            let t = p.t + ((s - p.s) as f64 * (q.t - p.t) as f64 / (q.s - p.s) as f64) as u64;
            if t > p.t && t < q.t {
                joints.push(Pin { s, t, hit: false });
            }
        }
    }
    let (told, found) = joints.split_at(marked);
    let far =
        |p: &Pin, q: &Pin| p.s.abs_diff(q.s) >= taste.least && p.t.abs_diff(q.t) >= taste.least;
    let mut all: Vec<Pin> = told.to_vec();
    all.extend(
        found
            .iter()
            .filter(|p| told.iter().chain([&first, &last]).all(|q| far(p, q))),
    );
    all.sort_by_key(|p| p.s);
    all.dedup_by_key(|p| p.s);
    let mut out = vec![];
    let mut from = 0;
    let mut start = first;
    for end in all.into_iter().chain([last]) {
        let mut own = vec![start];
        while from < pins.len() && pins[from].s <= start.s {
            from += 1;
        }
        while from < pins.len() && pins[from].s < end.s {
            own.push(pins[from]);
            from += 1;
        }
        own.push(end);
        out.push(Cell { pins: own });
        start = end;
    }
    out
}
/// The item with the largest key, the first of several.
trait RevMax {
    fn rev_max(self, key: impl Fn(&Pin) -> f32) -> Option<Pin>;
}
impl<'a, I: Iterator<Item = &'a Pin>> RevMax for I {
    fn rev_max(self, key: impl Fn(&Pin) -> f32) -> Option<Pin> {
        self.copied().fold(None, |best: Option<Pin>, p| match best {
            Some(b) if key(&b) >= key(&p) => Some(b),
            _ => Some(p),
        })
    }
}

/// A cell in the time of its pitched signal, in which the source moves on at
/// its own speed around everything that starts.
pub(super) struct Chart {
    pub clock: Clock,
    /// (pitched frame, source frame from the start of the cell).
    pub map: Vec<(f64, f64)>,
    /// The pins, likewise.
    pub pins: Vec<(f64, i64, bool)>,
    /// How far before and after each pin the source keeps its own speed.
    pub calm: Vec<(f64, f64)>,
}
impl Chart {
    /// `after` and `before` are how many frames around a start stay as they
    /// are, where there is room.
    pub fn new(recipe: &Recipe, cell: &Cell, before: f64, after: f64) -> Self {
        Self::with(Clock::over(recipe, cell), recipe, cell, before, after)
    }
    pub fn with(clock: Clock, recipe: &Recipe, cell: &Cell, before: f64, after: f64) -> Self {
        let zero = cell.pins[0];
        let pins: Vec<(f64, i64, bool)> = cell
            .pins
            .iter()
            .map(|p| {
                (
                    clock.at((p.t - zero.t) as f64),
                    (p.s - zero.s) as i64,
                    p.hit,
                )
            })
            .collect();
        // Backwards a sound swells up to its start and ends there.
        let (before, after) = match recipe.mirror {
            None => (before, after),
            Some(_) => (after, before),
        };
        let mut map: Vec<(f64, f64)> = vec![];
        let mut calm = vec![(0., 0.); pins.len()];
        let mut put = |u: f64, s: f64| {
            if map.last().is_none_or(|l| u > l.0 + 1e-6 && s > l.1 + 1e-6) {
                map.push((u, s));
            }
        };
        for (i, p) in pins.iter().enumerate() {
            let (u, s) = (p.0, p.1 as f64);
            let gap = |q: &(f64, i64, bool)| (q.0 - u).abs().min((q.1 as f64 - s).abs());
            if p.2 && i > 0 {
                let d = before.min(gap(&pins[i - 1]) * 0.4);
                calm[i].0 = d;
                put(u - d, s - d);
            }
            put(u, s);
            if p.2 && i + 1 < pins.len() {
                let d = after.min(gap(&pins[i + 1]) * 0.4);
                calm[i].1 = d;
                put(u + d, s + d);
            }
        }
        Self {
            clock,
            map,
            pins,
            calm,
        }
    }
    /// Source frame at a pitched one, from the start of the cell.
    pub fn source(&self, u: f64) -> f64 {
        match self.map.len() {
            1 => self.map[0].1 + u - self.map[0].0,
            _ => at(&self.map, u),
        }
    }
    pub fn end(&self) -> f64 {
        self.clock.end()
    }
}
impl Clock {
    /// For a cell, whose source does not move on evenly.
    fn over(recipe: &Recipe, cell: &Cell) -> Self {
        let part = cell.part();
        let steady = Self::new(recipe, &part);
        if steady.steady.is_some() || cell.pins.len() == 2 {
            return steady;
        }
        let places: Vec<(f64, f64)> = cell
            .pins
            .iter()
            .map(|p| ((p.t - part.t.0) as f64, p.s as f64))
            .collect();
        let ratio = |t: f64| 2f64.xpowf(recipe.cents_at(at(&places, t)) / 1200.);
        let len = part.len();
        let mut table = vec![0.];
        let (mut last, mut sum) = (ratio(0.), 0.);
        for i in 1..=len as usize / GRAIN + 1 {
            let next = ratio((i * GRAIN) as f64);
            sum += 0.5 * (last + next) * GRAIN as f64;
            table.push(sum);
            last = next;
        }
        Self {
            table,
            len,
            steady: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASTE: Taste = Taste {
        anywhere: true,
        at_markers: true,
        least: 16_384,
    };
    fn told<'a>(strong: &'a [(u64, f32)], any: &'a [(u64, f32)]) -> Heard<'a> {
        Heard {
            strong,
            any,
            paced: &[],
            near: SHORTEST,
        }
    }
    fn check(cells: &[Cell], anchors: &[(u64, u64)]) {
        assert_eq!(cells[0].pins[0].s, anchors[0].0);
        assert_eq!(
            cells[cells.len() - 1].part().s.1,
            anchors[anchors.len() - 1].0
        );
        for w in cells.windows(2) {
            let (a, b) = (w[0].part(), w[1].part());
            assert_eq!((a.s.1, a.t.1), (b.s.0, b.t.0));
        }
        for c in cells {
            assert!(c
                .pins
                .windows(2)
                .all(|w| w[0].s < w[1].s && w[0].t < w[1].t));
        }
    }

    #[test]
    fn cells_cover_a_map_and_stay_where_they_are_when_it_changes_elsewhere() {
        let strong: Vec<(u64, f32)> = (1..100u64)
            .map(|i| (i * 20_011, ((i * 7) % 11) as f32 * 0.1))
            .collect();
        let end = 100 * 20_011;
        let one = [(0, 0), (1_000_000, 1_500_000), (end, 2_600_000)];
        let two = [(0, 0), (1_000_000, 1_400_000), (end, 2_500_000)];
        let made: Vec<Vec<Cell>> = [&one, &two]
            .iter()
            .map(|a| cells(&pins(*a, &told(&strong, &strong), false), &strong, &TASTE))
            .collect();
        check(&made[0], &one);
        check(&made[1], &two);
        assert!(made[0].len() > 6);
        let same = made[0]
            .iter()
            .filter(|c| made[1].iter().any(|d| d.like(c)))
            .count();
        assert!(same * 2 >= made[0].len() - 2, "{same}");
        // A cell never becomes endless on a held sound, unless asked.
        let held = [(5, 0), (3_000_000, 6_000_000)];
        let all = cells(&pins(&held, &told(&[], &[]), false), &[], &TASTE);
        check(&all, &held);
        assert!(all.iter().all(|c| c.part().span() <= 2 * GRID));
        let taste = Taste {
            anywhere: false,
            ..TASTE
        };
        assert_eq!(
            cells(&pins(&held, &told(&[], &[]), false), &[], &taste).len(),
            1
        );
    }

    #[test]
    fn a_marker_takes_the_onset_beside_it_along() {
        let any = [(10_200, 0.1), (50_000, 0.5)];
        let anchors = [(0, 0), (10_000, 20_000), (100_000, 90_000)];
        let all = pins(&anchors, &told(&any[1..], &any), false);
        assert_eq!((all[1].s, all[1].t, all[1].hit), (10_200, 20_200, true));
        assert_eq!(all.len(), 4);
        // Without one it holds just what it names.
        let all = pins(&anchors, &told(&[], &[]), false);
        assert_eq!((all[1].s, all[1].t, all[1].hit), (10_000, 20_000, false));
    }

    #[test]
    fn a_marker_beside_an_onset_at_the_very_edges_keeps_its_order() {
        let any = [(100, 0.5), (700, 0.5), (1_180, 0.2)];
        let anchors = [(0, 0), (480, 480), (960, 1_920), (1_440, 2_400)];
        let all = pins(&anchors, &told(&any, &any), false);
        assert!(
            all.windows(2).all(|w| w[0].s < w[1].s && w[0].t < w[1].t),
            "{all:?}"
        );
    }

    #[test]
    fn a_ramp_moves_no_attack_and_cuts_no_slice() {
        // Anchors that follow a ramp, and an onset a little after the second.
        let anchors = [
            (0, 0),
            (40_000, 30_000),
            (80_000, 58_000),
            (120_000, 84_000),
        ];
        let strong = [(40_900, 1.)];
        let heard = Heard {
            strong: &strong,
            any: &strong,
            paced: &[30_000, 58_000],
            near: SHORTEST,
        };
        let all = pins(&anchors, &heard, true);
        let on = 30_000 + 900 * 28 / 40;
        let want = [(0, 0, true), (40_900, on, true), (80_000, 58_000, false)];
        let got: Vec<_> = all.iter().map(|p| (p.s, p.t, p.hit)).collect();
        assert_eq!(got[..3], want);
        let cells = slices(&all);
        assert_eq!((cells.len(), cells[1].pins.len()), (2, 3));
        // The same anchors by hand are starts.
        let heard = Heard {
            paced: &[],
            ..heard
        };
        assert_eq!(slices(&pins(&anchors, &heard, true)).len(), 3);
    }
}
