// SPDX-License-Identifier: GPL-3.0-or-later
//! Filters that move: a ladder, a comb, and a pair of filters one after the
//! other or side by side. The arithmetic of the ladder and the tuning of the
//! comb are those of the patch canvas.
use super::{
    colour::{bend, crease, Block},
    kit::{choice, on, Cell, Tape},
    over::Over,
    *,
};
use crate::audio::modular::{
    dsp,
    rough::{self, Side, Tune, MODELS},
};

pub const MODES: &[&str] = &["Low 24 dB", "Low 12 dB", "Band 12 dB", "High 24 dB"];
pub const TYPES: &[&str] = &[
    "Off",
    "Low-pass",
    "High-pass",
    "Band-pass",
    "Notch",
    "Comb",
    "Ladder",
];
const FROM: &[&str] = &["Input", "Side-chain"];
const BOTH_WAYS: Grid = Grid {
    coarse: 0.25,
    fine: 0.05,
    digits: 2,
    suffix: "oct",
};
const fn octaves(name: &'static str) -> Spec {
    lin(name, -5., 5., 0., Steps(&BOTH_WAYS))
}

/// What a wave shaper in front of or behind a filter can bend the sound into.
const SHAPES: &[&str] = &["Off", "Soft", "Tube", "Hard", "Diode", crate::lang::twice::WAVE_FOLD, "Sine fold"];

/// What moves a cutoff, the last of the first settings of both devices that
/// have it.
const MOVES: usize = 8;
macro_rules! with_moves {
    ($places:expr; $($own:expr),* $(,)?) => {
        with_moves![$places; $($own),*;]
    };
    ($places:expr; $($own:expr),*; $($last:expr),* $(,)?) => {
        &[
            $($own,)*
            log("Attack", 0.1, 500., 5., Ms),
            log("Release", 5., 5000., 150., Ms),
            pick("Envelope of", FROM, 0).fixed(),
            log("LFO rate", 0.02, 20., 0.5, Hz),
            lin("LFO sync", 0., 1., 0., Switch),
            lin("LFO beats", 0.125, 16., 4., Beats),
            lin("LFO stereo", 0., 1., 0., Percent),
            lin("Output", -36., 12., 0., Db),
            pick("Shaper", SHAPES, 0).later(),
            lin("Shape drive", 0., 36., 12., Db).later(),
            pick("Shaper at", $places, 0).later(),
            $($last,)*
        ]
    };
}
pub(super) const LADDER: &[Spec] = with_moves![
    &["Before", "After"];
    MIX,
    log("Cutoff", 20., 20000., 2000., Hz),
    lin("Resonance", 0., 1., 0.2, Percent),
    lin("Drive", 0., 36., 0., Db),
    pick("Mode", MODES, 0),
    lin("Key track", 0., 1., 0., Percent).fixed(),
    octaves("Envelope"),
    octaves("LFO"),
];
/// The settings of one filter of the pair, and where the first begins.
pub(super) const HEAD: usize = 3;
pub(super) const EACH: usize = 7;
pub(super) const PAIR: &[Spec] = with_moves![
    &["Before", "Between", "After"];
    MIX,
    // From one after the other to side by side.
    lin("Parallel", 0., 1., 0., Percent),
    lin("Move both", -5., 5., 0., Steps(&BOTH_WAYS)),
    pick("1 Type", TYPES, 1),
    log("1 Cutoff", 20., 20000., 4000., Hz),
    lin("1 Resonance", 0., 1., 0.2, Percent),
    lin("1 Drive", 0., 36., 0., Db),
    lin("1 Key track", 0., 1., 0., Percent).fixed(),
    octaves("1 Envelope"),
    octaves("1 LFO"),
    pick("2 Type", TYPES, 2),
    log("2 Cutoff", 20., 20000., 80., Hz),
    lin("2 Resonance", 0., 1., 0.2, Percent),
    lin("2 Drive", 0., 36., 0., Db),
    lin("2 Key track", 0., 1., 0., Percent).fixed(),
    octaves("2 Envelope"),
    octaves("2 LFO");
    pick("1 Character", CHARACTERS, 0).later(),
    lin("1 Edge", 0., 1., 0.5, Percent).later(),
    pick("2 Character", CHARACTERS, 0).later(),
    lin("2 Edge", 0., 1., 0.5, Percent).later(),
];
/// Filters that can stand in the place of the type.
const CHARACTERS: &[&str] = &["Off", "Fizz", "Grit", "Ripple"];
/// Where the character of one filter of the pair is, with its edge behind it.
pub(super) fn character(i: usize) -> usize {
    PAIR.len() - 4 + i * 2
}
/// What a filter of the pair is: one of the types, or behind them a character.
fn sort(p: &[f32], i: usize) -> usize {
    match choice(p[character(i)]) {
        0 => choice(p[HEAD + i * EACH]).min(TYPES.len() - 1),
        n => TYPES.len() - 1 + n.min(MODELS.len()),
    }
}
/// The edge as the filters have it. Ripples crowd at one end or the other.
fn edged(kind: usize, edge: f32) -> f32 {
    if kind == TYPES.len() + rough::Model::Ripple as usize {
        edge * 2. - 1.
    } else {
        edge
    }
}
pub(super) const COMB: &[Spec] = &[
    MIX,
    pick("Tune by", &["Frequency", "Note", "Played keys"], 0).fixed(),
    log("Frequency", 20., 5000., 220., Hz),
    lin("Note", 16., 108., 57., Unit::Key),
    lin("Cents", -100., 100., 0., Number),
    lin("Feedback", -0.995, 0.995, 0.7, Number),
    lin("Feed-forward", -1., 1., 0., Number),
    lin("Damping", 0., 1., 0.2, Percent),
    lin("Stereo", -100., 100., 0., Number),
    lin("Output", -36., 12., -6., Db),
];

