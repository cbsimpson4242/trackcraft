// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes with movement of their own, for plugins that only know channels: each
//! takes the next member channel of an MPE zone.
use super::{helper::Note, Lane, Touch};
use crate::session::mpe::{Channels, Spreader, Zone};

pub struct Spread {
    /// Used from when the first note moves. Until then all notes are on channel
    /// 1, as they always were.
    out: Spreader,
    on: bool,
    /// Made ahead, as the thread for audio may not.
    bytes: Vec<u8>,
}
impl Default for Spread {
    fn default() -> Self {
        let zone = Zone::default();
        Self {
            out: Spreader::new(Channels::Spread { upper: false, zone }),
            on: false,
            bytes: Vec::with_capacity(1024),
        }
    }
}
impl Spread {
    pub fn on(&self) -> bool {
        self.on
    }
    /// One block in time order, as messages of two or three bytes.
    pub fn run(&mut self, notes: &[Note], touches: &[Touch], mut send: impl FnMut(u16, &[u8])) {
        let Self { out, on, bytes } = self;
        if !std::mem::replace(on, true) {
            out.setup(bytes);
        }
        let mut flush = |at: u16, bytes: &mut Vec<u8>| {
            let mut rest = &bytes[..];
            while let Some(&status) = rest.first() {
                let size = if status >> 4 == 0xd { 2 } else { 3 };
                send(at, &rest[..size]);
                rest = &rest[size..];
            }
            bytes.clear();
        };
        flush(0, bytes);
        let unit = |t: &Touch| {
            let value = if t.lane == Lane::Pitch { 100. } else { 1000. } * t.value;
            (t.lane, t.lane.fit(value))
        };
        let mut next = 0;
        for n in notes {
            while let Some(t) = touches.get(next).filter(|t| t.at < n.at) {
                let (lane, value) = unit(t);
                out.express(t.key, lane, value, bytes);
                flush(t.at, bytes);
                next += 1;
            }
            if n.velocity == 0 {
                let held = out.holding();
                out.off(n.key, bytes);
                if out.holding() == held {
                    // Struck before the notes had channels.
                    bytes.extend([0x80, n.key, 0]);
                }
            } else {
                let mine = |t: &&Touch| t.at == n.at && t.key == n.key;
                let first = touches[next..].iter().take_while(|t| t.at <= n.at);
                // One for each lane is all that a note can start with.
                let mut start = [(Lane::Gain, 0); 16];
                let mut count = 0;
                for (to, t) in start.iter_mut().zip(first.filter(mine)) {
                    *to = unit(t);
                    count += 1;
                }
                out.on(n.key, n.velocity, &start[..count], bytes);
            }
            flush(n.at, bytes);
        }
        for t in &touches[next..] {
            let (lane, value) = unit(t);
            out.express(t.key, lane, value, bytes);
            flush(t.at, bytes);
        }
    }
}
