// SPDX-License-Identifier: GPL-3.0-or-later
//! Cycle: the way of early samplers. A short window repeats, each time a
//! little further into the source, and its ends are blended. The repetition is
//! meant to be heard: at a few milliseconds it hums, tuned to a note it sings.
use super::{
    cells::{Cell, Chart},
    pieces::{play, Piece, Tape},
    *,
};
use crate::audio::exact::Exact;

/// Settings of the repeated window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Loop {
    /// Length in tenths of a millisecond.
    pub length: u16,
    /// The key, as in MIDI, whose pitch the repetition has, instead of that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    /// How much of a cycle is blended with the next, in percent.
    pub blend: u8,
    /// A change of pitch also changes the length.
    #[serde(skip_serializing_if = "is")]
    pub follow: bool,
}
impl Default for Loop {
    fn default() -> Self {
        Self {
            length: 400,
            note: None,
            blend: 25,
            follow: false,
        }
    }
}
impl Loop {
    pub const LENGTH: (u16, u16) = (10, 5000);
    pub const NOTE: (u8, u8) = (12, 108);
    pub const BLEND: (u8, u8) = (1, 100);
    pub fn valid(&self) -> bool {
        let within = |x: u16, (a, b): (u16, u16)| (a..=b).contains(&x);
        within(self.length, Self::LENGTH)
            && within(
                self.blend.into(),
                (Self::BLEND.0.into(), Self::BLEND.1.into()),
            )
            && self
                .note
                .is_none_or(|n| within(n.into(), (Self::NOTE.0.into(), Self::NOTE.1.into())))
    }
    /// Frames of one cycle.
    fn frames(&self, rate: u32) -> f64 {
        let rate = rate as f64;
        match self.note {
            Some(n) => rate / (440. * 2f64.xpowf((n as f64 - 69.) / 12.)),
            None => rate * self.length as f64 / 10_000.,
        }
    }
}
/// The parts of this mode that depend on the rate alone. In frames.
fn sizes(rate: u32) -> (f64, f64, f64) {
    let ms = |x: f64| (x * rate as f64 / 1000.).round();
    // What stays as it is before and after a start, and the lead into one.
    (0., ms(5.), ms(1.))
}

impl Renderer {
    pub(super) fn cycle(
        &mut self,
        recipe: &Recipe,
        cell: &Cell,
        emit: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let (before, after, lead) = sizes(recipe.rate.hz());
        let set = recipe.style.cycle;
        let part = cell.part();
        let chart = Chart::new(recipe, cell, before, after);
        let (span, end) = (part.span() as f64, chart.end());
        let sinc = self.sincs.get(chart.clock.fastest());
        let exact = chart.clock.steady == Some(1.);
        let mut tape = Tape::new(&mut self.feed, &part, sinc);
        let ratio = |u: f64| {
            let s = part.s.0 as f64 + chart.source(u);
            2f64.xpowf(recipe.cents_at(s) / 1200.)
        };
        let base = set.frames(recipe.rate.hz());
        let next = |tape: &mut Tape, now: &Piece| -> Result<Option<Piece>> {
            if now.to >= end {
                return Ok(None);
            }
            // The pitched signal plays faster, so there it takes more frames.
            let length = |u: f64| if set.follow { base } else { base * ratio(u) };
            let to = now.to + length(now.to);
            let last = to + length(to).min(lead) * 0.5 >= end;
            let to = if last { end } else { to };
            let stay = (to + length(to)).min(end);
            // The end of the part belongs to what starts there.
            let shift = match last {
                true => span - end,
                false => (chart.source(to) - to).min(span - lead - stay),
            };
            // In place already, as at the speed of the source.
            let shift = if (shift - now.shift).abs() < 0.75 && !last {
                now.shift
            } else if exact {
                shift.round()
            } else {
                shift
            };
            let blend = match last {
                true => lead.min(to - now.to),
                false => (to - now.to) * set.blend as f64 / 100.,
            };
            let from = to - blend.max(1.);
            let like = match shift == now.shift {
                true => 1.,
                false => {
                    let at = |s: f64| (from + s).round() as i64;
                    // Too short to tell, or silent: as if they were alike.
                    match blend as i64 / 4 * 4 {
                        0..8 => 1.,
                        n => tape.alike(at(now.shift), at(shift), n)?,
                    }
                }
            };
            Ok(Some(Piece {
                from,
                to,
                shift,
                like,
            }))
        };
        let first = Piece {
            from: 0.,
            to: 0.,
            shift: 0.,
            like: 1.,
        };
        play(&mut tape, &chart.clock, part.len(), first, next, emit)
    }
}