/// Whether the device needs to know the notes of its track. What decides that
/// is fixed: the engine only brings notes and keys to who asked beforehand.
pub(super) fn follows(kind: Kind, p: &[f32]) -> bool {
    match kind {
        Kind::Comb => choice(p[1]) == 2,
        Kind::Ladder => p[5] > 0.,
        _ => (0..2).any(|i| p[HEAD + i * EACH + 4] > 0.),
    }
}
pub(super) fn listens(kind: Kind, p: &[f32]) -> bool {
    choice(p[outside(kind)]) == 1
}
/// The setting that says what the envelope hears.
pub(super) fn outside(kind: Kind) -> usize {
    kind.first() - MOVES + 2
}

/// The envelope of a signal and a slow wave, for every cutoff of a device.
struct Moves {
    /// Where its settings begin.
    at: usize,
    level: f32,
    phase: f64,
    step: f64,
    /// Octaves from middle C to the latest key.
    key: f32,
}
impl Moves {
    fn new(kind: Kind) -> Self {
        Self {
            at: kind.first() - MOVES,
            level: 0.,
            phase: 0.,
            step: 0.,
            key: 0.,
        }
    }
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let m = &p[self.at..];
        let place = |step: f64, from: f64| ((t.frame as f64 + from) * step).rem_euclid(1.);
        if on(m[4]) {
            self.step = t.bpm / (60. * t.rate.f64() * fx::division(m[5]) as f64);
            self.phase = place(self.step, t.origin);
        } else {
            self.step = m[3] as f64 / t.rate.f64();
            if t.jumped {
                self.phase = place(self.step, 0.);
            }
        }
    }
    /// Octaves of envelope, wave and key for one side.
    fn octaves(&self, stereo: f32, ch: usize, [track, envelope, lfo]: [f32; 3]) -> f32 {
        let turn = self.phase as f32 + stereo * 0.5 * ch as f32;
        self.key * track
            + self.level.min(1.) * envelope
            + (std::f32::consts::TAU * turn).xsin() * lfo
    }
    fn hear(&mut self, p: &Ramp, buf: &[f32], cue: &Cue) {
        let m = &p.to[self.at..];
        let (up, down) = (pole(p.rate, m[0]), pole(p.rate, m[1]));
        let outside = choice(m[2]) == 1;
        for (i, f) in buf.chunks_exact(2).enumerate() {
            let f = if outside { cue.key(i) } else { [f[0], f[1]] };
            let peak = f[0].abs().max(f[1].abs());
            let rate = if peak > self.level { up } else { down };
            self.level = flush(self.level + (peak - self.level) * rate);
            self.phase = (self.phase + self.step).fract();
        }
        let last = cue.keys().last;
        if last > 0 {
            self.key = (last as f32 - 60.) / 12.;
        }
    }
}
fn moved(hz: f32, octaves: f32) -> f32 {
    (hz * octaves.xexp2()).clamp(20., 20_000.)
}

