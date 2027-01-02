// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of the points of a curve.
//!
//! A point with a range is somewhere else on every pass: as far above or below
//! its value as the range goes, wherever between the two the dice fall. What
//! they show follows from three numbers and from nothing else: the seed of the
//! project, the number of the point, and which pass it is. So it is the same
//! for every block size, on every thread, in an export and in the next one.
//!
//! The number of a point is its own and goes along with it. A point that is
//! moved, cut free or carried to another track sounds as before, and so does a
//! copy, until somebody gives it new dice. The passes add up in it: every round
//! of what repeats inside of a clip, every round of a launched clip, every
//! round of the loop of the song and every launch add something of their own.
//! They are only added, so what is written out as a plain curve has points
//! whose numbers say which pass it was, in any order.
//!
//! A point that is put on the way between two others, without changing that
//! way, has no dice of its own. It is on the line between what the two of them
//! drew, and says so: it has a part of the one and a part of the other.
use super::*;
use crate::session::notefx::hash;

/// Where a point may land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Dice {
    /// On its value.
    #[default]
    None,
    /// So far above and below its value, both ends included, within the range
    /// of the setting. The other one is its number.
    Own(f32, u32),
    /// On the way between two others.
    Way(Part, Part),
}
/// What another point does to one on the way to it: its number, and how far
/// down and up it takes this one at most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part(u32, f32, f32);

/// The passes that a point is in, as what they add to its number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pass(u32);
impl Pass {
    /// The first of all.
    pub const FIRST: Self = Self(0);
    /// A round of what repeats inside of a clip, or of an automation clip.
    pub fn round(n: u64) -> Self {
        Self((n as u32).wrapping_mul(0x9E37_79B1))
    }
    /// A round of a clip that was launched.
    pub fn turn(n: u64) -> Self {
        Self((n as u32).wrapping_mul(0x85EB_CA77))
    }
    /// So many frames that the performance is ahead of the timeline, or the
    /// one that a clip was launched on.
    pub fn time(frames: u64) -> Self {
        match frames {
            0 => Self::FIRST,
            n => Self(hash(n, 0xD1CE) as u32),
        }
    }
    /// The same for frames of an engine at some rate.
    pub fn heard(frames: u64, rate: Rate) -> Self {
        Self::time(rate.back(frames))
    }
    pub fn and(self, other: Self) -> Self {
        Self(self.0.wrapping_add(other.0))
    }
    /// As it is stored with a printed clip.
    pub fn key(self) -> u32 {
        self.0
    }
    pub fn of(key: u32) -> Self {
        Self(key)
    }
    /// What takes this one away again.
    pub fn less(self) -> Self {
        Self(self.0.wrapping_neg())
    }
}
/// Who asks what the dice show: the seed of the project, and the pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Throw {
    pub seed: u32,
    pub pass: Pass,
}
impl Throw {
    /// From 0 to 1, both included.
    pub fn of(self, number: u32) -> f32 {
        let own = number.wrapping_add(self.pass.0);
        let h = hash(hash(self.seed as u64, 0x5EED), own as u64);
        (h >> 40) as f32 / ((1u64 << 24) - 1) as f32
    }
}
/// Another number for a point, made from its old one and a throw of chance.
pub fn number(old: u32, chance: u32) -> u32 {
    (hash(chance as u64, old as u64) >> 32) as u32
}

