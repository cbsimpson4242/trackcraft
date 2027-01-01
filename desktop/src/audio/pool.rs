// SPDX-License-Identifier: GPL-3.0-or-later
//! Threads that help the audio thread mix.
//!
//! `Pool::run` works off one block: a set of units, some of which have to wait
//! for others. The caller takes part and returns when everything is done.
//! Units that are ready stand in a queue made of atomics. Every unit enters it
//! once per block, so it never wraps and never fills up. A number that counts
//! the blocks is part of each entry and of the position in the queue, so a
//! thread that wakes up late can never take something from another block.
//!
//! Nothing here allocates or locks while mixing. Helpers with nothing to do
//! look around for a moment and then park. Waking them is the only call into
//! the system.
//!
//! The caller looks around for as long as others still compute. A unit can also
//! have to wait for a plugin in another process, though, and that needs a core.
//! Threads with real-time priority never leave theirs to anything ordinary, and
//! the system may leave the plugin queued behind one of them while other cores
//! are idle. So nobody looks around while a thread is [`Away`]: the caller and
//! the helpers park at once, and whoever finishes the last unit or finds more to
//! do wakes the caller.
use std::{
    cell::{Cell, UnsafeCell},
    hint::spin_loop,
    marker::PhantomData,
    ops::Range,
    os::unix::thread::JoinHandleExt,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{fence, AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::*},
        Arc, OnceLock,
    },
    thread::{self, JoinHandle, Thread},
    time::{Duration, Instant},
};

/// Units one block can have: two for each track, one for each bus, and the
/// numbered groups.
pub const MOST: usize = 2 * crate::session::MAX_TRACKS + super::routing::MAX_BUSES + 1;
const _: () = assert!(MOST <= u16::MAX as usize);
/// How long a helper looks for more before it parks. An export has the next
/// block ready sooner than a thread can be woken.
const LIVE: Duration = Duration::from_micros(50);
const OFFLINE: Duration = Duration::from_micros(200);
/// A block in a playback with less work than this, all in all, is a small part
/// of the time it lasts. Waking somebody for it would take about as long.
const LIGHT: Duration = Duration::from_micros(250);
/// Helpers woken at once. Those that find more to do wake others.
const CALL: usize = 2;

// ------------------------------------------------------------------ setting

/// Threads that mix, with the audio thread. Zero chooses from the machine.
static WANTED: AtomicUsize = AtomicUsize::new(0);

/// Processor cores this program may use.
pub fn cores() -> usize {
    static ALL: OnceLock<usize> = OnceLock::new();
    *ALL.get_or_init(|| thread::available_parallelism().map_or(1, |n| n.get()))
}
/// What zero stands for: every core but the one that draws the window.
pub fn automatic() -> usize {
    (cores() - 1).max(1)
}
/// For everything that starts to play or export from now on.
pub fn set(threads: usize) {
    WANTED.store(threads.min(cores()), Relaxed);
}
pub fn threads() -> usize {
    #[cfg(test)]
    if let n @ 1.. = FORCED.get() {
        return n;
    }
    match WANTED.load(Relaxed) {
        0 => automatic(),
        n => n.min(cores()),
    }
}

