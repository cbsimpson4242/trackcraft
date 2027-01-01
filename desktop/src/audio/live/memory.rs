// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory for the callback of the device.
//!
//! The live part is a graph like any other, and a graph makes and drops small
//! things when notes begin, clips start and another graph takes over. The
//! system's allocator locks and may ask the kernel, which the callback must
//! never do. So while the live part runs, the thread that runs it gets memory
//! from a region that was set aside and touched beforehand: each size has a
//! list of free blocks, and taking one or giving it back is a few moves of a
//! pointer. What it drops of everybody else's memory is noted down and freed by
//! another thread, see `sweep`.
//!
//! One thread at a time has the region. Anybody may free a block of it.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, UnsafeCell},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::*},
        Mutex,
    },
};

/// Every block begins at such a place, and is at least so long.
const ALIGNED: usize = 64;
/// Sizes of blocks. There are four of them on the way to twice as much, and the
/// largest is long enough for the voices of an instrument.
const SIZES: usize = 64;
/// The region grows by such parts, with what is to be played in it.
const PART: usize = 1 << 25;
const PARTS: usize = 32;
/// Blocks that may wait to be freed.
const GONE: usize = 1 << 15;

pub(crate) struct Stock;
// The tests have one that counts as well and asks this one.
#[cfg(not(test))]
#[global_allocator]
static STOCK: Stock = Stock;
thread_local! {
    /// This thread runs a live part now, and has the region.
    static ON: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// How often the system was asked all the same, and for how much last.
    static ASKED: Cell<(u64, usize)> = const { Cell::new((0, 0)) };
}
fn ask(size: usize) {
    ASKED.set((ASKED.get().0 + 1, size));
    #[cfg(test)]
    if std::env::var_os("TELL_ASKED").is_some() {
        // Where from, for whoever looks for it.
        let was = ON.replace((false, false));
        eprintln!("asked for {size}: {}", std::backtrace::Backtrace::force_capture());
        ON.set(was);
    }
}
static BASES: [AtomicPtr<u8>; PARTS] = [const { AtomicPtr::new(null_mut()) }; PARTS];
/// How much of the region has been cut into blocks. Those stay as they are.
static CUT: AtomicUsize = AtomicUsize::new(0);
static HELD: AtomicBool = AtomicBool::new(false);
/// Blocks given back by other threads.
static BACK: [AtomicPtr<u8>; SIZES] = [const { AtomicPtr::new(null_mut()) }; SIZES];

struct Shelf(UnsafeCell<Free>);
struct Free {
    /// The part that is cut up now, and how much of it is gone.
    part: usize,
    at: usize,
    lists: [*mut u8; SIZES],
}
// SAFETY: only the thread that holds `HELD` looks inside.
unsafe impl Sync for Shelf {}
static SHELF: Shelf = Shelf(UnsafeCell::new(Free {
    part: 0,
    at: 0,
    lists: [null_mut(); SIZES],
}));

/// What the callback has dropped, for another thread to free.
struct Gone {
    all: AtomicPtr<Dropped>,
    head: AtomicUsize,
    tail: AtomicUsize,
}
#[derive(Clone, Copy)]
struct Dropped(*mut u8, Layout);
static DROPPED: Gone = Gone {
    all: AtomicPtr::new(null_mut()),
    head: AtomicUsize::new(0),
    tail: AtomicUsize::new(0),
};

/// Which list a block for this belongs to.
fn size(layout: Layout) -> Option<usize> {
    let long = layout.size();
    if layout.align() > ALIGNED || long > PART {
        return None;
    }
    if long <= 4 * ALIGNED {
        return Some(long.div_ceil(ALIGNED).max(1) - 1);
    }
    // From one power of two to the next in four steps.
    let quarter = (long - 1).ilog2() - 2;
    let steps = (long - 1 >> quarter) as usize;
    Some((quarter as usize - 6) * 4 + steps).filter(|k| *k < SIZES)
}
/// How long the blocks of a list are.
const fn long(k: usize) -> usize {
    match k < 4 {
        true => (k + 1) * ALIGNED,
        false => (k % 4 + 5) << (k / 4 + 5),
    }
}
/// Whether a block lies in the region.
fn ours(p: *mut u8) -> bool {
    let bases = BASES.iter().map(|b| b.load(Relaxed) as usize);
    let mut there = bases.take_while(|b| *b != 0);
    there.any(|b| (p as usize).wrapping_sub(b) < PART)
}

