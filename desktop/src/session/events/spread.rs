// SPDX-License-Identifier: GPL-3.0-or-later
//! Values of their own for many events in one edit.
use super::{edit::Knob, *};
use crate::session::{elastic::Edit, stretch::Progress};
use std::cell::Cell;

impl Session {
    /// Give each of some events the value at its place in the list. One that is
    /// no number leaves its event alone. Their audio
    /// is only rendered anew where the pitch changes.
    pub(super) fn give_each(
        &self,
        t: &mut Track,
        events: &mut [Clip],
        picks: &[usize],
        zero: i64,
        progress: &Progress,
        (knob, to): (Knob, &[f64]),
    ) -> Result<()> {
        ensure!(picks.len() == to.len(), "Every event needs a value");
        if let Knob::Pitch | Knob::Formant = knob {
            // They are asked one after the other, in the order of `picks`.
            let next = Cell::new(0);
            return self.warp_on(t, events, picks, zero, progress, |w| {
                let to = to[next.replace(next.get() + 1)];
                if to.is_nan() {
                    return Ok(vec![]);
                }
                let to = to.round() as i32;
                Ok(match knob {
                    Knob::Pitch if to != w.cents() => vec![Edit::Pitch(to)],
                    Knob::Formant if to != w.formant() => vec![Edit::Formant(to)],
                    _ => vec![],
                })
            });
        }
        for (&k, &v) in picks.iter().zip(to).filter(|(_, v)| !v.is_nan()) {
            let e = &mut events[k];
            match knob {
                Knob::Gain => e.level.gain = (v as f32).clamp(0., level::MAX_GAIN),
                Knob::Pan => e.level.pan = (v as f32).clamp(-1., 1.),
                Knob::FadeIn => e.fade_to(false, v.max(0.) as u64),
                _ => e.fade_to(true, v.max(0.) as u64),
            }
        }
        Ok(())
    }
}
impl Clip {
    /// Another length for a fade, which keeps its shape.
    fn fade_to(&mut self, out: bool, len: u64) {
        let (a, b) = (self.offset, self.offset + self.len);
        let len = len.min(self.len);
        match out {
            true => self.fade_out = (len > 0).then_some((b - len, b)),
            false => self.fade_in = (len > 0).then_some((a, a + len)),
        }
    }
}
