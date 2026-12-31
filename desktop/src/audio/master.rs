// SPDX-License-Identifier: GPL-3.0-or-later
//! Controls that belong to the whole mix: the crossfader between the tracks
//! and buses on its two sides, and how loud the cue is where it is heard along
//! with the mix.
//!
//! The crossfader acts on what a track or bus gives to its output, behind the
//! fader. Sends, sidechain keys and the cue do not notice it. Tracks and buses
//! reach their output late by different amounts, so the way of the fader is
//! worked out once for each block at the cursor, and everyone reads the part
//! that belongs to its own sound.
use super::{
    automation::{self, follow, Curve, Line, Owner, Param, Visit},
    modulation::{
        run::{Engine, Tap},
        Modulators,
    },
    routing::Stretch,
    trim::{Bank, Trims},
    Frame, BLOCK,
};
use crate::audio::exact::Exact;
use crate::session::{control::Book, Session};
use serde::{Deserialize, Serialize};

/// A side of the crossfader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    A,
    B,
}
impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
    /// Neither, A, B and back again.
    pub fn next(now: Option<Self>, by: i32) -> Option<Self> {
        const ALL: [Option<Side>; 3] = [None, Some(Side::A), Some(Side::B)];
        let at = ALL.iter().position(|s| *s == now).unwrap_or(0) as i32;
        ALL[(at + by).rem_euclid(3) as usize]
    }
}
/// How the two sides change over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Law {
    /// The squares of both gains add up to one.
    #[default]
    Power,
    /// The gains themselves do.
    Linear,
    /// Both sides are open, and one closes in the last of the way.
    Cut,
}
impl Law {
    pub const ALL: [Self; 3] = [Self::Power, Self::Linear, Self::Cut];
    /// The part of the way over which a sharp cut closes one side.
    const EDGE: f32 = 0.05;
    pub fn name(self) -> &'static str {
        match self {
            Self::Power => "Constant power",
            Self::Linear => "Linear",
            Self::Cut => "Sharp cut",
        }
    }
    pub fn step(self, by: i32) -> Self {
        let at = Self::ALL.iter().position(|l| *l == self).unwrap_or(0) as i32;
        Self::ALL[(at + by).rem_euclid(3) as usize]
    }
    /// Gains of side A and side B with the fader at `at`, which is 0 on side A
    /// and 1 on side B.
    pub fn gains(self, at: f32) -> [f32; 2] {
        // The ends are silent to the last bit.
        if at <= 0. {
            return [1., 0.];
        }
        if at >= 1. {
            return [0., 1.];
        }
        match self {
            Self::Power => {
                let (b, a) = (at * std::f32::consts::FRAC_PI_2).xsin_cos();
                [a, b]
            }
            Self::Linear => [1. - at, at],
            Self::Cut => [((1. - at) / Self::EDGE).min(1.), (at / Self::EDGE).min(1.)],
        }
    }
}

/// As a project keeps them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Master {
    /// From 0, which is side A, to 1.
    pub fade: f32,
    pub law: Law,
    /// Gain of the cue.
    pub cue: f32,
    /// From the mix alone, at 0, to the cue alone, for where both share one
    /// output. In the middle both are at their full level.
    pub blend: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Curve>,
    #[serde(skip_serializing_if = "Modulators::is_empty")]
    pub modulation: Modulators,
    /// Pages of remote controls, once somebody has changed them.
    #[serde(skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
    /// The faders of the stem types.
    #[serde(skip_serializing_if = "Trims::is_empty")]
    pub trims: Trims,
}
impl Default for Master {
    fn default() -> Self {
        Self {
            fade: 0.5,
            law: Law::Power,
            cue: 1.,
            blend: 0.5,
            curves: vec![],
            modulation: Modulators::default(),
            remotes: Book::default(),
            trims: Trims::default(),
        }
    }
}
impl Master {
    pub const PARAMS: [Param; 3] = [Param::Crossfade, Param::CueLevel, Param::CueMix];
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    // Range checks also reject NaN.
    pub fn valid(&self) -> bool {
        (0. ..=1.).contains(&self.fade)
            && (0. ..=2.).contains(&self.cue)
            && (0. ..=1.).contains(&self.blend)
            && automation::valid(&self.curves)
            && self.modulation.valid()
            && self.remotes.valid()
            && self.trims.valid()
    }
    pub fn value(&self, param: &Param) -> Option<f32> {
        match param {
            Param::Crossfade => Some(self.fade),
            Param::CueLevel => Some(self.cue),
            Param::CueMix => Some(self.blend),
            Param::Trim(of) => Some(self.trims.gain(of)),
            _ => None,
        }
    }
    pub fn value_mut(&mut self, param: &Param) -> Option<&mut f32> {
        match param {
            Param::Crossfade => Some(&mut self.fade),
            Param::CueLevel => Some(&mut self.cue),
            Param::CueMix => Some(&mut self.blend),
            Param::Trim(of) => Some(self.trims.gain_mut(of)),
            _ => None,
        }
    }
}
/// Gains of the mix and of the cue where both share one output.
pub fn blended(blend: f32) -> [f32; 2] {
    [(2. * (1. - blend)).min(1.), (2. * blend).min(1.)]
}