/// A wave shaper at twice the rate that answers at once. It leaves its place or
/// its shape in a short fade, and comes in again with the new one.
struct Press {
    over: Over,
    block: Block,
    shape: usize,
    place: usize,
    share: f32,
    fresh: bool,
    /// The step in which it comes and goes.
    by: f32,
}
impl Press {
    fn new(rate: Rate) -> Self {
        Self {
            over: Over::new(0, 1),
            block: Block::new(rate),
            shape: 0,
            place: 0,
            share: 0.,
            fresh: true,
            by: 1. / (0.006 * rate.f32()),
        }
    }
    /// Once for each frame, before the sound goes through. `p` begins with the
    /// settings of the shaper.
    #[inline]
    fn step(&mut self, p: &[f32]) {
        let want = (choice(p[0]).min(SHAPES.len() - 1), choice(p[2]));
        if self.fresh {
            (self.shape, self.place) = want;
            (self.share, self.fresh) = ((want.0 > 0) as u8 as f32, false);
            return;
        }
        if self.share == 0. {
            (self.shape, self.place) = want;
        }
        let on = want.0 > 0 && want == (self.shape, self.place);
        let by = self.by;
        self.share = (self.share + if on { by } else { -by }).clamp(0., 1.);
    }
    #[inline]
    fn at(&mut self, place: usize, x: [f32; 2], drive: f32) -> [f32; 2] {
        if self.share == 0. || place != self.place {
            return x;
        }
        let gain = amp(drive);
        let shape = self.shape;
        // Loud sound goes down by about as much as quiet sound comes up.
        let back = 1. / gain.sqrt();
        let mut y = x;
        for (ch, y) in y.iter_mut().enumerate() {
            let bent = self
                .over
                .run(ch, *y, &mut |v| back * pressed(shape, v * gain));
            let bent = self.block.run(ch, bent);
            *y += (bent - *y) * self.share;
        }
        y
    }
}
/// What a shape makes of a level that has its drive.
pub(super) fn pressed(shape: usize, x: f32) -> f32 {
    match shape {
        0 => x,
        1 => bend(0, x),
        2 => bend(1, x),
        3 => bend(3, x),
        4 => bend(4, x),
        5 => crease(0, x),
        _ => crease(1, x),
    }
}

