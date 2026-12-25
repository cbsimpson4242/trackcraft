// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes with movement of their own, for plugins that only know channels: each
//! takes the next member channel of an MPE zone.
use super::{helper::Note, Lane, Touch};
use crate::session::mpe::{Channels, Spreader, Zone};

#[derive(Default)]
pub struct Spread {
    /// Made when the first note moves. Until then all notes are on channel 1,
    /// as they always were.
    out: Option<Spreader>,
}
impl Spread {
    pub fn on(&self) -> bool {
        self.out.is_some()
    }
    /// One block in time order, as messages of two or three bytes.
    pub fn run(&mut self, notes: &[Note], touches: &[Touch], mut send: impl FnMut(u16, &[u8])) {
        let mut bytes = vec![];
        let out = self.out.get_or_insert_with(|| {
            let zone = Zone::default();
            let out = Spreader::new(Channels::Spread { upper: false, zone });
            out.setup(&mut bytes);
            out
        });
        let mut flush = |at: u16, bytes: &mut Vec<u8>| {
            let mut rest = &bytes[..];
            while let Some(&status) = rest.first() {
                let size = if status >> 4 == 0xd { 2 } else { 3 };
                send(at, &rest[..size]);
                rest = &rest[size..];
            }
            bytes.clear();
        };
        flush(0, &mut bytes);
        let unit = |t: &Touch| {
            let value = if t.lane == Lane::Pitch { 100. } else { 1000. } * t.value;
            (t.lane, t.lane.fit(value))
        };
        let mut next = 0;
        for n in notes {
            while let Some(t) = touches.get(next).filter(|t| t.at < n.at) {
                let (lane, value) = unit(t);
                out.express(t.key, lane, value, &mut bytes);
                flush(t.at, &mut bytes);
                next += 1;
            }
            if n.velocity == 0 {
                let held = out.holding();
                out.off(n.key, &mut bytes);
                if out.holding() == held {
                    // Struck before the notes had channels.
                    bytes.extend([0x80, n.key, 0]);
                }
            } else {
                let mine = |t: &&Touch| t.at == n.at && t.key == n.key;
                let start: Vec<_> = touches[next..]
                    .iter()
                    .take_while(|t| t.at <= n.at)
                    .filter(mine)
                    .map(unit)
                    .collect();
                out.on(n.key, n.velocity, &start, &mut bytes);
            }
            flush(n.at, &mut bytes);
        }
        for t in &touches[next..] {
            let (lane, value) = unit(t);
            out.express(t.key, lane, value, &mut bytes);
            flush(t.at, &mut bytes);
        }
    }
}