/// What a moved control sends to the engine: where the three rest, and the
/// curve of the crossfader.
pub(super) type Rests = ([f32; 3], Law);
pub(super) fn rests(m: &Master) -> Rests {
    ([m.fade, m.cue / 2., m.blend], m.law)
}

/// Gains at one frame: side A, side B, and mix and cue on a shared output.
#[derive(Clone, Copy)]
struct Gains {
    sides: [f32; 2],
    cue: f32,
    blend: f32,
}
/// Frames over which another curve of the crossfader takes over, at the rate of
/// files.
const TURN: u32 = 480;

/// The same while the graph runs.
pub(super) struct Desk {
    lines: [Line; 3],
    law: Law,
    /// The curve before this one, and how long it is still heard.
    was: (Law, u32),
    turn: u32,
    pub engine: Option<Box<Engine>>,
    /// Gains of the last frames, by how many have come before them.
    past: Box<[Gains]>,
    /// Frames worked out, and those of them in the last block.
    made: usize,
    frames: usize,
    /// The faders of the stem types.
    pub trims: Bank,
}
impl Desk {
    /// `lead` is how late the latest of the readers is.
    pub fn new(s: &Session, lead: usize) -> Self {
        let mut lines = automation::lines(s, Owner::PROJECT);
        let engine = Engine::new(s, Owner::PROJECT, &mut lines);
        let m = &s.routing.master;
        let (rest, law) = rests(m);
        let mut find = |i: usize| {
            let param = Master::PARAMS[i].clone();
            match lines.iter().position(|l| l.param == param) {
                Some(at) => lines.remove(at),
                None => Line::fixed(param, rest[i], s.rate),
            }
        };
        let gains = Gains {
            sides: law.gains(m.fade),
            cue: m.cue,
            blend: m.blend,
        };
        let own = [find(0), find(1), find(2)];
        let mut desk = Self {
            turn: s.rate.of(TURN as usize) as u32,
            trims: Bank::new(s, lead, &mut lines),
            lines: own,
            law,
            was: (law, 0),
            engine,
            past: vec![gains; (lead + 2 * BLOCK).next_power_of_two()].into(),
            made: 0,
            frames: 0,
        };
        if let Some(m) = &mut desk.engine {
            m.reach(0);
            desk.lines.iter_mut().for_each(|l| m.tie(l));
            desk.trims.tie(m);
        }
        desk
    }
    pub fn visit(&mut self, f: Visit) {
        self.lines.iter_mut().for_each(&mut *f);
        self.trims.visit(&mut *f);
        if let Some(m) = &mut self.engine {
            m.visit(f);
        }
    }
    /// Go on from another graph's.
    pub fn adopt(&mut self, old: &mut Self) {
        if let (Some(new), Some(old)) = (&mut self.engine, &mut old.engine) {
            new.adopt(old);
        }
        self.trims.adopt(&mut old.trims);
        let mut lines = vec![];
        old.visit(&mut |l| lines.push(std::mem::replace(l, l.blank())));
        self.visit(&mut |l| follow(l, &mut lines));
        self.was = if self.law == old.law {
            old.was
        } else {
            (old.law, self.turn)
        };
        self.made = old.made;
        for back in 1..=self.past.len() {
            let at = old.made.wrapping_sub(back);
            let known = old.made.wrapping_sub(back.min(old.past.len()));
            self.past[at & (self.past.len() - 1)] = old.past[known & (old.past.len() - 1)];
        }
    }
    /// The controls were moved by hand.
    pub fn rest(&mut self, (rests, law): Rests) {
        for (l, rest) in self.lines.iter_mut().zip(rests) {
            if l.rest() != rest {
                l.move_rest(rest);
            }
        }
        if self.law != law {
            self.was = (self.law, self.turn);
            self.law = law;
        }
    }
    /// Work out the next block.
    pub fn run(&mut self, spans: &[Stretch], frames: usize) {
        if let Some(m) = &mut self.engine {
            m.run_bus(spans);
        }
        self.trims.run(spans, frames);
        self.frames = frames;
        let mask = self.past.len() - 1;
        let still = self.lines.iter().all(Line::still) && self.was.1 == 0;
        for &(start, count, _, shift) in spans {
            let mut gains = None;
            for at in start..start + count as u64 {
                let next = match gains.filter(|_| still) {
                    Some(gains) => gains,
                    None => {
                        let mut read = |i: usize| {
                            let l = &mut self.lines[i];
                            l.enter(at + shift, shift, &automation::Scene::Arrangement);
                            l.at(at)
                        };
                        let [fade, cue, blend] = [read(0), read(1) * 2., read(2)];
                        let mut sides = self.law.gains(fade);
                        if self.was.1 > 0 {
                            let t = self.was.1 as f32 / self.turn as f32;
                            let old = self.was.0.gains(fade);
                            sides = [0, 1].map(|i| sides[i] + (old[i] - sides[i]) * t);
                            self.was.1 -= 1;
                        }
                        Gains { sides, cue, blend }
                    }
                };
                gains = Some(next);
                self.past[self.made & mask] = next;
                self.made = self.made.wrapping_add(1);
            }
        }
    }
    /// What `run` worked out for the sound that is `late` frames behind the
    /// cursor now.
    fn heard(&self, late: usize) -> impl Iterator<Item = &Gains> {
        let from = self.made.wrapping_sub(self.frames + late);
        let mask = self.past.len() - 1;
        (0..self.frames).map(move |i| &self.past[from.wrapping_add(i) & mask])
    }
    /// Take one side of the crossfader through its way.
    pub fn fade(&self, side: Side, late: usize, from: &[f32], to: &mut [f32]) {
        let pairs = to.chunks_exact_mut(2).zip(from.chunks_exact(2));
        for ((y, x), gains) in pairs.zip(self.heard(late)) {
            let gain = gains.sides[side as usize];
            y[0] = x[0] * gain;
            y[1] = x[1] * gain;
        }
    }
    /// Gains of the cue, and the mix and the cue on a shared output, for a
    /// block that is `late` frames behind the cursor.
    pub fn levels(&self, late: usize) -> impl Iterator<Item = (f32, [f32; 2])> + '_ {
        self.heard(late).map(|g| (g.cue, blended(g.blend)))
    }
    /// The same as they are now, for beats before the song.
    pub fn resting(&self) -> (f32, [f32; 2]) {
        let last = self.made.wrapping_sub(1) & (self.past.len() - 1);
        let g = &self.past[last];
        (g.cue, blended(g.blend))
    }
    /// Followers of the mix hear the block that was finished last.
    pub fn hear(&mut self, mix: &[Frame]) {
        if let Some(m) = &mut self.engine {
            m.hear(Tap::Whole, mix.as_flattened());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_meet_in_the_middle_and_end_in_silence() {
        for law in Law::ALL {
            assert_eq!(law.gains(0.), [1., 0.]);
            assert_eq!(law.gains(1.), [0., 1.]);
            let mut last = [1., 0.];
            for i in 0..=1000 {
                let at = i as f32 / 1000.;
                let now = law.gains(at);
                assert!(now[0] <= last[0] && now[1] >= last[1], "{law:?} {at}");
                let other = law.gains(1. - at);
                assert!((now[0] - other[1]).abs() < 1e-4, "{law:?} {at}");
                last = now;
            }
        }
        let [a, b] = Law::Power.gains(0.5);
        assert!((a * a + b * b - 1.).abs() < 1e-6 && (a - b).abs() < 1e-6);
        assert_eq!(Law::Linear.gains(0.5), [0.5, 0.5]);
        assert_eq!(Law::Cut.gains(0.5), [1., 1.]);
        assert_eq!(Law::Cut.gains(0.95)[1], 1.);
    }
    #[test]
    fn a_shared_output_has_the_mix_at_one_end_and_the_cue_at_the_other() {
        assert_eq!(blended(0.), [1., 0.]);
        assert_eq!(blended(0.5), [1., 1.]);
        assert_eq!(blended(1.), [0., 1.]);
        assert_eq!(blended(0.75), [0.5, 1.]);
    }
    #[test]
    fn sides_go_round_and_defaults_stay_out_of_the_file() {
        let mut side = None;
        for want in [Some(Side::A), Some(Side::B), None] {
            side = Side::next(side, 1);
            assert_eq!(side, want);
        }
        assert_eq!(Side::next(None, -1), Some(Side::B));
        assert!(Master::default().valid() && Master::default().is_default());
        let bad = Master {
            fade: f32::NAN,
            ..Master::default()
        };
        assert!(!bad.valid());
    }
}
