// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of a mode that change while a clip plays. A curve of an event moves
//! one, as those of its pitch and its resonances do: over the frames of the
//! source, so that it stays on the sound however that is stretched, cut or
//! turned around. While there is a curve it takes the place of the setting.
//!
//! A piece of sound has the value that the curve has where the piece begins:
//! every slice in Slice and Hits, and every round in Cycle. An attack is kept in
//! place if it is strong enough for the sensitivity where it is, and formants
//! are held as much as the curve says at every look of the vocoder.
use super::*;

/// What a curve can move. Their names are in project files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Curved {
    Formants,
    Gaps,
    Cycle,
    Note,
    Blend,
    Follow,
    Tail,
    Kept,
    Fade,
    Sense,
}
pub type Curves = Vec<(Curved, Vec<Point>)>;
/// Steps that a value between two whole ones can have.
const FINE: f64 = 100.;

impl Curved {
    #[cfg(test)]
    pub const ALL: [Self; 10] = [
        Self::Formants,
        Self::Gaps,
        Self::Cycle,
        Self::Note,
        Self::Blend,
        Self::Follow,
        Self::Tail,
        Self::Kept,
        Self::Fade,
        Self::Sense,
    ];
    /// Those that say something in a mode.
    pub fn of(mode: Mode) -> &'static [Self] {
        match mode {
            Mode::Stretch | Mode::Mix => &[Self::Formants, Self::Sense],
            Mode::Voice | Mode::Light => &[Self::Sense],
            Mode::Slice => &[Self::Gaps, Self::Fade, Self::Sense],
            Mode::Hits => &[Self::Tail, Self::Kept, Self::Fade, Self::Sense],
            Mode::Cycle => &[
                Self::Cycle,
                Self::Note,
                Self::Blend,
                Self::Follow,
                Self::Sense,
            ],
            Mode::Raw | Mode::Grain => &[],
        }
    }
    /// How many choices it has, if it has no amount.
    pub fn choices(self) -> Option<usize> {
        match self {
            Self::Gaps => Some(Tail::ALL.len()),
            Self::Tail => Some(After::ALL.len()),
            Self::Follow => Some(2),
            _ => None,
        }
    }
    /// What a place of the curve stands for, in the units of `Style`: percent,
    /// tenths of a millisecond for a cycle, a key for its note, milliseconds for
    /// a fade, the number of a choice, and a share for formants.
    pub fn plain(self, v: f32) -> f64 {
        let v = f64::from(v.clamp(0., 1.));
        let span = |(a, b): (u8, u8)| f64::from(a) + v * f64::from(b - a);
        let x = match self {
            Self::Formants => return v,
            Self::Cycle => {
                let (a, b) = Loop::LENGTH;
                f64::from(a) * (f64::from(b) / f64::from(a)).xpowf(v)
            }
            Self::Note => span(Loop::NOTE),
            Self::Blend => span(Loop::BLEND),
            Self::Kept => span(Cutting::KEEP),
            // Short ones have more room.
            Self::Fade => v * v * f64::from(FADE),
            Self::Sense => v * 100.,
            Self::Gaps | Self::Tail | Self::Follow => {
                let last = self.choices().unwrap_or(1) - 1;
                return (v * last as f64).round();
            }
        };
        (x * FINE).round() / FINE
    }
    /// The place of a value.
    pub fn norm(self, x: f64) -> f32 {
        let within = |(a, b): (u8, u8)| (x - f64::from(a)) / f64::from(b - a);
        let v = match self {
            Self::Formants => x,
            Self::Cycle => {
                let (a, b) = Loop::LENGTH;
                let a = f64::from(a);
                (x.max(a) / a).xln() / (f64::from(b) / a).xln()
            }
            Self::Note => within(Loop::NOTE),
            Self::Blend => within(Loop::BLEND),
            Self::Kept => within(Cutting::KEEP),
            Self::Fade => (x.max(0.) / f64::from(FADE)).sqrt(),
            Self::Sense => x / 100.,
            Self::Gaps | Self::Tail | Self::Follow => x / (self.choices().unwrap_or(1) - 1) as f64,
        };
        v.clamp(0., 1.) as f32
    }
    /// Where the setting itself is.
    pub fn now(self, style: &Style) -> f32 {
        let place = |i: Option<usize>| i.unwrap_or(0) as f64;
        self.norm(match self {
            Self::Formants => f64::from(u8::from(style.formants)),
            Self::Gaps => place(Tail::ALL.iter().position(|t| *t == style.tail)),
            Self::Cycle => style.cycle.length.into(),
            Self::Note => match style.cycle.note {
                Some(n) => n.into(),
                // The one that the length has by now.
                None => 69. + 12. * (10_000. / f64::from(style.cycle.length) / 440.).xlog2(),
            },
            Self::Blend => style.cycle.blend.into(),
            Self::Follow => f64::from(u8::from(style.cycle.follow)),
            Self::Tail => place(After::ALL.iter().position(|t| *t == style.cutting.after)),
            Self::Kept => style.cutting.keep.into(),
            Self::Fade => style.fade.into(),
            Self::Sense => style.sense.into(),
        })
    }
    /// Give the setting the nearest value that it can have.
    pub fn put(self, style: &mut Style, v: f32) {
        let x = self.plain(v);
        let i = x as usize;
        let whole = x.round();
        match self {
            Self::Formants => style.formants = v > 0.,
            Self::Gaps => style.tail = Tail::ALL[i],
            Self::Cycle => (style.cycle.length, style.cycle.note) = (whole as u16, None),
            Self::Note => style.cycle.note = Some(whole as u8),
            Self::Blend => style.cycle.blend = whole as u8,
            Self::Follow => style.cycle.follow = i == 1,
            Self::Tail => style.cutting.after = After::ALL[i],
            Self::Kept => style.cutting.keep = whole as u8,
            Self::Fade => style.fade = whole as u16,
            Self::Sense => style.sense = whole as u8,
        }
    }
}
/// The curve of a setting, if it has one.
pub fn curve_of(all: &Curves, what: Curved) -> Option<&[Point]> {
    let found = all.iter().find(|c| c.0 == what);
    found.map(|c| &c.1[..]).filter(|p| !p.is_empty())
}
/// Give a setting a curve, or none. The length of a cycle and its note stand
/// for each other, so there is one for either.
pub fn set_curve(all: &mut Curves, what: Curved, points: &[Point]) {
    let other = match what {
        Curved::Cycle => Curved::Note,
        Curved::Note => Curved::Cycle,
        other => other,
    };
    let goes = |c: &Curved| *c == what || *c == other && !points.is_empty();
    all.retain(|c| !goes(&c.0));
    if !points.is_empty() {
        all.push((what, points.to_vec()));
        all.sort_by_key(|c| c.0);
    }
}
/// Each setting once and in order, with something to say.
pub fn valid_curves(all: &Curves) -> bool {
    all.windows(2).all(|w| w[0].0 < w[1].0) && all.iter().all(|c| !c.1.is_empty())
}

