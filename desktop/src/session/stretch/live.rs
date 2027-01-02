// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretched sound that is played before it is written.
//!
//! An edit that somebody waits for writes all sound that it changes and is done
//! then. While the song plays nobody wants to wait, so an edit can also leave
//! the sound `Fresh`: everything that decides it is known, its place behind the
//! audio of the track is taken, and a few threads beside the program write it
//! there, what is heard next before all else. Whoever reads such a place either
//! has the part that it lies in written first, or, as the engine does, makes
//! the frames as it goes (`play.rs`). The same machines do both, so nobody can
//! tell from the samples which way they came.
use super::{super::media::Slot, voice::Kit, *};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak,
    },
    time::Duration,
};

mod play;
mod rough;
#[cfg(test)]
pub(super) mod tests;
pub use play::{strained, Haste};
pub(in crate::session) use play::{Live, Sort};

/// The sound of one clip that is being written, part behind part in one place.
pub(in crate::session) struct Fresh {
    score: Score,
    /// For a mode that cannot be made as it plays: what is heard until then.
    stand: Option<Score>,
    source: Arc<Media>,
    /// Peaks of the source, from the window that holds the region's start on.
    level: (u64, Vec<f32>),
    slot: Slot,
    /// Where each part begins in there, and the end of the last one.
    at: Vec<u64>,
    /// Frames of each part that are written.
    made: Box<[AtomicU64]>,
    taken: Box<[AtomicU8]>,
    left: AtomicU64,
    /// A frame that is heard, and when that was said.
    wish: AtomicU64,
    heard: AtomicU64,
    /// What keeps it from being written.
    broken: Mutex<Option<String>>,
    /// Who wants to know when all is written.
    after: Mutex<Vec<Weak<Media>>>,
}
fn lock<T>(x: &Mutex<T>) -> MutexGuard<'_, T> {
    x.lock().unwrap_or_else(|e| e.into_inner())
}
impl Fresh {
    /// For parts of `source` that go into `slot` one behind the other.
    pub fn new(score: Score, source: &Media, slot: Slot) -> Result<Arc<Self>> {
        let (from, to) = score.recipe.region;
        // What it reads has to be there.
        source.settle_range(from, to)?;
        let first = from / PEAK as u64;
        let last = to.div_ceil(PEAK as u64).min(source.peaks.len() as u64);
        let level = source.peaks[first as usize..(last.max(first)) as usize].to_vec();
        let mut at = vec![0];
        for p in &score.parts {
            at.push(at[at.len() - 1] + p.len());
        }
        let n = score.parts.len();
        Ok(Arc::new(Self {
            stand: score.stand(),
            score,
            source: source.view(to)?,
            level: (first, level),
            slot,
            at,
            made: (0..n).map(|_| AtomicU64::new(0)).collect(),
            taken: (0..n).map(|_| AtomicU8::new(0)).collect(),
            left: AtomicU64::new(n as u64),
            wish: AtomicU64::new(0),
            heard: AtomicU64::new(0),
            broken: Mutex::new(None),
            after: Mutex::new(vec![]),
        }))
    }
    pub fn done(&self) -> bool {
        self.left.load(Ordering::Acquire) == 0
    }
    /// Whether all frames between two are written.
    pub fn written(&self, from: u64, to: u64) -> bool {
        let whole = |i: usize| self.made[i].load(Ordering::Acquire) == self.score.parts[i].len();
        self.done() || (self.part(from)..=self.part(to.max(from + 1) - 1)).all(whole)
    }
    /// The first frame of its place in the file.
    pub fn first(&self) -> u64 {
        self.slot.first()
    }
    fn part(&self, at: u64) -> usize {
        self.at
            .partition_point(|a| *a <= at)
            .clamp(1, self.score.parts.len())
            - 1
    }
    /// Frames from `at` on that are written, up to the end of its part.
    fn ready(&self, at: u64) -> u64 {
        let i = self.part(at);
        (self.at[i] + self.made[i].load(Ordering::Acquire)).saturating_sub(at)
    }
    fn feed(&self) -> Result<Feed<'static>> {
        Feed::new(
            &self.source,
            self.score.recipe.region,
            self.score.recipe.mirror,
        )
    }
    /// Somebody hears frame `at`, or will soon.
    fn hear(&self, at: u64) {
        static CLOCK: AtomicU64 = AtomicU64::new(1);
        self.wish.store(at, Relaxed);
        self.heard.store(CLOCK.fetch_add(1, Relaxed), Relaxed);
    }
    /// How far ahead of what is heard the next part is that nobody writes yet.
    fn next(&self) -> Option<(u64, usize)> {
        if self.done() || lock(&self.broken).is_some() {
            return None;
        }
        let wish = self.wish.load(Relaxed);
        let n = self.score.parts.len();
        let now = self.part(wish);
        let open = |i: &usize| self.taken[*i].load(Relaxed) == 0;
        let i = (now..n).chain(0..now).find(open)?;
        let far = match i >= now {
            true => self.at[i].saturating_sub(wish),
            false => self.at[n] - wish + self.at[i],
        };
        let never = self.heard.load(Relaxed) == 0;
        Some((far + if never { 1 << 40 } else { 0 }, i))
    }
    fn take(&self, i: usize) -> bool {
        let took = self.taken[i].compare_exchange(0, 1, Ordering::AcqRel, Relaxed);
        took.is_ok()
    }
    /// Write part `i`, which has been taken.
    fn write(&self, i: usize, renderer: &mut Renderer) -> Result<()> {
        let mut at = 0;
        let done = renderer.render(&self.score, i, &Progress::default(), |x| {
            self.slot.write(self.at[i] + at, x)?;
            at += x.len() as u64 / 2;
            self.made[i].store(at, Ordering::Release);
            Ok(())
        });
        let done = done.and_then(|()| {
            ensure!(at == self.score.parts[i].len(), "A part came out too short");
            Ok(())
        });
        if let Err(e) = &done {
            lock(&self.broken).get_or_insert_with(|| format!("{e:#}"));
        } else if self.left.fetch_sub(1, Ordering::AcqRel) == 1 {
            for media in std::mem::take(&mut *lock(&self.after)) {
                if let Some(media) = media.upgrade() {
                    media.look_again();
                }
            }
        }
        pool().told.notify_all();
        done
    }
    /// Tell the media when all is written.
    pub fn tell(&self, media: &Arc<Media>) {
        lock(&self.after).push(Arc::downgrade(media));
        if self.done() {
            media.look_again();
        }
    }
    /// Have everything between two frames written, and wait for that.
    pub fn settle(&self, from: u64, to: u64) -> Result<()> {
        if self.done() || from >= to {
            return Ok(());
        }
        let parts = self.part(from)..self.part(to - 1) + 1;
        let whole = |i: usize| self.made[i].load(Ordering::Acquire) == self.score.parts[i].len();
        // Whoever waits for all of it finds it done afterwards.
        let all = parts.len() == self.score.parts.len();
        let over = || {
            if all {
                self.done()
            } else {
                parts.clone().all(whole)
            }
        };
        if over() {
            return Ok(());
        }
        let work = || -> Result<()> {
            let mut renderer = None;
            for i in parts.clone() {
                if self.take(i) {
                    let renderer = match &mut renderer {
                        Some(r) => r,
                        None => renderer.insert(Renderer::new(self.feed()?, &self.score)),
                    };
                    self.write(i, renderer)?;
                }
            }
            Ok(())
        };
        let hands = hands().min(parts.len());
        std::thread::scope(|s| {
            let all: Vec<_> = (1..hands).map(|_| s.spawn(work)).collect();
            let own = work();
            let rest = all.into_iter().map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Stretch worker stopped")))
            });
            rest.fold(own, |done, r| done.and(r))
        })?;
        // Another thread may still be at one of them.
        while !over() {
            if let Some(e) = lock(&self.broken).clone() {
                bail!("{e}", e);
            }
            let list = lock(&pool().list);
            let wait = pool().told.wait_timeout(list, Duration::from_millis(20));
            drop(wait);
        }
        Ok(())
    }
    /// Read frames that are written.
    pub fn read(&self, at: u64, out: &mut [f32]) -> Result<()> {
        self.slot.read(at, out)
    }
    /// About the highest sample between two frames that are not written yet.
    pub fn guess(&self, from: u64, to: u64) -> f32 {
        let (a, b) = (self.part(from), self.part(to.max(from + 1) - 1));
        let mut most = 0f32;
        for i in a..=b {
            let p = &self.score.parts[i];
            let share = |x: u64| {
                let t = x.clamp(self.at[i], self.at[i + 1]) - self.at[i];
                p.s.0 as f64 + p.span() as f64 * t as f64 / p.len().max(1) as f64
            };
            let (mut a, mut b) = (share(from), share(to));
            if let Some(m) = self.score.recipe.mirror {
                (a, b) = (m as f64 - b, m as f64 - a);
            }
            let bin = |x: f64| (x.max(0.) as u64 / PEAK as u64).saturating_sub(self.level.0);
            let all = self.level.1.iter();
            let all = all.skip(bin(a) as usize);
            most = all
                .take((bin(b) + 1).saturating_sub(bin(a)) as usize)
                .fold(most, |m, x| m.max(*x));
        }
        most
    }
}

