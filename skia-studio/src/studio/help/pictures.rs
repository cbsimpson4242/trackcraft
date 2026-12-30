// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures beside the lines of a help topic. A line that begins with
//! `* name:` has one, and what it shows is worked out by the program itself, so
//! that it can never tell anything else than the sound does.
use crate::audio::modulation::{spreads, Home, Kind, Modulator};

/// Voices in the picture of a spread.
const VOICES: usize = 8;

/// The title of a picture, and its values from -1 to 1, by name.
pub fn find(name: &str) -> Option<(&'static str, Vec<f32>)> {
    let at: usize = name.strip_prefix("spread.")?.parse().ok()?;
    let title = *spreads::NAMES.get(at)?;
    let mut m = Modulator::new(Kind::Stack, Home::Track);
    spreads::choose(&mut m.params, at);
    if at == spreads::CURVE {
        // Something that was drawn, not the straight line that it begins with.
        m.use_points(4);
        for (i, (place, level)) in [(0., 0.1), (0.35, 1.), (0.7, 0.35), (1., 0.6)]
            .into_iter()
            .enumerate()
        {
            m.point_move(i, place, level);
        }
    }
    Some((title, spreads::picture(&m.params, 1, VOICES)))
}
/// The names of all pictures that there are.
#[cfg(test)]
pub fn all() -> Vec<String> {
    let spreads = (0..spreads::NAMES.len()).map(|i| format!("spread.{i}"));
    spreads.collect()
}
/// The same as a drawing for a page of the written manual.
pub fn drawing(values: &[f32]) -> String {
    const EACH: usize = 10;
    let mut out = format!(
        "<svg width=\"{0}\" height=\"40\" viewBox=\"0 0 {0} 40\" fill=\"currentColor\">",
        values.len() * EACH
    );
    for (i, v) in values.iter().enumerate() {
        let tall = (v.abs() * 19.).max(1.);
        let top = if *v > 0. { 20. - tall } else { 20. };
        out += &format!(
            "<rect x=\"{}\" y=\"{top:.1}\" width=\"{}\" height=\"{tall:.1}\"/>",
            i * EACH,
            EACH - 2
        );
    }
    out + "</svg>"
}
