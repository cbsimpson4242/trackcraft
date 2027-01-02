// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the parts synth, made by the modules that play it.
use super::*;
use crate::audio::{instruments::Patch, modular::dsp::fft};

/// Pictures are made for this one.
const RATE: Rate = Rate::FILE;

fn set(p: &Patch) -> Set {
    let mut set = Set::default();
    set.read(&mut Reader::new(p.values(), 120., RATE));
    set
}
fn span(at: usize, on: u32, used: u32) -> Span {
    Span {
        at: at as u64,
        frames: FRAMES,
        on,
        used,
        sides: 1,
        seed: 1,
    }
}
/// One cycle of the oscillator without its unison.
pub fn cycle(p: &Patch) -> Vec<f32> {
    const SIZE: usize = 512;
    let osc = set(p).osc;
    let mut values = osc.values;
    (values[0], values[1], values[2]) = (0., 0., 1.);
    if let Some(i) = osc.kind.choir() {
        values[i] = 1.;
    }
    if osc.kind == Module::Trio {
        values[8] = 0.;
    }
    if osc.kind == Module::Swarm {
        values[4] = 1.;
    }
    let osc = Recipe::new(osc.kind, &values, RATE);
    let drawn = p.drawn_wave(RATE).unwrap_or_default();
    let own = p.waves[0].as_ref().and_then(|w| w.table());
    let mut x: Ins = part::SILENT;
    x[0] = [[(RATE.f32() / SIZE as f32 / part::MIDDLE_C).log2(); FRAMES]; 2];
    x[4] = [[1.; FRAMES]; 2];
    if osc.kind == Module::Swarm {
        x[2] = x[4];
    }
    let mut cell = Cell::NEW;
    let mut fast = [part::rates(), part::rates()];
    let mut out = vec![];
    // The first cycle is for the filters around some oscillators.
    for at in (0..SIZE * 2).step_by(FRAMES) {
        let mut y = [[0.; FRAMES]; 2];
        let state = State {
            cell: &mut cell,
            more: &mut [],
            fast: &mut fast,
            table: own.as_deref(),
            drawn: &drawn,
        };
        part::play(&osc, state, span(at, 0, 1), &x, &mut y);
        if at >= SIZE {
            out.extend(y[0]);
        }
    }
    out
}
/// Gain of the filter at multiples of `HERTZ`, for a quiet sound.
pub fn response(p: &Patch) -> Vec<f32> {
    const SIZE: usize = 4096;
    const QUIET: f32 = 1e-3;
    let set = set(p);
    let mut x: Ins = part::SILENT;
    let mut cell = Cell::NEW;
    let mut fast = [part::rates(), part::rates()];
    let (mut re, mut im) = (vec![0.; SIZE], vec![0.; SIZE]);
    for at in (0..SIZE).step_by(FRAMES) {
        x[0][0][0] = if at == 0 { QUIET } else { 0. };
        let mut y = [[0.; FRAMES]; 8];
        let state = State {
            cell: &mut cell,
            more: &mut [],
            fast: &mut fast,
            table: None,
            drawn: &[],
        };
        part::play(&set.filter, state, span(at, 1, 1 << set.pass), &x, &mut y);
        for (re, y) in re[at..].iter_mut().zip(y[set.pass * 2]) {
            *re = (y / QUIET) as f64;
        }
    }
    fft(&mut re, &mut im, -1.);
    let all = re.iter().zip(&im).take(SIZE / 2);
    all.map(|(a, b)| (a * a + b * b).sqrt() as f32).collect()
}
/// Distance between the frequencies of `response`.
pub const HERTZ: f32 = RATE.f32() / 4096.;

/// An envelope over its whole length.
pub struct Outline {
    pub levels: Vec<f32>,
    /// Where the key comes up, as a share of the width, if that does anything.
    pub up: Option<f32>,
    /// Attack, hold, decay and release together.
    pub seconds: f32,
}
/// Of the filter if `filter`, or else of the level.
pub fn outline(p: &Patch, filter: bool) -> Outline {
    const WIDE: usize = 1024;
    let set = set(p);
    let recipe = if filter { set.shaper } else { set.amp }.recipe;
    let at = |i| recipe.frames(i);
    let (on, off) = match recipe.kind {
        Module::Adsr => (at(0) + at(1), at(3)),
        Module::Ahdsr => (at(0) + at(1) + at(2), at(4)),
        Module::Ad => (at(0) + at(1), 0.),
        _ => (at(0), at(1)),
    };
    let once = recipe.kind == Module::Ad;
    // A held stretch, a quarter of all.
    let all = if once { on } else { (on + off) / 0.75 };
    let up = if once { all } else { all - off };
    let small = recipe.squeezed(WIDE as f32 / all.max(1.));
    let up = up / all.max(1.);
    let mut x: Ins = part::SILENT;
    x[1] = [[1.; FRAMES]; 2];
    let mut cell = Cell::NEW;
    let mut levels = Vec::with_capacity(WIDE);
    for from in (0..WIDE).step_by(FRAMES) {
        for (i, y) in x[0][0].iter_mut().enumerate() {
            let held = (from + i) as f32 / (WIDE as f32) < up || once;
            *y = f32::from(u8::from(held));
        }
        let mut y = [[0.; FRAMES]; 4];
        part::play(&small, alone(&mut cell), span(from, 0, 1), &x, &mut y);
        levels.extend(y[0]);
    }
    Outline {
        levels,
        up: (!once).then_some(up),
        seconds: (on + off) / RATE.f32(),
    }
}
