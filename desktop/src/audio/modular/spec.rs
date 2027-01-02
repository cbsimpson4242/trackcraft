// SPDX-License-Identifier: GPL-3.0-or-later
//! Range, unit and wording of one setting.
use crate::lang::say;
use crate::audio::exact::Exact;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Db,
    Hz,
    Ms,
    Percent,
    Semitones,
    Cents,
    Beats,
    Number,
    Whole,
    /// A MIDI key, shown as a note.
    Key,
    /// Channels of the audio device, as `Jack::code` has them.
    Port,
    /// Whole numbers that select one of these names.
    Choice(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    pub log: bool,
}
pub(super) const fn lin(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        name,
        min,
        max,
        default,
        unit,
        log: false,
    }
}
pub(super) const fn log(name: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Spec {
    Spec {
        log: true,
        ..lin(name, min, max, default, unit)
    }
}
pub(super) const fn choice(name: &'static str, names: &'static [&'static str]) -> Spec {
    lin(name, 0., names.len() as f32 - 1., 0., Unit::Choice(names))
}
/// Middle C is C4.
pub fn key_name(key: f32) -> String {
    let key = key.clamp(-128., 255.) as i32;
    let name = super::kinds::ROOTS[key.rem_euclid(12) as usize];
    format!("{name}{}", key.div_euclid(12) - 1)
}
impl Spec {
    pub fn norm(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.max);
        if self.log {
            (v / self.min).xln() / (self.max / self.min).xln()
        } else {
            (v - self.min) / (self.max - self.min)
        }
        .clamp(0., 1.)
    }
    pub fn value(&self, norm: f32) -> f32 {
        let n = norm.clamp(0., 1.);
        let v = if self.log {
            self.min * (self.max / self.min).xpowf(n)
        } else {
            self.min + (self.max - self.min) * n
        };
        if self.whole() { v.round() } else { v }.clamp(self.min, self.max)
    }
    /// Values move in whole steps.
    pub fn whole(&self) -> bool {
        matches!(
            self.unit,
            Unit::Choice(_) | Unit::Whole | Unit::Key | Unit::Semitones | Unit::Cents | Unit::Port
        )
    }
    pub fn show(&self, v: f32) -> String {
        match self.unit {
            Unit::Db => told!("{v:.1} dB", v),
            Unit::Hz if v >= 1000. => told!("{number:.2} kHz", number = v / 1000.),
            Unit::Hz if v >= 100. => told!("{v:.0} Hz", v),
            Unit::Hz => told!("{v:.2} Hz", v),
            Unit::Ms if v >= 1000. => told!("{number:.2} s", number = v / 1000.),
            Unit::Ms => told!("{v:.1} ms", v),
            Unit::Percent => told!("{number:.1}%", number = v * 100.),
            Unit::Semitones => told!("{v:+.0} st", v),
            Unit::Cents => told!("{v:+.0} ct", v),
            Unit::Beats => told!("{v:.2} beats", v),
            Unit::Number => told!("{v:.2}", v),
            Unit::Whole => told!("{v:.0}", v),
            Unit::Key => key_name(v),
            Unit::Port => crate::audio::io::Jack::of_code(v).map_or(say("None").into(), |j| j.label()),
            Unit::Choice(names) => say(names.get(v as usize).copied().unwrap_or("None")).into(),
        }
    }
    pub(crate) fn accepts(&self, v: f32) -> bool {
        // The range check also rejects NaN.
        (self.min..=self.max).contains(&v) && (!self.whole() || v.fract() == 0.)
    }
}