/// A ladder for both sides, whose coefficients move in straight lines.
#[derive(Clone, Copy, Default)]
struct Core {
    s: [[f32; 4]; 2],
    /// Gain of a stage and of the loop, at the last tick and at the next one.
    from: [[f32; 2]; 2],
    to: [[f32; 2]; 2],
    ready: bool,
}
impl Core {
    fn tune(&mut self, rate: Rate, ch: usize, hz: f32, resonance: f32) {
        let g = dsp::warp(hz / rate.f32());
        let k = dsp::LADDER_LOOP * resonance.clamp(0., 1.);
        self.from[ch] = self.to[ch];
        self.to[ch] = [g / (1. + g), k];
        if !self.ready {
            self.from[ch] = self.to[ch];
            self.ready = ch == 1;
        }
    }
    #[inline]
    fn run(&mut self, ch: usize, t: f32, x: f32) -> [f32; 5] {
        let [a, k] = [0, 1].map(|i| {
            let (from, to) = (self.from[ch][i], self.to[ch][i]);
            from + (to - from) * t
        });
        let turn = 1. / (1. + k * a * a * a * a);
        // Part of the bass that resonance takes away is given back.
        dsp::ladder(&mut self.s[ch], x * (1. + 0.4 * k), a, k, turn)
    }
    fn rest(&mut self) {
        self.s.iter_mut().flatten().for_each(|s| *s = flush(*s));
    }
}

pub(super) struct Ladder {
    core: Core,
    moves: Moves,
    press: Press,
    /// The mode before the last change, and how far the change has gone.
    modes: [usize; 2],
    turn: f32,
    fresh: bool,
    /// The cutoff of the left side in hertz.
    shown: f32,
}
impl Ladder {
    pub fn new(rate: Rate) -> Self {
        Self {
            core: Core::default(),
            moves: Moves::new(Kind::Ladder),
            press: Press::new(rate),
            modes: [0; 2],
            turn: 1.,
            fresh: true,
            shown: 0.,
        }
    }
}
impl Device for Ladder {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        self.moves.tick(p, t);
        let stereo = p[self.moves.at + 6];
        for ch in 0..2 {
            let far = self.moves.octaves(stereo, ch, [p[5], p[6], p[7]]);
            let hz = moved(p[1], far);
            self.core.tune(t.rate, ch, hz, p[2]);
            if ch == 0 {
                self.shown = hz;
            }
        }
        let mode = choice(p[4]).min(3);
        if self.fresh {
            (self.modes, self.fresh) = ([mode; 2], false);
        }
        if mode != self.modes[0] && self.turn >= 1. {
            (self.modes, self.turn) = ([mode, self.modes[0]], 0.);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        self.moves.hear(p, buf, cue);
        let last = self.moves.at + 7;
        let step = 1. / (0.01 * p.rate.f32());
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let t = (p.at + i + 1) as f32 / TICK as f32;
            let (drive, output) = (p.amp(3, i), p.amp(last, i));
            if self.turn < 1. {
                self.turn = (self.turn + step).min(1.);
            }
            self.press.step(&p.to[last + 1..]);
            let push = p.get(last + 2, i);
            let x = self.press.at(0, [f[0], f[1]], push);
            f.copy_from_slice(&x);
            for (ch, x) in f.iter_mut().enumerate() {
                let taps = self.core.run(ch, t, *x * drive);
                let mut y = dsp::ladder_out(self.modes[0] as u8, taps);
                if self.turn < 1. {
                    let old = dsp::ladder_out(self.modes[1] as u8, taps);
                    y = old + (y - old) * self.turn;
                }
                *x = y;
            }
            let y = self.press.at(1, [f[0], f[1]], push);
            f.copy_from_slice(&y.map(|y| y * output));
        }
        self.core.rest();
    }
    fn show(&mut self, tap: &Tap) {
        tap.level(0, self.moves.level);
        tap.level(1, self.shown);
    }
}

