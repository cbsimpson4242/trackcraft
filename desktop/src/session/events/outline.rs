// SPDX-License-Identifier: GPL-3.0-or-later
//! What pictures of clips are made from, whatever they hold.
use super::*;

impl Media {
    /// The largest sample of a few frames, from the outline that is kept.
    fn crest(&self, (a, b): (u64, u64)) -> f32 {
        let last = self.peaks.len();
        let from = (a / PEAK as u64) as usize;
        let to = ((b.max(a + 1) - 1) / PEAK as u64) as usize + 1;
        let part = self.peaks.get(from..to.clamp(from.min(last), last));
        part.unwrap_or(&[]).iter().fold(0., |m, x| m.max(*x))
    }
}

impl Clip {
    /// The largest sample it plays from its source frame `a` up to `b`, with the
    /// levels of its events but not its own. Those count content frames where it
    /// has events.
    pub fn crest(&self, media: &Media, (a, b): (u64, u64)) -> f32 {
        let b = b.max(a + 1);
        let Some(reel) = &self.reel else {
            return media.crest((a, b));
        };
        // Several rounds look like one of them.
        let whole = |t: &Turn| a >= t.from && b - a >= 2 * t.len;
        let part = match reel.repeat.filter(whole) {
            Some(t) => (t.from, t.end()),
            None => (a, b),
        };
        let mut most = 0f32;
        let _ = reel.each(part, |p| {
            let e = &reel.list()[p.event];
            if !e.silent {
                let level = e.shade(p.offset + p.len / 2);
                most = most.max(level * media.crest((p.offset, p.offset + p.len)));
            }
            Ok::<(), ()>(())
        });
        most
    }
    /// The stretch of its audio, or of the first of its events that has one.
    #[allow(dead_code)] // Classic does not show it.
    pub fn stretch(&self) -> Option<&crate::session::elastic::Warp> {
        self.pieces().iter().find_map(|e| e.elastic.as_ref())
    }
}
