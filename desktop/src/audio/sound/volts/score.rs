// SPDX-License-Identifier: GPL-3.0-or-later
//! The notes of a track in full: velocities, what happens to a note while it is
//! held, and where the song has jumped. `NoteLog` only knows which keys are
//! down, which is all that most devices ask for.
use super::super::{link::NoteLog, *};
use crate::{audio::notes::Notes, session::expression::Lane};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::audio) enum Say {
    /// The song jumped, and nothing of what was held is.
    Clear,
    /// Another version of the project tells the notes from here on. One that
    /// was held is told again if it still is.
    Again,
    On {
        key: u8,
        velocity: u8,
    },
    Off {
        key: u8,
    },
    /// As `notes::Touch` has it.
    Feel {
        key: u8,
        lane: Lane,
        value: f32,
    },
}
/// More than the notes of a second with eight curves on each.
const SAID: usize = 16_384;
pub(in crate::audio::sound) struct Score {
    log: Box<[(u64, Say)]>,
    count: u64,
}
impl Score {
    fn new() -> Self {
        Self {
            log: vec![(0, Say::Clear); SAID].into(),
            count: 0,
        }
    }
    fn say(&mut self, at: u64, x: Say) {
        self.log[self.count as usize % SAID] = (at, x);
        self.count += 1;
    }
    /// The next entry before frame `end` that a reader has not seen.
    pub fn next(&self, seen: &mut u64, end: i64) -> Option<(i64, Say)> {
        // Whoever is too late goes on with the oldest there is.
        *seen = (*seen).max(self.count.saturating_sub(SAID as u64));
        if *seen >= self.count {
            return None;
        }
        let (at, x) = self.log[*seen as usize % SAID];
        if at as i64 >= end {
            return None;
        }
        *seen += 1;
        Some((at as i64, x))
    }
}
/// One for a sound with a device that reads it.
pub(in crate::audio::sound) fn of(patch: &Patch) -> Option<Box<Score>> {
    asked(patch).then(|| Box::new(Score::new()))
}
/// Whether any device wants to know all about the notes.
pub(in crate::audio) fn asked(patch: &Patch) -> bool {
    fn any(list: &[Module]) -> bool {
        list.iter()
            .any(|m| m.on && (m.kind == Kind::VoltSynth || m.chains.iter().any(|c| any(c))))
    }
    patch.enabled && any(&patch.modules)
}
impl NoteLog {
    pub(in crate::audio) fn score(&mut self, notes: &Notes) {
        let now = self.now();
        let again = std::mem::take(&mut self.again);
        let Some(score) = &mut self.full else { return };
        if notes.fresh {
            score.say(now, if again { Say::Again } else { Say::Clear });
        }
        // Two lists in order of time, in front of the notes that come later.
        let (mut moved, mut ends) = (&notes.touches[..], notes.ends.as_deref().unwrap_or(&[]));
        let mut feel = |before: u16, score: &mut Score| loop {
            let first = |l: &[crate::audio::notes::Touch]| l.first().map_or(u16::MAX, |t| t.at);
            let (a, b) = (first(moved), first(ends));
            if a.min(b) >= before {
                break;
            }
            let from = if a <= b { &mut moved } else { &mut ends };
            let Some((t, rest)) = from.split_first() else {
                break;
            };
            *from = rest;
            let said = Say::Feel {
                key: t.key,
                lane: t.lane,
                value: t.value,
            };
            score.say(now + t.at as u64, said);
        };
        for &(at, key, velocity) in &notes.events {
            feel(at, score);
            let x = match velocity {
                0 => Say::Off { key },
                _ => Say::On { key, velocity },
            };
            score.say(now + at as u64, x);
        }
        feel(u16::MAX, score);
    }
}
impl Rack {
    /// What the track plays in the frames that are processed next.
    pub(in crate::audio) fn score(&mut self, notes: &Notes) {
        if self.active {
            self.notes.score(notes);
        }
    }
}
