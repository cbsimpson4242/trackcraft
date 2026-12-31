// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the partials of a spectrum go: apart from each other or together
//! around a centre, and to the notes of the project's key.
use super::params::*;
use crate::audio::exact::Exact;
use crate::session::{key::Key, rate::Rate};

pub const PARTIALS: &[Param] = &[
    amount("spread", "Spread", 0.),
    choice("around", "Around", &["Played note", "Frequency"], 0),
    hertz("center", "Center", 20., 10_000., 440.),
    percent("snap", "Snap to key", 0.),
];
#[derive(Clone, Copy, Debug, Default)]
pub struct Partials {
    /// Octaves of the exponent that distances from the centre get.
    pub spread: f32,
    /// Hertz, or None for the note that is played.
    pub center: Option<f32>,
    /// How far partials go towards the nearest note.
    pub snap: f32,
    /// The project's key at this moment. Without one, every note counts.
    pub key: Option<Key>,
}
impl Partials {
    pub fn read(r: &mut Reader) -> Self {
        let spread = r.share();
        let given = r.index() == 1;
        let center = Some(r.raw()).filter(|_| given);
        Self {
            spread,
            center,
            snap: r.share(),
            key: None,
        }
    }
    pub fn still(&self) -> bool {
        self.spread == 0. && self.snap == 0.
    }
    /// For windows of `n` frames that are read at `speed`, of a recording
    /// whose partials lie `apart`, as a share of the sample rate.
    pub fn warp(&self, n: usize, speed: f64, apart: f32, rate: Rate) -> Option<Warp> {
        if self.still() {
            return None;
        }
        // Hertz that are heard of each bin.
        let wide = rate.f64() * speed / n as f64;
        let center = match self.center {
            Some(hertz) => hertz as f64 / wide,
            None => apart as f64 * n as f64,
        };
        Some(Warp {
            power: (self.spread as f64).xexp2(),
            center: center.max(1e-3),
            snap: self.snap as f64,
            key: self.key,
            wide,
        })
    }
}
/// Moves partials, whose places are counted in bins.
#[derive(Clone, Copy, Debug)]
pub struct Warp {
    power: f64,
    center: f64,
    snap: f64,
    key: Option<Key>,
    wide: f64,
}
impl Warp {
    pub fn to(&self, bin: f64) -> f64 {
        let mut out = self.center * (bin.max(1e-3) / self.center).xpowf(self.power);
        if self.snap > 0. {
            let note = 69. + 12. * (out * self.wide / 440.).xlog2();
            let off = nearest(self.key, note) - note;
            out *= (off * self.snap / 12.).xexp2();
        }
        out
    }
}
/// The note of a key, or any note without one, that lies closest.
pub fn nearest(key: Option<Key>, note: f64) -> f64 {
    let near = note.round();
    let Some(key) = key else { return near };
    let base = near as i32;
    let has = |k: &i32| key.has(*k);
    let all = (0..=12).flat_map(|d| [base - d, base + d]).filter(has);
    let far = |k: &i32| (*k as f64 - note).abs();
    all.min_by(|a, b| far(a).total_cmp(&far(b)))
        .map_or(near, f64::from)
}
