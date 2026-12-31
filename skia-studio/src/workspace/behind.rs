// SPDX-License-Identifier: GPL-3.0-or-later
//! The wave or the spectrum of audio clips, on the rows of the piano roll and
//! below its notes. Its colour is a quiet one in every theme, so that the notes
//! in front stay what one sees first.
use super::*;
use crate::studio::{
    behind::{Kind, Scene},
    roll::Frame,
};

/// Share of the height that a wave takes at most.
const TALL: f32 = 0.84;
const WAVE: f32 = 0.8;
/// A column of a spectrum, in logical pixels.
const COLUMN: f32 = 3.;

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, f: &Frame) {
    let Some(s) = v.studio.behind_scene().filter(|s| !s.is_empty()) else {
        return;
    };
    let a = f.area;
    d.clip(a.x, a.y, a.w, a.h);
    match s.kind {
        Kind::Nothing => {}
        Kind::Wave => wave(d, &s, f),
        Kind::Spectrum => spectrum(d, &s, f),
    }
    d.restore();
}
fn wave(d: &mut Draw<'_>, s: &Scene<'_>, f: &Frame) {
    let a = f.area;
    let (left, step) = (d.px(a.x), 1. / d.sx);
    let n = (a.w * d.sx).ceil() as usize;
    let x = |i: usize| left + i as f32 * step;
    let all = s.heights(&s.spans(f, n, x));
    let thin = d.unit().1 / 2.;
    let mid = d.py(a.y + a.h / 2. - thin) + thin;
    let mut from = 0;
    while from < n {
        let run: Vec<f32> = all[from..].iter().map_while(|h| *h).collect();
        if run.is_empty() {
            from += 1;
            continue;
        }
        // A soft curve keeps quiet sound in sight, as in the arrangement.
        let half = |h: &f32| (h.powf(0.6) * a.h * TALL / 2.).max(thin);
        let mut top: Vec<_> = run
            .iter()
            .enumerate()
            .map(|(i, h)| (x(from + i), half(h)))
            .collect();
        top.push((x(from + run.len()), half(&run[run.len() - 1])));
        let below = top.iter().rev().map(|p| (p.0, mid + p.1));
        let shape: Vec<_> = top.iter().map(|p| (p.0, mid - p.1)).chain(below).collect();
        d.glaze(&shape, BEHIND, WAVE);
        from += run.len();
    }
}
fn spectrum(d: &mut Draw<'_>, s: &Scene<'_>, f: &Frame) {
    let a = f.area;
    let wide = (COLUMN * d.sx).round().max(1.) / d.sx;
    let left = d.px(a.x);
    let n = (a.w / wide).ceil() as usize;
    // Lanes of drums are no keys.
    let keys: Vec<u8> = f.lines().filter_map(|k| u8::try_from(k).ok()).collect();
    let keys: Vec<u8> = keys.into_iter().filter(|k| *k < 128).collect();
    if n == 0 || keys.is_empty() {
        return;
    }
    let cells = s.colors(&s.spans(f, n, |i| left + i as f32 * wide), &keys);
    let rows: Vec<_> = keys.iter().map(|k| (f.y((*k).into()), f.row)).collect();
    d.cells((left, n as f32 * wide), &rows, &cells, BEHIND);
}