/// Longest period of a comb, twenty hertz.
fn period(rate: Rate) -> usize {
    rate.usize() / 20
}
/// Highest pitch of a comb. Above it the filter in its loop is too late.
const HIGHEST: f32 = 0.2 * Rate::FILE.f32();
/// A tuned echo with a filter in its loop, for both sides.
struct Loop {
    tape: Tape,
    dull: [f32; 2],
    late: [f32; 2],
    aim: [f32; 2],
    damp: f32,
    fresh: bool,
    rate: Rate,
    kept: Kept,
    /// Share of the way to a new pitch with every frame.
    glide: f32,
}
impl Loop {
    fn new(rate: Rate) -> Self {
        Self {
            tape: Tape::new(period(rate) + 64),
            dull: [0.; 2],
            late: [0.; 2],
            aim: [0.; 2],
            damp: 1.,
            fresh: true,
            rate,
            kept: Kept::new(),
            glide: rate.ease(0.004),
        }
    }
    fn tune(&mut self, hz: [f32; 2], damping: f32) {
        self.damp = self.kept.ease(self.rate, 1. - 0.95 * damping);
        // One frame passes between reading and writing.
        let (own, most) = (self.rate.f32(), period(self.rate) as f32);
        self.aim = hz.map(|hz| {
            let f = (hz / own).clamp(20. / own, HIGHEST / own);
            dsp::comb_delay(f, self.damp).clamp(3., most)
        });
        if self.fresh {
            (self.late, self.fresh) = (self.aim, false);
        }
    }
    /// The filtered echo, and the plain one, of what `feed` makes of them.
    #[inline]
    fn run(&mut self, x: [f32; 2], back: f32) -> [[f32; 2]; 2] {
        let mut out = [[0.; 2]; 2];
        let mut put = [0.; 2];
        for ch in 0..2 {
            self.late[ch] += (self.aim[ch] - self.late[ch]) * self.glide;
            if (self.aim[ch] - self.late[ch]).abs() < 1e-3 {
                self.late[ch] = self.aim[ch];
            }
            let y = self.tape.read(self.late[ch], ch);
            self.dull[ch] = flush(self.dull[ch] + (y - self.dull[ch]) * self.damp);
            put[ch] = (x[ch] + back * self.dull[ch]).clamp(-64., 64.);
            out[0][ch] = put[ch];
            out[1][ch] = y;
        }
        self.tape.write(put);
        out
    }
}
/// The pitch a comb is tuned to.
pub(super) fn pitch(p: &[f32], played: u8) -> f32 {
    let key = match choice(p[1]) {
        0 => return p[2] * (p[4] / 1200.).xexp2(),
        2 if played > 0 => played as f32,
        _ => p[3],
    };
    440. * ((key - 69. + p[4] / 100.) / 12.).xexp2()
}
pub(super) struct Comb {
    echo: Loop,
    played: u8,
}
impl Comb {
    pub fn new(rate: Rate) -> Self {
        Self {
            echo: Loop::new(rate),
            played: 0,
        }
    }
}
impl Device for Comb {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        let hz = pitch(p, self.played);
        let apart = (p[8] / 2400.).xexp2();
        self.echo.tune([hz / apart, hz * apart], p[7]);
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let [mut y, late] = self.echo.run([f[0], f[1]], p.get(5, i));
            let (ahead, output) = (p.get(6, i), p.amp(9, i));
            for ch in 0..2 {
                y[ch] += ahead * late[ch];
                f[ch] = y[ch] * output;
            }
        }
        self.played = cue.keys().last;
    }
}
/// Gain of the comb in decibels at a frequency.
pub(super) fn comb_db(p: &[f32], hz: f64, rate: Rate) -> f64 {
    let own = pitch(p, 0) as f64;
    let damp = 1. - 0.95 * p[7] as f64;
    comb_gain(own, hz, [p[5] as f64, p[6] as f64, damp], rate)
}
/// `back` and `ahead` are what goes back and forwards, `damp` the filter in the
/// loop as it is at the rate of files.
fn comb_gain(own: f64, hz: f64, [back, ahead, damp]: [f64; 3], rate: Rate) -> f64 {
    let damp = rate.eased(damp);
    let rate = rate.f64();
    let w = std::f64::consts::TAU * hz / rate;
    let late = dsp::comb_delay((own / rate) as f32, damp as f32) as f64;
    let turn = |x: f64| ((w * x).xcos(), -(w * x).xsin());
    let (ec, es) = turn(late);
    // The filter in the loop: damp / (1 - (1 - damp) / z).
    let (zc, zs) = turn(1.);
    let (dr, di) = (1. - (1. - damp) * zc, -(1. - damp) * zs);
    let size = dr * dr + di * di;
    let (fr, fi) = (damp * dr / size, -damp * di / size);
    let (lr, li) = (ec * fr - es * fi, ec * fi + es * fr);
    let top = (1. + ahead * ec).xhypot(ahead * es);
    let bottom = (1. - back * lr).xhypot(back * li);
    20. * (top / bottom.max(1e-9)).max(1e-6).xlog10()
}

