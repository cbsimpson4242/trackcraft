// SPDX-License-Identifier: GPL-3.0-or-later
//! How tests measure time on a machine that has other work as well.
//!
//! * What a piece of work costs: `worked`, the processor time of this thread.
//! * How long a thread is held up, by its work, a lock, a disk or another
//!   thread: `Watch`. It stands still while the thread could go on but every
//!   core is taken, which says nothing about the program.
//! * At which moment something happens, across threads: `undisturbed`. It looks
//!   how late the machine wakes threads up meanwhile, and measures again only
//!   where that was too late for the limit in question.
//!
//! None of them loosens a limit. Where a test only waits for something, it asks
//! until it is so (`tests::wait`), or is told, and measures nothing.
use super::*;
use std::time::Instant;

/// Processor time that this thread has used.
pub(crate) fn worked() -> Duration {
    #[repr(C)]
    struct Time {
        seconds: i64,
        nanos: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Time) -> i32;
    }
    const THREAD: i32 = 3;
    let mut t = Time {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: the call fills in a live value of the C layout.
    assert_eq!(unsafe { clock_gettime(THREAD, &mut t) }, 0);
    Duration::new(t.seconds as u64, t.nanos as u32)
}

/// How long this thread has been ready to go on without getting a core. Nothing
/// where the system does not tell, and a `Watch` counts all of the time then.
fn queued() -> Duration {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let waited = text.split_whitespace().nth(1).and_then(|x| x.parse().ok());
    Duration::from_nanos(waited.unwrap_or(0))
}
/// A stopwatch for how long this thread is held up by what it does itself, and
/// by everything that it waits for, apart from a free core.
pub(crate) struct Watch(Instant, Duration);
impl Watch {
    pub fn start() -> Self {
        // In this order nothing is taken off that was not counted.
        let queued = queued();
        Self(Instant::now(), queued)
    }
    pub fn elapsed(&self) -> Duration {
        let all = self.0.elapsed();
        // What came between the two readings at the start is far below a limit.
        all.saturating_sub(queued().saturating_sub(self.1))
    }
}

/// A thread on every core that asks to be woken up again and again, and keeps
/// how late that was at worst.
struct Witness {
    over: Arc<AtomicBool>,
    all: Vec<JoinHandle<Duration>>,
}
impl Witness {
    fn call() -> Self {
        const STEP: Duration = Duration::from_millis(1);
        let over = Arc::new(AtomicBool::new(false));
        let watch = |core| {
            let over = over.clone();
            thread::spawn(move || {
                keep_to(core);
                let mut late = Duration::ZERO;
                while !over.load(Relaxed) {
                    let at = Instant::now();
                    thread::sleep(STEP);
                    late = late.max(at.elapsed().saturating_sub(STEP));
                }
                late
            })
        };
        let all = cores().into_iter().map(watch).collect();
        Self { over, all }
    }
    fn dismiss(self) -> Duration {
        self.over.store(true, Relaxed);
        let late = self.all.into_iter().map(|w| w.join().unwrap());
        late.max().unwrap_or_default()
    }
}
extern "C" {
    fn sched_getaffinity(thread: i32, size: usize, set: *mut u64) -> i32;
    fn sched_setaffinity(thread: i32, size: usize, set: *const u64) -> i32;
}
type Set = [u64; 16];
/// The cores that this thread may use.
fn cores() -> Vec<usize> {
    let mut set: Set = [0; 16];
    // SAFETY: a live value and its size.
    let read = unsafe { sched_getaffinity(0, size_of::<Set>(), set.as_mut_ptr()) };
    assert!(read >= 0);
    let on = |c: &usize| set[c / 64] >> (c % 64) & 1 == 1;
    (0..set.len() * 64).filter(on).collect()
}
fn keep_to(core: usize) {
    let mut set: Set = [0; 16];
    set[core / 64] = 1 << (core % 64);
    // SAFETY: as above. Where it is refused the thread watches any core.
    unsafe { sched_setaffinity(0, size_of::<Set>(), set.as_ptr()) };
}

/// Measure what only the clock on the wall can tell, such as the moment at which
/// another thread sends something. `measure` gives an error for what is outside
/// of its limits. That counts at once if every core could be had within `most`
/// all the time. Otherwise it is measured again, up to ten times, and one of
/// them has to keep to the limits.
pub(crate) fn undisturbed<T>(most: Duration, mut measure: impl FnMut() -> Result<T>) -> Result<T> {
    let mut tries = 0;
    loop {
        tries += 1;
        let witness = Witness::call();
        let result = measure();
        let late = witness.dismiss();
        match result {
            Err(e) if late > most && tries < 10 => {
                println!("AGAIN: {e:#}. A core could not be had for {late:?}");
                thread::sleep(Duration::from_millis(300));
            }
            Err(e) => return Err(e.context(format!("try {tries}, cores late by {late:?}"))),
            done => return done,
        }
    }
}

/// Work for about so long, which takes a core but waits for nothing.
fn toil(by: Duration) {
    let until = worked() + by;
    while worked() < until {
        std::hint::black_box((0..1000u64).fold(1, |a, b| a ^ b.wrapping_mul(a)));
    }
}

#[test]
fn a_watch_counts_work_and_waiting_but_not_the_queue_for_a_core() {
    const MS: Duration = Duration::from_millis(1);
    let watch = Watch::start();
    toil(30 * MS);
    let work = watch.elapsed();
    assert!(work >= 29 * MS, "{work:?}");
    let watch = Watch::start();
    thread::sleep(30 * MS);
    assert!(watch.elapsed() >= 29 * MS, "{:?}", watch.elapsed());
    // A lock that somebody else holds is what it is there to find.
    let (lock, barrier) = (std::sync::Mutex::new(()), std::sync::Barrier::new(2));
    thread::scope(|s| {
        s.spawn(|| {
            let _held = lock.lock().unwrap();
            barrier.wait();
            thread::sleep(50 * MS);
        });
        barrier.wait();
        let watch = Watch::start();
        drop(lock.lock().unwrap());
        assert!(watch.elapsed() >= 40 * MS, "{:?}", watch.elapsed());
    });
    // Four threads that work on one core: each has a quarter of it.
    if queued().is_zero() {
        println!("NOT RUN: this system does not tell how long a thread waits for a core");
        return;
    }
    let core = cores()[0];
    let one = || {
        keep_to(core);
        let (wall, watch) = (Instant::now(), Watch::start());
        toil(100 * MS);
        (wall.elapsed(), watch.elapsed())
    };
    let all: Vec<_> = thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(one)).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let slowest = all.iter().map(|t| t.0).max().unwrap();
    assert!(slowest >= 300 * MS, "{all:?}");
    assert!(all.iter().all(|t| t.1 >= 99 * MS && t.1 < 200 * MS), "{all:?}");
}
#[test]
fn a_quiet_machine_gets_one_try_and_a_busy_one_more() {
    // Nothing is late by an hour.
    let mut tries = 0;
    let result = undisturbed(Duration::from_secs(3600), || {
        tries += 1;
        ensure!(tries > 1, "too late");
        Ok(())
    });
    assert!(result.is_err() && tries == 1);
    // Everything is late by nothing, and then one good try is enough.
    let mut tries = 0;
    let good = undisturbed(Duration::ZERO, || {
        tries += 1;
        thread::sleep(Duration::from_millis(5));
        ensure!(tries > 2, "too late");
        Ok(tries)
    });
    assert_eq!(good.unwrap(), 3);
}
