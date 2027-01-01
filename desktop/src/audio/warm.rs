// SPDX-License-Identifier: GPL-3.0-or-later
//! Converts the audio of a project that works at another rate than that of
//! files, before the song comes to it.
//!
//! Whoever reads audio converts what is missing, so nothing depends on this. It
//! only takes the work away from the threads that read ahead of the player,
//! which would fall behind where many tracks begin at once.
use super::*;
use session::{Media, Rate};
use std::sync::atomic::AtomicUsize;

/// Goes on until everything is converted or this is dropped.
pub struct Warm(Arc<AtomicBool>);
impl Drop for Warm {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}
impl Warm {
    /// What lies behind `from` first. None where nothing is converted.
    pub fn new(s: &Session, from: u64) -> Option<Self> {
        let own = s.chosen;
        let all = parts(s, from);
        if own == Rate::FILE || all.is_empty() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let work = Arc::new((all, AtomicUsize::new(0)));
        // The mix and the picture need the others.
        let threads = thread::available_parallelism().map_or(1, |n| n.get() / 2);
        for _ in 0..threads.clamp(1, 4) {
            let (stop, work) = (stop.clone(), work.clone());
            let run = move || {
                let done = || stop.load(Relaxed);
                while let Some((m, range)) = work.0.get(work.1.fetch_add(1, Relaxed)) {
                    // Whoever reads it says what is wrong with it.
                    if done() || m.warm(own, *range, &done).is_err() {
                        break;
                    }
                }
            };
            let _ = thread::Builder::new().name("convert".into()).spawn(run);
        }
        Some(Self(stop))
    }
}
/// Every stretch of audio that is heard, in the order in which it comes.
fn parts(s: &Session, from: u64) -> Vec<(Arc<Media>, (u64, u64))> {
    let mut all = vec![];
    for t in &s.tracks {
        for c in t.lane.clips.iter().filter(|c| !t.keys(c) && !c.silent) {
            // Something that is over comes at last, with what is launched.
            let wait = match c.end() > from {
                true => c.start.saturating_sub(from),
                false => u64::MAX,
            };
            all.push((wait, t.media_of(c), (c.offset, c.offset + c.len)));
        }
        for c in t.lane.slots.iter().flatten().flatten().filter(|c| !t.keys(c)) {
            all.push((u64::MAX, t.media_of(c), (c.offset, c.offset + c.len)));
        }
    }
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|(_, m, range)| (m.clone(), range)).collect()
}