#[cfg(test)]
thread_local! {
    /// What a test wants for itself, while others run beside it.
    pub static FORCED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// ----------------------------------------------------------------- priority

/// What the system said when it was last asked for real-time priority.
static GRANTED: AtomicU8 = AtomicU8::new(0);

/// None before anyone asked.
pub fn granted() -> Option<bool> {
    match GRANTED.load(Relaxed) {
        0 => None,
        n => Some(n == 1),
    }
}
/// Move a thread ahead of everything ordinary, or back among it. Called for
/// threads that mix by the one that made them, so they never have to ask the
/// system themselves. Most systems leave this to members of an audio group.
pub fn prefer<T>(thread: &JoinHandle<T>, ahead: bool) {
    #[repr(C)]
    struct Param {
        priority: i32,
    }
    extern "C" {
        fn pthread_setschedparam(
            thread: std::os::unix::thread::RawPthread,
            policy: i32,
            param: *const Param,
        ) -> i32;
    }
    const OTHER: i32 = 0;
    const FIFO: i32 = 1;
    let (policy, priority) = if ahead { (FIFO, 10) } else { (OTHER, 0) };
    // SAFETY: the handle has not been joined, so the thread's id is valid, and
    // the parameter is a live value of the C layout.
    let done =
        unsafe { pthread_setschedparam(thread.as_pthread_t(), policy, &Param { priority }) == 0 };
    if ahead {
        GRANTED.store(if done { 1 } else { 2 }, Relaxed);
    }
}

/// How this thread rounds and treats denormals. Helpers take it over from the
/// thread they help, or their results would differ.
fn rounding() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        let mut word = 0u32;
        // SAFETY: stores the control word to a live value.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut word, options(nostack)) };
        // The low bits only report what has happened.
        u64::from(word & !0x3F)
    }
    #[cfg(target_arch = "aarch64")]
    {
        let word: u64;
        // SAFETY: reads a register that any program may read.
        unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) word, options(nomem, nostack)) };
        word
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    0
}
fn round_as(word: u64) {
    if rounding() == word {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let word = word as u32;
        // SAFETY: the word was read by `rounding`, so no reserved bit is set.
        unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &word, options(nostack, readonly)) };
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) word, options(nomem, nostack))
    };
}

// -------------------------------------------------------------------- units

/// A slice whose items are lent to units, each to one at a time.
pub struct Lent<'a, T>(*mut T, usize, PhantomData<&'a mut [T]>);
// SAFETY: an item is only reached through the pointer from `at`, whose user
// makes sure that no two threads do so at once.
unsafe impl<T: Send> Sync for Lent<'_, T> {}
unsafe impl<T: Send> Send for Lent<'_, T> {}
impl<'a, T> Lent<'a, T> {
    pub fn new(all: &'a mut [T]) -> Self {
        Self(all.as_mut_ptr(), all.len(), PhantomData)
    }
    /// Valid for as long as the slice is lent. What it points at must not be
    /// written while another unit has it, too.
    pub fn at(&self, i: usize) -> *mut T {
        assert!(i < self.1);
        // SAFETY: inside the slice.
        unsafe { self.0.add(i) }
    }
}

/// The units of a block and what each has to wait for.
pub struct Tasks {
    /// How many units each one waits for, and how many of those are missing.
    needs: Vec<u32>,
    left: Vec<AtomicU32>,
    /// The units that wait for unit `i` are `after[ends[i]]`.
    after: Vec<u16>,
    ends: Vec<Range<u32>>,
    /// Units that wait for nothing, in the order they are started.
    pub first: Vec<u16>,
}
impl Tasks {
    /// `needs` names the units before each one. None if some wait in a circle
    /// or there are too many.
    pub fn new(needs: &[Vec<usize>]) -> Option<Self> {
        let count = needs.len();
        if count > MOST {
            return None;
        }
        let clean: Vec<Vec<usize>> = needs
            .iter()
            .map(|n| {
                let mut n = n.clone();
                n.sort_unstable();
                n.dedup();
                n
            })
            .collect();
        let mut waiting = vec![vec![]; count];
        for (j, needs) in clean.iter().enumerate() {
            needs.iter().for_each(|&i| waiting[i].push(j as u16));
        }
        let (mut after, mut ends) = (vec![], vec![]);
        for waits in waiting {
            let from = after.len() as u32;
            after.extend(waits);
            ends.push(from..after.len() as u32);
        }
        let tasks = Self {
            needs: clean.iter().map(|n| n.len() as u32).collect(),
            left: (0..count).map(|_| AtomicU32::new(0)).collect(),
            first: (0..count as u16)
                .filter(|&i| clean[i as usize].is_empty())
                .collect(),
            after,
            ends,
        };
        (tasks.order().len() == count).then_some(tasks)
    }
    /// One order that respects every wait. Shorter where some never end.
    pub fn order(&self) -> Vec<usize> {
        let mut left = self.needs.clone();
        let mut order: Vec<_> = self.first.iter().map(|&i| i as usize).collect();
        let mut at = 0;
        while at < order.len() {
            for &j in self.waiting(order[at]) {
                left[j as usize] -= 1;
                if left[j as usize] == 0 {
                    order.push(j as usize);
                }
            }
            at += 1;
        }
        order
    }
    pub fn len(&self) -> usize {
        self.needs.len()
    }
    /// The units before each one.
    #[cfg(test)]
    pub fn before(&self) -> Vec<Vec<usize>> {
        let all = 0..self.len();
        let waits = |i: usize, j: usize| self.waiting(j).contains(&(i as u16));
        all.clone()
            .map(|i| all.clone().filter(|&j| waits(i, j)).collect())
            .collect()
    }
    fn waiting(&self, i: usize) -> &[u16] {
        let Range { start, end } = self.ends[i];
        &self.after[start as usize..end as usize]
    }
}

