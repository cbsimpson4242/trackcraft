// SPDX-License-Identifier: GPL-3.0-or-later
//! How urgent the thread of the device is.
//!
//! As long as it only copies what is ready, an ordinary thread is enough. Once
//! something is played live it has to work out sound in the time of one block,
//! so it asks to go ahead of everything ordinary, and ahead of the threads that
//! mix, which are further ahead of the speakers than it is. It asks once, when
//! the first live part comes to it. A plug-in that it waits for follows it, one
//! step behind (`plugins/rank.rs`), and it never waits for one longer than its
//! block. What a sound server has made urgent by itself stays as it is.
use crate::audio::plugins::rank;
use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering::Relaxed},
};

/// One more than the threads that mix have.
const AHEAD: i32 = 11;
/// What the system said when it was last asked.
static GRANTED: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// Any other thread, such as one that plays a device that is not there.
    Us,
    Device,
    Asked,
}
thread_local! {
    static THIS: Cell<Of> = const { Cell::new(Of::Us) };
}
/// This thread is one that a device of the system calls.
pub fn serves() {
    if THIS.get() == Of::Us {
        THIS.set(Of::Device);
    }
}
/// Something is played live here. Two short calls into the system, once in the
/// life of the thread.
pub(super) fn hurry() {
    if THIS.get() == Of::Device {
        THIS.set(Of::Asked);
        GRANTED.store(if rank::lead(AHEAD) { 1 } else { 2 }, Relaxed);
    }
}
/// None before anyone asked.
pub fn granted() -> Option<bool> {
    match GRANTED.load(Relaxed) {
        0 => None,
        n => Some(n == 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn only_the_thread_of_a_device_asks_and_only_once() {
        // Another thread stays as it is.
        let other = thread::spawn(|| {
            let was = rank::relax();
            hurry();
            (was, rank::relax(), THIS.get() == Of::Us)
        });
        assert_eq!(other.join().unwrap(), (0, 0, true));
        let device = thread::spawn(|| {
            serves();
            hurry();
            let first = rank::relax();
            hurry();
            (first, rank::relax())
        });
        let (first, again) = device.join().unwrap();
        // Not every machine allows it.
        assert!([0, AHEAD].contains(&first) && again == 0);
        assert!(granted().is_some());
    }
}
