// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips under edits of marked time, and above clips that are turned
//! around or change their pace. They fare like the clips of a track:
//!
//! - Time that is taken out, put in or repeated cuts them at its ends, and they
//!   go where their time goes. A copy of a linked one is linked as well.
//! - Time that is turned around turns each one around and puts it at the other
//!   side. It has content of its own from then on, and repeats if it did.
//! - Where a clip below changes its pace, each keeps its name, colour and mute,
//!   and has what is heard there now as its content.
use super::{bake::slice, *};
use crate::session::{
    lanes::{placed, Reshape as Turn},
    ranges::curves::{timed, Time},
};

/// Values closer than this are the same.
const SAME: f32 = 1e-3;

/// Whether the tempo does not move between two frames.
fn even_tempo(map: &[Section], (a, b): (u64, u64)) -> bool {
    let mut all = map.iter().filter(|s| s.frame < b && a < s.end);
    let first = all.clone().next().map(|s| s.bpm);
    all.all(|s| Some(s.bpm) == first && s.to == s.bpm)
}
impl Block {
    /// Its name and looks on what a curve does over a stretch.
    fn dressed(&self, points: &[Point], span: (u64, u64), map: &[Section]) -> Option<Self> {
        Some(Self {
            name: self.name.clone(),
            color: self.color,
            muted: self.muted,
            ..Self::of(points, span, map)?
        })
    }
}
impl Held {
    /// The lane after an edit of the time from `a` to `b`.
    pub(super) fn timed(&mut self, (a, b): (u64, u64), what: Time, ground: &Ground) -> Result<()> {
        if a >= b {
            return Ok(());
        }
        let (len, map) = (b - a, &ground.map);
        let lot = self.lot((a, b), map);
        let after = match what {
            Time::Reverse => Some(timed(&self.heard(ground)?, (a, b), what)),
            _ => None,
        };
        self.under = timed(&self.under, (a, b), what);
        match what {
            Time::Clear => self.clear((a, b), map),
            Time::Delete => self.shift(travel::Shift::Out(a, b), map),
            Time::Insert => self.shift(travel::Shift::In(a, len), map),
            Time::Again(times) => {
                let more = len * u64::from(times);
                self.shift(travel::Shift::In(b, more), map);
                for k in 0..u64::from(times) {
                    for one in &lot.blocks {
                        let at = b + k * len + one.at;
                        if at + one.len <= MAX_FRAMES {
                            self.put(Block { at, ..one.clone() }, map);
                        }
                    }
                }
            }
            Time::Cut => {
                for at in [a, b] {
                    self.split(at, map);
                }
            }
            Time::Reverse => {
                self.clear((a, b), map);
                let even = even_tempo(map, (a, b));
                for one in lot.blocks {
                    let was = Block {
                        at: a + one.at,
                        ..one
                    };
                    let at = a + b - was.end();
                    let turned = match even {
                        true => {
                            let mut lone = Self {
                                param: self.param.clone(),
                                under: vec![],
                                blocks: vec![Block { at, ..was }],
                            };
                            lone.reverse(at, map)?;
                            lone.blocks.pop()
                        }
                        // Its beats are of other lengths there, so what is heard
                        // is written down.
                        false => {
                            let last = was.at + was.end() - 1;
                            let mut all = auto::turned(&was.heard(map), |x| last - x);
                            all.iter_mut().for_each(|p| p.at = p.at + at - was.at);
                            was.dressed(&all, (at, at + was.len), map)
                        }
                    };
                    if let Some(turned) = turned {
                        self.put(turned, map);
                    }
                }
            }
        }
        if let Some(after) = after {
            self.keep_between(&after, ground)?;
        }
        Ok(())
    }
    /// Cut the block at a frame in two, if there is one.
    pub(in crate::session) fn split(&mut self, at: u64, map: &[Section]) -> bool {
        let Some(i) = self.over(at).filter(|i| self.blocks[*i].at < at) else {
            return false;
        };
        let b = &self.blocks[i];
        let parts = [(b.at, at), (at, b.end())].map(|span| b.part(map, span));
        self.blocks.splice(i..=i, parts);
        true
    }
    /// Without a curve below, blocks hold their last value until the next one.
    /// Where that would be another value now, what was heard there is written
    /// into a curve below them.
    fn keep_between(&mut self, after: &[Point], ground: &Ground) -> Result<()> {
        if !self.under.is_empty() || ground.neutral.is_some() || after.is_empty() {
            return Ok(());
        }
        let now = self.heard(ground)?;
        let mut free = vec![];
        let mut from = 0;
        for b in self.blocks.iter().filter(|b| !b.muted) {
            free.extend((from < b.at).then_some((from, b.at - 1)));
            from = b.end();
        }
        free.push((from, MAX_FRAMES));
        let same = |at: u64| {
            let (x, y) = (auto::value(after, at), auto::value(&now, at));
            x.zip(y).is_none_or(|(x, y)| (x - y).abs() < SAME)
        };
        if free.iter().all(|s| same(s.0) && same(s.1)) {
            return Ok(());
        }
        self.under = after.to_vec();
        for (from, to) in self
            .blocks
            .iter()
            .map(|b| (b.at, b.end()))
            .collect::<Vec<_>>()
        {
            self.vacate((from, to), ground);
        }
        Ok(())
    }
}
impl Session {
    /// As `time_curves`, for a lane with automation clips.
    pub(in crate::session) fn time_blocks(
        &mut self,
        owner: Owner,
        param: &Param,
        range: (u64, u64),
        what: Time,
    ) -> Result<bool> {
        let before = self.held(owner, param).cloned();
        let old = auto::points(self, owner, param);
        match what {
            // Not one value is another.
            Time::Cut => self.rename_blocks(owner, param, |h, g| h.timed(range, what, g))?,
            _ => self.edit_blocks(owner, param, |h, g| h.timed(range, what, g))?,
        }
        Ok(before.as_ref() != self.held(owner, param) || old != auto::points(self, owner, param))
    }
    /// The same where a clip below them is turned around, or has its frames
    /// somewhere else.
    pub(in crate::session) fn turn_blocks(
        &mut self,
        owner: Owner,
        param: &Param,
        (from, to): (u64, u64),
        turn: &Turn,
    ) -> Result<()> {
        let f = match turn {
            Turn::Reverse => {
                self.time_blocks(owner, param, (from, to), Time::Reverse)?;
                return Ok(());
            }
            Turn::Place(f) => f,
        };
        let span = (from, to - 1);
        self.edit_blocks(owner, param, |h, g| {
            let lot = h.lot((from, to), &g.map);
            h.clear((from, to), &g.map);
            if !h.under.is_empty() {
                let inner = placed(&auto::within(&h.under, span), span, f);
                h.under = lanes::draw::lay(&h.under, span, inner);
            }
            for mut b in lot.blocks {
                b.at += from;
                let edge = |x: u64| f(x).clamp(from as i64, to as i64) as u64;
                let (at, end) = (edge(b.at), edge(b.end()));
                if at >= end {
                    continue;
                }
                let own = slice(&b.heard(&g.map), (b.at, b.end() - 1));
                let own = placed(&own, (at, end - 1), f);
                if let Some(b) = b.dressed(&own, (at, end), &g.map) {
                    h.put(b, &g.map);
                }
            }
            Ok(())
        })
    }
    /// Take what lies between two frames out of the automation clips of a lane.
    /// What is below them is heard there. False if none was there.
    pub fn rub_blocks(
        &mut self,
        owner: Owner,
        param: &Param,
        (from, to): (u64, u64),
    ) -> Result<bool> {
        let touched = |b: &Block| b.at < to && from < b.end();
        if from >= to || !self.blocks(owner, param).iter().any(touched) {
            return Ok(false);
        }
        self.edit_blocks(owner, param, |h, g| {
            h.clear((from, to), &g.map);
            Ok(true)
        })
    }
    /// Cut the automation clips of a lane at some frames. Returns how many cuts
    /// there were, none of which is heard.
    pub fn cut_blocks(&mut self, owner: Owner, param: &Param, times: &[u64]) -> Result<usize> {
        if self.held(owner, param).is_none() {
            return Ok(0);
        }
        self.rename_blocks(owner, param, |h, g| {
            Ok(times.iter().filter(|at| h.split(**at, &g.map)).count())
        })
    }
}
