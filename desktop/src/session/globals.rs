// SPDX-License-Identifier: GPL-3.0-or-later
//! Knobs of a project that belong to no track. Any modulator row can read them,
//! controllers can turn them, and curves can move them.
use crate::audio::{automation, modulation::kinds::KNOBS};
use serde::{Deserialize, Serialize};

pub const MAX_NAME: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Knob {
    /// 0 to 1.
    pub value: f32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}
/// All of them, up to the last one that was ever used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Globals {
    knobs: Vec<Knob>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<automation::Curve>,
}
impl Globals {
    /// Nobody has touched them, so a file does not mention them.
    pub fn is_default(&self) -> bool {
        self.curves.is_empty() && self.knobs.iter().all(|k| *k == Knob::default())
    }
    pub fn valid(&self) -> bool {
        self.knobs.len() <= KNOBS
            && self
                .knobs
                .iter()
                .all(|k| (0. ..=1.).contains(&k.value) && k.name.chars().count() <= MAX_NAME)
            && automation::valid(&self.curves)
    }
    pub fn value(&self, i: usize) -> f32 {
        self.knobs.get(i).map_or(0., |k| k.value)
    }
    /// What a knob is called: its own name, or its number.
    pub fn name(&self, i: usize) -> String {
        match self.knobs.get(i).map(|k| k.name.as_str()) {
            None | Some("") => told!("Knob {number}", number = i + 1),
            Some(name) => name.into(),
        }
    }
    pub fn knob_mut(&mut self, i: usize) -> Option<&mut Knob> {
        if i >= KNOBS {
            return None;
        }
        if self.knobs.len() <= i {
            self.knobs.resize(i + 1, Knob::default());
        }
        self.knobs.get_mut(i)
    }
}
