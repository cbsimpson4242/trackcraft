// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a key was heard, for whoever writes it down.
//!
//! A key is heard one block of the device after it went down, and later still
//! by what its track has of a latency. That is the same for every key, so it is
//! taken off again: a recorded note lies at the frame that was heard when the
//! finger came down, and played back it has the distance to every other note
//! that it had while it was played. The callback says where that is, since it is
//! the one that placed the note. The clock of the window would guess it anew.
//!
//! A key that reached the callback too late to be heard in time is not in here.
//! Nobody played it late, so its own moment says where it belongs.
use crate::audio::{performance::Board, Playback};
use std::time::Instant;

/// A message that was played on a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck {
    /// The number of the track in the project, and when the key moved, as it
    /// was given to the board.
    pub track: u16,
    pub at: Instant,
    /// The performance frame that was heard then.
    pub frame: i64,
}
/// More than anybody plays between two looks of the window.
const MOST: usize = 1 << 14;

impl Board {
    pub(super) fn struck_at(&self, x: Struck) {
        if let Ok(mut all) = self.struck.lock() {
            if all.len() >= MOST {
                all.pop_front();
            }
            all.push_back(x);
        }
    }
}
impl Playback {
    /// What was played since the last time.
    pub fn struck(&self) -> Vec<Struck> {
        let first = self.first as i64;
        let all = self.board.struck.lock();
        let mut all: Vec<Struck> = all.map(|mut a| a.drain(..).collect()).unwrap_or_default();
        // The callback counts for the engine, and from where that began.
        let gauge = self.board.gauge();
        all.iter_mut().for_each(|s| s.frame = gauge.early(first + s.frame));
        all
    }
}
