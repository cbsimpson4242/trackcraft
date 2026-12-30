// SPDX-License-Identifier: GPL-3.0-or-later
//! How an effect selector gives each new note of the track to a layer that is
//! free. A note keeps its layer until its key comes up.
use super::link::NoteLog;

/// Ways of the setting "Free layers", in the words of the other selectors.
pub(super) const FIRST: usize = 1;

pub(super) struct Turns {
    /// Events that were looked at.
    seen: usize,
    /// Keys that are held with their layers. The log knows of eight.
    held: [(u8, u8); 9],
    count: usize,
    /// The layer of the latest note, among those that are heard.
    pub layer: Option<usize>,
}
impl Turns {
    pub fn new() -> Self {
        Self {
            seen: 0,
            held: [(0, 0); 9],
            count: 0,
            layer: None,
        }
    }
    fn drop(&mut self, keep: impl Fn(u8) -> bool) {
        let mut n = 0;
        for i in 0..self.count {
            if keep(self.held[i].0) {
                self.held[n] = self.held[i];
                n += 1;
            }
        }
        self.count = n;
    }
    /// Take in what happened since the last time. `open` has a bit for each
    /// layer that can be heard.
    pub fn look(&mut self, notes: &NoteLog, lag: usize, way: usize, room: usize, open: u32) {
        while let Some((keys, struck)) = notes.next(&mut self.seen, lag) {
            let held = &keys.held[..keys.count];
            self.drop(|key| held.contains(&key));
            if !struck {
                continue;
            }
            // The same key again is a new note.
            self.drop(|key| key != keys.last);
            let Some(layer) = self.choose(way, room, open) else {
                continue;
            };
            self.layer = Some(layer);
            self.held[self.count] = (keys.last, layer as u8);
            self.count += 1;
        }
    }
    fn choose(&self, way: usize, room: usize, open: u32) -> Option<usize> {
        let from = match (way, self.layer) {
            (FIRST, _) | (_, None) => 0,
            (_, Some(last)) => last + 1,
        };
        let held = |i: usize| {
            let own = self.held[..self.count].iter();
            own.filter(|h| h.1 as usize == i).count()
        };
        let all = (0..32).map(|k| (from + k) % 32);
        let mut all = all.filter(|i| open >> i & 1 != 0);
        // Where all are full it is the one with the fewest notes.
        all.clone()
            .find(|i| held(*i) < room)
            .or_else(|| all.by_ref().min_by_key(|i| held(*i)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layers of the notes that begin, for keys that go down and up.
    fn given(way: usize, room: usize, open: u32, keys: &[(u8, bool)]) -> Vec<usize> {
        let (mut log, mut turns, mut out) = (NoteLog::new(None), Turns::new(), vec![]);
        for &(key, down) in keys {
            log.play(&[(3, key, if down { 90 } else { 0 })]);
            // Nothing has reached this place yet.
            turns.look(&log, 0, way, room, open);
            log.advance(16);
            turns.look(&log, 0, way, room, open);
            if down {
                out.push(turns.layer.unwrap());
            }
        }
        out
    }
    #[test]
    fn a_note_goes_to_a_layer_that_is_free() {
        let (d, u) = (true, false);
        let run = [
            (60, d),
            (62, d),
            (60, u),
            (64, d),
            (65, d),
            (67, d),
            (62, u),
            (69, d),
        ];
        // First: 60 on 0, 62 on 1, then 0 is free, 65 on 2, and 67 finds all
        // full, so it goes to the first of them. 69 follows 62 on 1.
        assert_eq!(given(1, 1, 0b111, &run), [0, 1, 0, 2, 0, 1]);
        // Next goes on: 64 on 2 behind 1, 65 on 0, 67 on 1 which is full like
        // the others, 69 on 2, the first behind it with as few notes as any.
        assert_eq!(given(2, 1, 0b111, &run), [0, 1, 2, 0, 1, 2]);
        // Two notes fit into each, and the layer in the middle is muted.
        assert_eq!(given(1, 2, 0b101, &run), [0, 0, 0, 2, 2, 0]);
        assert_eq!(given(2, 1, 0b100, &run), [2; 6]);
        // The same key struck again, and two events on one frame.
        assert_eq!(given(1, 1, 0b11, &[(60, d), (60, d), (61, d)]), [0, 0, 1]);
        let (mut log, mut turns) = (NoteLog::new(None), Turns::new());
        log.play(&[(0, 60, 90), (0, 64, 90), (0, 67, 90)]);
        turns.look(&log, 0, 2, 1, 0b1111);
        assert_eq!(turns.layer, Some(2));
        // What is behind a latency hears of it as late.
        log.advance(100);
        log.play(&[(0, 71, 90)]);
        turns.look(&log, 10, 2, 1, 0b1111);
        assert_eq!(turns.layer, Some(2));
        log.advance(10);
        turns.look(&log, 10, 2, 1, 0b1111);
        assert_eq!(turns.layer, Some(3));
    }
}
