// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip-local scheduling for external instruments and modular voices.
use super::*;
pub type Event = (u16, u8, u8);
#[derive(Default)]
pub(super) struct Notes {
    notes: Vec<(u64, u64, u8, u8)>,
    held: Vec<(u64, u8)>,
    pub events: Vec<Event>,
    base: u64,
    chase: Option<u64>,
}
impl Notes {
    pub fn new(t: &session::Track) -> Self {
        let mut out = Self::default();
        if let Ok(seq) = t.sequence() {
            let at = |tick| seq.frame(tick, t.lane.swing);
            for n in &seq.notes {
                let start = at(n.tick);
                out.notes
                    .push((start, at(n.tick + n.len).max(start + 1), n.key, n.velocity));
            }
        }
        out
    }
    pub fn begin(&mut self, start: u64, jump: bool) {
        self.events.clear();
        self.base = start;
        self.chase = jump.then_some(start);
        if jump {
            self.held.clear();
        }
    }
    pub fn transition(&mut self, at: u64) {
        self.flush(at, true);
        self.chase = Some(at);
    }
    fn flush(&mut self, at: u64, force: bool) {
        self.held.retain(|&(end, key)| {
            if force || end < at {
                self.events
                    .push(((end.min(at).saturating_sub(self.base)) as u16, key, 0));
                false
            } else {
                true
            }
        });
    }
    /// Follow a track whose notes have changed. What sounds now goes on.
    pub fn follow(&mut self, next: Self) {
        self.notes = next.notes;
    }
    pub fn clip(&mut self, c: &session::Clip, start: u64, stop: u64, offset: u64) -> Result<()> {
        self.span((c.offset, c.offset + c.len), start, stop, offset)
    }
    /// Play frames from source frame `offset` on. Notes are held up to the end
    /// of `bounds`, and ones that already sound are struck at its start.
    pub fn span(&mut self, bounds: (u64, u64), start: u64, stop: u64, offset: u64) -> Result<()> {
        let chase = self.chase == Some(start) || offset == bounds.0;
        let first = if chase {
            0
        } else {
            self.notes.partition_point(|n| n.0 < offset)
        };
        for &(on, off, key, velocity) in &self.notes[first..] {
            if on >= offset + stop - start {
                break;
            }
            if off <= offset {
                continue;
            }
            let frame = start + on.saturating_sub(offset);
            let end = start + (off.min(bounds.1) - offset);
            ensure!(
                self.events.len() < 8192 && self.held.len() < 8192,
                "Too many simultaneous note events"
            );
            self.events
                .push(((frame - self.base) as u16, key, velocity));
            self.held.push((end, key));
        }
        Ok(())
    }
    pub fn finish(&mut self, end: u64) {
        self.flush(end, false);
        self.events
            .sort_unstable_by_key(|&(at, key, v)| (at, v != 0, key));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_gate_edges_seeks_and_launch_cutoff() -> Result<()> {
        let mut n = Notes {
            notes: vec![(3, 72, 46, 50), (72, 300, 46, 61)],
            ..Default::default()
        };
        let c = session::Clip {
            offset: 0,
            len: 198,
            ..Default::default()
        };
        n.begin(0, true);
        n.clip(&c, 0, 72, 0)?;
        n.finish(72);
        assert_eq!(n.events, [(3, 46, 50)]);
        n.begin(72, false);
        n.clip(&c, 72, 120, 72)?;
        n.finish(120);
        assert_eq!(n.events, [(0, 46, 0), (0, 46, 61)]);
        n.begin(100, true);
        n.clip(&c, 100, 118, 100)?;
        n.transition(118);
        n.clip(&c, 118, 150, 0)?;
        n.finish(150);
        assert_eq!(n.events, [(0, 46, 61), (18, 46, 0), (21, 46, 50)]);
        Ok(())
    }
}
