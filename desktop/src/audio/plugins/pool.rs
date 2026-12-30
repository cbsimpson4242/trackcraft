// SPDX-License-Identifier: GPL-3.0-or-later
//! Threads that a plugin may share out the work of one block to. They are made
//! before it plays, sleep between blocks, and end with the plugin.
use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
    Condvar,
};

/// Helpers beside the thread that asks.
const MOST: usize = 3;
/// Between two looks at whether the others are done.
const NAP: Duration = Duration::from_micros(20);

/// One round of work: a number for it, how much there is and how much is taken.
#[derive(Default)]
struct Round {
    /// Round in the upper half, tasks in the lower one.
    now: AtomicU64,
    next: AtomicUsize,
    done: AtomicUsize,
    /// Workers that look at this round.
    busy: AtomicUsize,
    over: AtomicBool,
    urgency: rank::Followers<MOST>,
    bell: Mutex<()>,
    rung: Condvar,
}
pub struct Pool {
    round: Arc<Round>,
    workers: Mutex<Vec<thread::JoinHandle<()>>>,
}
/// Waits for the others, who are nearly done. One of them may be waiting for the
/// very core that this thread is on, so it does not keep that for long.
fn rest(busy: impl Fn() -> bool, urgency: &rank::Followers<MOST>) {
    let mut turns = 0;
    while busy() {
        turns += 1;
        if turns < 2000 {
            std::hint::spin_loop();
        } else {
            // This one may have become less urgent, for being late.
            urgency.follow();
            thread::sleep(NAP);
        }
    }
}
impl Round {
    fn work(&self, tasks: usize, task: &dyn Fn(u32)) {
        loop {
            let i = self.next.fetch_add(1, SeqCst);
            if i >= tasks {
                return;
            }
            task(i as u32);
            self.done.fetch_add(1, SeqCst);
        }
    }
}
impl Pool {
    /// `task` is called with the number of each task, on any of the threads.
    /// `who` is the guest that they work for.
    pub fn new(who: u64, task: impl Fn(u32) + Send + Sync + 'static) -> Self {
        let round = Arc::new(Round::default());
        let task = Arc::new(task);
        let cores = thread::available_parallelism().map_or(1, |n| n.get());
        let workers = (0..MOST.min(cores.saturating_sub(1))).filter_map(|place| {
            let (round, task) = (round.clone(), task.clone());
            let work = move || {
                room::working_for(who);
                round.urgency.join(place);
                let mut last = 0;
                loop {
                    let mut bell = locked(&round.bell);
                    while round.now.load(SeqCst) >> 32 == last && !round.over.load(SeqCst) {
                        bell = round.rung.wait(bell).unwrap_or_else(|e| e.into_inner());
                    }
                    if round.over.load(SeqCst) {
                        return;
                    }
                    // Counted while the bell is held, so a round never ends
                    // under a worker that has just seen it.
                    let now = round.now.load(SeqCst);
                    last = now >> 32;
                    round.busy.fetch_add(1, SeqCst);
                    drop(bell);
                    round.work(now as u32 as usize, task.as_ref());
                    round.busy.fetch_sub(1, SeqCst);
                }
            };
            thread::Builder::new()
                .name("audio-task".into())
                .spawn(work)
                .ok()
        });
        Self {
            workers: Mutex::new(workers.collect()),
            round,
        }
    }
    /// Does all tasks, on this thread as well, and returns when they are done.
    pub fn run(&self, tasks: u32, task: &dyn Fn(u32)) {
        let r = &self.round;
        r.urgency.follow();
        {
            let _bell = locked(&r.bell);
            rest(|| r.busy.load(SeqCst) > 0, &r.urgency);
            r.next.store(0, SeqCst);
            r.done.store(0, SeqCst);
            let round = (r.now.load(SeqCst) >> 32) + 1;
            r.now.store(round << 32 | u64::from(tasks), SeqCst);
            r.rung.notify_all();
        }
        r.work(tasks as usize, task);
        rest(|| r.done.load(SeqCst) < tasks as usize, &r.urgency);
        // One that woke late still looks at the counters of this round.
        let _bell = locked(&r.bell);
        rest(|| r.busy.load(SeqCst) > 0, &r.urgency);
        // Nobody finds work in a round that is over.
        r.next.store(usize::MAX / 2, SeqCst);
        r.now.store(r.now.load(SeqCst) >> 32 << 32, SeqCst);
    }
}
impl Pool {
    /// Ends the threads. Whoever asks again does the work alone.
    pub fn end(&self) {
        {
            let _bell = locked(&self.round.bell);
            self.round.over.store(true, SeqCst);
            self.round.rung.notify_all();
        }
        for w in locked(&self.workers).drain(..) {
            let _ = w.join();
        }
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_is_done_once_and_before_the_round_is_over() {
        let counts: Arc<Vec<AtomicUsize>> = Arc::new((0..64).map(|_| Default::default()).collect());
        let own = counts.clone();
        let pool = Pool::new(0, move |i| {
            own[i as usize].fetch_add(1, SeqCst);
        });
        for round in 1..2000usize {
            let tasks = round % 65;
            let mine = counts.clone();
            pool.run(tasks as u32, &move |i| {
                mine[i as usize].fetch_add(1, SeqCst);
            });
            for (i, c) in counts.iter().enumerate() {
                assert_eq!(c.swap(0, SeqCst), usize::from(i < tasks), "{round} {i}");
            }
        }
    }
}