// --------------------------------------------------------------------- pool

/// What every thread needs to know about the block at hand. The pointers are
/// good while any of its units is unfinished.
struct Job {
    tasks: *const Tasks,
    work: *const (dyn Fn(usize) + Sync),
    rounding: u64,
    /// The thread that waits for the end of the block.
    caller: Option<Thread>,
}
struct Helper {
    asleep: AtomicBool,
    thread: OnceLock<Thread>,
}
struct Shared {
    /// Number of the block in the upper half, position in the queue below.
    head: AtomicU64,
    tail: AtomicUsize,
    /// Number of the block and the unit.
    queue: Box<[AtomicU64]>,
    /// Units of this block that are not finished.
    left: AtomicUsize,
    /// Written while `left` is zero, and only read by whoever holds a unit.
    job: UnsafeCell<Job>,
    helpers: Box<[Helper]>,
    /// The number of the block that the caller has parked in, or zero.
    dozing: AtomicU32,
    /// Threads that wait for another process in the middle of a unit.
    away: AtomicUsize,
    patience: Duration,
    quit: AtomicBool,
    broken: AtomicBool,
}
// SAFETY: see `job`. Everything else is atomic.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

thread_local! {
    /// Whose unit this thread is working on.
    static CREW: Cell<*const Shared> = const { Cell::new(std::ptr::null()) };
}
/// While this lives, the thread that made it waits for another process, and has
/// no use for a core itself. Outside of a unit that means nothing.
pub struct Away(*const Shared);
impl Away {
    pub fn begin() -> Self {
        let crew = CREW.get();
        // SAFETY: the pool outlives the unit that this thread is working on, and
        // this value, which cannot leave the thread, does not outlast that.
        if let Some(crew) = unsafe { crew.as_ref() } {
            crew.away.fetch_add(1, AcqRel);
        }
        Self(crew)
    }
}
impl Drop for Away {
    fn drop(&mut self) {
        // SAFETY: as above.
        if let Some(crew) = unsafe { self.0.as_ref() } {
            crew.away.fetch_sub(1, AcqRel);
        }
    }
}

