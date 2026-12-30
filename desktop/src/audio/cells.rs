// SPDX-License-Identifier: GPL-3.0-or-later
//! Readings of tracks and buses, in rows that are as long as the project needs.
//!
//! The audio thread writes into them and windows read them, both at any time.
//! A row grows where a project gets more buses while it plays: the window adds
//! another part before it hands on the graph that needs it, and the audio
//! thread finds the part there once that graph takes over between two blocks.
//! What is there already never moves, so nobody has to wait for anybody.
use std::sync::OnceLock;

/// Cells that are made at once.
const PART: usize = 64;

pub struct Row<T>(Box<[OnceLock<Box<[T]>>]>);
impl<T: Default> Row<T> {
    /// With room for `now` of them, and never for more than `most`.
    pub fn new(now: usize, most: usize) -> Self {
        let parts = most.max(now).div_ceil(PART);
        let row = Self((0..parts).map(|_| OnceLock::new()).collect());
        row.grow(now);
        row
    }
    /// Make room for `count` of them. Not for the audio thread.
    pub fn grow(&self, count: usize) {
        for part in self.0.iter().take(count.div_ceil(PART)) {
            part.get_or_init(|| (0..PART).map(|_| T::default()).collect());
        }
    }
}
impl<T> Row<T> {
    pub fn get(&self, i: usize) -> Option<&T> {
        self.0.get(i / PART)?.get()?.get(i % PART)
    }
    /// All that there is room for.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter().map_while(OnceLock::get).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[test]
    fn a_row_grows_around_what_is_in_it() {
        let row = Row::<AtomicU32>::new(3, 1000);
        assert_eq!(row.iter().count(), PART);
        let third = row.get(2).unwrap();
        third.store(9, Relaxed);
        assert!(row.get(PART).is_none() && row.get(1_000_000).is_none());
        row.grow(PART + 1);
        row.grow(5);
        assert_eq!(row.iter().count(), 2 * PART);
        assert!(std::ptr::eq(third, row.get(2).unwrap()));
        assert_eq!(row.get(2).unwrap().load(Relaxed), 9);
        // Not further than it was meant to.
        row.grow(5000);
        assert_eq!(row.iter().count(), 1000usize.next_multiple_of(PART));
        assert_eq!(Row::<AtomicU32>::new(0, 10).iter().count(), 0);
    }
}
