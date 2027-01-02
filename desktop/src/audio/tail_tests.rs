// SPDX-License-Identifier: GPL-3.0-or-later
//! What has rung out is at rest.
//!
//! A level that only ever gets smaller ends below the normal range of its
//! numbers, where many processors take dozens of times as long for a sum. So
//! everything that decays has to settle at exactly nothing long before. Here
//! each instrument, effect, patch module and modulator that the program knows
//! gets a short sound, rings out and is then watched for a second: nothing may
//! work with such a number or give one, and no second of the silence may take
//! much longer than the sound did.
use super::{
    instruments::{self, still, Act, Event, Host, Program, Wave},
    modular::{self, dsp::random, Cable, Engine, Node},
    modulation::{
        self,
        kernel::{Moment, State, Struck},
        Home, Modulator,
    },
    sound::{self, Module, Rack, Route, Source},
};
use crate::session::Rate;
use trackcraft_native::{
    dsp::{Effect, Meter},
    project::Device,
};

const BLOCK: usize = 256;
/// Blocks of a second.
const fn second(rate: Rate) -> usize {
    rate.usize() / BLOCK
}
/// The rates beside that of files at which devices ring out, and the settings
/// that they have there: as they come, all of them high, and any.
const OTHERS: [Rate; 2] = [Rate::ALL[0], Rate::ALL[3]];
const FEWER: [u64; 3] = [0, 1, 3];
/// Blocks in which nothing has had the time to decay: 21 ms.
const FIRST: usize = 4;
/// How much longer a second of silence may take than one of the sound.
const SLOWER: f64 = 3.;
/// What stands in free memory before a device is made. Read as a number it is
/// below the normal range.
const LITTER: u32 = 0x0005_dcba;

