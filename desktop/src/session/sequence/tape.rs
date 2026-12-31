// SPDX-License-Identifier: GPL-3.0-or-later
//! Other notes on the tape of a track, where each clip has bars of its own.
//! Only what can sound different is rendered. Everything else is read from
//! where it is, so an edit of one clip costs what that clip costs.
use super::*;
use crate::session::media::Build;

/// Changes this close together are rendered in one go.
const NEAR: u64 = BLOCK * 8;

/// What `Work::run` gives, in blocks for a slot.
struct Fill<'a> {
    slot: &'a crate::session::media::Slot,
    at: u64,
    held: Vec<f32>,
}
impl Fill<'_> {
    const MOST: usize = 1 << 15;
    fn put(&mut self, x: f32) -> Result<()> {
        self.held.push(x);
        if self.held.len() == Self::MOST {
            self.flush()?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.slot.write(self.at, &self.held)?;
        self.at += self.held.len() as u64 / 2;
        self.held.clear();
        Ok(())
    }
}

/// Stretches where two lists in order of attack differ.
fn apart<T: PartialEq>(
    was: &[T],
    now: &[T],
    order: impl Fn(&T) -> (u64, u8, u8),
    span: impl Fn(&T) -> (u64, u64),
) -> Vec<(u64, u64)> {
    let (mut i, mut j) = (0, 0);
    let mut out: Vec<(u64, u64)> = vec![];
    while i < was.len() || j < now.len() {
        let x = match (was.get(i), now.get(j)) {
            (Some(a), Some(b)) if a == b => {
                (i, j) = (i + 1, j + 1);
                continue;
            }
            (Some(a), b) if b.is_none_or(|b| order(a) <= order(b)) => {
                i += 1;
                a
            }
            (_, Some(b)) => {
                j += 1;
                b
            }
            _ => break,
        };
        let (from, to) = span(x);
        match out.last_mut() {
            Some(last) if from <= last.1 + NEAR => last.1 = last.1.max(to),
            _ if from < to => out.push((from, to)),
            _ => {}
        }
    }
    out
}
impl Work<'_> {
    fn changes(&self, next: &Self) -> Vec<(u64, u64)> {
        match (&self.part, &next.part) {
            (Part::Classic(a), Part::Classic(b)) => {
                apart(a, b, |s| (s.start, s.key, 0), |s| (s.start, s.stop))
            }
            (Part::Score(_, a), Part::Score(_, b)) => a.changes(b, NEAR),
            _ => vec![(0, next.seq.frames())],
        }
    }
}
/// Settings that the rendered audio follows.
fn settings(s: &Sequence) -> Sequence {
    Sequence {
        notes: vec![],
        phrases: vec![],
        bars: 1,
        fx: Chain::default(),
        seed: if s.collected() { s.seed } else { 0 },
        straight: false,
        ..s.clone()
    }
}
impl Sequence {
    /// Whether both sound the same but for their notes.
    pub(in crate::session) fn sounds_like(&self, other: &Self) -> bool {
        settings(self) == settings(other)
    }
}
impl Track {
    /// Put other notes on the tape, or give it more bars. Clips stay as they
    /// are, and only what changed is rendered.
    pub(in crate::session) fn retape(&mut self, next: Sequence) -> Result<()> {
        let old = self.sequence()?;
        ensure!(
            self.lane.sequence.is_some() && old.sounds_like(&next),
            "Change the notes of a clip by themselves"
        );
        next.holds(0)?;
        ensure!(
            next.bars <= next.most_bars() && next.valid(),
            "This track has no room for more notes"
        );
        let before = old.frames();
        let source = match old.sample {
            Some(s) => self.media.samples(before, s.len)?,
            None => vec![],
        };
        let (voice, swing) = (self.lane.voice, self.lane.swing);
        let was = Work::new(&old, voice, swing, &source, &self.bank, self.media.rate)?;
        let now = Work::new(&next, voice, swing, &source, &self.bank, self.media.rate)?;
        let total = next.frames();
        let mut spans = was.changes(&now);
        if total != before {
            // The last notes of either fade with the end.
            let least = total.min(before);
            spans.push((least.saturating_sub(480), total));
        }
        let mut whole: Vec<(u64, u64)> = vec![];
        spans.sort_unstable();
        for (from, to) in spans {
            let from = from / BLOCK * BLOCK;
            let to = to.next_multiple_of(BLOCK).min(total);
            match whole.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ if from < to => whole.push((from, to)),
                _ => {}
            }
        }
        if !whole.is_empty() || total != before {
            let mut build = Build::new(&self.media, 0);
            for (from, to) in whole {
                build.reuse(build.frames(), from - build.frames());
                let slot = build.reserve(to - from)?;
                let mut fill = Fill {
                    slot: &slot,
                    at: 0,
                    held: Vec::with_capacity(Fill::MOST),
                };
                now.run((from, to), |x| fill.put(x))?;
                fill.flush()?;
            }
            build.reuse(build.frames(), total - build.frames());
            if let Some(s) = old.sample {
                build.reuse(before, s.len);
            }
            self.media = Arc::new(build.finish()?);
        }
        drop((was, now));
        self.lane.sequence = Some(next);
        Ok(())
    }
}
