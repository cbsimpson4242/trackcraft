// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking a recording apart into drums, bass, voice and the rest.
//!
//! Nothing here was trained and nothing is looked up: the parts are told from
//! each other by what holds on, what is sudden, what is lowest, and what sounds
//! like one voice in the middle. See `split` for the order of the steps, `job`
//! for how a long recording is worked on in stretches, `place` for what becomes
//! of a project, and `hook` for a program of the user's own in place of all
//! this.
#![allow(dead_code)] // Classic offers none of this.

pub mod bass;
pub mod hook;
pub mod job;
pub mod masks;
#[cfg(test)]
pub mod mixes;
#[cfg(test)]
mod moves_tests;
pub mod place;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod along_tests;
pub mod spectrum;
pub mod split;
#[cfg(test)]
mod tests;
pub mod voice;

use serde::{Deserialize, Serialize};

/// How long it may take. See `Sizes::of` for what changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Fast,
    #[default]
    Normal,
    Careful,
}
impl Quality {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Normal, Self::Careful];
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "Fast",
            Self::Normal => "Normal",
            Self::Careful => "Careful",
        }
    }
}
/// Into how many parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ways {
    /// Drums, and everything else.
    Two,
    #[default]
    Four,
    /// What holds on in the rest is apart from what does not.
    Five,
}
impl Ways {
    pub const ALL: [Self; 3] = [Self::Two, Self::Four, Self::Five];
    pub fn name(self) -> &'static str {
        match self {
            Self::Two => "Drums and the rest",
            Self::Four => "Drums, bass, voice and the rest",
            Self::Five => "The rest in two as well",
        }
    }
    /// The parts in the order that they are taken away in. The last one is the
    /// source without all of the others, to the sample.
    pub fn stems(self) -> &'static [Stem] {
        match self {
            Self::Two => &[Stem::Drums, Stem::Rest],
            Self::Four => &[Stem::Drums, Stem::Bass, Stem::Voice, Stem::Rest],
            Self::Five => &[
                Stem::Drums,
                Stem::Bass,
                Stem::Voice,
                Stem::Harmony,
                Stem::Rest,
            ],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stem {
    Drums,
    Bass,
    Voice,
    /// What holds on in the rest.
    Harmony,
    Rest,
}
impl Stem {
    pub fn name(self) -> &'static str {
        match self {
            Self::Drums => "Drums",
            Self::Bass => "Bass",
            Self::Voice => "Voice",
            Self::Harmony => "Harmony",
            Self::Rest => "Rest",
        }
    }
    /// What its track is marked as.
    pub fn kind(self) -> crate::session::stemtypes::Type {
        match self {
            Self::Drums => crate::session::stemtypes::Type::Drums,
            Self::Bass => crate::session::stemtypes::Type::Bass,
            Self::Voice => crate::session::stemtypes::Type::Voice,
            Self::Harmony => crate::session::stemtypes::Type::Harmony,
            Self::Rest => crate::session::stemtypes::Type::Other,
        }
    }
}

/// Splits that a file may name.
const MAX_WAITING: usize = 256;

/// What a project keeps of all this. Not in its file while there is nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shared {
    /// Splits that were under way when the file was written. Whoever opens it
    /// begins them again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<place::Order>,
}
impl Shared {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.waiting.len() <= MAX_WAITING
    }
}
