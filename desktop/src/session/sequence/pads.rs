// SPDX-License-Identifier: GPL-3.0-or-later
//! What each pad plays in a drum track whose audio was computed ahead. The mix
//! has only the sum of them then, so the levels of single pads are worked out
//! beside it, from the same notes.
use super::*;
use crate::audio::exact::Exact;
use std::sync::atomic::AtomicBool;

/// The levels of all pads of a track, over the time of the song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadLevels {
    pub pads: Vec<instruments::PadLine>,
    /// Stretches of the song, and where each is in what was rendered.
    spans: Vec<(u64, u64, u64)>,
}
impl PadLevels {
    /// The peak of a pad between two frames of the song, and the average of
    /// the time before, with less weight the longer ago it was.
    pub fn told(&self, pad: u8, (from, to): (u64, u64)) -> (f32, f32) {
        const STEP: u64 = instruments::PadLine::STEP;
        const WINDOW: f32 = crate::audio::levels::WINDOW * RATE as f32 / STEP as f32;
        let Some(line) = self.pads.iter().find(|p| p.pad == pad) else {
            return (0., 0.);
        };
        let at = |frame: u64| -> (f32, f32) {
            // Where clips lie over each other, the later one is heard.
            let mut all = self.spans.iter().rev();
            let span = all.find(|s| (s.0..s.1).contains(&frame));
            let place = span.map(|s| (frame - s.0 + s.2) / STEP);
            let bin = place.and_then(|p| line.bins.get(usize::try_from(p).ok()?));
            bin.copied().unwrap_or_default()
        };
        let mut peak = at(to).0;
        let mut frame = from;
        while frame < to {
            peak = peak.max(at(frame).0);
            frame += STEP;
        }
        let keep = (-1. / WINDOW).xexp();
        let (mut square, mut weight) = (0., 1. - keep);
        for k in 0..(4. * WINDOW) as u64 {
            let Some(frame) = to.checked_sub(k * STEP) else {
                break;
            };
            square += at(frame).1 * weight;
            weight *= keep;
        }
        (peak, square.sqrt())
    }
}
impl Track {
    /// The levels of its pads, or nothing if it is no drum machine that was
    /// rendered ahead or `stop` was set.
    pub fn pad_levels(&self, stop: &AtomicBool) -> Result<Option<PadLevels>> {
        let seq = self.sequence()?;
        let drums = seq.patch.as_ref();
        if drums.is_none_or(|p| p.kind != instruments::Kind::Drums) {
            return Ok(None);
        }
        let work = Work::new(
            &seq,
            self.lane.voice,
            self.lane.swing,
            &[],
            &self.bank,
            Rate::FILE,
        )?;
        let Part::Score(p, score) = &work.part else {
            return Ok(None);
        };
        let Some(pads) = score.pads(p, stop) else {
            return Ok(None);
        };
        let laid = self.laid();
        let heard = laid.iter().filter(|c| !c.silent && !c.off);
        Ok(Some(PadLevels {
            pads,
            spans: heard.map(|c| (c.start, c.end(), c.offset)).collect(),
        }))
    }
}