/// Sharpness of a filter at a resonance from 0 to 1.
fn sharp(resonance: f32) -> f64 {
    0.5 * 40f64.xpowf(resonance.clamp(0., 1.) as f64)
}
/// One filter of the pair in one shape.
struct Single {
    kind: usize,
    cells: [Cell; 2],
    ladder: Core,
    echo: Loop,
    rough: [(Side, Tune); 2],
    rate: Rate,
    pace: rough::Pace,
}
impl Single {
    fn new(rate: Rate) -> Self {
        let pace = rough::Pace::at(rate);
        Self {
            kind: 0,
            cells: Default::default(),
            ladder: Core::default(),
            echo: Loop::new(rate),
            rough: [(); 2].map(|()| (Side::new(), Tune::new(MODELS[0], 0.1, 0., 0., pace))),
            rate,
            pace,
        }
    }
    /// Start over in another shape, without a trace of the old one.
    fn turn_into(&mut self, kind: usize) {
        self.kind = kind;
        self.cells = Default::default();
        self.ladder = Core::default();
        self.echo.fresh = true;
        self.echo.dull = [0.; 2];
        self.echo.tape.clear();
        self.rough.iter_mut().for_each(|r| r.0.clear());
    }
    fn tune(&mut self, hz: [f32; 2], resonance: f32, edge: f32) {
        match self.kind {
            0 => {}
            5 => self.echo.tune(hz.map(|hz| hz.min(5000.)), 0.1),
            6 => (0..2).for_each(|ch| self.ladder.tune(self.rate, ch, hz[ch], resonance)),
            kind if kind >= TYPES.len() => {
                let (model, edge) = (MODELS[kind - TYPES.len()], edged(kind, edge));
                for ((_, tune), hz) in self.rough.iter_mut().zip(hz) {
                    let g = rough::place(hz, self.rate.f32());
                    *tune = Tune::new(model, g, resonance, edge, self.pace);
                }
            }
            kind => {
                for (cell, hz) in self.cells.iter_mut().zip(hz) {
                    cell.pass(self.rate, kind - 1, hz as f64, sharp(resonance));
                }
            }
        }
    }
    #[inline]
    fn run(&mut self, x: [f32; 2], t: f32, resonance: f32) -> [f32; 2] {
        match self.kind {
            0 => x,
            5 => {
                let back = resonance * 0.98;
                // As loud at its peaks as without.
                self.echo.run(x, back)[0].map(|y| y * (1. - back * 0.8))
            }
            6 => [0, 1].map(|ch| dsp::ladder_out(0, self.ladder.run(ch, t, x[ch]))),
            kind if kind >= TYPES.len() => [0, 1].map(|ch| {
                let (side, tune) = &mut self.rough[ch];
                side.run(tune, x[ch])
            }),
            _ => [0, 1].map(|ch| self.cells[ch].run(ch, x[ch] as f64) as f32),
        }
    }
    fn rest(&mut self) {
        self.cells.iter_mut().for_each(Cell::rest);
        self.ladder.rest();
    }
}
/// A filter of the pair with the one it takes over from.
struct Slot {
    units: [Single; 2],
    fade: f32,
    step: f32,
}
impl Slot {
    fn new(rate: Rate) -> Self {
        Self {
            units: [Single::new(rate), Single::new(rate)],
            fade: 1.,
            step: 1. / (0.012 * rate.f32()),
        }
    }
    fn tick(&mut self, kind: usize, hz: [f32; 2], [resonance, edge]: [f32; 2], fresh: bool) {
        if fresh {
            self.units[0].turn_into(kind);
        } else if kind != self.units[0].kind && self.fade >= 1. {
            self.units.swap(0, 1);
            self.units[0].turn_into(kind);
            self.fade = 0.;
        }
        self.units[0].tune(hz, resonance, edge);
        if self.fade < 1. {
            self.units[1].tune(hz, resonance, edge);
        }
    }
    #[inline]
    fn run(&mut self, x: [f32; 2], t: f32, resonance: f32, drive: f32) -> [f32; 2] {
        // Below three decibels the shaper comes in by and by.
        let x = if drive > 0. {
            let gain = amp(drive);
            let share = (drive / 3.).min(1.);
            x.map(|x| x + ((x * gain).xtanh() / gain.sqrt() - x) * share)
        } else {
            x
        };
        let mut y = self.units[0].run(x, t, resonance);
        if self.fade < 1. {
            let old = self.units[1].run(x, t, resonance);
            for (y, old) in y.iter_mut().zip(old) {
                *y = old + (*y - old) * self.fade;
            }
            self.fade = (self.fade + self.step).min(1.);
        }
        y
    }
}
pub(super) struct Pair {
    slots: [Slot; 2],
    moves: Moves,
    press: Press,
    shown: [f32; 2],
    fresh: bool,
}
impl Pair {
    pub fn new(rate: Rate) -> Self {
        Self {
            slots: [Slot::new(rate), Slot::new(rate)],
            moves: Moves::new(Kind::FilterPair),
            press: Press::new(rate),
            shown: [0.; 2],
            fresh: true,
        }
    }
}
impl Device for Pair {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        self.moves.tick(p, t);
        let stereo = p[self.moves.at + 6];
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let q = &p[HEAD + i * EACH..][..EACH];
            let hz = [0, 1].map(|ch| {
                let far = self.moves.octaves(stereo, ch, [q[4], q[5], q[6]]);
                moved(q[1], far + p[2])
            });
            self.shown[i] = hz[0];
            slot.tick(sort(p, i), hz, [q[2], p[character(i) + 1]], self.fresh);
        }
        self.fresh = false;
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        self.moves.hear(p, buf, cue);
        let last = self.moves.at + 7;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let t = (p.at + i + 1) as f32 / TICK as f32;
            self.press.step(&p.to[last + 1..]);
            let push = p.get(last + 2, i);
            let x = self.press.at(0, [f[0], f[1]], push);
            let [q, r] = [0, 1].map(|n| {
                let at = HEAD + n * EACH;
                (p.get(at + 2, i), p.get(at + 3, i))
            });
            let beside = p.get(1, i);
            let [a, b] = &mut self.slots;
            let first = a.run(x, t, q.0, q.1);
            let first = self.press.at(1, first, push);
            // What the second hears goes from the first one's sound to the
            // input, while the first comes in beside it.
            let next = [0, 1].map(|ch| first[ch] + (x[ch] - first[ch]) * beside);
            let second = b.run(next, t, r.0, r.1);
            let output = p.amp(last, i);
            let both = [0, 1].map(|ch| second[ch] + first[ch] * beside);
            let both = self.press.at(2, both, push);
            for ch in 0..2 {
                f[ch] = both[ch] * output;
            }
        }
        for unit in self.slots.iter_mut().flat_map(|s| &mut s.units) {
            unit.rest();
        }
    }
    fn show(&mut self, tap: &Tap) {
        tap.level(0, self.moves.level);
        tap.level(1, self.shown[0]);
        tap.level(2, self.shown[1]);
    }
}
/// Response of one filter as a complex number, for the pictures.
type Turned = (f64, f64);
/// A ladder whose loop is not driven, from its stages in frequency.
pub(super) fn ladder_at(hz: f64, cut: f32, resonance: f32, mode: usize, rate: Rate) -> Turned {
    let g = dsp::warp(cut / rate.f32()) as f64;
    let t = (std::f64::consts::PI * hz.min(rate.top()) / rate.f64()).xtan() / g;
    let k = (dsp::LADDER_LOOP * resonance.clamp(0., 1.)) as f64;
    // One stage is 1 / (1 + jt).
    let size = 1. + t * t;
    let one = (1. / size, -t / size);
    let mul = |a: Turned, b: Turned| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let two = mul(one, one);
    let (three, four) = (mul(two, one), mul(two, two));
    let taps = [(1., 0.), one, two, three, four];
    let weights: [f64; 5] = match mode {
        0 => [0., 0., 0., 0., 1.],
        1 => [0., 0., 1., 0., 0.],
        2 => [0., 0., 4., -8., 4.],
        _ => [1., -4., 6., -4., 1.],
    };
    let sum = taps
        .iter()
        .zip(weights)
        .fold((0., 0.), |s, (t, w)| (s.0 + t.0 * w, s.1 + t.1 * w));
    let (dr, di) = (1. + k * four.0, k * four.1);
    let size = (dr * dr + di * di).max(1e-12);
    let top = mul(sum, (dr / size, -di / size));
    (top.0 * (1. + 0.4 * k), top.1 * (1. + 0.4 * k))
}
/// The second order shapes of the pair.
fn cell_at(kind: usize, hz: f64, cut: f32, resonance: f32, rate: Rate) -> Turned {
    let warp = |hz: f64| (std::f64::consts::PI * hz.min(rate.top()) / rate.f64()).xtan();
    let t = warp(hz) / warp(cut.min(20_000.) as f64);
    let k = 1. / sharp(resonance);
    let (dr, di) = (1. - t * t, k * t);
    let (nr, ni) = match kind {
        1 => (1., 0.),
        2 => (-t * t, 0.),
        3 => (0., k * t),
        _ => (1. - t * t, 0.),
    };
    let size = (dr * dr + di * di).max(1e-12);
    ((nr * dr + ni * di) / size, (ni * dr - nr * di) / size)
}
/// Gain of both filters together in decibels, where they rest. The combs and
/// the three characters are a little late, which is left out side by side.
pub(super) fn pair_db(p: &[f32], hz: f64, rate: Rate) -> f64 {
    let one = |i: usize| -> Turned {
        let q = &p[HEAD + i * EACH..][..EACH];
        let cut = moved(q[1], p[2]);
        match sort(p, i) {
            0 => (1., 0.),
            5 => {
                let back = q[2] as f64 * 0.98;
                let cut = cut.min(5000.) as f64;
                let db = comb_gain(cut, hz, [back, 0., 0.905], rate);
                (10f64.xpowf(db / 20.) * (1. - back * 0.8), 0.)
            }
            6 => ladder_at(hz, cut, q[2], 0, rate),
            kind if kind >= TYPES.len() => {
                let set = [cut, q[2], edged(kind, p[character(i) + 1])];
                let model = MODELS[kind - TYPES.len()];
                rough::response(model, hz as f32, set, rate).map(f64::from).into()
            }
            kind => cell_at(kind, hz, cut, q[2], rate),
        }
    };
    let (a, b, side) = (one(0), one(1), p[1] as f64);
    let mul = |a: Turned, b: Turned| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let next = (a.0 + (1. - a.0) * side, a.1 - a.1 * side);
    let y = mul(next, b);
    let y = (y.0 + a.0 * side, y.1 + a.1 * side);
    20. * y.0.xhypot(y.1).max(1e-6).xlog10()
}
