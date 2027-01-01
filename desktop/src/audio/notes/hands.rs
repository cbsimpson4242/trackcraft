// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes that a hand moves while it holds them.
//!
//! The notes are in the pass that never ends. Whatever the note effects made of
//! them moves with the channel that it is on, as it would after a recording. A
//! movement of one key reaches what is played on that key.
use super::*;
use crate::audio::live::hands::{Move, LANES, MOVES};

impl Live {
    /// Take notes from a hand, and how it moves them.
    pub(super) fn take_hands(&mut self) {
        self.open = true;
        self.hands = Vec::with_capacity(MOVES);
        self.wheels = Some(Box::new([[0; 3]; session::CHANNELS]));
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
        let (base, end) = (base + EPOCH, end + EPOCH);
        let hosted = self.hosted;
        let (stages, owners, hands) = (&mut self.stages, &self.owners, &self.hands);
        let open = |r: &&mut Running| matches!(r.source, Some(Source::Open));
        if let Some(r) = self.running.iter_mut().find(open) {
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
                    for m in hands.iter().filter(|m| m.frame + EPOCH <= start) {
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
                let at = m.frame + EPOCH;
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
