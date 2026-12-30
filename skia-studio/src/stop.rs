// SPDX-License-Identifier: GPL-3.0-or-later
//! The system asks the program to end: the session closes, the machine goes
//! down, or a terminal is shut. The windowing library would make a click on
//! the cross of that, and the program would ask about unsaved work, where there
//! may be nobody to answer and no screen for the question. So the signal is
//! heard here, and work is kept as it is for a crash, see `Studio::stop`.
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Hang-up, interrupt and end.
const ENDS: [i32; 3] = [1, 2, 15];
/// Whoever is stuck, say in a driver whose screen is gone, ends by itself after
/// so many seconds. The window takes over from that once it has heard.
const LEFT: u32 = 10;
const USUAL: usize = 0;
const IGNORED: usize = 1;

extern "C" {
    fn signal(signal: i32, handler: usize) -> usize;
    fn alarm(seconds: u32) -> u32;
}
static ASKED: AtomicBool = AtomicBool::new(false);

/// Only does what a signal handler may do.
extern "C" fn hear(number: i32) {
    ASKED.store(true, SeqCst);
    // SAFETY: both may be called here. The next signal does what it always does.
    unsafe {
        signal(number, USUAL);
        alarm(LEFT);
    }
}
/// Hear such signals from now on. Before the windowing library begins.
pub fn listen() {
    sdl2::hint::set("SDL_NO_SIGNAL_HANDLERS", "1");
    let hear: extern "C" fn(i32) = hear;
    for number in ENDS {
        // SAFETY: the handler does nothing that is not allowed in one.
        unsafe {
            if signal(number, hear as usize) == IGNORED {
                // Whoever started the program wants it to outlast that.
                signal(number, IGNORED);
            }
        }
    }
}
/// True once for a signal that has come.
pub fn asked() -> bool {
    let asked = ASKED.swap(false, SeqCst);
    if asked {
        // SAFETY: takes no pointers.
        unsafe { alarm(0) };
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" {
        fn raise(signal: i32) -> i32;
    }
    #[test]
    fn a_signal_is_told_once_and_the_next_one_ends_the_program() {
        // Not one that somebody may send to the tests.
        const USER: i32 = 10;
        unsafe {
            signal(USER, hear as extern "C" fn(i32) as usize);
            assert!(!asked());
            raise(USER);
            assert_eq!(signal(USER, USUAL), USUAL, "it would end the program now");
        }
        assert!(asked() && !asked());
        assert_eq!(unsafe { alarm(0) }, 0, "nobody is waiting any more");
    }
}
