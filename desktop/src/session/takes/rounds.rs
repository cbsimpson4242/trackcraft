// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording a slot round after round: how often it goes round, where each
//! round lies in the recording, which of them plays on, and the marks that say
//! how good a take is.
use super::{Place, Takes, MAX_TAKES};
use crate::lang::{say, Context};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// The best mark of a take.
pub const MARKS: u8 = 3;
/// Most rounds that can be asked for by number.
pub const MAX_ROUNDS: u8 = 64;

/// How many rounds a slot records. Each becomes a take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Rounds {
    #[default]
    One,
    /// Two or more.
    Count(u8),
    /// Until it is stopped.
    Open,
}
impl Rounds {
    pub const ALL: [Self; 7] = [
        Self::One,
        Self::Count(2),
        Self::Count(3),
        Self::Count(4),
        Self::Count(8),
        Self::Count(16),
        Self::Open,
    ];
    pub fn is_one(&self) -> bool {
        *self == Self::One
    }
    pub fn valid(self) -> bool {
        !matches!(self, Self::Count(n) if !(2..=MAX_ROUNDS).contains(&n))
    }
    pub fn name(self) -> String {
        match self {
            Self::One => say("1 round").into(),
            Self::Count(n) => told!("{n} rounds", n),
            Self::Open => say("Until stopped").into(),
        }
    }
    /// The number of them, if it is known.
    pub fn count(self) -> Option<usize> {
        match self {
            Self::One => Some(1),
            Self::Count(n) => Some(n.into()),
            Self::Open => None,
        }
    }
    pub fn step(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        Self::ALL[(at as i32 + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}
/// Which round plays on when the recording is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plays {
    #[default]
    Last,
    /// The one with the best mark. Among equals that is the later one.
    Best,
}
impl Plays {
    pub fn is_last(&self) -> bool {
        *self == Self::Last
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Last => "Last take",
            Self::Best => "Best take",
        }
    }
    /// One of the rounds that were played whole, by their marks.
    pub fn choose(self, marks: &[u8]) -> usize {
        let last = marks.len().saturating_sub(1);
        match self {
            Self::Last => last,
            Self::Best => best(marks.iter().copied()).unwrap_or(last),
        }
    }
}
/// Position of the best mark. Without any there is no best one.
fn best(marks: impl Iterator<Item = u8>) -> Option<usize> {
    let all = marks.enumerate().filter(|m| m.1 > 0);
    all.max_by_key(|m| (m.1, m.0)).map(|m| m.0)
}

/// The rounds of a recording that has lasted `long` frames, by their first
/// frame and length. What is left over at the end is one of its own, unless it
/// was hardly begun.
pub fn cut(long: u64, round: u64, least: u64) -> Vec<(u64, u64)> {
    if round == 0 || long <= round {
        return vec![(0, long)];
    }
    let all = (0..long.div_ceil(round)).map(|k| (k * round, round.min(long - k * round)));
    all.filter(|r| r.1 == round || r.1 >= least).collect()
}
/// Rounds that a clip has room for beside the takes that it has. What it plays
/// without takes becomes one too.
pub fn room(takes: Option<&Takes>, filled: bool) -> usize {
    let have = takes.map_or(usize::from(filled), |t| t.takes.len() + usize::from(t.flat));
    MAX_TAKES.saturating_sub(have)
}
impl Takes {
    /// The take with the best mark, the later one among equals.
    pub fn best(&self) -> Option<usize> {
        best(self.takes.iter().map(|t| t.mark))
    }
}
impl super::Session {
    /// Say how good a take is. Nothing sounds different.
    pub fn mark_take(&mut self, track: usize, p: Place, k: usize, mark: u8) -> Result<()> {
        ensure!(mark <= MARKS, "A take has up to {MARKS} marks", MARKS);
        let t = self.tracks.get_mut(track).context("Select a clip")?;
        let c = t.lane.at_place_mut(p).context("Select a clip")?;
        let takes = c.takes.as_mut().context("This clip has no takes")?;
        let take = takes.takes.get_mut(k);
        take.context("Choose one of the takes")?.mark = mark;
        t.relink(p);
        Ok(())
    }
}

#[cfg(test)]
#[path = "rounds_tests.rs"]
mod tests;
