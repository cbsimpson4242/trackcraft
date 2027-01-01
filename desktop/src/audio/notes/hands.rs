// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that a hand moves while it holds them.
//!
//! The notes are in the pass that never ends. Whatever the note effects made of
//! them moves with the channel that it is on, as it would after a recording. A
//! movement of one key reaches what is played on that key.
use super::*;
use crate::audio::live::hands::{Move, KEYS, LANES, MOVES};

impl Live {
    /// Take notes from a hand, and how it moves them.
    pub(super) fn take_hands(&mut self) {
        self.open = true;
        self.hands = Vec::with_capacity(MOVES);
        self.downs = Vec::with_capacity(KEYS);
        self.left = Vec::with_capacity(KEYS);
        self.wheels = Some(Box::new([[0; 3]; session::CHANNELS]));
    }
    /// Count what is held. True if a note is one of those that were held when
    /// the performance began anew.
    pub(super) fn leave_hold(&mut self, t: &Told) -> bool {
        if self.wheels.is_none() {
            return false;
        }
        if t.on {
            if self.downs.len() < self.downs.capacity() {
                self.downs.push(t.id);
            }
            return false;
        }
        self.downs.retain(|id| *id != t.id);
        let Some(i) = self.left.iter().position(|id| *id == t.id) else {
            return false;
        };
        self.left.swap_remove(i);
        true
    }
    /// What a hand has struck so far plays on by itself, and what it strikes
    /// from now on is another pass. That one may have other note effects and
    /// another instrument. False if nothing can be kept.
    pub(super) fn keep_hold(&mut self, can: bool) -> bool {
        if !can || self.wheels.is_none() {
            return false;
        }
        for r in &mut self.running {
            if matches!(r.source, Some(Source::Open)) {
                r.source = Some(Source::Left);
            }
        }
        self.left.clear();
        self.left.extend(&self.downs);
        true
    }
    /// What was held before gets nothing more from this frame on.
    pub(super) fn leave(&mut self, at: u64) {
        let late = self.late();
        let read = looking(&self.dials, (self.epoch, late));
        let look = (!self.dials.is_empty()).then_some(&read as Look);
        let left = |r: &&mut Running| matches!(r.source, Some(Source::Left));
        for r in self.running.iter_mut().filter(left) {
            if let Some(pass) = &mut r.pass {
                pass.close_led(at, look.filter(|_| !r.old));
            }
            r.source = None;
        }
    }
    /// The performance begins anew with frame `now`, where it was at `was`.
    /// What is held sounds on. Notes of clips end as if they were let go, and
    /// those that are under way at the new place come in.
    pub(super) fn move_on(&mut self, was: u64, now: u64) {
        self.transition(was, Next::New);
        self.epoch = self.epoch + was - now;
        self.keep_hold(true);
        if self.left.is_empty() {
            self.leave(now + self.epoch);
        }
        let epoch = self.epoch as i64;
        self.guides.iter_mut().for_each(|g| g.move_to(epoch));
        for s in &mut self.stages {
            s.host.move_to(epoch);
        }
        (self.jumped, self.turned, self.carried) = (true, None, false);
    }
    /// Pass on what the hand did in a block whose notes are known.
    pub(super) fn follow_hand(
        &mut self,
        base: u64,
        end: u64,
        touches: &mut Vec<Touch>,
        rises: &mut Vec<(u8, u8)>,
    ) {
        let Some(wheels) = &mut self.wheels else {
            return;
        };
        let epoch = self.epoch;
        let (base, end) = (base + epoch, end + epoch);
        let hosted = self.hosted;
        let (stages, owners, hands) = (&mut self.stages, &self.owners, &self.hands);
        let open = |r: &&mut Running| matches!(r.source, Some(Source::Open | Source::Left));
        for r in self.running.iter_mut().filter(open) {
            let (serial, voices) = (r.serial, &mut r.voices);
            let mut events = told(stages, r.stage);
            let bound = r.stage.is_some() || hosted;
            let mut tell = |v: &mut Voice, at: u64, what: Move| {
                let act = match what {
                    Move::Lane(lane, value) => {
                        Act::Shape(lane, instruments::Curve::flat(lane.plain(value as f32)))
                    }
                    Move::Lift(speed) => Act::Expect(speed as f32 / 127.),
                    Move::Control(..) => return,
                };
                let staged = events.as_deref_mut().filter(|e| e.len() < e.capacity());
                if let Some(events) = staged {
                    let (channel, tag, id) = (v.channel, serial, v.id);
                    events.push(instruments::Event {
                        at,
                        act,
                        channel,
                        tag,
                        id,
                    });
                }
                let (lane, value) = match what {
                    Move::Lane(lane, value) => (lane, value),
                    Move::Lift(speed) if rises.len() < rises.capacity() => {
                        return rises.push((v.strike.key & 127, speed));
                    }
                    _ => return,
                };
                let plain = lane.plain(value as f32);
                if !bound && lane == Lane::Pitch {
                    // The older instruments do so once a block.
                    let own = lane.plain(v.strike.feel().0.cents as f32);
                    v.strike.bend(base.max(v.strike.start), plain - own);
                }
                let key = v.strike.key & 127;
                let mine = owners[key as usize] == Some((serial, v.id));
                if mine && v.held && touches.len() < touches.capacity() {
                    touches.push(Touch {
                        at: (at.clamp(base, end - 1) - base) as u16,
                        key,
                        lane,
                        value: plain,
                    });
                }
            };
            // What is struck now finds its channel as it stands there.
            for v in voices.iter_mut().filter(|v| v.strike.start >= base) {
                let start = v.strike.start;
                for (k, lane) in LANES.into_iter().enumerate() {
                    let mut value = wheels[v.channel as usize % wheels.len()][k];
                    for m in hands.iter().filter(|m| m.frame + epoch <= start) {
                        match m.what {
                            Move::Lane(l, x) if (l, m.channel, m.key) == (lane, v.channel, None) => {
                                value = x
                            }
                            _ => {}
                        }
                    }
                    if value != 0 {
                        tell(v, start, Move::Lane(lane, value));
                    }
                }
            }
            for m in hands {
                let at = m.frame + epoch;
                let mine = |v: &&mut Voice| {
                    let key = m.key.is_none_or(|key| key == v.strike.key);
                    // For its whole channel a new note has been told already.
                    let new = v.strike.start >= at && m.key.is_none();
                    v.channel == m.channel && key && !new && v.strike.start <= at
                };
                for v in voices.iter_mut().filter(mine) {
                    tell(v, at, m.what);
                }
            }
        }
        for m in self.hands.drain(..) {
            let lane = |lane| LANES.iter().position(|l| *l == lane);
            if let (None, Move::Lane(l, value)) = (m.key, m.what) {
                if let Some(k) = lane(l) {
                    wheels[m.channel as usize % session::CHANNELS][k] = value;
                }
            }
        }
    }
}
