// SPDX-License-Identifier: GPL-3.0-or-later
//! The table that an oscillator reads, as a stack of its cycles from the first
//! in front to the last at the back, with the one that plays now in between.
use super::{
    instrument::{frame, Area},
    *,
};
use crate::{
    audio::instruments::{pictures, Kind, Patch},
    studio::Shown,
};

/// Most cycles that are drawn. Of more, some are left out evenly.
const LINES: usize = 40;

fn shown(p: &Patch, osc: usize, id: &str) -> f32 {
    let id = match p.kind {
        Kind::Parts => format!("wave.{id}"),
        _ => format!("osc{}.{id}", osc + 1),
    };
    p.get(&id).unwrap_or(0.)
}
/// The name of what the oscillator reads, and what it holds.
fn title(p: &Patch, osc: usize) -> (String, String) {
    if let Some(own) = &p.waves[osc] {
        let count = own.cycles();
        let size = own.size();
        let note = counted!(count, "{n} cycle of {size} samples", "{n} cycles of {size} samples", size);
        return (own.name.clone(), note);
    }
    let layout = p.kind.layout();
    let name = p.kind.tables().get(osc).and_then(|id| layout.find(id));
    let name = name.map(|i| layout.param(i).show(p.at(i)));
    (name.unwrap_or_default(), say("Built in").into())
}
pub(super) fn stack(d: &mut Draw<'_>, v: &View<'_>, s: &Shown<'_>, area: Area, accent: u32) {
    let (p, osc) = (s.patch, s.osc);
    let (name, note) = title(p, osc);
    let (x, y, w, h) = frame(d, area, "", "");
    let end = tables::opener(d, v, area.0 + area.2 - 3., area.1 + 1.);
    let room = end - area.0 - 20.;
    let name = fit_bold(d, &name, 10., room * 0.55);
    d.bold(area.0 + 8., area.1 + 10., 10., &name, MID);
    let used = d.measure_bold(&name, 10.) + 8.;
    let note = fit(d, &note, 10., room - used);
    d.text(area.0 + 8. + used, area.1 + 10., 10., &note, DIM);
    if w < 40. || h < 40. {
        return;
    }
    let count = p.waves[osc].as_ref().map_or(16, |o| o.cycles());
    if count == 0 {
        let (text, size) = snug(d, "Damaged. The built-in table plays instead", 11., w);
        d.text(x, y + h / 2., size, &text, MID);
        return;
    }
    let lines = count.min(LINES);
    let points = (w * 0.7 / 2.) as usize + 2;
    let at = |i: usize| i as f32 / (lines - 1).max(1) as f32;
    let now = (shown(p, osc, "position") / 100.).clamp(0., 1.);
    let mut places: Vec<f32> = (0..lines).map(at).collect();
    places.push(now);
    let mut all = pictures::stack(p, osc + 1, &places, points);
    let current = all.pop().unwrap_or_default();
    // Those at the back stand higher and further to the right.
    let deep = if lines > 1 { 1. } else { 0. };
    let (wide, tall) = (w * (1. - 0.28 * deep), h * (0.8 - 0.46 * deep) / 2.);
    let line = |wave: &[f32], back: f32| -> Vec<(f32, f32)> {
        let left = x + w * 0.28 * back;
        let middle = y + h - tall * 1.1 - (h - tall * 2.2) * back;
        let step = wide / (wave.len() - 1).max(1) as f32;
        let points = wave.iter().enumerate();
        points
            .map(|(i, v)| (left + i as f32 * step, middle - v.clamp(-1.1, 1.1) * tall))
            .collect()
    };
    let mut drawn = false;
    for (i, wave) in all.iter().enumerate().rev() {
        let back = at(i) * deep;
        if !drawn && back <= now * deep && lines > 1 {
            drawn = true;
            d.path(&line(&current, now * deep), 2.4, accent);
        }
        let near = 1. - back;
        d.path(
            &line(wave, back),
            1.,
            mix(LINE_MID, TEXT, 0.12 + 0.3 * near),
        );
    }
    // Once more on top, faintly, so that those in front do not hide it.
    d.path(
        &line(&current, now * deep),
        if drawn { 1.2 } else { 2. },
        accent,
    );
}
