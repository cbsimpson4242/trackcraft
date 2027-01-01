// SPDX-License-Identifier: GPL-3.0-or-later
//! Start and stop under the hands of a player.
//!
//! While the song stands, what is played live goes through a live part of its
//! own: that of the project as it stands at the cursor (`session/still.rs`),
//! without a rest. Start and stop put another live part in its place. Both are
//! made in the callback, and never for the same time: the one before plays up
//! to a frame, and the one after it from there on. They share the instances of
//! plug-ins, which so never hear a stretch twice either.
//!
//! If nothing can be heard of the one before, the song begins as it always
//! does, from nothing. Else every voice, device, bus and plug-in of it goes on
//! in the new one, and only the count of the performance is another one there.
//! For those notes the start of the song is a jump of the cursor like the one
//! at the end of a loop.
use crate::audio::{performance, Graph, BLOCK};

/// A performance ended at `was`, and its sound goes on in one at `now`.
#[derive(Clone, Copy, Debug)]
pub(in crate::audio) struct Anew {
    pub was: u64,
    pub now: u64,
}
impl Anew {
    /// A frame of the one before as the other one counts it.
    pub fn at(self, frame: u64) -> u64 {
        (frame + self.now).saturating_sub(self.was)
    }
}
/// What is softer than this can be cut off.
pub(super) const FAINT: f32 = 1e-5;

impl Graph {
    /// Go on with all that sounds in `old`, whose performance has ended. What
    /// of this one would have sounded by now comes too late.
    pub(super) fn carry(&mut self, old: &mut Graph) {
        // What is late in the mix is still to come from the one before.
        let late = self.lead();
        if self.ahead_empty() {
            let mut left = late;
            while left > 0 {
                let Some(span) = self.cursor.next_span(left) else { break };
                let n = (span.end - span.start) as usize;
                performance::finish_block(&mut self.now, n, &mut self.sources);
                left -= n;
            }
            self.ahead.filled();
            if let Some(j) = &mut self.joint {
                // Blocks stay where the rest has them.
                j.beat.at = (late - left) % BLOCK;
                j.beat.fresh = j.beat.at > 0;
            }
        }
        let anew = Anew {
            was: old.now,
            now: self.now,
        };
        old.overhear();
        (self.heard, old.heard) = (true, true);
        for (new, old) in self.sources.iter_mut().zip(&mut old.sources) {
            if !new.away && !old.away {
                new.adopt_at(old, Some(anew));
            }
        }
        self.adopt_router(old);
        if let Some(router) = &mut self.router {
            router.move_on(anew);
        }
        for (i, (new, was)) in self.sources.iter_mut().zip(&old.sources).enumerate() {
            if !new.away && !was.away {
                new.handed = false;
                self.mixer.follow_track(i, &old.mixer);
                self.mixer.follow_sound(i, &mut old.mixer);
            }
        }
    }
    /// The song is over or was stopped: the tracks fall silent but for what is
    /// played by hand, and time goes on.
    pub(super) fn settle(&mut self) {
        let at = self.now + self.delay();
        for s in &mut self.sources {
            s.deck.report = None;
            s.deck.queue(None, true, at);
            s.follow_decks(&mut |d| d.queue(None, true, at));
        }
        for i in 0..self.sources.len() {
            self.copies(i, &mut |s| s.deck.queue(None, true, at));
        }
        let _ = self.cursor.set_loop(None);
        if let Some(j) = &mut self.joint {
            j.endless = true;
            j.window.rests = Some(self.now);
        }
        // At once, as a song may end in the middle of a block.
        self.open_end();
    }
    /// How many frames of the song are still to be heard, if that is known and
    /// not more than two blocks.
    pub(super) fn ending(&mut self) -> Option<usize> {
        self.open_end();
        if self.joint.as_ref().is_some_and(|j| j.endless) || self.cursor.cycles() {
            return None;
        }
        let left = self.limit as i64 - self.cursor.position();
        (left <= 2 * BLOCK as i64).then(|| left.max(0) as usize + self.lead())
    }
}