/// While this lives, this thread does not ask the system for memory.
pub(in crate::audio) struct Aside {
    before: (bool, bool),
    has: bool,
}
impl Aside {
    pub fn enter() -> Self {
        let before = ON.get();
        let mut has = !before.1 && !HELD.swap(true, Acquire);
        // A program has one device. Tests have many at once, and take turns.
        while cfg!(test) && !has && !before.1 {
            std::thread::yield_now();
            has = !HELD.swap(true, Acquire);
        }
        ON.set((true, has || before.1));
        Self { before, has }
    }
}
impl Drop for Aside {
    fn drop(&mut self) {
        ON.set(self.before);
        if self.has {
            HELD.store(false, Release);
        }
    }
}
/// Have so many bytes ready that are in no block yet, before a live part that
/// needs them runs. Blocks that are free by then are for other sizes, maybe, so
/// they do not count. After a few changes of what is played there are enough of
/// them of each size, and nothing more is cut.
pub(in crate::audio) fn prepare(bytes: usize) {
    static THERE: Mutex<usize> = Mutex::new(0);
    let Ok(mut there) = THERE.lock() else { return };
    if DROPPED.all.load(Relaxed).is_null() {
        let none = Dropped(null_mut(), Layout::new::<u8>());
        let list = vec![none; GONE].into_boxed_slice();
        DROPPED.all.store(Box::leak(list).as_mut_ptr(), Release);
    }
    let Ok(layout) = Layout::from_size_align(PART, 4096) else {
        return;
    };
    let cut = CUT.load(Relaxed);
    while *there < (cut + bytes).div_ceil(PART).clamp(1, PARTS) {
        // SAFETY: the size is not zero. All of it is written once, so that the
        // callback is never the first to touch a page.
        unsafe {
            let p = System.alloc(layout);
            if p.is_null() {
                return;
            }
            p.write_bytes(1, PART);
            BASES[*there].store(p, Release);
        }
        *there += 1;
    }
}
/// Free what the callback has dropped. Never for the callback itself.
pub(in crate::audio) fn sweep() {
    static ONE: Mutex<()> = Mutex::new(());
    let Ok(_one) = ONE.try_lock() else { return };
    let all = DROPPED.all.load(Acquire);
    if all.is_null() {
        return;
    }
    let (mut at, end) = (DROPPED.tail.load(Relaxed), DROPPED.head.load(Acquire));
    while at != end {
        // SAFETY: everything between the two was written by the callback, which
        // does not write there again before `tail` has moved on.
        unsafe {
            let Dropped(p, layout) = *all.add(at % GONE);
            System.dealloc(p, layout);
        }
        at = at.wrapping_add(1);
        DROPPED.tail.store(at, Release);
    }
}
/// How often live parts on this thread have asked the system for memory so far,
/// and how much they wanted last, or nothing if they gave something back.
#[cfg(test)]
pub(in crate::audio) fn asked() -> (u64, usize) {
    ASKED.get()
}

/// A block of the region. Only for the thread that has it.
unsafe fn take(k: usize) -> *mut u8 {
    let free = &mut *SHELF.0.get();
    if free.lists[k].is_null() {
        // None of these is taken anywhere else, so the whole list can be.
        free.lists[k] = BACK[k].swap(null_mut(), Acquire);
    }
    let p = free.lists[k];
    if !p.is_null() {
        free.lists[k] = *p.cast::<*mut u8>();
        return p;
    }
    let long = long(k);
    while free.part < PARTS {
        let base = BASES[free.part].load(Acquire);
        if base.is_null() {
            break;
        }
        if free.at + long <= PART {
            free.at += long;
            CUT.store(free.part * PART + free.at, Relaxed);
            return base.add(free.at - long);
        }
        if free.part + 1 == PARTS || BASES[free.part + 1].load(Acquire).is_null() {
            break;
        }
        (free.part, free.at) = (free.part + 1, 0);
    }
    null_mut()
}
/// Note down a block of the system that the callback has dropped.
unsafe fn leave(p: *mut u8, layout: Layout) -> bool {
    let all = DROPPED.all.load(Relaxed);
    let head = DROPPED.head.load(Relaxed);
    if all.is_null() || head.wrapping_sub(DROPPED.tail.load(Acquire)) >= GONE {
        return false;
    }
    *all.add(head % GONE) = Dropped(p, layout);
    DROPPED.head.store(head.wrapping_add(1), Release);
    true
}

