// SPDX-License-Identifier: GPL-3.0-or-later
//! What a clip does to the level of its audio: gain, pan, a gain envelope and
//! shaped fades. Nothing here touches samples on disk. Positions are media
//! frames, like fades, so they stay with the material through trims, moves and
//! splits.
#![allow(dead_code)] // Classic offers only part of this.
use super::*;

/// +36 dB.
pub const MAX_GAIN: f32 = 64.;
/// Largest value on a clip's gain envelope, +12 dB.
pub const MAX_POINT: f32 = 4.;
pub const MAX_POINTS: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fade {
    #[default]
    Linear,
    /// Keeps the power of two unrelated signals level across a crossfade.
    Power,
    /// Even steps in decibels over most of its length.
    Exponential,
    /// Flat at both ends.
    Smooth,
}
impl Fade {
    pub const ALL: [Self; 4] = [Self::Linear, Self::Power, Self::Exponential, Self::Smooth];
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Power => "Equal power",
            Self::Exponential => "Exponential",
            Self::Smooth => "S-curve",
        }
    }
    pub fn step(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
    /// Gain where the fade is `x` of the way from silent to full.
    pub fn at(self, x: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        const DEPTH: f32 = 5.;
        match self {
            Self::Linear => x,
            _ if x <= 0. => 0.,
            _ if x >= 1. => 1.,
            Self::Power => (x * FRAC_PI_2).xsin(),
            Self::Exponential => ((DEPTH * x).xexp() - 1.) / (DEPTH.xexp() - 1.),
            Self::Smooth => 0.5 - 0.5 * (PI * x).xcos(),
        }
    }
}

fn flat(x: &f32) -> bool {
    *x == 1.
}
fn centred(x: &f32) -> bool {
    *x == 0.
}
fn straight(x: &(Fade, Fade)) -> bool {
    *x == Default::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Level {
    /// Linear.
    #[serde(skip_serializing_if = "flat")]
    pub gain: f32,
    /// -1 left to 1 right.
    #[serde(skip_serializing_if = "centred")]
    pub pan: f32,
    /// Of the fade in and the fade out.
    #[serde(skip_serializing_if = "straight")]
    pub shape: (Fade, Fade),
    /// (media frame, linear gain), rising in time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub envelope: Vec<(u64, f32)>,
}
impl Default for Level {
    fn default() -> Self {
        Self {
            gain: 1.,
            pan: 0.,
            shape: Default::default(),
            envelope: vec![],
        }
    }
}
impl Level {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        (0.0..=MAX_GAIN).contains(&self.gain)
            && (-1.0..=1.).contains(&self.pan)
            && self.envelope.len() <= MAX_POINTS
            && self.envelope.windows(2).all(|w| w[0].0 < w[1].0)
            && self
                .envelope
                .iter()
                .all(|p| p.0 <= MAX_FRAMES * 2 && (0.0..=MAX_POINT).contains(&p.1))
    }
    /// Envelope value between points, and the end values beyond them.
    pub fn envelope_at(&self, frame: u64) -> f32 {
        crate::audio::curve_value(&self.envelope, frame, false)
    }
    /// Factors for the left and right channel.
    pub fn sides(&self) -> [f32; 2] {
        [1. - self.pan.max(0.), 1. + self.pan.min(0.)]
    }
}