/// Finds out whether any work is done with numbers below the normal range. The
/// processor stops at the first such instruction, as at a division by zero.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod below {
    use std::{arch::asm, cell::Cell, ffi::c_void, sync::Once};

    /// Where the kernel puts the registers of a thread that stopped: the plain
    /// ones, and among them the place in the program, the flags and the address
    /// of the other ones.
    const PLAIN: usize = 40;
    const PLACE: usize = 16;
    const FLAGS: usize = 17;
    const OTHERS: usize = 23;
    /// Among the others, the control word and the sixteen times four floats.
    const CONTROL: usize = 24;
    const FLOATS: usize = 160;
    /// In the flags: stop again after one instruction.
    const STEP: u64 = 1 << 8;
    /// In the control word: do not stop at such numbers. Below it stands what
    /// has been met so far.
    const PASS: u32 = 1 << 8;
    const MET: u32 = 0x3f;
    /// The signals of a stop at a number and of one after a step.
    const NUMBER: i32 = 8;
    const STEPPED: i32 = 5;

    /// How much of each kind is remembered. There are one or two as a rule, but
    /// eight voices have addresses of their own, and several each. A distortion
    /// may well give hundreds of tiny numbers while it sounds, so that these are
    /// kept apart from the addresses.
    const KEPT: usize = 256;

    thread_local! {
        static FOUND: Cell<bool> = const { Cell::new(false) };
        /// The first number that was found.
        static WHICH: Cell<u32> = const { Cell::new(0) };
        /// Whether there was more to remember than there is room for.
        static FULL: Cell<bool> = const { Cell::new(false) };
        /// Whether to remember what is met instead, and what that was: numbers
        /// in registers, and places where the number stood in memory.
        static LEARNS: Cell<bool> = const { Cell::new(false) };
        static NUMBERS: Cell<[u32; KEPT]> = const { Cell::new([0; KEPT]) };
        static HALVES: Cell<[u32; KEPT]> = const { Cell::new([0; KEPT]) };
        static PLACES: Cell<[u64; KEPT]> = const { Cell::new([0; KEPT]) };
        /// Where the program has memory at addresses whose lower half would be
        /// below the normal range: a bit for each page, first those of the
        /// positive numbers and then those of the negative ones.
        static ROOMS: Cell<Pages> = const { Cell::new([0; PAGES / 64]) };
        /// The last one that was found: its instruction, how far that is from
        /// `stopped`, and what is in the registers that it names.
        static LAST: Cell<([u8; 12], i64, [[u32; 4]; 2])> =
            const { Cell::new(([0; 12], 0, [[0; 4]; 2])) };
    }
    /// Pages of 4 KiB in the 8 MiB that numbers of one sign take.
    const SIDE: usize = 1 << 11;
    const PAGES: usize = 2 * SIDE;
    type Pages = [u64; PAGES / 64];

    type Handler = unsafe extern "C" fn(i32, *mut c_void, *mut u8);
    /// As the plugins' own process has it, where a handler gets the number
    /// alone.
    #[repr(C)]
    struct Action {
        handler: unsafe extern "C" fn(i32),
        mask: [u64; 16],
        flags: i32,
        restorer: usize,
    }
    extern "C" {
        fn sigaction(signal: i32, action: *const Action, old: *mut Action) -> i32;
    }
    /// The registers that an instruction works with, as far as it names them.
    ///
    /// # Safety
    /// There has to be an instruction at `at`.
    unsafe fn named(mut at: *const u8) -> [Option<usize>; 2] {
        let mut next = || {
            // SAFETY: goes no further than the instruction does.
            unsafe {
                at = at.add(1);
                *at.sub(1)
            }
        };
        let mut byte = next();
        while matches!(byte, 0x66 | 0xf2 | 0xf3) {
            byte = next();
        }
        let mut high = 0;
        if byte & 0xf0 == 0x40 {
            (high, byte) = (byte as usize, next());
        }
        if byte != 0x0f {
            return [None; 2];
        }
        next();
        let which = next() as usize;
        let second = (which >> 6 == 3).then_some(which & 7 | (high & 1) << 3);
        [Some(which >> 3 & 7 | (high & 4) << 1), second]
    }
    /// Some flags, a count or half of an address, read as a number. Or a place
    /// that nobody ever wrote to, but for its first byte: what fills up the
    /// room behind a choice, or belongs to a choice that was not taken.
    fn small(x: u32) -> bool {
        x < 0x1_0000 || x & !0x0101_0101 == 0 || x >> 8 == super::LITTER >> 8
    }
    /// The lower half of an address, read as a number. The upper half is always
    /// a small one. This one is below the normal range only if the memory lies
    /// at certain places, which is by chance and differs with every run.
    fn half(x: u32) -> bool {
        let page = (x as usize >> 31) * SIDE + (x as usize >> 12 & (SIDE - 1));
        f32::from_bits(x).is_subnormal() && ROOMS.get()[page / 64] >> (page % 64) & 1 == 1
    }
    /// Compilers take registers for four numbers where they need two, and load
    /// what stands behind those along with them. They also begin to work with a
    /// setting before they ask whether it is a number or a choice, or which kind
    /// of instrument it belongs to, and throw away what comes out. Neither is a
    /// number of the program. Where that happens changes with every build, but a
    /// choice or an address is there from the start, before anything can have
    /// decayed, and stays the same to the bit.
    fn left_over(place: usize, x: u32) -> bool {
        small(x) && place % 4 >= 2 || NUMBERS.get().contains(&x) || HALVES.get().contains(&x)
    }
    /// Looks up where the program has memory now.
    fn look_around() {
        let maps = std::fs::read_to_string("/proc/self/maps");
        let maps = maps.expect("the system says where memory is");
        let mut rooms = [0; PAGES / 64];
        for line in maps.lines() {
            // From where to where, and whether it may be read.
            let mut words = line.split([' ', '-']);
            let mut read = || u64::from_str_radix(words.next()?, 16).ok();
            let (Some(from), Some(to)) = (read(), read()) else {
                continue;
            };
            if !words.next().is_some_and(|w| w.starts_with('r')) {
                continue;
            }
            // No more than once around.
            for page in (from >> 12..to >> 12).take(1 << 20) {
                let low = (page as usize) << 12 & 0xffff_ffff;
                if low & 0x7f80_0000 == 0 {
                    let at = (low >> 31) * SIDE + (low >> 12 & (SIDE - 1));
                    rooms[at / 64] |= 1 << (at % 64);
                }
            }
        }
        ROOMS.set(rooms);
    }
    fn keep<T: Copy + Default + PartialEq>(list: &Cell<[T; KEPT]>, x: T) {
        let mut all = list.get();
        if !all.contains(&x) {
            match all.iter_mut().find(|y| **y == T::default()) {
                Some(free) => {
                    *free = x;
                    list.set(all);
                }
                None => FULL.set(true),
            }
        }
    }
    unsafe extern "C" fn stopped(signal: i32, _: *mut c_void, at: *mut u8) {
        // SAFETY: the kernel lends the registers of the thread that stopped,
        // which is this one, and gives them back as they are left here.
        unsafe {
            let plain = at.add(PLAIN).cast::<u64>();
            let others = *plain.add(OTHERS) as *mut u8;
            let control = others.add(CONTROL).cast::<u32>();
            if signal == STEPPED {
                *plain.add(FLAGS) &= !STEP;
                *control &= !PASS;
                return;
            }
            *control |= PASS;
            let floats = std::slice::from_raw_parts(others.add(FLOATS).cast::<u32>(), 64);
            let place = *plain.add(PLACE);
            let learns = LEARNS.get();
            let (mut any, mut fine) = (false, true);
            for r in named(place as *const u8).into_iter().flatten() {
                for (i, x) in floats.iter().enumerate().skip(r * 4).take(4) {
                    if f32::from_bits(*x).is_subnormal() {
                        any = true;
                        if learns && half(*x) {
                            HALVES.with(|n| keep(n, *x));
                        } else if learns && small(*x) {
                            NUMBERS.with(|n| keep(n, *x));
                        }
                        let passed = left_over(i, *x);
                        if !passed && !learns && !FOUND.get() {
                            WHICH.set(*x);
                        }
                        fine &= passed;
                    }
                }
            }
            if !any {
                if learns {
                    PLACES.with(|p| keep(p, place));
                }
                fine = PLACES.get().contains(&place);
            }
            if fine || learns {
                // Get over this instruction and look out for the next one.
                *plain.add(FLAGS) |= STEP;
            } else {
                // One is enough, the rest may run.
                FOUND.set(true);
                let mut held = [[0; 4]; 2];
                for (to, r) in held.iter_mut().zip(named(place as *const u8)) {
                    if let Some(r) = r {
                        to.copy_from_slice(&floats[r * 4..r * 4 + 4]);
                    }
                }
                let far = (place as i64).wrapping_sub(stopped as *const () as i64);
                LAST.set((*(place as *const [u8; 12]), far, held));
            }
        }
    }
    /// Where the last of them was, for whoever looks for it.
    pub fn last() -> String {
        let (code, far, held) = LAST.get();
        format!("{code:02x?} at {far:#x} with {held:08x?}")
    }
    /// Remembers what is there from the start, in place of what was before.
    pub fn learn(work: impl FnOnce()) {
        NUMBERS.set([0; KEPT]);
        HALVES.set([0; KEPT]);
        PLACES.set([0; KEPT]);
        FULL.set(false);
        learn_more(work);
    }
    /// Whether something could not be remembered, so that it may be taken for a
    /// fault later.
    pub fn full() -> bool {
        FULL.get()
    }
    /// The first number that was found by the last look, as it stands in memory.
    /// Nothing if it is a longer one or came from memory.
    pub fn which() -> u32 {
        WHICH.get()
    }
    pub fn learn_more(work: impl FnOnce()) {
        look_around();
        LEARNS.set(true);
        meets(work);
        LEARNS.set(false);
    }
    pub fn meets(work: impl FnOnce()) -> bool {
        static READY: Once = Once::new();
        READY.call_once(|| {
            let action = Action {
                // SAFETY: with these flags it gets all three.
                handler: unsafe {
                    std::mem::transmute::<Handler, unsafe extern "C" fn(i32)>(stopped)
                },
                mask: [0; 16],
                // With the registers as a third argument.
                flags: 4,
                restorer: 0,
            };
            for signal in [NUMBER, STEPPED] {
                // SAFETY: laid out as the C library has it, and no other test
                // uses these two.
                let failed = unsafe { sigaction(signal, &action, std::ptr::null_mut()) };
                assert_eq!(failed, 0);
            }
        });
        FOUND.set(false);
        WHICH.set(0);
        let mut usual = 0u32;
        // SAFETY: this changes where the processor stops and no result, and it
        // is as before once the work is done.
        unsafe {
            asm!("stmxcsr [{}]", in(reg) &raw mut usual, options(nostack));
            let watch = usual & !(PASS | MET);
            asm!("ldmxcsr [{}]", in(reg) &raw const watch, options(nostack));
            work();
            asm!("ldmxcsr [{}]", in(reg) &raw const usual, options(nostack));
        }
        FOUND.get()
    }
    #[test]
    fn finds_numbers_below_the_normal_range() {
        use std::hint::black_box;
        let half = |x: f32| {
            move || {
                black_box(black_box(x) * black_box(0.5));
            }
        };
        assert!(meets(half(1e-40)) && meets(half(-1e-45)));
        assert!(!meets(half(1e-37)) && !meets(half(0.)));
        let long = |x: f64| {
            move || {
                black_box(black_box(x) * 0.5);
            }
        };
        assert!(meets(long(1e-310)) && !meets(long(1e-300)));
    }
    #[test]
    fn gets_over_what_was_there_from_the_start() {
        let square = |bits: u32| {
            move || {
                // SAFETY: a multiplication and nothing else.
                unsafe { asm!("mulss {0}, {0}", inout(xmm_reg) f32::from_bits(bits) => _) }
            }
        };
        learn(|| ());
        assert!(meets(square(6)) && meets(square(30)));
        learn(square(6));
        assert!(!meets(square(6)));
        // Not any other one, and nothing that is no small count.
        assert!(meets(square(30)) && meets(square(0x8000_0006)));
        learn_more(square(0x7f_0000));
        assert!(!meets(square(6)));
        // Unless it is half of an address in this run, see below.
        assert!(meets(square(0x7f_0000)) != half(0x7f_0000));
        learn(|| ());
        assert!(meets(square(6)));
    }
    /// Eight voices bring dozens of addresses along, and those of a device that
    /// is gone take no room.
    #[test]
    fn remembers_many_and_says_when_there_is_no_more_room() {
        let squares = |to: u32| {
            move || {
                for bits in 1..=to {
                    // SAFETY: a multiplication and nothing else.
                    unsafe { asm!("mulss {0}, {0}", inout(xmm_reg) f32::from_bits(bits) => _) }
                }
            }
        };
        for _ in 0..3 {
            learn(squares(200));
            assert!(!full() && !meets(squares(200)));
        }
        assert!(meets(squares(201)));
        assert_eq!(which(), 201);
        learn_more(squares(300));
        assert!(full());
        learn(|| ());
        assert!(!full());
    }
    /// The lower half of an address counts as one only if there is memory, and
    /// only the very one that was there from the start is passed over.
    #[test]
    fn gets_over_half_of_an_address_that_was_there_from_the_start() {
        extern "C" {
            fn mmap(at: *mut u8, len: usize, may: i32, how: i32, file: i32, from: i64)
                -> *mut u8;
            fn munmap(at: *mut u8, len: usize) -> i32;
        }
        let square = |bits: u32| {
            move || {
                // SAFETY: a multiplication and nothing else.
                unsafe { asm!("mulss {0}, {0}", inout(xmm_reg) f32::from_bits(bits) => _) }
            }
        };
        const LEN: usize = 1 << 16;
        // At a place that is free, or not at all.
        const NEW: i32 = 0x10_0022;
        // SAFETY: new memory where there is none, of which nothing is used.
        let room = |at| unsafe { mmap(at, LEN, 3, NEW, -1, 0) };
        // After hours of other work there is memory at many such places.
        let many = (0x5000..0x5080usize).map(|high| (high << 32 | 0x10_0000) as *mut u8);
        let many: Vec<_> = many.filter(|at| room(*at) == *at).collect();
        assert!(many.len() > 100);
        for low in [0x0036_0000u32, 0x8036_0000] {
            let (own, other) = (low + 0xcf30, low + 0xcf40);
            let at = (0x5100..0x5200usize).map(|high| (high << 32 | low as usize) as *mut u8);
            let got = at.map(|a| (a, room(a))).find(|(a, b)| a == b);
            let (at, _) = got.expect("no free place");
            learn(square(own));
            assert!(half(own) && !meets(square(own)));
            assert!(meets(square(other)), "only the one that was there");
            // SAFETY: the same memory, which nobody has used.
            assert_eq!(unsafe { munmap(at, LEN) }, 0);
            // Some other memory of this run may lie at such a place as well.
            learn(square(own));
            assert!(meets(square(own)) != half(own));
        }
        for at in many {
            // SAFETY: as above.
            assert_eq!(unsafe { munmap(at, LEN) }, 0);
        }
        learn(|| ());
    }
    #[test]
    fn gets_over_what_was_never_written() {
        use super::LITTER;
        let add = |bits: [u32; 4]| {
            move || {
                let x = bits.map(f32::from_bits);
                // SAFETY: loads these four, adds nothing to them and forgets
                // them again.
                unsafe {
                    asm!("movups {0}, [{1}]", "xorps {2}, {2}", "addps {0}, {2}",
                        out(xmm_reg) _, in(reg) &raw const x, out(xmm_reg) _);
                }
            }
        };
        learn(|| ());
        // Behind the two that are needed, with a choice in its first byte.
        assert!(!meets(add([0, 0, 0, LITTER])));
        assert!(!meets(add([0, 0, LITTER, LITTER & !0xff | 5])));
        // Not in place of a number that is needed, unless it was there from
        // the start, and nothing else of that size.
        assert!(meets(add([LITTER, 0, 0, 0])) && meets(add([0, LITTER, 0, 0])));
        assert!(meets(add([0, 0, 0, LITTER ^ 0x100])));
        assert!(meets(add([0, 0, 0, LITTER | 0x8000_0000])));
        learn(add([LITTER, 0, 0, 0]));
        assert!(!meets(add([LITTER, 0, 0, 0])));
        assert!(meets(add([LITTER ^ 0x100, 0, 0, 0])));
    }
}
/// Elsewhere only what comes out and how long it takes can be judged.
#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
mod below {
    pub fn learn(work: impl FnOnce()) {
        work();
    }
    pub fn learn_more(work: impl FnOnce()) {
        work();
    }
    pub fn full() -> bool {
        false
    }
    pub fn which() -> u32 {
        0
    }
    pub fn last() -> String {
        String::new()
    }
    pub fn meets(work: impl FnOnce()) -> bool {
        work();
        false
    }
}