/// Threads that write, beside whatever else there is to do.
struct Pool {
    list: Mutex<List>,
    /// There is more to write.
    bell: Condvar,
    /// A part is done.
    told: Condvar,
}
#[derive(Default)]
struct List {
    all: Vec<Weak<Fresh>>,
    /// Recordings of instruments whose notes get their beginnings, which waits
    /// for everything else.
    kits: VecDeque<Weak<Kit>>,
    threads: usize,
    /// Nobody takes anything while this is above zero.
    held: usize,
}
fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool {
        list: Default::default(),
        bell: Condvar::new(),
        told: Condvar::new(),
    })
}
/// Threads for work beside the program.
pub(super) fn hands() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get() / 2)
        .clamp(1, 8)
}
/// Have it written by and by.
pub(in crate::session) fn write_later(new: &Arc<Fresh>) {
    let mut list = lock(&pool().list);
    list.all.push(Arc::downgrade(new));
    hire(&mut list);
}
fn hire(list: &mut List) {
    while list.threads < hands() {
        let made = std::thread::Builder::new()
            .name(told!("stretch {threads}", threads = list.threads))
            .spawn(write);
        if made.is_err() {
            break;
        }
        list.threads += 1;
    }
    pool().bell.notify_all();
}
/// How long a song waits for the notes of its instruments before it starts.
const PATIENCE: Duration = Duration::from_millis(300);
/// Make ready what notes begin with in every stretched instrument that plays
/// now. That is most often done before this returns, and else goes on behind it.
pub(crate) fn warm() {
    wait_for_notes(PATIENCE);
}
pub(crate) fn wait_for_notes(most: Duration) {
    let new = voice::cold();
    if new.is_empty() {
        return;
    }
    let mut list = lock(&pool().list);
    list.kits.extend(new.iter().map(Arc::downgrade));
    hire(&mut list);
    if list.held > 0 {
        return;
    }
    let busy = |_: &mut List| !new.iter().all(|k| k.has_heads());
    let done = pool().told.wait_timeout_while(list, most, busy);
    drop(done);
}
impl List {
    /// The next notes to be made ready, a few for each recording in turn.
    fn notes(&mut self) -> Option<(Arc<Kit>, std::ops::Range<usize>)> {
        if self.held > 0 {
            return None;
        }
        loop {
            let Some(kit) = self.kits.pop_front()?.upgrade() else {
                continue;
            };
            if let Some((which, more)) = kit.claim() {
                if more {
                    self.kits.push_back(Arc::downgrade(&kit));
                }
                return Some((kit, which));
            }
            pool().told.notify_all();
        }
    }
    /// What is heard soonest and not written yet.
    fn next(&mut self) -> Option<(Arc<Fresh>, usize)> {
        if self.held > 0 {
            return None;
        }
        loop {
            let mut best: Option<(u64, Arc<Fresh>, usize)> = None;
            self.all.retain(|w| {
                let Some(f) = w.upgrade() else {
                    return false;
                };
                let Some((far, i)) = f.next() else {
                    return false;
                };
                if best.as_ref().is_none_or(|b| far < b.0) {
                    best = Some((far, f, i));
                }
                true
            });
            let (_, f, i) = best?;
            if f.take(i) {
                return Some((f, i));
            }
        }
    }
}
fn write() {
    yield_to_others();
    let pool = pool();
    let mut own: Option<(Arc<Fresh>, Renderer)> = None;
    let mut list = lock(&pool.list);
    loop {
        if let Some((f, i)) = list.next() {
            drop(list);
            if own.as_ref().is_none_or(|o| !Arc::ptr_eq(&o.0, &f)) {
                own = match f.feed() {
                    Ok(feed) => Some((f.clone(), Renderer::new(feed, &f.score))),
                    Err(e) => {
                        lock(&f.broken).get_or_insert_with(|| format!("{e:#}"));
                        pool.told.notify_all();
                        None
                    }
                };
            }
            if let Some((f, renderer)) = &mut own {
                // What went wrong is told to whoever needs the sound.
                let _ = f.write(i, renderer);
            }
            list = lock(&pool.list);
            continue;
        }
        drop(own.take());
        if let Some((kit, which)) = list.notes() {
            drop(list);
            kit.make_heads(which);
            drop(kit);
            list = lock(&pool.list);
            pool.told.notify_all();
            continue;
        }
        let (again, late) = pool
            .bell
            .wait_timeout(list, Duration::from_secs(5))
            .unwrap_or_else(|e| e.into_inner());
        list = again;
        if late.timed_out() && list.all.is_empty() && list.kits.is_empty() {
            list.threads -= 1;
            return;
        }
    }
}
/// The thread that calls this, and every one that it starts from now on, gets
/// what the others leave.
pub fn yield_to_others() {
    unsafe extern "C" {
        fn setpriority(which: i32, who: u32, priority: i32) -> i32;
    }
    // SAFETY: a plain call. Zero stands for this thread alone.
    unsafe {
        setpriority(0, 0, 10);
    }
}

/// While this lives, nothing is written unless somebody waits for it.
#[cfg(test)]
pub(crate) struct Hold;
#[cfg(test)]
impl Hold {
    pub fn new() -> Self {
        lock(&pool().list).held += 1;
        Self
    }
    /// Somebody holds the writers.
    pub fn on() -> bool {
        lock(&pool().list).held > 0
    }
}
#[cfg(test)]
impl Drop for Hold {
    fn drop(&mut self) {
        lock(&pool().list).held -= 1;
        pool().bell.notify_all();
    }
}
