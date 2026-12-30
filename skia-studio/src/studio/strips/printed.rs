// SPDX-License-Identifier: GPL-3.0-or-later
//! Meters of single pads on a drum track whose audio was computed ahead. The
//! mix has only the sum of its pads then. What each of them plays is worked out
//! from the same notes on a thread of its own, once after each change, and only
//! while a window shows the strips of the pads.
use super::super::*;
use crate::session::{sequence::PadLevels, Track};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
    thread::JoinHandle,
};

struct Making {
    track: usize,
    what: Box<Track>,
    stop: Arc<AtomicBool>,
    handle: JoinHandle<Option<PadLevels>>,
}
struct Made {
    track: usize,
    /// What it was made of.
    what: Box<Track>,
    levels: Option<PadLevels>,
}
#[derive(Default)]
pub struct Printed {
    made: Vec<Made>,
    making: Option<Making>,
    /// The state of the project that all of this was compared with last.
    seen: Option<u64>,
    /// Where the song was at the last look.
    at: u64,
}
/// What decides how loud its pads are.
fn same(a: &Track, b: &Track) -> bool {
    let (x, y) = (&a.lane, &b.lane);
    let bank = a.bank.len() == b.bank.len();
    bank && a.bank.iter().zip(&b.bank).all(|(a, b)| Arc::ptr_eq(a, b))
        && (x.voice, x.swing) == (y.voice, y.swing)
        && x.sequence == y.sequence
        && x.notes == y.notes
        && x.clips == y.clips
}
impl Drop for Printed {
    fn drop(&mut self) {
        if let Some(m) = &self.making {
            m.stop.store(true, Relaxed);
        }
    }
}
impl Studio {
    /// Take what was found, and look for what is missing on these tracks.
    pub(super) fn printed_tick(&mut self, tracks: &[usize]) {
        let p = &mut self.mixer.printed;
        if let Some(m) = p.making.take_if(|m| m.handle.is_finished()) {
            p.made.retain(|x| x.track != m.track);
            p.made.push(Made {
                track: m.track,
                what: m.what,
                levels: m.handle.join().ok().flatten(),
            });
            p.seen = None;
        }
        if let Some(m) = p.making.as_ref().filter(|m| !tracks.contains(&m.track)) {
            m.stop.store(true, Relaxed);
        }
        p.made.retain(|m| tracks.contains(&m.track));
        let here = self.now.id;
        if p.seen == Some(here) && p.made.len() == tracks.len() {
            return;
        }
        // The old levels stay until the new ones are there.
        let all = &self.now.session.tracks;
        let stale = |i: &&usize| {
            let old = p.made.iter().find(|m| m.track == **i);
            let now = all.get(**i);
            now.is_some_and(|t| old.is_none_or(|m| !same(&m.what, t)))
        };
        let next = tracks.iter().find(stale).copied();
        if let Some(m) = &p.making {
            // What is being made may be out of date already.
            let good = all.get(m.track).is_some_and(|t| same(&m.what, t));
            if !good {
                m.stop.store(true, Relaxed);
            }
            return;
        }
        let Some((i, t)) = next.and_then(|i| Some((i, all.get(i)?))) else {
            p.seen = Some(here);
            return;
        };
        let (what, stop) = (Box::new(t.clone()), Arc::new(AtomicBool::new(false)));
        let (own, halt) = (what.clone(), stop.clone());
        let work = move || own.pad_levels(&halt).ok().flatten();
        let begun = std::thread::Builder::new()
            .name("pad meters".into())
            .spawn(work);
        p.making = begun.ok().map(|handle| Making {
            track: i,
            what,
            stop,
            handle,
        });
    }
    /// The time that passed since the last look, in frames of the song.
    pub(super) fn printed_time(&mut self) -> Option<(u64, u64)> {
        let to = self.play.as_ref()?.position();
        let from = std::mem::replace(&mut self.mixer.printed.at, to);
        // After a jump there is only here.
        let near = (from..from + u64::from(RATE)).contains(&to);
        Some((if near { from } else { to }, to))
    }
    /// The peak and the average of a pad in that time.
    pub(super) fn printed_pad(
        &self,
        track: usize,
        pad: u8,
        time: (u64, u64),
    ) -> Option<(f32, f32)> {
        let mut made = self.mixer.printed.made.iter();
        let own = made.find(|m| m.track == track)?.levels.as_ref()?;
        Some(own.told(pad, time))
    }
}