/// Processor time of this thread.
fn busy_seconds() -> f64 {
    super::pace::worked().as_secs_f64()
}
fn noise(at: usize) -> f32 {
    random(9, at as u64) * 0.5
}
/// Stereo noise for one block out of many.
fn hiss(at: usize, y: &mut [f32]) {
    for (k, v) in y.iter_mut().enumerate() {
        *v = noise(at * BLOCK * 2 + k);
    }
}

/// Threads get the stacks of others that are gone, with all that these left
/// there, and so does the memory that a device takes hold what was there before.
/// An option without a value keeps what lies in its place, and so does the room
/// beside a choice. The compiler may load that, and even begin to work with it,
/// before it asks whether there is a value. So whether the processor stops there
/// would depend on the tests before. This empties the stack that comes next, and
/// fills memory off it with something that is known.
#[inline(never)]
fn clean_memory() {
    let mut below = [0u8; 1 << 20];
    std::hint::black_box(&mut below);
    let some: Vec<_> = (4..18).map(|n| vec![LITTER; 1 << n]).collect();
    std::hint::black_box(some);
}

/// What to do with a device: how many blocks there is something to hear, for
/// how many seconds it rings out, and whether the first tells how long the
/// second may take. Some settings may move shortly before the first is over.
struct Course {
    rate: Rate,
    loud: usize,
    tail: usize,
    timed: bool,
    moved: bool,
}
impl Course {
    /// What is wrong with the device that `make` gives, if anything.
    fn judge<P: FnMut(usize, &mut [f32])>(&self, make: impl Fn() -> P) -> Option<String> {
        let mut slow = f64::MAX;
        let second = second(self.rate);
        // What only this machine was slow with is not slow each time.
        for _ in 0..3 {
            clean_memory();
            let mut play = make();
            let mut y = [0f32; BLOCK * 2];
            // What is there from the start is remembered, and once more after
            // settings have moved. Addresses are its own, so what is known of
            // the one before is forgotten. The time that this takes says nothing
            // about the sound.
            let (mut loud, mut heard) = (0., 0);
            let peak = |y: &[f32]| y.iter().fold(0f32, |m, x| m.max(x.abs()));
            let mut top = 0f32;
            for i in 0..self.loud {
                y.fill(0.);
                if i == 0 {
                    below::learn(|| play(i, &mut y));
                } else if i < FIRST || self.moved && i >= self.loud - FIRST {
                    below::learn_more(|| play(i, &mut y));
                } else {
                    let begun = busy_seconds();
                    play(i, &mut y);
                    loud += busy_seconds() - begun;
                    heard += 1;
                }
                top = top.max(peak(&y));
            }
            let mut at = self.loud;
            let mut run = |blocks: usize| {
                let (mut took, mut loudest) = (0., 0f32);
                for _ in 0..blocks {
                    y.fill(0.);
                    let begun = busy_seconds();
                    play(at, &mut y);
                    took += busy_seconds() - begun;
                    loudest = loudest.max(peak(&y));
                    at += 1;
                }
                top = top.max(loudest);
                // A held key can sound on as loud as ever, and take more work as
                // its pitch rises. That is no silence, and where nothing was ever
                // heard there is no sound to hold it against.
                match loudest >= top * 0.01 {
                    true => 0.,
                    false => took / blocks as f64,
                }
            };
            let loud = loud / heard as f64;
            let worst = (1..self.tail).map(|_| run(second)).fold(0., f64::max);
            let (mut met, mut given) = (0, 0);
            let mut which = 0;
            // What does not rest is there in every block, and what still fades
            // after so many seconds does not pass the whole range below the
            // normal one within a tenth of another. To stop the processor at what
            // is allowed takes most of the time, so at the other rates only some
            // blocks are looked at, all over the same second.
            let apart = if self.rate == Rate::FILE { 1 } else { 16 };
            for i in at..at + second {
                y.fill(0.);
                match (i - at) % apart {
                    0 => met += usize::from(below::meets(|| play(i, &mut y))),
                    _ => play(i, &mut y),
                }
                if which == 0 {
                    which = below::which();
                }
                given += y.iter().filter(|x| x.is_subnormal()).count();
            }
            if met + given > 0 {
                let more = match below::full() {
                    true => ", but there was more from the start than can be remembered",
                    false => "",
                };
                return Some(format!(
                    "works with numbers below the normal range in {met} of {second} blocks, \
                     and gives {given}, for instance {which:#010x}{more}. The last: {}",
                    below::last()
                ));
            }
            slow = slow.min(worst / loud);
            if !self.timed || slow < SLOWER {
                return None;
            }
        }
        Some(format!("takes {slow:.1} times as long as when it sounds"))
    }
}
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn a_level_that_never_rests_is_found() {
    let rate = Rate::FILE;
    let course = Course {
        rate,
        loud: 20,
        tail: 12,
        timed: false,
        moved: false,
    };
    let fades = |rests: bool| {
        course.judge(|| {
            // On the heap, as the state of a device is.
            let mut level = Box::new(1f32);
            move |_, y: &mut [f32]| {
                for y in y {
                    *level *= std::hint::black_box(0.9998);
                    if rests && *level < 1e-15 {
                        *level = 0.;
                    }
                    *y = *level * 1e-3;
                }
            }
        })
    };
    let found = fades(false).expect("it works with such numbers");
    assert!(found.contains("below the normal range"), "{found}");
    assert_eq!(fades(true), None);
}
/// All that is wrong, by the name of the device.
#[derive(Default)]
struct Report {
    seen: usize,
    wrong: Vec<String>,
}
impl Report {
    fn add(&mut self, name: String, wrong: Option<String>) {
        self.seen += 1;
        self.wrong.extend(wrong.map(|w| format!("{name} {w}")));
    }
    fn close(self, least: usize) {
        println!("{} ways to ring out", self.seen);
        assert!(self.seen >= least, "only {} were heard", self.seen);
        assert!(self.wrong.is_empty(), "{:#?}", self.wrong);
    }
}
/// The settings of a round: as they come, all of them high or low, or any.
fn place(round: u64, seed: u64, i: usize) -> f32 {
    match round {
        1 => 1.,
        2 => 0.,
        _ => (random(round, seed * 300 + i as u64) * 0.7 + 0.5).clamp(0., 1.),
    }
}