impl Recipe {
    fn curve(&self, what: Curved) -> Option<&[Point]> {
        curve_of(&self.curves, what)
    }
    fn curve_at(&self, what: Curved, s: f64) -> Option<f32> {
        automation::value(self.curve(what)?, s.max(0.) as u64)
    }
    /// The highest place of a curve over a part of the source.
    fn top(&self, what: Curved, span: (u64, u64)) -> Option<f32> {
        let all = about(self.curve(what)?, span).iter().map(|p| p.value);
        all.reduce(f32::max)
    }
    /// The settings of the mode at a source frame.
    pub(super) fn style_at(&self, s: f64) -> Style {
        let mut style = self.style;
        for (what, _) in &self.curves {
            if let Some(v) = self.curve_at(*what, s) {
                what.put(&mut style, v);
            }
        }
        style
    }
    /// Frames of the cycle at a source frame. Between two whole numbers of its
    /// setting there is no step.
    pub(super) fn cycle_at(&self, s: f64) -> f64 {
        let hz = self.rate.hz();
        let of = |what: Curved| self.curve_at(what, s).map(|v| what.plain(v));
        match (of(Curved::Note), of(Curved::Cycle)) {
            (Some(key), _) => Loop::tuned(key, hz),
            (None, Some(tenths)) => Loop::lasting(tenths, hz),
            (None, None) => self.style.cycle.frames(hz),
        }
    }
    /// The longest cycle of a part, in frames of the source.
    pub(super) fn longest_cycle(&self, part: &Part) -> f64 {
        let hz = self.rate.hz();
        let own = self.style.cycle.frames(hz);
        if let Some(c) = self.curve(Curved::Note) {
            // The lowest note has the longest.
            let low = about(c, part.s).iter().map(|p| p.value).reduce(f32::min);
            return low.map_or(own, |v| Loop::tuned(Curved::Note.plain(v), hz));
        }
        let top = self.top(Curved::Cycle, part.s);
        top.map_or(own, |v| Loop::lasting(Curved::Cycle.plain(v), hz))
    }
    /// Leaves gaps in this part, even if it keeps its speed.
    pub(super) fn gates(&self, part: &Part) -> bool {
        self.style.mode == Mode::Hits && self.style_at(part.s.0 as f64).gates()
    }
    /// Resonances are held somewhere in this part while its pitch changes.
    pub(super) fn holds(&self, part: &Part) -> bool {
        let some = self.top(Curved::Formants, part.s);
        some.map_or(self.style.formants, |v| v > 0.) && self.tuned(part)
    }
    /// How far resonances have to move ahead of the change of pitch to be held as
    /// they are asked to at a source frame.
    pub(super) fn held_at(&self, s: f64) -> f64 {
        let pitch = || self.cents_at(s) / 1200.;
        match self.curve_at(Curved::Formants, s) {
            Some(v) => 2f64.xpowf(pitch() * f64::from(v)),
            None if self.style.formants => 2f64.xpowf(pitch()),
            None => 1.,
        }
    }
    /// The attacks that are strong enough where they are.
    pub(super) fn strong(&self, heard: &impl Fn(u8) -> Vec<(u64, f32)>) -> Vec<(u64, f32)> {
        if self.curve(Curved::Sense).is_none() {
            return heard(self.style.sense);
        }
        let mut all = heard(100);
        all.retain(|(at, strength)| {
            let sense = self.curve_at(Curved::Sense, *at as f64).unwrap_or(0.);
            *strength >= onsets::Analysis::threshold(Curved::Sense.plain(sense) as f32)
        });
        all
    }
    /// What curves do around a part, to tell whether it sounds as it did. An
    /// attack is a matter of where parts begin.
    pub(super) fn curves_about(&self, span: (u64, u64)) -> Curves {
        let own = self.curves.iter().filter(|c| c.0 != Curved::Sense);
        own.map(|(what, c)| (*what, about(c, span).to_vec()))
            .collect()
    }
}
