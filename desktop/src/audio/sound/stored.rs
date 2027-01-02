// SPDX-License-Identifier: GPL-3.0-or-later
//! How a module is written to files. Settings and chains that a kind got after
//! its first build stand at the end of its lists, and are left out as long as
//! nothing was done with them. So a project of any earlier build is saved again
//! as it was, and one of an earlier build opens with what is new at rest.
use super::*;

impl Kind {
    /// How many settings the kind had from the start, which all files have.
    pub fn first(self) -> usize {
        let specs = self.specs();
        specs.iter().position(|s| s.later).unwrap_or(specs.len())
    }
}

/// What is written, borrowed from the module.
#[derive(Serialize)]
struct Written<'a> {
    id: u16,
    on: bool,
    kind: Kind,
    params: &'a [f32],
    routing: Routing,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    chains: &'a [Vec<Module>],
    #[serde(skip_serializing_if = "Option::is_none")]
    impulse: &'a Option<impulse::Impulse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hosted: &'a Option<Box<crate::audio::plugins::Plugin>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tap: &'a Option<crate::audio::plugins::Tap>,
    #[serde(skip_serializing_if = "str::is_empty")]
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tuning: &'a Option<volts::tuning::Tuning>,
}
impl Module {
    /// How many of its chains a file holds: all but the places that a device got
    /// later, for as long as there is nothing in them.
    pub fn places(&self) -> usize {
        let (mut all, first) = (self.chains.len(), nest::first_slots(self.kind));
        if first < self.kind.slots().len() {
            while all > first && self.chains[all - 1].is_empty() {
                all -= 1;
            }
        }
        all
    }
}
impl Serialize for Module {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let specs = self.kind.specs();
        let mut count = self.params.len();
        // See `rounds.rs`: what this one is worth unsaid depends on the loop.
        let unsaid = rounds::unsaid(self.kind, &self.chains);
        let worth = |at: usize| match unsaid {
            Some((n, v)) if n == at => Some(v),
            _ => specs.get(at).map(|s| s.default),
        };
        while count > self.kind.first() && worth(count - 1) == Some(self.params[count - 1])
        {
            count -= 1;
        }
        let mut chains = self.chains.len();
        let first = catalog::first_parts(self.kind);
        // Of all others, how many there are is the user's own choice.
        if self.kind.parts().len() > first {
            while chains > first && self.chains[chains - 1].is_empty() {
                chains -= 1;
            }
        }
        if !self.kind.slots().is_empty() {
            chains = self.places();
        }
        Written {
            id: self.id,
            on: self.on,
            kind: self.kind,
            params: &self.params[..count],
            routing: self.routing,
            chains: &self.chains[..chains],
            impulse: &self.impulse,
            hosted: &self.hosted,
            off: self.off,
            port: &self.port,
            tap: &self.tap,
            name: &self.name,
            tuning: &self.tuning,
        }
        .serialize(s)
    }
}

/// What is read. Whoever takes it checks the module as before.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    id: u16,
    on: bool,
    kind: Kind,
    params: Vec<f32>,
    #[serde(default)]
    routing: Routing,
    #[serde(default)]
    chains: Vec<Vec<Module>>,
    #[serde(default)]
    impulse: Option<impulse::Impulse>,
    #[serde(default)]
    hosted: Option<Box<crate::audio::plugins::Plugin>>,
    #[serde(default)]
    off: bool,
    #[serde(default)]
    port: Option<String>,
    #[serde(default)]
    tap: Option<crate::audio::plugins::Tap>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tuning: Option<volts::tuning::Tuning>,
}
impl From<Stored> for Module {
    fn from(s: Stored) -> Self {
        let specs = s.kind.specs();
        let mut params = s.params;
        // Fewer than there were from the start are an error, and stay one.
        if (s.kind.first()..specs.len()).contains(&params.len()) {
            let unsaid = rounds::unsaid(s.kind, &s.chains);
            params.extend(specs[params.len()..].iter().map(|x| x.default));
            if let Some((at, v)) = unsaid {
                params[at] = v;
            }
        }
        let (first, all) = (catalog::first_parts(s.kind), s.kind.parts().len());
        let mut chains = s.chains;
        if (first..all).contains(&chains.len()) {
            chains.resize_with(all, Vec::new);
        }
        let places = s.kind.slots().len();
        if (1..places).contains(&chains.len()) {
            chains.resize_with(places, Vec::new);
        }
        Self {
            id: s.id,
            on: s.on,
            kind: s.kind,
            params,
            routing: s.routing,
            chains,
            impulse: s.impulse,
            hosted: s.hosted,
            off: s.off,
            port: s.port,
            tap: s.tap,
            name: s.name,
            tuning: s.tuning,
        }
    }
}
