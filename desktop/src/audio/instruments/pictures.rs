// SPDX-License-Identifier: GPL-3.0-or-later
//! What pages draw, computed by the code that plays it.
use super::{analog, dsp::Adsr, operators, params::Reader, Kind, Patch};

/// One cycle of oscillator or operator `i` from 1, at `t` from 0 to 1.
pub fn cycle(p: &Patch, i: usize, t: f32) -> f32 {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    match p.kind {
        Kind::Phase => operators::picture(
            get(&format!("op{i}_bend.shape")) as usize,
            get(&format!("op{i}_bend.bend")) / 100.,
            t,
        ),
        Kind::Wavetable => analog::table_picture(
            get(&format!("osc{i}.table")) as usize,
            get(&format!("osc{i}.position")) / 100.,
            t,
        ),
        _ => analog::shape_picture(
            get(&format!("osc{i}.shape")) / 100.,
            get(&format!("osc{i}.width")) / 100.,
            t,
        ),
    }
}
/// The envelope in the group `prefix`.
pub fn envelope(p: &Patch, prefix: &str) -> Adsr {
    let ids = ["attack", "decay", "sustain", "release", "velocity"];
    let values = ids.map(|id| p.get(&format!("{prefix}.{id}")).unwrap_or(0.));
    Reader::new(&values, 120.).envelope().0
}