impl Shared {
    /// Take the next unit that is ready.
    fn take(&self) -> Option<usize> {
        loop {
            let head = self.head.load(Acquire);
            let entry = self.queue.get(head as u32 as usize)?.load(Acquire);
            if entry >> 32 != head >> 32 {
                return None;
            }
            // Fails if somebody was faster, or this block is long over.
            let next = self
                .head
                .compare_exchange_weak(head, head + 1, AcqRel, Relaxed);
            if next.is_ok() {
                return Some(entry as u32 as usize);
            }
        }
    }
    fn ready(&self) -> bool {
        let head = self.head.load(Acquire);
        let entry = self.queue.get(head as u32 as usize);
        entry.is_some_and(|e| e.load(Acquire) >> 32 == head >> 32)
    }
    /// Only for units of the block at hand.
    fn put(&self, unit: usize) {
        let block = self.head.load(Relaxed) >> 32;
        let at = self.tail.fetch_add(1, Relaxed);
        self.queue[at].store(block << 32 | unit as u64, Release);
    }
    /// Wake up to `count` helpers that have parked.
    fn wake(&self, mut count: usize) {
        // Either a helper about to park sees what was put into the queue, or
        // it is seen here.
        fence(SeqCst);
        for h in &self.helpers {
            if count == 0 {
                break;
            }
            if h.asleep.load(Relaxed) && h.asleep.swap(false, AcqRel) {
                if let Some(t) = h.thread.get() {
                    t.unpark();
                }
                count -= 1;
            }
        }
    }
    fn block(&self) -> u32 {
        (self.head.load(Relaxed) >> 32) as u32
    }
    /// Wake the caller if it has parked in this block. It may be long past that,
    /// and then somebody else sees to it.
    fn call(&self, block: u32, caller: &Option<Thread>) -> bool {
        // As in `wake`.
        fence(SeqCst);
        let parked = self.dozing.load(Relaxed) == block
            && self
                .dozing
                .compare_exchange(block, 0, AcqRel, Relaxed)
                .is_ok();
        if let Some(t) = caller.as_ref().filter(|_| parked) {
            t.unpark();
        }
        parked
    }
    /// The caller has nothing to do. It parks if somebody is away, until all is
    /// done or there is something for it again.
    fn doze(&self) {
        if self.away.load(Acquire) == 0 {
            return;
        }
        self.dozing.store(self.block(), Relaxed);
        fence(SeqCst);
        if self.left.load(Acquire) > 0 && !self.ready() {
            thread::park();
        }
        self.dozing.store(0, Relaxed);
    }
    /// Do a unit and whatever becomes ready through it.
    fn work(&self, unit: usize) {
        // SAFETY: this unit is not finished, so the job is there.
        let job = unsafe { &*self.job.get() };
        // Only counts one more user of the handle. It is needed at the end, when
        // the job is not there any more.
        let (block, caller) = (self.block(), job.caller.clone());
        let before = CREW.replace(self);
        round_as(job.rounding);
        let mut next = Some(unit);
        while let Some(unit) = next.take() {
            // SAFETY: as above.
            let work = || unsafe { (*job.work)(unit) };
            if catch_unwind(AssertUnwindSafe(work)).is_err() {
                self.broken.store(true, Relaxed);
            }
            // SAFETY: as above.
            let tasks = unsafe { &*job.tasks };
            let mut more = 0;
            for &j in tasks.waiting(unit) {
                let j = j as usize;
                if tasks.left[j].fetch_sub(1, AcqRel) == 1 {
                    if next.is_none() {
                        next = Some(j);
                    } else {
                        self.put(j);
                        more += 1;
                    }
                }
            }
            if more > 0 {
                more -= usize::from(self.call(block, &caller));
                self.wake(more);
            }
            // Nothing of the job may be touched after the last of these.
            if self.left.fetch_sub(1, AcqRel) == 1 {
                self.call(block, &caller);
            }
        }
        CREW.set(before);
    }
    fn help(&self, me: usize) {
        let h = &self.helpers[me];
        let _ = h.thread.set(thread::current());
        let mut idle: Option<Instant> = None;
        let mut slept = false;
        while !self.quit.load(Acquire) {
            if let Some(unit) = self.take() {
                if std::mem::take(&mut slept) && self.ready() {
                    self.wake(CALL);
                }
                self.work(unit);
                idle = None;
                continue;
            }
            let wanted = self.away.load(Acquire) == 0;
            if wanted && idle.get_or_insert_with(Instant::now).elapsed() < self.patience {
                (0..32).for_each(|_| spin_loop());
                continue;
            }
            h.asleep.store(true, Relaxed);
            fence(SeqCst);
            if !self.ready() && !self.quit.load(Acquire) {
                thread::park();
            }
            h.asleep.store(false, Relaxed);
            (idle, slept) = (None, true);
        }
    }
}

