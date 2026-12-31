// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones that share settings. A zone belongs to one group or to none, and a
//! knob chooses which groups play.
use super::{dsp::Adsr, params::*};

/// Groups a sampler has.
pub const COUNT: usize = 8;
pub const SELECT: &[Param] = &[
    percent("select", "Select", 0.),
    percent("fade", "Crossfade", 0.),
    choice("when", "Selects", &["At the start", "All the time"], 0),
];
pub const GROUP: &[Param] = &[
    decibels("level", "Level", 0.),
    amount("pan", "Pan", 0.),
    semitones("tune", "Tune", 48., 0.),
    percent("low", "From", 0.),
    percent("high", "To", 100.),
];
pub const ENVELOPE: &[Param] = &[
    choice("own", "Envelope", &["Sampler's", "Its own"], 0),
    time("attack", "Attack", 10_000., 0.),
    time("hold", "Hold", 10_000., 0.),
    time("decay", "Decay", 20_000., 500.),
    percent("sustain", "Sustain", 100.),
    time("release", "Release", 20_000., 120.),
];
#[derive(Clone, Copy, Default)]
pub struct Shared {
    /// Factors for the left and right channel.
    sides: [f32; 2],
    pub tune: f32,
    low: f32,
    high: f32,
    /// In place of the sampler's.
    pub amp: Option<Adsr>,
}
#[derive(Clone, Copy, Default)]
pub struct Groups {
    select: f32,
    fade: f32,
    /// The knob is followed while a note sounds.
    pub follows: bool,
    all: [Shared; COUNT],
}
impl Groups {
    pub fn read(r: &mut Reader) -> Self {
        let (select, fade, follows) = (r.share(), r.share(), r.index() == 1);
        let all = std::array::from_fn(|_| {
            let (level, pan) = (r.gain(), r.share());
            let (tune, low, high, own) = (r.raw(), r.share(), r.share(), r.index() == 1);
            let (attack, hold) = (r.raw(), r.frames().round());
            let amp = Adsr {
                hold,
                ..Adsr::ms(attack, r.raw(), r.share(), r.raw(), r.rate())
            };
            Shared {
                sides: [level * (1. - pan.max(0.)), level * (1. + pan.min(0.))],
                tune,
                low,
                high,
                amp: own.then_some(amp),
            }
        });
        Self {
            select,
            fade,
            follows,
            all,
        }
    }
    /// What a zone shares with others. None for a zone in no group.
    pub fn of(&self, group: u8) -> Option<&Shared> {
        self.all.get((group as usize).checked_sub(1)?)
    }
    /// How loud a group is with the knob where it is. Two groups that overlap
    /// as far as the fade reaches are as loud together as one.
    pub fn weight(&self, group: u8) -> f32 {
        let Some(g) = self.of(group) else { return 1. };
        let at = self.select;
        // The last place belongs to a group that goes up to it.
        if at < g.low || at > g.high || (at == g.high && g.high < 1. && g.low < g.high) {
            return 0.;
        }
        let part = |edge: bool, inside: f32| match edge && self.fade > 0. {
            true => (inside / self.fade).clamp(0., 1.),
            false => 1.,
        };
        let share = part(g.low > 0., at - g.low) * part(g.high < 1., g.high - at);
        share.sqrt()
    }
    /// Factors for both channels of a zone, if it is in a group. `held` is
    /// how loud its group was when the note began.
    pub fn sides(&self, group: u8, held: f32, x: [f32; 2]) -> [f32; 2] {
        let Some(g) = self.of(group) else { return x };
        let level = if self.follows {
            self.weight(group)
        } else {
            held
        };
        [x[0] * g.sides[0] * level, x[1] * g.sides[1] * level]
    }
}
