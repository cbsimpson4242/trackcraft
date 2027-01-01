// SPDX-License-Identifier: GPL-3.0-or-later
//! The highest sample of every window of a track's audio, for drawing. Where
//! the audio is still being written they are those of the source at the same
//! place, until the true ones are known.
use std::{ops::Deref, sync::OnceLock};

#[derive(Clone, Debug, Default)]
pub struct Peaks {
    first: Vec<f32>,
    /// Those in `first` are true.
    whole: bool,
    exact: OnceLock<Vec<f32>>,
}
impl Peaks {
    /// Not all of these are true yet.
    pub(super) fn rough(first: Vec<f32>) -> Self {
        Self {
            first,
            ..Self::default()
        }
    }
    pub(super) fn exact(&self) -> bool {
        self.whole || self.exact.get().is_some()
    }
    pub(super) fn set(&self, all: Vec<f32>) {
        let _ = self.exact.set(all);
    }
}
impl From<Vec<f32>> for Peaks {
    fn from(first: Vec<f32>) -> Self {
        Self {
            first,
            whole: true,
            exact: OnceLock::new(),
        }
    }
}
impl Deref for Peaks {
    type Target = [f32];
    fn deref(&self) -> &[f32] {
        self.exact.get().unwrap_or(&self.first)
    }
}
impl PartialEq for Peaks {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}
impl PartialEq<Vec<f32>> for Peaks {
    fn eq(&self, other: &Vec<f32>) -> bool {
        **self == **other
    }
}
