// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether two settings of different devices mean the same: a share and a
//! share, a time and a time, or one of the same names. How far each of them
//! goes may differ, as the value goes over in its own unit.
use super::*;

/// What a value is counted in.
#[derive(Debug, PartialEq)]
enum Measure {
    Share,
    Level,
    Frequency,
    /// Milliseconds.
    Time,
    Semitones,
    Cents,
    Beats,
    Switch,
    /// One of these.
    Name(&'static [&'static str]),
    /// Whatever else, which only its own kind knows.
    Sound(sound::Unit),
    Node(modular::Unit),
    Patch(instruments::Unit),
    Notes(notefx::Show),
    Own(Unit),
}
fn measure(s: &Scale) -> Measure {
    use Measure as M;
    match s {
        Scale::Sound(s) => match s.unit {
            sound::Unit::Percent => M::Share,
            sound::Unit::Db => M::Level,
            sound::Unit::Hz => M::Frequency,
            sound::Unit::Ms => M::Time,
            sound::Unit::Semitones => M::Semitones,
            sound::Unit::Beats => M::Beats,
            sound::Unit::Switch => M::Switch,
            sound::Unit::Choice(all) => M::Name(all),
            other => M::Sound(other),
        },
        Scale::Node(s) => match s.unit {
            modular::Unit::Percent => M::Share,
            modular::Unit::Db => M::Level,
            modular::Unit::Hz => M::Frequency,
            modular::Unit::Ms => M::Time,
            modular::Unit::Semitones => M::Semitones,
            modular::Unit::Cents => M::Cents,
            modular::Unit::Choice(all) => M::Name(all),
            other => M::Node(other),
        },
        Scale::Patch(p) => M::Patch(p.unit),
        Scale::Notes(s) => match s.manner() {
            notefx::Show::Choice(all) => M::Name(all),
            // Whole percents, where the others have shares.
            other => M::Notes(other),
        },
        Scale::Own(r) => M::Own(r.unit),
    }
}
impl Scale {
    /// The same sort of value, so that one can be taken over for the other.
    pub fn means(&self, other: &Self) -> bool {
        measure(self) == measure(other)
    }
    /// A position of this control as one of another that means the same.
    pub fn over_to(&self, other: &Self, norm: f32) -> f32 {
        match self == other {
            true => norm,
            false => other.norm(self.plain(norm)),
        }
    }
}
