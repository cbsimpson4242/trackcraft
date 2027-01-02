// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound cards that can be chosen. Tests put others there.
use super::*;

/// What is asked about cards before any of them is opened.
pub trait Shelf: Send + Sync {
    /// Names of those that play or listen.
    fn names(&self, input: bool) -> Result<Vec<String>>;
    /// Channels that a card has at most.
    fn channels(&self, name: &str, input: bool) -> Option<usize>;
    /// What a card is known by, whatever its name is. None if that is all.
    fn identity(&self, name: &str) -> Option<String>;
    /// The name that a card has now, if it had another one before.
    fn renamed(&self, name: &str, identity: &str) -> Option<String>;
    /// How loud a card is set in the system, as far as it says so.
    fn volume(&self, _name: &str) -> Vec<volume::Knob> {
        vec![]
    }
}
/// Those of this computer.
pub struct Real;
impl Shelf for Real {
    fn names(&self, input: bool) -> Result<Vec<String>> {
        devices(input)
    }
    fn channels(&self, name: &str, input: bool) -> Option<usize> {
        let name = (name != "default").then(|| name.to_string());
        let config = AudioConfig {
            input: name.clone(),
            output: name,
            ..AudioConfig::default()
        };
        direct::count(input, &config).ok()
    }
    fn identity(&self, name: &str) -> Option<String> {
        identity::identity(name)
    }
    fn renamed(&self, name: &str, identity: &str) -> Option<String> {
        identity::renamed(name, identity)
    }
    fn volume(&self, name: &str) -> Vec<volume::Knob> {
        volume::read(name)
    }
}
