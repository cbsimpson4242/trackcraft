// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings whose two ends are the same place, such as a phase or the root of a
//! scale. A route may lead on past the end of one and come in at the other.
use super::Kind;
use crate::{
    audio::{
        automation::{Param, Scale},
        modular,
    },
    session::notefx,
};

/// Whether the ends of a setting meet.
pub fn meets(to: &Param) -> bool {
    match to {
        // Phases of slow waves.
        Param::Modulator { kind, param, .. } => {
            let spec = kind.specs().get(*param as usize);
            *kind != Kind::Maths && spec.is_some_and(|s| s.name == "Phase" && s.steps() == 0)
        }
        Param::Node { kind, param, .. } | Param::NoteNode { kind, param, .. } => {
            let spec = kind.info().params.get(*param as usize);
            spec.is_some_and(|s| node(*kind, s))
        }
        Param::Notes { kind, param, .. } => {
            use notefx::Kind::*;
            let spec = kind.specs().get(*param as usize);
            spec.is_some_and(|s| match s.name {
                "Root" => s.steps() == 11,
                "Angle" => *kind == Reflect,
                _ => false,
            })
        }
        Param::Within { param, .. } => meets(param),
        _ => false,
    }
}
fn node(kind: modular::Kind, s: &modular::Spec) -> bool {
    use modular::Kind::*;
    let whole_turn = s.min == 0. && s.max == 1. && !s.whole();
    match s.name {
        "Phase" => whole_turn,
        "Offset" => whole_turn && matches!(kind, BeatPhase | BarPhase | SharedPhase),
        "From" => kind == Wavetable,
        "Root" => s.whole() && s.max - s.min == 11.,
        _ => false,
    }
}
/// How far apart the same places lie, as a share of the range: all of it, or a
/// step more for one that has steps.
pub fn turn(scale: &Scale) -> f32 {
    match scale.steps() {
        0 => 1.,
        n => (n + 1) as f32 / n as f32,
    }
}
/// A place on the range that may lie beyond its ends, brought back by whole
/// turns.
pub fn wrap(v: f32, turn: f32) -> f32 {
    // Half a step on both sides belongs to the last one.
    let slack = (turn - 1.) / 2.;
    if (-slack..=1. + slack).contains(&v) {
        return v.clamp(0., 1.);
    }
    ((v + slack).rem_euclid(turn) - slack).clamp(0., 1.)
}