impl Part {
    fn some(&self) -> bool {
        self.1 != 0. || self.2 != 0.
    }
    fn size(&self) -> f32 {
        self.2 - self.1
    }
    fn scaled(self, by: f32) -> Self {
        Self(self.0, self.1 * by, self.2 * by)
    }
    fn drawn(&self, t: Throw) -> f32 {
        match self.some() {
            true => self.1 + (self.2 - self.1) * t.of(self.0),
            false => 0.,
        }
    }
    fn valid(&self) -> bool {
        (-1. ..=0.).contains(&self.1) && (0. ..=1.).contains(&self.2)
    }
}
impl Dice {
    pub fn some(&self) -> bool {
        *self != Self::None
    }
    /// The same dice for a setting whose range is so much of the one before.
    pub(crate) fn scaled(self, by: f32) -> Self {
        match self {
            Self::None => self,
            Self::Own(spread, number) => Self::Own(spread * by, number),
            Self::Way(a, b) => Self::Way(a.scaled(by), b.scaled(by)),
        }
    }
    /// How far a point may land from its value. What is on the way between two
    /// others never leaves the range.
    pub(crate) fn reach(self) -> f32 {
        match self {
            Self::Own(spread, _) => spread,
            _ => 0.,
        }
    }
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::None => true,
            Self::Own(spread, _) => *spread > 0. && *spread <= 1.,
            Self::Way(a, b) => a.valid() && b.valid() && a.some(),
        }
    }
    /// What it does to a point there, as parts.
    fn parts(self, value: f32) -> [Part; 2] {
        match self {
            Self::None => Default::default(),
            Self::Own(spread, number) => [
                Part(number, -spread.min(value), spread.min(1. - value)),
                Part::default(),
            ],
            Self::Way(a, b) => [a, b],
        }
    }
    /// For a point at a share of the way between two others.
    pub(super) fn between(a: &Point, b: &Point, share: f32) -> Self {
        if !a.dice.some() && !b.dice.some() {
            return Self::None;
        }
        let first = a.dice.parts(a.value).map(|p| p.scaled(1. - share));
        let second = b.dice.parts(b.value).map(|p| p.scaled(share));
        let mut all = [Part::default(); 4];
        for p in first.into_iter().chain(second).filter(Part::some) {
            // Both may be on the way between the same two.
            let same = |x: &&mut Part| x.some() && x.0 == p.0;
            if let Some(x) = all.iter_mut().find(same) {
                (x.1, x.2) = (x.1 + p.1, x.2 + p.2);
            } else if let Some(x) = all.iter_mut().find(|x| !x.some()) {
                *x = p;
            }
        }
        // Three only meet where a point that others were on the way to is gone.
        // The ones that say least keep quiet.
        while all[2].some() {
            let small = (0..4).filter(|i| all[*i].some());
            let small = small.min_by(|i, j| all[*i].size().total_cmp(&all[*j].size()));
            let Some(i) = small else { break };
            all[i..].rotate_left(1);
            all[3] = Part::default();
        }
        match all[0].some() {
            true => Self::Way(all[0], all[1]),
            false => Self::None,
        }
    }
}
impl Point {
    /// The same with a range, or without one.
    pub fn ranged(self, spread: f32, number: u32) -> Self {
        let dice = match spread > 0. {
            true => Dice::Own(spread.min(1.), number),
            false => Dice::None,
        };
        Self { dice, ..self }
    }
    /// The same without any dice.
    pub fn plain(self) -> Self {
        Self {
            dice: Dice::None,
            ..self
        }
    }
    /// How far its range goes to both sides. For one on the way between two
    /// others that is half of all it may cover.
    pub fn spread(&self) -> f32 {
        match self.dice {
            Dice::None => 0.,
            Dice::Own(spread, _) => spread,
            Dice::Way(a, b) => ((a.size() + b.size()) / 2.).min(1.),
        }
    }
    /// The number that its dice are thrown with.
    pub fn number(&self) -> Option<u32> {
        match self.dice {
            Dice::None => None,
            Dice::Own(_, n) | Dice::Way(Part(n, ..), _) => Some(n),
        }
    }
    /// The lowest and the highest place that it may land at.
    pub fn reach(&self) -> (f32, f32) {
        let [a, b] = self.dice.parts(self.value);
        (
            (self.value + a.1 + b.1).clamp(0., 1.),
            (self.value + a.2 + b.2).clamp(0., 1.),
        )
    }
    /// The same on a scale that puts its values elsewhere. Wherever its dice
    /// fall it goes along, in a straight line from the lowest to the highest.
    pub fn through(self, to: impl Fn(f32) -> f32) -> Self {
        let value = to(self.value);
        let part = |p: Part| {
            let ends = [p.1, p.2].map(|x| to((self.value + x).clamp(0., 1.)) - value);
            let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
            Part(p.0, low.clamp(-1., 0.), high.clamp(0., 1.))
        };
        let dice = match self.dice {
            Dice::None => Dice::None,
            Dice::Own(..) => {
                let p = part(self.dice.parts(self.value)[0]);
                match (p.1 + p.2).abs() < 1e-6 && p.some() {
                    true => Dice::Own(p.2, p.0),
                    false => Dice::Way(p, Part::default()),
                }
            }
            Dice::Way(a, b) => Dice::Way(part(a), if b.some() { part(b) } else { b }),
        };
        match dice {
            Dice::Way(a, b) if !a.some() => match b.some() {
                true => Self { value, dice: Dice::Way(b, a), ..self },
                false => Self { value, dice: Dice::None, ..self },
            },
            dice => Self { value, dice, ..self },
        }
    }
    /// It is at the same place, on every pass.
    pub fn level(&self, other: &Self) -> bool {
        (self.value, self.dice) == (other.value, other.dice)
    }
    /// The same for a pass that is written out.
    pub fn on(self, pass: Pass) -> Self {
        let step = |n: u32| n.wrapping_add(pass.0);
        let dice = match self.dice {
            Dice::None => Dice::None,
            Dice::Own(spread, n) => Dice::Own(spread, step(n)),
            Dice::Way(a, b) => {
                let own = |p: Part| match p.some() {
                    true => Part(step(p.0), p.1, p.2),
                    false => p,
                };
                Dice::Way(own(a), own(b))
            }
        };
        Self { dice, ..self }
    }
    /// Where it lands.
    #[inline]
    pub fn thrown(&self, t: Throw) -> f32 {
        match self.dice {
            Dice::None => self.value,
            dice => {
                let [a, b] = dice.parts(self.value);
                (self.value + a.drawn(t) + b.drawn(t)).clamp(0., 1.)
            }
        }
    }
    /// The point that there is on that pass.
    #[inline]
    pub(super) fn cast(&self, t: Throw) -> Self {
        match self.dice {
            Dice::None => *self,
            _ => Point::new(self.at, self.thrown(t), self.shape),
        }
    }
}
/// Points that belong to a pass that is written out.
pub fn on_pass(points: &mut [Point], pass: Pass) {
    if pass != Pass::FIRST {
        points.iter_mut().for_each(|p| *p = p.on(pass));
    }
}
/// The same for all curves of a clip.
pub fn curves_on(curves: &mut [Curve], pass: Pass) {
    curves.iter_mut().for_each(|c| on_pass(&mut c.points, pass));
}
/// New dice for the points that are chosen. Those on the way between two others
/// go along with them, so that lines stay as straight as they were.
pub fn again(points: &mut [Point], chosen: impl Fn(&Point) -> bool, chance: u32) {
    // One that says the same as the one before it, as where a curve rests, is
    // that one again. Any other is on its own, also if it is a copy.
    let mut count = 0;
    let mut new: Vec<Option<(u32, u32)>> = vec![];
    for (i, p) in points.iter().enumerate() {
        new.push(match p.dice {
            Dice::Own(_, n) => {
                let all = points[..i].iter().rev();
                let mut all = all.skip_while(|q| match q.dice {
                    Dice::Way(a, b) => a.0 == n && !b.some() && q.value == p.value,
                    _ => false,
                });
                count += u64::from(!all.next().is_some_and(|q| p.level(q)));
                let fresh = number(n, chance ^ hash(count, 0xD1CE) as u32);
                Some((n, if chosen(p) { fresh } else { n }))
            }
            _ => None,
        });
    }
    let mut before: Vec<(u32, u32)> = vec![];
    for i in 0..points.len() {
        match points[i].dice {
            Dice::None => {}
            Dice::Own(spread, _) => {
                let Some(own) = new[i] else { continue };
                points[i].dice = Dice::Own(spread, own.1);
                before.push(own);
            }
            Dice::Way(a, b) => {
                let p = points[i];
                let turn = |part: Part| {
                    let same = |x: &&(u32, u32)| x.0 == part.0;
                    // The closest ones on both sides.
                    let near = before.iter().rev().take(4).find(same);
                    let next = || new[i + 1..].iter().flatten().take(4).find(same);
                    let to = match near.or_else(next) {
                        Some(x) => x.1,
                        None if chosen(&p) && part.some() => number(part.0, chance),
                        None => part.0,
                    };
                    Part(to, part.1, part.2)
                };
                points[i].dice = Dice::Way(turn(a), turn(b));
            }
        }
    }
}
/// Whether any point has a range.
pub fn diced(points: &[Point]) -> bool {
    points.iter().any(|p| p.dice.some())
}
/// The curve as it is on one pass, without any dice left.
pub fn thrown(points: &[Point], t: Throw) -> Vec<Point> {
    points.iter().map(|p| p.cast(t)).collect()
}
/// The exact value at a frame on one pass.
pub fn value_on(points: &[Point], frame: u64, t: Throw) -> Option<f32> {
    let i = points.partition_point(|p| p.at <= frame);
    match (i.checked_sub(1).map(|j| &points[j]), points.get(i)) {
        (Some(a), Some(b)) => Some(between(&a.cast(t), &b.cast(t), frame)),
        (Some(a), None) => Some(a.thrown(t)),
        (None, b) => b.map(|b| b.thrown(t)),
    }
}
/// The point that would be on a curve at a frame without changing it.
pub fn here(points: &[Point], at: u64) -> Option<Point> {
    let i = points.partition_point(|p| p.at <= at);
    let near = &points[i.saturating_sub(1)..(i + 1).min(points.len())];
    let mut near = near.to_vec();
    let i = cut(&mut near, at)?;
    Some(near[i])
}
/// Other ranges for the points that are chosen, as `to` makes them from what
/// each has. One that had none gets dice of its own.
pub fn widen(
    points: &mut [Point],
    chosen: impl Fn(&Point) -> bool,
    to: impl Fn(f32) -> f32,
    chance: u32,
) {
    for p in points.iter_mut().filter(|p| chosen(p)) {
        let (old, new) = (p.spread(), to(p.spread()));
        if old != new {
            let fresh = || number(hash(p.at, 0xD1CE) as u32, chance);
            *p = p.ranged(new, p.number().unwrap_or_else(fresh));
        }
    }
}