/// Helpers for one audio thread. Dropping it ends them.
pub struct Pool {
    shared: Arc<Shared>,
    crew: Vec<JoinHandle<()>>,
    live: bool,
    /// Blocks with less work are not worth sharing.
    pub light: Duration,
}
impl Pool {
    /// Threads for playback. `threads` counts the audio thread, so there is
    /// nothing to make for one.
    pub fn live(threads: usize) -> Option<Self> {
        Self::new(threads, true)
    }
    /// Threads for work that nobody waits for in real time.
    pub fn offline(threads: usize) -> Option<Self> {
        Self::new(threads, false)
    }
    fn new(threads: usize, live: bool) -> Option<Self> {
        let count = threads.min(MOST).checked_sub(1).filter(|n| *n > 0)?;
        fn nothing(_: usize) {}
        let shared = Arc::new(Shared {
            head: AtomicU64::new(1 << 32),
            tail: AtomicUsize::new(0),
            queue: (0..MOST).map(|_| AtomicU64::new(0)).collect(),
            left: AtomicUsize::new(0),
            job: UnsafeCell::new(Job {
                tasks: std::ptr::null(),
                work: &nothing,
                rounding: 0,
                caller: None,
            }),
            helpers: (0..count)
                .map(|_| Helper {
                    asleep: AtomicBool::new(false),
                    thread: OnceLock::new(),
                })
                .collect(),
            dozing: AtomicU32::new(0),
            away: AtomicUsize::new(0),
            patience: if live { LIVE } else { OFFLINE },
            quit: AtomicBool::new(false),
            broken: AtomicBool::new(false),
        });
        let mut crew = Vec::with_capacity(count);
        for me in 0..count {
            let shared = shared.clone();
            let thread = thread::Builder::new().name(format!("mix {}", me + 2));
            // With fewer threads than asked for the mix is the same.
            let Ok(thread) = thread.spawn(move || shared.help(me)) else {
                break;
            };
            if live {
                prefer(&thread, true);
            }
            crew.push(thread);
        }
        let light = if live { LIGHT } else { Duration::ZERO };
        #[cfg(test)]
        let light = if FORCED.get() > 0 {
            Duration::ZERO
        } else {
            light
        };
        (!crew.is_empty()).then_some(Self {
            shared,
            crew,
            live,
            light,
        })
    }
    /// With the thread that calls `run`.
    pub fn threads(&self) -> usize {
        self.crew.len() + 1
    }
    /// Do every unit, each after those it waits for. `work` is called once for
    /// each, on any thread.
    pub fn run(&mut self, tasks: &Tasks, work: &(dyn Fn(usize) + Sync)) {
        let s = &*self.shared;
        if tasks.len() == 0 {
            return;
        }
        debug_assert_eq!(s.left.load(Relaxed), 0);
        for (left, &needs) in tasks.left.iter().zip(&tasks.needs) {
            left.store(needs, Relaxed);
        }
        // SAFETY: no unit is unfinished, so nobody else reads the job. It only
        // forgets how long the work lives, and this call outlasts every use.
        unsafe {
            *s.job.get() = Job {
                tasks,
                work: std::mem::transmute::<
                    *const (dyn Fn(usize) + Sync + '_),
                    *const (dyn Fn(usize) + Sync + 'static),
                >(work),
                rounding: rounding(),
                caller: Some(thread::current()),
            };
        }
        s.left.store(tasks.len(), Relaxed);
        s.tail.store(0, Relaxed);
        // Zero marks entries that were never used.
        let block = match ((s.head.load(Relaxed) >> 32) as u32).wrapping_add(1) {
            0 => 1,
            n => n,
        };
        s.head.store(u64::from(block) << 32, Release);
        tasks.first.iter().for_each(|&i| s.put(i as usize));
        s.wake(CALL.min(tasks.first.len() - 1));
        let mut idle: Option<Instant> = None;
        while s.left.load(Acquire) > 0 {
            if let Some(unit) = s.take() {
                s.work(unit);
                idle = None;
            } else {
                spin_loop();
                s.doze();
                // Nobody is late for an export, so let others have the core.
                if !self.live && idle.get_or_insert_with(Instant::now).elapsed() > OFFLINE {
                    thread::yield_now();
                }
            }
        }
        assert!(
            !s.broken.swap(false, Relaxed),
            "part of the mix could not be rendered"
        );
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Release);
        for t in self.crew.drain(..) {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random and are always the same.
    pub fn dice(seed: u64) -> impl FnMut(usize) -> usize {
        let mut x = seed | 1;
        move |n| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) as usize % n.max(1)
        }
    }

    #[test]
    fn units_run_once_and_after_all_they_wait_for() {
        let mut roll = dice(77);
        for threads in [2, 3, 8] {
            let mut pool = Pool::offline(threads).unwrap();
            assert_eq!(pool.threads(), threads);
            for _ in 0..200 {
                let count = 1 + roll(90);
                let needs: Vec<Vec<usize>> = (0..count)
                    .map(|i| (0..roll(4).min(i)).map(|_| roll(i)).collect())
                    .collect();
                let tasks = Tasks::new(&needs).unwrap();
                assert_eq!(tasks.order().len(), count);
                for _ in 0..20 {
                    let done: Vec<_> = (0..count).map(|_| AtomicU32::new(0)).collect();
                    pool.run(&tasks, &|i| {
                        // What came before has to be visible, too.
                        assert!(needs[i].iter().all(|&j| done[j].load(Relaxed) == 1));
                        done[i].fetch_add(1, Relaxed);
                    });
                    assert!(done.iter().all(|d| d.load(Relaxed) == 1));
                }
            }
        }
    }
    #[test]
    fn circles_and_crowds_are_refused() {
        assert!(Tasks::new(&[vec![1], vec![0]]).is_none());
        assert!(Tasks::new(&[vec![], vec![1]]).is_none());
        assert!(Tasks::new(&vec![vec![]; MOST + 1]).is_none());
        assert!(Tasks::new(&vec![vec![]; MOST]).is_some());
        assert!(Pool::live(0).is_none() && Pool::live(1).is_none());
        // Nothing to do is no reason to wait.
        let none = Tasks::new(&[]).unwrap();
        Pool::offline(2).unwrap().run(&none, &|_| unreachable!());
    }
    /// Parked helpers wake up, and nobody waits for one that does not.
    #[test]
    fn helpers_park_and_come_back() {
        let mut pool = Pool::live(4).unwrap();
        let tasks = Tasks::new(&vec![vec![]; 12]).unwrap();
        for round in 0..30 {
            if round % 3 == 0 {
                let helpers = &pool.shared.helpers;
                crate::audio::tests::wait("they do not park", || {
                    helpers.iter().all(|h| h.asleep.load(Relaxed))
                });
            }
            let sum = AtomicUsize::new(0);
            pool.run(&tasks, &|i| {
                thread::sleep(Duration::from_micros(50));
                sum.fetch_add(i, Relaxed);
            });
            assert_eq!(sum.load(Relaxed), 66);
        }
    }
    #[test]
    fn a_failing_unit_ends_the_block_and_not_the_program() {
        let mut pool = Pool::offline(4).unwrap();
        let tasks = Tasks::new(&[vec![], vec![0], vec![1], vec![], vec![]]).unwrap();
        let done = AtomicUsize::new(0);
        let failed = catch_unwind(AssertUnwindSafe(|| {
            pool.run(&tasks, &|i| {
                done.fetch_add(1, Relaxed);
                assert!(i != 1, "expected by this test");
            })
        }));
        assert!(failed.is_err());
        assert_eq!(done.swap(0, Relaxed), 5);
        // The pool is as good as new.
        pool.run(&tasks, &|_| {
            done.fetch_add(1, Relaxed);
        });
        assert_eq!(done.load(Relaxed), 5);
    }
    /// Denormals are treated on every thread as on the one that mixes.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn helpers_round_like_the_audio_thread() {
        let mut pool = Pool::offline(4).unwrap();
        let tasks = Tasks::new(&vec![vec![]; 32]).unwrap();
        let before = rounding();
        // Flush to zero, and denormals are zero.
        for word in [before, before | 0x8040, before] {
            round_as(word);
            let same = AtomicUsize::new(0);
            pool.run(&tasks, &|_| {
                thread::sleep(Duration::from_micros(100));
                same.fetch_add((rounding() == word) as usize, Relaxed);
            });
            assert_eq!(same.load(Relaxed), 32);
        }
        round_as(before);
    }
    #[test]
    fn the_setting_stays_within_the_machine() {
        assert!(cores() >= 1 && automatic() >= 1);
        assert!(automatic() < cores() || cores() == 1);
        assert!((1..=cores()).contains(&threads()));
    }
}