// SAFETY: blocks come from the system or from a region of it that is never
// freed. Those of the region are as long and as aligned as `size` says, and
// belong to whoever took them until they are given back.
unsafe impl GlobalAlloc for Stock {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (on, has) = ON.get();
        if on {
            let own = size(layout).filter(|_| has).map(|k| take(k));
            if let Some(p) = own.filter(|p| !p.is_null()) {
                return p;
            }
            ask(layout.size());
        }
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if ON.get().0 {
            let p = self.alloc(layout);
            if !p.is_null() {
                p.write_bytes(0, layout.size());
            }
            return p;
        }
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        let (on, has) = ON.get();
        if ours(p) {
            let Some(k) = size(layout) else { return };
            if has {
                let free = &mut (*SHELF.0.get()).lists[k];
                *p.cast::<*mut u8>() = *free;
                *free = p;
                return;
            }
            let mut first = BACK[k].load(Relaxed);
            loop {
                *p.cast::<*mut u8>() = first;
                match BACK[k].compare_exchange_weak(first, p, Release, Relaxed) {
                    Ok(_) => return,
                    Err(now) => first = now,
                }
            }
        }
        if on {
            if has && leave(p, layout) {
                return;
            }
            ask(0);
        }
        System.dealloc(p, layout)
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if !ON.get().0 && !ours(p) {
            return System.realloc(p, layout, size);
        }
        let same = ours(p) && self::size(layout).is_some_and(|k| {
            Layout::from_size_align(size, layout.align()).is_ok_and(|l| self::size(l) == Some(k))
        });
        if same {
            return p;
        }
        let Ok(wanted) = Layout::from_size_align(size, layout.align()) else {
            return null_mut();
        };
        let new = self.alloc(wanted);
        if !new.is_null() {
            new.copy_from_nonoverlapping(p, layout.size().min(size));
            self.dealloc(p, layout);
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, thread};

    #[test]
    fn a_callback_gets_and_gives_back_memory_without_the_system() {
        prepare(1);
        let old: Vec<Vec<u64>> = (0..100).map(|i| vec![i; i as usize]).collect();
        let (mut kept, mut seen) = (VecDeque::new(), 0u64);
        let mut old = Some(old);
        for _ in 0..50 {
            let aside = Aside::enter();
            let before = asked();
            drop(old.take());
            for i in 0..200u64 {
                let mut v = vec![];
                (0..i).for_each(|x| v.push(x * seen));
                assert_eq!(v.iter().sum::<u64>(), (0..i).map(|x| x * seen).sum::<u64>());
                kept.push_back(v);
                if kept.len() > 20 {
                    kept.pop_front();
                }
                seen += 1;
            }
            assert_eq!(asked(), before);
            drop(aside);
            // Others free what was made there.
            let gone = std::mem::take(&mut kept);
            thread::spawn(move || drop(gone)).join().unwrap();
            sweep();
        }
    }
    #[test]
    fn every_size_goes_into_the_shortest_block_that_holds_it() {
        for n in (1..5_000).chain([1 << 20, 1_252_352, (1 << 21) + 1, 1 << 23]) {
            let k = size(Layout::from_size_align(n, 8).unwrap()).unwrap();
            assert!(long(k) >= n, "{n}");
            assert!(k == 0 || long(k - 1) < n, "{n}");
            assert!(long(k).is_multiple_of(ALIGNED), "{n}");
        }
    }
    #[test]
    fn what_does_not_fit_comes_from_the_system() {
        prepare(1);
        let long = {
            let _aside = Aside::enter();
            vec![7u8; PART * 2]
        };
        assert!(!ours(long.as_ptr().cast_mut()));
        assert!(long.iter().all(|x| *x == 7));
    }
}
