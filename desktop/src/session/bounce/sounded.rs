// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes for edits that work on sound: a split into stems, and one
//! clip of both kinds. They are printed beside the project, and the edit goes
//! on with that, so that both are one step for whoever takes it back.
use super::*;
use crate::session::{stretch, takes::Place};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The project with the sound of some clips in their place.
pub struct Sounded {
    pub session: Session,
    /// The clips of audio in it that are what was asked for.
    pub clips: Vec<(usize, usize)>,
}

impl Session {
    /// The notes among these clips.
    pub fn notes_among(&self, clips: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let notes = |&&(i, j): &&(usize, usize)| {
            let t = self.tracks.get(i);
            t.is_some_and(|t| t.lane.clips.get(j).is_some_and(|c| t.keys(c)))
        };
        clips.iter().filter(notes).copied().collect()
    }
    /// Whether hardware plays notes of these tracks, so that there is nothing to
    /// take ahead of it.
    pub fn gear_among(&self, clips: &[(usize, usize)]) -> bool {
        let mut all = clips.iter().filter_map(|c| self.tracks.get(c.0));
        all.any(|t| t.gear_plays(self.rate))
    }
    /// How to print the notes among these clips, taking as little as possible
    /// away from them, and up to where they have rung out. All of the clips go
    /// the same way through their channel then, so that they can become one. If
    /// that is behind the devices, the audio among them is printed as well.
    pub fn sound_order(&self, clips: &[(usize, usize)]) -> Result<Order> {
        let notes = self.notes_among(clips);
        let audio = clips.iter().filter(|c| !notes.contains(c));
        let past = |c: &&(usize, usize)| self.tracks[c.0].lane.clips.get(c.1).is_some_and(|c| c.past);
        let (past, early): (Vec<_>, Vec<_>) = audio.partition(past);
        let gear = self.gear_among(clips);
        let mut why = None;
        for point in [Point::Raw, Point::Devices] {
            let mut all = notes.clone();
            match point {
                Point::Raw if !past.is_empty() || gear => continue,
                Point::Raw => {}
                _ => all.extend(&early),
            }
            let order = Order {
                what: What::Clips(all),
                point,
                tail: Tail::Silent,
                returns: false,
            };
            match self.bounce_length(&order, true) {
                Ok(_) => return Ok(order),
                Err(e) => why = why.or(Some(e)),
            }
        }
        Err(why.unwrap_or_else(|| anyhow::anyhow!("Select a clip")))
    }
    /// Print such an order and put it in the place of its clips, in a copy. What
    /// of `clips` was not printed is found there as it was.
    pub fn sounded(
        &self,
        order: &Order,
        clips: &[(usize, usize)],
        dir: &Path,
        progress: &stretch::Progress,
    ) -> Result<Sounded> {
        let What::Clips(printed) = &order.what else {
            bail!("Select a clip");
        };
        let takes = self.print_until(order, dir, progress)?;
        let mut session = self.clone();
        let made = session.take_place(&takes, false)?;
        let new = made.into_iter().filter_map(|(i, p)| match p {
            Place::Clip(j) => Some((i, j)),
            Place::Slot(_) => None,
        });
        let mut all: Vec<(usize, usize)> = new.collect();
        for c in clips.iter().filter(|c| !printed.contains(c)) {
            let old = self.tracks.get(c.0).and_then(|t| t.lane.clips.get(c.1));
            let old = old.context("This clip is gone")?;
            let mut there = session.tracks[c.0].lane.clips.iter().enumerate();
            let same = |(j, x): &(usize, &Clip)| *x == old && !all.contains(&(c.0, *j));
            let at = there.find(same).context("This clip is gone")?.0;
            all.push((c.0, at));
        }
        let start = |c: &(usize, usize)| (c.0, session.tracks[c.0].lane.clips[c.1].start, c.1);
        all.sort_by_key(start);
        Ok(Sounded {
            session,
            clips: all,
        })
    }
    /// Print in place, until the edit that waits for it is given up.
    fn print_until(
        &self,
        order: &Order,
        dir: &Path,
        progress: &stretch::Progress,
    ) -> Result<Vec<Take>> {
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.store(true, Relaxed);
            }
        }
        let (own, over) = (Progress::default(), AtomicBool::new(false));
        std::thread::scope(|s| {
            // The print stays on this thread, which knows what hardware gave.
            s.spawn(|| {
                while !over.load(Relaxed) {
                    if progress.cancelled() {
                        own.cancel();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            });
            let _over = Over(&over);
            let takes = self.print(order, true, dir, &own);
            progress.step(0)?;
            takes
        })
    }
}

#[cfg(test)]
#[path = "sounded_tests.rs"]
mod tests;
