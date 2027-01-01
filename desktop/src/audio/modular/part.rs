// SPDX-License-Identifier: GPL-3.0-or-later
//! Modules on their own, as the parts of an instrument. Each voice keeps their
//! state itself, and the work is done by the same code that plays a patch, so
//! an instrument sounds like the patch that is wired like it.
pub(in crate::audio) use super::run::Cell;
use super::{
    dsp,
    engine::{self, Board, Io, Lane, Now},
    run::{self, Space, Work, LINES_MOST},
    Kind, Node, MAX_INS,
};
use crate::session::rate::Rate;
pub use super::{
    dsp::{amp, Blend, Rates, Table, BLENDS},
    run::{line, MIDDLE_C},
};

/// Most frames that are worked on at once.
pub const FRAMES: usize = engine::N;
pub type Buf = [f32; FRAMES];
/// What the inputs of a module hear, by input and side.
pub type Ins = [[Buf; 2]; MAX_INS];
pub const SILENT: Ins = [[[0.; FRAMES]; 2]; MAX_INS];
/// Most lines of a unison.
pub const LINES: usize = LINES_MOST;
/// Most settings of a module that can be a part.
pub const SETTINGS: usize = 16;

/// A module and its settings: as its page has them, and made ready to play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    pub rate: Rate,
    pub kind: Kind,
    pub values: [f32; SETTINGS],
    ready: [f32; SETTINGS],
}
impl Default for Recipe {
    fn default() -> Self {
        Self::new(Kind::Sine, &[], Rate::default())
    }
}
impl Recipe {
    /// Values are kept within what the module can take. Those that are missing
    /// are its own.
    pub fn new(kind: Kind, values: &[f32], rate: Rate) -> Self {
        let specs = kind.info().params;
        let mut out = Self {
            rate,
            kind,
            values: [0.; SETTINGS],
            ready: [0.; SETTINGS],
        };
        for (i, s) in specs.iter().enumerate().take(SETTINGS) {
            let v = values.get(i).copied().unwrap_or(s.default);
            let v = v.clamp(s.min, s.max);
            out.values[i] = v;
            out.ready[i] = engine::prepared(kind, s, v, rate.f32());
        }
        out
    }
    /// Its settings.
    pub fn values(&self) -> &[f32] {
        &self.values[..self.kind.info().params.len().min(SETTINGS)]
    }
    /// The same with other times, for a picture.
    pub fn squeezed(&self, by: f32) -> Self {
        let mut out = *self;
        for (v, s) in out.ready.iter_mut().zip(self.kind.info().params) {
            if s.unit == super::Unit::Ms {
                *v *= by;
            }
        }
        out
    }
    /// A time among its settings, in frames.
    pub fn frames(&self, i: usize) -> f32 {
        self.ready[i]
    }
}

/// What a module keeps in one voice.
pub struct State<'a> {
    pub cell: &'a mut Cell,
    /// The other lines of a unison.
    pub more: &'a mut [Cell],
    /// Filters around work at a higher rate, two for each line.
    pub fast: &'a mut [Rates],
    /// A wavetable of the user's own.
    pub table: Option<&'a Table>,
    /// What [`drawn`] gives, for a drawn wave.
    pub drawn: &'a [f32],
}
/// Settings of a drawn wave with all its points, as they are played.
pub const DRAWN: usize = 4 + 1 + super::POINTS * super::POINT + 1 + super::POINTS;
/// A drawn wave as it is played. Its first settings are those of a recipe.
pub fn drawn(node: &Node, rate: Rate) -> Vec<f32> {
    let specs = node.kind.info().params;
    let all = (node.params.iter().zip(specs))
        .map(|(v, s)| engine::prepared(node.kind, s, *v, rate.f32()));
    all.chain(node.ways.codes()).collect()
}
/// Which frames are worked on, and how.
#[derive(Clone, Copy)]
pub struct Span {
    /// Frames since the voice began, and how many are wanted.
    pub at: u64,
    pub frames: usize,
    /// Inputs that hear anything of their own, as bits. For the others there
    /// has to be what they hear without a cable.
    pub on: u32,
    /// Outputs that are wanted.
    pub used: u32,
    pub sides: usize,
    pub seed: u64,
}
/// Let a module do its work for one voice.
pub fn play(r: &Recipe, state: State, span: Span, x: &Ins, out: &mut [Buf]) {
    static LANE: Lane = Lane::SILENT;
    static BOARD: Board = Board::NEW;
    static NOTHING: [Buf; 2] = [[0.; FRAMES]; 2];
    let mut none = Space::None;
    let mut all = [0.; DRAWN];
    let p = match r.kind {
        Kind::DrawnWave if state.drawn.len() >= 4 => {
            let n = state.drawn.len().min(DRAWN);
            all[4..n].copy_from_slice(&state.drawn[4..n]);
            all[..4].copy_from_slice(&r.ready[..4]);
            &all[..n]
        }
        _ => &r.ready[..r.kind.info().params.len().min(SETTINGS)],
    };
    let mut work = Work {
        kind: r.kind,
        p,
        cells: std::slice::from_mut(state.cell),
        space: &mut none,
        fast: state.fast,
        more: state.more,
        used: span.used,
        seed: span.seed,
        // None of the parts needs any of it.
        fixed: &run::Fixed::FILE,
        sample: None,
        table: state.table,
        tonal: false,
        home: 0.,
    };
    let io = Io {
        x,
        on: span.on,
        a: 0,
        b: span.frames,
        chans: span.sides,
        slot: 0,
        lane: &LANE,
        now: &Now::alone(span.at, r.rate),
        audio: &NOTHING,
        key: None,
        board: &BOARD,
        rate: r.rate.f32(),
    };
    work.run(&io, out);
}
/// Make what the module reads, so that playing never has to.
pub fn prepare(kind: Kind) {
    run::prepare(kind);
}
/// How much of the way to a new pitch a patch goes on every frame, for a glide
/// of so many milliseconds.
pub fn slide(ms: f32, rate: Rate) -> f32 {
    if ms > 0. {
        engine::reach(ms, rate.f32())
    } else {
        1.
    }
}
/// The same as a patch does it: one frame on the way to a pitch in octaves.
#[inline(always)]
pub fn glide(now: &mut f32, to: f32, by: f32) {
    *now += (to - *now) * by;
    if (to - *now).abs() < 1e-5 {
        *now = to;
    }
}
/// Filters for work at a higher rate, for a voice to begin with.
pub fn rates() -> Rates {
    dsp::Rates::new()
}
