// SPDX-License-Identifier: GPL-3.0-or-later
//! How urgent a thread is that the mix waits for in another process.
//!
//! Where the threads that mix have real-time priority, an ordinary thread only
//! gets a core that none of them is on, and the system is in no hurry to find it
//! one. So the thread that plays a plugin's blocks is as urgent as whoever waits
//! for them, less one step:
//!
//! - It comes ahead of everything ordinary, as the mix does.
//! - It never keeps a thread that mixes from a core, whatever the plugin does.
//!   The mix wakes up when its patience is over, on a single core as well.
//! - It is an ordinary thread again while its answer is late, and while no
//!   blocks come. A plugin that hangs does not take the computer with it.
//! - Where the mix is ordinary, or the system does not allow more, it is an
//!   ordinary thread. Nothing else is different then.
//!
//! The program gives the priority, right after it has sent a block, and takes
//! it away. No thread or process that the plugin starts from there inherits it.
use std::{
    path::Path,
    sync::atomic::{
        AtomicI32, AtomicU8,
        Ordering::{Relaxed, SeqCst},
    },
};

#[repr(C)]
struct Param {
    priority: i32,
}
extern "C" {
    fn sched_getscheduler(thread: i32) -> i32;
    fn sched_getparam(thread: i32, param: *mut Param) -> i32;
    fn sched_setscheduler(thread: i32, policy: i32, param: *const Param) -> i32;
}
const OTHER: i32 = 0;
const FIFO: i32 = 1;
const ROUND_ROBIN: i32 = 2;
/// Whatever a thread starts begins as an ordinary one.
const NOT_INHERITED: i32 = 0x4000_0000;
/// The thread that asks.
const MINE: i32 = 0;

/// The number of this thread in the system, or zero if it does not tell.
pub fn number() -> i32 {
    let link = std::fs::read_link("/proc/thread-self").ok();
    let name = link.as_deref().and_then(Path::file_name);
    name.and_then(|n| n.to_str()?.parse().ok()).unwrap_or(0)
}
/// The real-time priority of a thread, zero for an ordinary one. None if there
/// is no such thread.
fn of(thread: i32) -> Option<i32> {
    // SAFETY: both only read, the second one into a live value of the C layout.
    match unsafe { sched_getscheduler(thread) } {
        n if n < 0 => None,
        n if matches!(n & !NOT_INHERITED, FIFO | ROUND_ROBIN) => {
            let mut param = Param { priority: 0 };
            (unsafe { sched_getparam(thread, &mut param) } == 0).then_some(param.priority)
        }
        _ => Some(0),
    }
}
/// True if the system allows it.
fn give(thread: i32, priority: i32) -> bool {
    let policy = if priority > 0 { FIFO } else { OTHER };
    // SAFETY: the parameter is a live value of the C layout.
    unsafe { sched_setscheduler(thread, policy | NOT_INHERITED, &Param { priority }) == 0 }
}

/// What the system said when a plugin's thread was last to get real-time
/// priority.
static GRANTED: AtomicU8 = AtomicU8::new(0);
/// None before that was asked for.
pub fn granted() -> Option<bool> {
    match GRANTED.load(Relaxed) {
        0 => None,
        n => Some(n == 1),
    }
}

/// The program's hold on the thread that plays the blocks of one plugin.
pub struct Rank {
    thread: i32,
    refused: bool,
}
impl Rank {
    /// From the number that the thread itself has sent.
    pub fn new(reply: &[u8]) -> Self {
        let thread = reply.try_into().map_or(0, i32::from_ne_bytes);
        Self {
            thread: thread.max(0),
            refused: false,
        }
    }
    /// This thread is about to wait for that one, which has just been sent
    /// something: so it is there, and its number is not somebody else's by now.
    /// Two short calls into the system where nothing has changed and the mix is
    /// ordinary, four where it is not. None of them ever waits.
    pub fn raise(&mut self) {
        let want = of(MINE).map_or(0, |mine| (mine - 1).max(0));
        if self.refused || self.thread == 0 && want == 0 {
            return;
        }
        let known = Some(self.thread).filter(|t| *t > 0);
        if known.is_some_and(|t| of(t) == Some(want)) {
            return;
        }
        let done = known.is_some_and(|t| give(t, want));
        if want > 0 {
            self.refused = !done;
            GRANTED.store(if done { 1 } else { 2 }, Relaxed);
        }
    }
    /// Its answer is late. The connection was open a moment ago, so this is
    /// still the same thread.
    pub fn lower(&self) {
        if self.thread > 0 && of(self.thread).is_some_and(|n| n > 0) {
            give(self.thread, 0);
        }
    }
    #[cfg(test)]
    pub fn now(&self) -> Option<i32> {
        of(self.thread)
    }
}

/// Nobody waits for this thread at the moment, so it becomes an ordinary one.
/// Returns what it was.
pub fn relax() -> i32 {
    let was = of(MINE).unwrap_or(0);
    if was > 0 {
        give(MINE, 0);
    }
    was
}
/// This thread has to go ahead of everything ordinary from now on. False if
/// the system does not allow it. One that is ahead already stays as it is.
pub fn lead(priority: i32) -> bool {
    of(MINE).is_some_and(|n| n > 0) || give(MINE, priority)
}
/// Somebody does after all.
pub fn resume(was: i32) {
    if was > 0 {
        give(MINE, was);
    }
}

/// Threads that share the work of another one, and are as urgent as that one is.
pub struct Followers<const N: usize> {
    threads: [AtomicI32; N],
    last: AtomicI32,
}
impl<const N: usize> Default for Followers<N> {
    fn default() -> Self {
        Self {
            threads: [const { AtomicI32::new(0) }; N],
            last: AtomicI32::new(0),
        }
    }
}
impl<const N: usize> Followers<N> {
    /// This thread is one of them.
    pub fn join(&self, place: usize) {
        self.threads[place].store(number(), SeqCst);
        // Either this is seen by `follow`, or what that has said is seen here.
        resume(self.last.load(SeqCst));
    }
    /// Called by the thread that they work for, as often as it likes.
    pub fn follow(&self) {
        let mine = of(MINE).unwrap_or(0);
        if self.last.swap(mine, SeqCst) == mine {
            return;
        }
        for thread in &self.threads {
            if let n @ 1.. = thread.load(SeqCst) {
                give(n, mine);
            }
        }
    }
}