impl Clip {
    /// Gain at a media frame, without pan.
    pub fn gain(&self, frame: u64) -> f32 {
        if self.silent {
            0.
        } else {
            self.shade(frame)
        }
    }
    /// The same for a silenced clip as if it could be heard, for drawing.
    pub fn shade(&self, frame: u64) -> f32 {
        self.shade_as(&events::Look::of(self), frame)
    }
    /// The same with other fades and another gain than its own.
    pub(super) fn shade_as(&self, look: &events::Look, frame: u64) -> f32 {
        let level = self.slope_as(look, frame);
        let level = self.blend.iter().fold(level, |g, e| g * e.gain(frame));
        match &self.over {
            Some(o) => level * o.host.shade(o.content(frame)),
            None => level,
        }
    }
    /// Fades, gain and envelope without printed hand-overs.
    pub fn slope(&self, frame: u64) -> f32 {
        self.slope_as(&events::Look::of(self), frame)
    }
    fn slope_as(&self, look: &events::Look, frame: u64) -> f32 {
        let frame = frame + self.along;
        let ramp = |(a, b): (u64, u64)| {
            (frame.saturating_sub(a) as f32 / (b - a).saturating_sub(1).max(1) as f32).min(1.)
        };
        let (up, down) = self.level.shape;
        let fade = look.fade_in.map_or(1., |f| up.at(ramp(f)))
            * down.at(1. - look.fade_out.map_or(0., ramp));
        let envelope = if self.level.envelope.is_empty() {
            1.
        } else {
            self.level.envelope_at(frame)
        };
        let level = fade * look.gain * envelope;
        match self.tag {
            // An event may have a curve of its own.
            Some(_) => level * self.lifted(frame),
            None => level,
        }
    }
    /// Add this clip's sound from media frame `at` on to interleaved `out`.
    /// `scratch` is working space of at least the same length.
    pub fn mix(
        &self,
        media: &mut impl Frames,
        at: u64,
        out: &mut [f32],
        scratch: &mut [f32],
    ) -> Result<()> {
        self.lay(media, at, out, scratch, |_, gain| gain)
    }
    /// The same with every frame's gain changed on the way, for hand-overs.
    pub fn lay(
        &self,
        media: &mut impl Frames,
        at: u64,
        out: &mut [f32],
        scratch: &mut [f32],
        shape: impl Fn(u64, f32) -> f32,
    ) -> Result<()> {
        if let Some(reel) = &self.reel {
            return self.lay_events(reel, media, at, out, scratch, shape);
        }
        if self.tag.is_some() || self.over.is_some() {
            let look = events::Look::of(self);
            return self.pour(None, look, media, at, out, scratch, shape);
        }
        let input = &mut scratch[..out.len()];
        media.read(at, input)?;
        let [left, right] = self.level.sides();
        for (i, (y, x)) in out
            .chunks_exact_mut(2)
            .zip(input.chunks_exact(2))
            .enumerate()
        {
            let gain = shape(i as u64, self.gain(at + i as u64));
            y[0] += x[0] * (gain * left);
            y[1] += x[1] * (gain * right);
        }
        Ok(())
    }
    /// Where this clip plays a media frame, whether or not it is inside.
    pub fn place(&self, frame: u64) -> i64 {
        self.start as i64 + frame as i64 - self.offset as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_have_their_shapes_and_cross_evenly() {
        for f in Fade::ALL {
            assert_eq!((f.at(0.), f.at(1.)), (0., 1.), "{f:?}");
            let y: Vec<_> = (0..=100).map(|i| f.at(i as f32 / 100.)).collect();
            assert!(y.windows(2).all(|w| w[0] <= w[1]), "{f:?}");
            assert_eq!(f.step(1).step(-1), f);
        }
        for i in 0..=100 {
            let x = i as f32 / 100.;
            let pair = |f: Fade| (f.at(x), f.at(1. - x));
            for f in [Fade::Linear, Fade::Smooth] {
                let (a, b) = pair(f);
                assert!((a + b - 1.).abs() < 1e-6);
            }
            let (a, b) = pair(Fade::Power);
            assert!((a * a + b * b - 1.).abs() < 1e-6);
        }
        // Exponential: equal steps give nearly equal ratios.
        let f = |x| Fade::Exponential.at(x);
        assert!((f(1.) / f(0.8) / (f(0.8) / f(0.6)) - 1.).abs() < 0.05);
    }

    #[test]
    fn gain_pan_and_envelope_multiply_and_an_unused_level_is_not_stored() -> Result<()> {
        let mut c = Clip {
            len: 1000,
            fade_in: Some((0, 101)),
            ..Default::default()
        };
        let plain = serde_json::to_string(&c)?;
        assert!(!plain.contains("level") && !plain.contains("brace"));
        assert_eq!(c.gain(50), 0.5);
        c.level.gain = 2.;
        c.level.envelope = vec![(0, 1.), (100, 0.5)];
        assert_eq!(c.gain(50), 0.5 * 2. * 0.75);
        assert_eq!(c.gain(500), 1.);
        c.level.shape.0 = Fade::Smooth;
        assert!((c.gain(25) - 2. * 0.875 * Fade::Smooth.at(0.25)).abs() < 1e-6);
        c.level.pan = 0.25;
        assert_eq!(c.level.sides(), [0.75, 1.]);
        assert!(c.level.valid());
        let back: Clip = serde_json::from_str(&serde_json::to_string(&c)?)?;
        assert_eq!(back, c);
        c.level.envelope[1].0 = 0;
        assert!(!c.level.valid());
        c.silent = true;
        assert_eq!(c.gain(500), 0.);
        Ok(())
    }
}