/// Eight keys, for a moment or for as long as anybody listens.
fn keys(name: &str, p: &instruments::Patch, rate: Rate, all: &mut Report) {
    let base = match p.kind {
        instruments::Kind::Drums => p.base(),
        _ => 48,
    };
    let wave = || Wave::Memory((0..96_000).map(noise).collect());
    for held in [false, true] {
        let course = Course {
            rate,
            loud: 20,
            tail: 12,
            timed: true,
            moved: false,
        };
        let wrong = course.judge(|| {
            let mut host = Host::new(Program::at_rate(p, vec![wave()], 7, 120, rate).unwrap());
            move |i, y: &mut [f32]| {
                for k in 0..8 {
                    let act = match i {
                        0 => Act::On {
                            key: base + k as u8,
                            velocity: 100,
                            time: 0,
                            curves: still(),
                            carry: Default::default(),
                        },
                        24 if !held => Act::Off,
                        _ => break,
                    };
                    host.event(&Event {
                        at: 0,
                        act,
                        channel: 0,
                        tag: 0,
                        id: k,
                    });
                }
                let out = y.as_chunks_mut::<2>().0;
                host.render(out, None);
                host.program.finish(out);
            }
        });
        all.add(format!("{name}, held: {held},"), wrong);
    }
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_instrument_comes_to_rest() {
    let mut all = Report::default();
    instruments_ring_out(Rate::FILE, &mut all);
    all.close(instruments::Kind::ALL.len() * 8);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_instrument_comes_to_rest_at_the_lowest_rate() {
    let mut all = Report::default();
    instruments_ring_out(OTHERS[0], &mut all);
    all.close(instruments::Kind::ALL.len() * 4);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_instrument_comes_to_rest_at_twice_the_rate() {
    let mut all = Report::default();
    instruments_ring_out(OTHERS[1], &mut all);
    all.close(instruments::Kind::ALL.len() * 4);
}
fn instruments_ring_out(rate: Rate, all: &mut Report) {
    for kind in instruments::Kind::ALL {
        let mut one = |name: String, mut p: instruments::Patch| {
            if kind == instruments::Kind::Sampler {
                // Short enough for its length to be a count of frames that
                // `small` knows at twice the rate as well: it lies beside numbers
                // of the voice and gets into a register along with them.
                p.zones = vec![instruments::Zone::new("A".into(), 0, 24_000, 60)];
                p.zones[0].repeat = Some((5_000, 20_000));
            }
            keys(&format!("{kind:?} {name} at {}", rate.name()), &p, rate, all);
        };
        one("as it comes".into(), instruments::Patch::new(kind));
        // At the other rates one sound of each is enough.
        let fewer = if rate == Rate::FILE { usize::MAX } else { 1 };
        for p in instruments::factory(kind).into_iter().take(fewer) {
            one(p.name.clone(), p);
        }
        if kind == instruments::Kind::Parts {
            for more in 1..=3u8 {
                let mut p = instruments::Patch::new(kind);
                p.set("more.type", f32::from(more));
                one(format!("with further oscillator {more}"), p);
            }
        }
        let layout = kind.layout();
        for round in 3..5 {
            let mut p = instruments::Patch::new(kind);
            for i in 0..layout.len() {
                let s = layout.param(i);
                let part = place(round, kind as u64, i);
                p.set(&layout.id(i), s.min + (s.max - s.min) * part);
            }
            one(format!("at random {round}"), p);
        }
    }
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_drum_comes_to_rest() {
    let mut all = Report::default();
    for m in 1..instruments::percussion::MODELS.len() {
        let mut p = instruments::Patch::new(instruments::Kind::Drum);
        p.dress_alone(m);
        for rate in [Rate::FILE, OTHERS[m % 2]] {
            keys(&format!("drum {m} at {}", rate.name()), &p, rate, &mut all);
        }
    }
    all.close(instruments::percussion::MODELS.len() * 4 - 4);
}

/// Settings that move to other places while there is something to hear.
fn moves(round: u64) -> Option<u64> {
    match round {
        5 => Some(2),
        6 => Some(4),
        _ => None,
    }
}
fn effect(kind: sound::Kind, rate: Rate, all: &mut Report) {
    let seed = kind as u64;
    let fewer = |round: &u64| rate == Rate::FILE || FEWER.contains(round);
    for round in (0..8).filter(fewer) {
        let mut m = Module::new(kind);
        let specs = kind.specs();
        if round > 0 {
            for (i, s) in specs.iter().enumerate() {
                m.params[i] = s.land(place(if round == 5 { 1 } else { round }, seed, i));
            }
        }
        let mut p = sound::Patch {
            enabled: true,
            modules: vec![m],
            ..Default::default()
        };
        if round == 7 {
            // The envelope of the sound holds the settings and lets them go.
            p.routes = (0..specs.len().min(8))
                .map(|i| Route {
                    source: Source::Follower,
                    module: 0,
                    param: i as u8,
                    depth: 0.5,
                })
                .collect();
        }
        assert!(p.valid(), "{kind:?} {round}");
        let course = Course {
            rate,
            loud: 50,
            tail: 20,
            timed: moves(round).is_none(),
            moved: moves(round).is_some(),
        };
        let wrong = course.judge(|| {
            let mut rack = Rack::at(&p, 120, rate).unwrap();
            move |i, y: &mut [f32]| {
                if i < 50 {
                    hiss(i, y);
                }
                if let Some(to) = moves(round).filter(|_| i == 45) {
                    for (k, s) in specs.iter().enumerate() {
                        rack.set(0, k, s.land(place(to, seed, k)));
                    }
                }
                if rack.listens() {
                    rack.hear(y);
                }
                match i {
                    0 => rack.play(&[(3, 50, 100)]),
                    40 => rack.play(&[(3, 50, 0)]),
                    _ => {}
                }
                rack.process(y, (i * BLOCK) as u64);
            }
        });
        all.add(format!("{kind:?} {round} at {}", rate.name()), wrong);
    }
}
/// A third of the effects, so that a machine can do several at a time.
fn effects(third: usize) {
    let mut all = Report::default();
    for kind in sound::Kind::ALL.into_iter().skip(third).step_by(3) {
        effect(kind, Rate::FILE, &mut all);
    }
    all.close(8 * (sound::Kind::ALL.len() / 3));
}
/// Every effect at another rate.
fn effects_at(rate: Rate) {
    let mut all = Report::default();
    for kind in sound::Kind::ALL {
        effect(kind, rate, &mut all);
    }
    all.close(FEWER.len() * sound::Kind::ALL.len());
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_effect_comes_to_rest_at_the_lowest_rate() {
    effects_at(OTHERS[0]);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_effect_comes_to_rest_at_twice_the_rate() {
    effects_at(OTHERS[1]);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_first_effect_of_three_comes_to_rest() {
    effects(0);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_second_effect_of_three_comes_to_rest() {
    effects(1);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_third_effect_of_three_comes_to_rest() {
    effects(2);
}
/// The effects of the mixer, the meter behind it and the factory racks.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn the_mixer_comes_to_rest() {
    for rate in [Rate::FILE, OTHERS[0], OTHERS[1]] {
        mixer(rate);
    }
}
fn mixer(rate: Rate) {
    let mut all = Report::default();
    let course = Course {
        rate,
        loud: 50,
        tail: 30,
        timed: true,
        moved: false,
    };
    for (kind, set) in [
        ("filter", &[][..]),
        ("filter", &[("cutoff", 30.), ("resonance", 16.)]),
        ("filter", &[("cutoff", 20_000.), ("resonance", -6.)]),
        ("drive", &[]),
        ("delay", &[]),
        ("delay", &[("time", 0.0625), ("feedback", 85.)]),
        ("delay", &[("time", 2.), ("feedback", 85.)]),
    ] {
        let device = Device {
            kind: kind.into(),
            enabled: true,
            params: set
                .iter()
                .map(|(k, v)| (k.to_string(), (*v).into()))
                .collect(),
        };
        let wrong = course.judge(|| {
            let mut effect = Effect::new(&device, rate.hz(), 120., 2);
            move |i, y: &mut [f32]| {
                if i < 50 {
                    hiss(i, y);
                }
                effect.process(y, 2);
            }
        });
        all.add(format!("{kind} {set:?}"), wrong);
    }
    let wrong = course.judge(|| {
        let mut meter = Meter::new(rate.hz(), 2, false);
        move |i, y: &mut [f32]| {
            if i < 50 {
                hiss(i, y);
            }
            meter.push(y);
        }
    });
    all.add("the meter".into(), wrong);
    for n in 0..=sound::PRESETS.len() {
        let wrong = course.judge(|| {
            let mut rack = Rack::at(&sound::Patch::preset(n), 120, rate).unwrap();
            move |i, y: &mut [f32]| {
                if i < 50 {
                    hiss(i, y);
                }
                rack.process(y, (i * BLOCK) as u64);
            }
        });
        all.add(format!("rack {n}"), wrong);
    }
    all.close(12);
}

/// One module of a patch with something at each input, and all it gives.
pub(super) fn around(n: Node) -> Option<(modular::Patch, u16)> {
    let info = n.kind.info();
    let mut p = modular::Patch {
        enabled: true,
        voices: 2,
        ..Default::default()
    };
    let ends = [modular::Kind::Input, modular::Kind::Output].map(Node::new);
    let mut ids = [0; 3];
    for (id, n) in ids.iter_mut().zip(ends.into_iter().chain([n])) {
        *id = p.add(n).ok().map(|i| p.nodes[i].id)?;
    }
    let [enter, leave, own] = ids;
    // Not every kind of cable fits everywhere. Enough of them do.
    for i in 0..info.ins.len() {
        let _ = p.connect(Cable {
            from: enter,
            output: 0,
            to: own,
            input: i as u8,
            amount: [1., 0.5, 0.2][i % 3],
        });
    }
    for o in 0..info.outs.len() {
        let _ = p.connect(Cable {
            from: own,
            output: o as u8,
            to: leave,
            input: 0,
            amount: 1. / (o + 1) as f32,
        });
    }
    Some((p, own))
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_patch_module_comes_to_rest() {
    patches(Rate::FILE);
}
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_patch_module_comes_to_rest_at_other_rates() {
    for rate in OTHERS {
        patches(rate);
    }
}
fn patches(rate: Rate) {
    let fewer = |round: &u64| rate == Rate::FILE || FEWER.contains(round);
    let mut all = Report::default();
    let mut one = |name: String, p: &modular::Patch, turn: Option<(u16, modular::Kind)>| {
        if Engine::wide(p, 120, rate, false).is_err() {
            return;
        }
        let course = Course {
            rate,
            loud: 50,
            tail: 15,
            timed: turn.is_none(),
            moved: turn.is_some(),
        };
        let wrong = course.judge(|| {
            let mut engine = Engine::wide(p, 120, rate, false).unwrap();
            move |i, y: &mut [f32]| {
                if i < 50 {
                    hiss(i, y);
                }
                let notes: &[_] = match i {
                    0 => &[(0, 57, 100)],
                    40 => &[(0, 57, 0)],
                    _ => &[],
                };
                if let Some((id, kind)) = turn.filter(|_| i == 38) {
                    for (k, s) in kind.info().params.iter().enumerate() {
                        engine.tweak(id, k, s.min);
                    }
                }
                engine.process(y, notes, (i * BLOCK) as u64);
            }
        });
        all.add(name, wrong);
    };
    for i in 0..=modular::PRESETS.len() {
        one(format!("patch {i}"), &modular::Patch::preset(i), None);
    }
    for &kind in modular::Kind::ALL {
        for round in (0..6).filter(fewer) {
            let mut n = Node::new(kind);
            if round > 0 {
                for (i, s) in kind.info().params.iter().enumerate() {
                    let round = if round == 5 { 1 } else { round };
                    n.params[i] = s.value(place(round, kind as u64, i));
                }
            }
            if let Some((p, id)) = around(n) {
                let turn = (round == 5).then_some((id, kind));
                one(format!("{kind:?} {round}"), &p, turn);
            }
        }
    }
    let rounds = if rate == Rate::FILE { 5 } else { 2 };
    all.close(modular::Kind::ALL.len() * rounds);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn every_modulator_comes_to_rest() {
    for rate in [Rate::FILE, OTHERS[0], OTHERS[1]] {
        modulators(rate);
    }
}
fn modulators(rate: Rate) {
    /// Looks at the clock in a block, and frames between them.
    const LOOKS: usize = 16;
    let mut all = Report::default();
    for kind in modulation::Kind::ALL {
        for round in 0..5 {
            let mut m = Modulator::new(kind, Home::Track);
            if round > 0 {
                for (i, s) in kind.specs().iter().enumerate() {
                    m.params[i] = s.land(place(round, kind as u64, i));
                }
            }
            let course = Course {
                rate,
                loud: 100,
                tail: 30,
                // Some have next to nothing to do until something happens.
                timed: false,
                moved: false,
            };
            let p = &m.params;
            let wrong = course.judge(|| {
                let mut s = State::at(rate);
                move |i, y: &mut [f32]| {
                    let tempo = 2. / rate.f64();
                    for (t, y) in y.as_chunks_mut::<2>().0.iter_mut().enumerate().take(LOOKS) {
                        let frame = ((i * LOOKS + t) * LOOKS) as f64;
                        let now = Moment {
                            frame,
                            beat: frame * tempo,
                            tempo,
                            bend: 0.,
                        };
                        let heard = [if i < 100 { noise(i).abs() } else { 0. }; LOOKS];
                        s.advance(kind, p, &now, LOOKS as f32, &heard);
                        match (i, t) {
                            (0, 0) => {
                                let struck = Struck {
                                    key: 64.,
                                    velocity: 0.7,
                                    seed: 99,
                                    touch: [0.3, -0.2],
                                    lift: None,
                                    stack: [0, 1],
                                    carry: Default::default(),
                                    slice: [0.3, 0.6, 0.9],
                                };
                                s.strike(kind, p, &struck, 5);
                            }
                            (80, 0) => s.lift(kind, p, None),
                            _ => {}
                        }
                        let given = s.read(kind, p, &now, 5);
                        *y = [given[0], given[1]];
                    }
                }
            });
            all.add(format!("{kind:?} {round}"), wrong);
        }
    }
    all.close(modulation::Kind::ALL.len() * 5);
}
