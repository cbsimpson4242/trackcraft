// SPDX-License-Identifier: GPL-3.0-or-later
//! Prepared runtime of a patch: voices, the order of work, signals on their way
//! between nodes, and the change from one version of a patch to the next.
//!
//! Nodes run for up to `N` frames at a time, one after the other. Those that
//! belong to a loop take turns for every frame. All results are functions of
//! the frame, never of how the host cut its blocks.
use super::{
    dsp::{amp, random, Rates},
    kinds::Normal,
    run::{self, Cell, Space},
    spec::Spec,
    tap::{Probe, Tap},
    *,
};
use crate::audio::exact::Exact;
use crate::session::{rate::Rate, Bpm, Section};
use crate::{
    audio::{
        automation::{Line, Param, Visit, TICK},
        even,
        modulation::follow::Ear,
        notes,
    },
    session::key::Key,
};
use rtrb::Producer;
use std::sync::Arc;

/// A module whose value somebody outside of the patch reads, with its place.
struct Offer {
    node: Option<u16>,
    at: Option<usize>,
    ear: Arc<Ear>,
}

/// About +48 dBFS. Keeps extreme gain stages finite.
pub(super) const RAIL: f32 = 256.;
pub(super) const GATE: f32 = 0.5;
/// Frames worked on at once.
pub(super) const N: usize = 32;
pub(super) type Buf = [f32; N];
pub(super) type Frame = [f32; 2];
/// Frames, at the rate of files, over which a new version of a patch takes over.
const FADE: usize = 480;
/// Most frames of a block for which that works.
const BLOCK: usize = 512;
/// Frames, at the rate of files, that a setting takes to a value sent while
/// playing.
const GLIDE: usize = 240;
/// Frames a held note takes to the next point of a curve, which is as far apart
/// as they come at any rate.
const SMOOTH: usize = 64;
/// Movements of notes that one block may carry.
const MOVES: usize = 4096;
/// Movements of controllers that one block may carry.
const DIALS: usize = 512;
/// Settings of one node that may move at the same time.
const GLIDES: usize = 4;

#[inline(always)]
pub(super) fn safe(x: f32) -> f32 {
    // One bad sample must not poison recursive state.
    if x.abs() <= f32::MAX {
        x.clamp(-RAIL, RAIL)
    } else {
        0.
    }
}
/// The first release's time constant: all but 1/10000 of the way in `ms`.
pub(super) fn reach(ms: f32, rate: f32) -> f32 {
    1. - (-9.21 / (ms.max(0.02) * rate / 1000.)).xexp()
}
/// A setting as the node uses it: levels as gains and times as frames, or as
/// coefficients in modules of the first release.
pub(super) fn prepared(kind: Kind, s: &Spec, v: f32, rate: f32) -> f32 {
    match (kind, s.unit) {
        (Kind::Drive | Kind::Shape, Unit::Db) if s.name == "Drive" => v,
        (Kind::Envelope, _) if s.name == "Attack" => 1000. / (v * rate),
        (Kind::Delay, Unit::Ms) => v * rate / 1000.,
        (_, Unit::Db) => amp(v),
        (k, Unit::Ms) if k.legacy() => reach(v, rate),
        (_, Unit::Ms) => v * rate / 1000.,
        _ => v,
    }
}
/// Bytes of delay lines and recordings in a patch.
pub(super) fn memory(p: &Patch, voiced: &[bool]) -> usize {
    let node = |(n, voiced): (&Node, &bool)| {
        let slots = if *voiced { p.slots() } else { 1 };
        Space::bytes(n, slots, p.oversample as usize) + n.sample.as_ref().map_or(0, |s| s.bytes())
    };
    p.nodes.iter().zip(voiced).map(node).sum()
}

struct Wire {
    /// Where the source's signals begin, and how many each voice has.
    base: usize,
    width: usize,
    voiced: bool,
    mono: bool,
    input: usize,
    amount: f32,
    late: bool,
}
#[derive(Clone, Copy, Default)]
struct Glide {
    param: usize,
    to: f32,
    step: f32,
    left: usize,
}
/// An automated setting of one node. Whole numbers and choices change at once,
/// the rest in straight lines from one tick to the next.
struct Moving {
    param: usize,
    line: Line,
    whole: bool,
    /// Added on every frame until the end of the tick.
    step: f32,
    to: f32,
}
/// A prepared node.
pub(super) struct Proc {
    pub id: u16,
    pub kind: Kind,
    pub on: bool,
    /// Takes its root and scale from the project.
    pub tonal: bool,
    pub voiced: bool,
    /// A released voice waits for this envelope.
    keeps: bool,
    /// Works on both sides. Otherwise the left one stands for both.
    pub stereo: bool,
    pub seed: u64,
    pub p: Box<[f32]>,
    /// In order of their inputs.
    wires: Vec<Wire>,
    /// Inputs and outputs in use.
    pub patched: u32,
    pub used: u32,
    normals: Vec<Normal>,
    base: usize,
    /// Signals each voice puts out, two for every output.
    width: usize,
    /// Outputs that are the same on both sides.
    flat: u32,
    follows: bool,
    pub cells: Vec<Cell>,
    pub space: Space,
    pub fixed: run::Fixed,
    pub sample: Option<Sample>,
    /// Its own wavetable.
    pub table: Option<std::sync::Arc<dsp::Table>>,
    glides: [Glide; GLIDES],
    gliding: usize,
    moving: Vec<Moving>,
    /// Its gate can only be that of the note.
    pub keyed: bool,
    /// The proc whose delay line or recording it reads.
    tape: Option<usize>,
    /// The large picture that it writes.
    picture: Option<usize>,
    /// Notes and controllers it has sent. Without room it sends none.
    pub said: Vec<Said>,
    probe: Probe,
    /// Which of the sources outside of the patch it hears.
    side: Option<usize>,
    /// What it needs to reach out of the computer.
    gear: Option<Box<gear::Gear>>,
}
/// The keys of a project, by the frame from which each holds.
pub type Keys = std::sync::Arc<[(u64, Option<Key>)]>;
/// Room for what one node sends between two looks.
pub(super) const SAID: usize = 1024;
/// What a node sends to whoever hosts the patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Saying {
    /// Pitch in cents from the key, pressure, timbre, gain and pan.
    On {
        key: u8,
        velocity: u8,
        channel: u8,
        feel: [f32; 5],
        /// The key that is played, where this note lasts just as long.
        follows: Option<u8>,
    },
    Off,
    /// A lane of a note that sounds has moved, by its place in `Lane::ALL`.
    Move {
        lane: u8,
        value: f32,
    },
    Control {
        channel: u8,
        cc: u8,
        value: u8,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    /// Timeline frame.
    pub at: u64,
    pub node: u16,
    pub slot: u8,
    pub what: Saying,
}
/// What the keys and controllers do now, for modules that look beyond their
/// own note. Channels count from zero.
#[derive(Clone)]
pub(super) struct Board {
    /// Zero while the key is up.
    pub velocity: [u8; 128],
    pub channel: [u8; 128],
    /// Channel of the next note on a key.
    next: [u8; 128],
    /// The last value of every controller: on any channel, then on each.
    pub control: [[u8; 128]; 17],
    /// The key of the project.
    pub tonal: Option<Key>,
}
impl Board {
    pub(super) const NEW: Self = Self {
        velocity: [0; 128],
        channel: [0; 128],
        next: [0; 128],
        control: [[0; 128]; 17],
        tonal: None,
    };
}
impl Proc {
    fn reset(&mut self) {
        self.cells.fill(Cell::NEW);
        self.space.reset();
        self.gear.iter_mut().for_each(|g| g.reset());
    }
    /// Move a setting towards a new value without a step.
    fn turn(&mut self, param: usize, to: f32, frames: usize) {
        let whole = self.kind.info().params[param].whole();
        let at = self.glides[..self.gliding]
            .iter()
            .position(|g| g.param == param);
        if whole || at.is_none() && self.gliding == GLIDES {
            self.p[param] = to;
            return self.touched();
        }
        let at = at.unwrap_or_else(|| {
            self.gliding += 1;
            self.gliding - 1
        });
        self.glides[at] = Glide {
            param,
            to,
            step: (to - self.p[param]) / frames as f32,
            left: frames,
        };
    }
    /// One frame further on the way.
    fn step(&mut self) {
        let mut i = 0;
        while i < self.gliding {
            let g = &mut self.glides[i];
            g.left -= 1;
            if g.left == 0 {
                self.p[g.param] = g.to;
                self.gliding -= 1;
                self.glides[i] = self.glides[self.gliding];
            } else {
                self.p[g.param] += g.step;
                i += 1;
            }
        }
        self.touched();
    }
    /// Whether its curves leave nothing alone for the frames at hand.
    fn led(&self) -> bool {
        self.moving.iter().any(|m| m.whole || m.step != 0.)
    }
    /// Look at the curves once for every tick, on its first frame.
    fn aim(&mut self, frame: u64, first: bool, jumped: bool, rate: f32) {
        let specs = self.kind.info().params;
        for m in self.moving.iter_mut().filter(|m| !m.whole) {
            let (spec, p) = (&specs[m.param], &mut self.p[m.param]);
            if !jumped {
                *p = m.to;
            }
            let end = frame | (TICK - 1);
            m.to = prepared(self.kind, spec, spec.value(m.line.at(end)), rate);
            if first {
                *p = m.to;
            }
            m.step = (m.to - *p) / (end - frame + 1) as f32;
        }
        self.touched();
    }
    /// Move automated settings to where they belong on this frame, or part of
    /// one.
    fn lead(&mut self, now: &Now, i: usize, rate: f32) {
        let specs = self.kind.info().params;
        for m in &mut self.moving {
            let p = &mut self.p[m.param];
            if !m.whole {
                *p += m.step * now.part as f32;
            } else if i.is_multiple_of(1 << now.shift) {
                let spec = &specs[m.param];
                let v = spec.value(m.line.at(now.moment(i)));
                *p = prepared(self.kind, spec, v, rate);
            }
        }
    }
    /// The first release's filter works out its coefficients for a new key
    /// only.
    fn touched(&mut self) {
        if self.kind == Kind::Filter {
            self.cells.iter_mut().for_each(|c| c.key[0] = f32::NAN);
        }
    }
    /// Whether this envelope holds a released voice.
    fn releasing(&self, slot: usize) -> bool {
        self.voiced && self.on && self.cells[slot].releasing(self.kind)
    }
}

/// What a note says beyond its key and velocity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// Octaves away from the key, and how many more the note slides.
    pub bend: f32,
    pub slide: f32,
    /// Where pressure is at the end of the slide. Timbre is there from the start.
    pub pressure: f32,
    pub timbre: f32,
    pub pan: f32,
    /// The two that make up pressure: what the note adds to its level, and how
    /// hard its key is leaned on.
    pub level: f32,
    pub touch: f32,
    /// Frames the slide takes.
    pub frames: f32,
}

impl Touch {
    /// From a note in the piano roll, whose slide takes so many frames. Both the
    /// level a note reaches and how hard its key is leaned on are pressure.
    pub fn of(e: crate::session::sequence::Expression, frames: u64) -> Self {
        Self {
            bend: e.cents as f32 / 1200.,
            slide: e.slide as f32 / 1200.,
            pressure: (e.pressure as f32 + e.touch as f32).clamp(-100., 100.) / 100.,
            timbre: e.timbre as f32 / 100.,
            pan: e.pan as f32 / 100.,
            level: e.pressure as f32 / 100.,
            touch: e.touch as f32 / 100.,
            frames: frames as f32,
        }
    }
}

/// Semitones, pressure, timbre, gain and pan of a note that has no curves.
const STILL: [f32; 5] = [0., 0., 0., 1., 0.];
/// Where the curves of a held note are. They move in straight lines from one
/// point to the next.
#[derive(Clone, Copy)]
struct Feel {
    now: [f32; 5],
    to: [f32; 5],
    left: [u16; 5],
    /// Lanes that have a curve, as bits. The note's own settings stand for the
    /// others.
    bent: u8,
}
impl Feel {
    const NONE: Self = Self {
        now: STILL,
        to: STILL,
        left: [0; 5],
        bent: 0,
    };
    fn head(&mut self, lane: usize, value: f32, frames: usize) {
        (self.to[lane], self.left[lane]) = (value, frames as u16);
        if frames == 0 {
            self.now[lane] = value;
        }
        self.bent |= 1 << lane;
    }
    /// One frame further.
    fn step(&mut self) {
        for k in 0..5 {
            if self.left[k] > 0 {
                self.now[k] += (self.to[k] - self.now[k]) / self.left[k] as f32;
                self.left[k] -= 1;
            }
        }
    }
}
impl Default for Feel {
    fn default() -> Self {
        Self::NONE
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    active: bool,
    gate: bool,
    /// The gate closes for one frame so envelopes start over.
    again: bool,
    /// Fading out; nothing but a new note brings it back.
    ending: bool,
    key: u8,
    velocity: f32,
    release: f32,
    random: f32,
    pitch: f32,
    target: f32,
    life: f32,
    serial: u64,
    /// Which copy of the stack it is, and what that means.
    copy: u8,
    offset: f32,
    gain: Frame,
    touch: Touch,
    channel: u8,
    feel: Feel,
    /// Frames since the note started.
    age: f32,
}
/// A voice's signals for the frames at hand.
#[derive(Clone)]
pub(super) struct Lane {
    pub pitch: Buf,
    pub gate: Buf,
    life: Buf,
    /// The gate of the note is open at the end.
    pub open: bool,
    /// Pitch, pressure, timbre and pan of the note.
    pub touch: [Buf; 4],
    /// The level that the note is set to, and how hard its key is leaned on.
    pub lean: [Buf; 2],
    /// Level and place that curves give to the whole voice, if they do.
    shaped: bool,
    level: Buf,
    sides: [Buf; 2],
    pub velocity: f32,
    pub release: f32,
    pub random: f32,
    pub number: f32,
    pub place: f32,
    /// Its place in the stack as a number, and how many there are.
    pub copy: usize,
    pub copies: usize,
    pub channel: u8,
    pub key: u8,
    /// Level that a curve gives the note.
    pub gain: Buf,
    /// Only fading out.
    pub over: bool,
}
impl Lane {
    pub(super) const SILENT: Self = Self {
        pitch: [0.; N],
        gate: [0.; N],
        life: [0.; N],
        open: false,
        touch: [[0.; N]; 4],
        lean: [[1.; N], [0.; N]],
        shaped: false,
        level: [1.; N],
        sides: [[1.; N]; 2],
        velocity: 0.,
        release: 0.,
        random: 0.,
        number: 0.,
        place: 0.,
        copy: 0,
        copies: 1,
        channel: 0,
        key: 0,
        gain: [1.; N],
        over: true,
    };
}

/// What every node may read about the frames at hand.
#[derive(Clone, Copy)]
pub(super) struct Now {
    /// That of the timeline.
    pub rate: Rate,
    /// Timeline frame of the first.
    frame: u64,
    start: f64,
    /// Frames of the timeline for each sample.
    part: f64,
    /// Doublings of the rate.
    shift: u32,
    /// The part of the song that plays, and it once more as it is around here.
    section: Section,
    bpm: Bpm,
    /// Beats at frame `origin.1`.
    origin: (f64, f64),
    /// Beats in a bar, and the number of bars at `origin`.
    meter: f64,
    bar: f64,
    /// Beats per frame of the timeline.
    pub tempo: f64,
    /// Samples since playback began or jumped.
    pub since: u64,
}
impl Now {
    fn stand(&mut self, s: Section) {
        self.bpm = s.bpm;
        self.origin = (s.beats, s.frame as f64);
        self.meter = s.measure();
        self.bar = s.bar.saturating_sub(1) as f64 + s.lead / self.meter;
    }
    /// Go on at a frame, which changes nothing where the tempo stands still.
    fn turn(&mut self, frame: u64) {
        if !self.section.steady() || self.section.exact != self.section.frame as f64 {
            // The same for every way to divide the time around it.
            let s = self
                .section
                .here((frame - frame % N as u64).max(self.section.frame));
            self.stand(s);
            self.pace();
        }
    }
    fn pace(&mut self) {
        self.tempo = self.bpm.f64() / (60. * self.rate.f64());
    }
    /// For a voice that is on its own, so many frames after it began.
    pub(super) fn alone(frame: u64, rate: Rate) -> Self {
        Self {
            rate,
            frame,
            start: frame as f64,
            part: 1.,
            shift: 0,
            section: Section::default(),
            bpm: Bpm::whole(120),
            origin: (0., 0.),
            meter: 4.,
            bar: 0.,
            tempo: 0.,
            since: frame,
        }
    }
    /// A number that no other sample has.
    #[inline(always)]
    pub fn tick(&self, i: usize) -> u64 {
        (self.frame << self.shift).wrapping_add(i as u64)
    }
    /// The timeline frame a sample belongs to, whatever the rate.
    pub fn moment(&self, i: usize) -> u64 {
        self.frame.wrapping_add((i >> self.shift) as u64)
    }
    /// What random choices at a sample go by: the frame of files of that moment,
    /// or a project would play something else at another rate.
    pub fn draw(&self, i: usize) -> u64 {
        self.rate.due(self.moment(i))
    }
    /// Timeline position in frames.
    #[inline(always)]
    pub fn at(&self, i: usize) -> f64 {
        self.start + i as f64 * self.part
    }
    #[inline(always)]
    pub fn beat(&self, i: usize) -> f64 {
        self.origin.0 + (self.at(i) - self.origin.1) * self.tempo
    }
    pub fn bars(&self, i: usize) -> f64 {
        self.bar + (self.beat(i) - self.origin.0) / self.meter
    }
    /// Samples per frame of the timeline.
    pub fn times(&self) -> f64 {
        (1u32 << self.shift) as f64
    }
    /// Noise from sample `from` on. Its numbers go by their place in the song.
    pub fn noise(&self, from: usize, out: &mut [f32], seed: u64) {
        even::stretch(self.rate, self.tick(from), out, |k| dsp::random(seed, k));
    }
    /// Samples for each frame at the rate of files.
    pub fn long(&self) -> f64 {
        self.times() * self.rate.times()
    }
}

/// Everything a node hears for frames `a..b`.
pub(super) struct Io<'a> {
    pub x: &'a [[Buf; 2]; MAX_INS],
    pub on: u32,
    pub a: usize,
    pub b: usize,
    pub chans: usize,
    pub slot: usize,
    pub lane: &'a Lane,
    pub now: &'a Now,
    pub audio: &'a [Buf; 2],
    /// What it hears of others.
    pub key: Option<&'a [Buf; 2]>,
    pub board: &'a Board,
    pub rate: f32,
}

/// Prepared patch for one track.
pub struct Engine {
    /// That of the timeline. Modules run at `times` as much.
    rate: Rate,
    active: bool,
    procs: Vec<Proc>,
    /// Ranges of `procs`, and whether their nodes take turns frame by frame.
    groups: Vec<(usize, usize, bool)>,
    /// Audio outputs in the order they add up.
    ends: Vec<usize>,
    /// Latest signals: for each node, for each voice, for each output, left
    /// and right.
    outs: Vec<Buf>,
    ins: Box<[[Buf; 2]; MAX_INS]>,
    voices: Vec<Voice>,
    lanes: Vec<Lane>,
    silent: Box<Lane>,
    /// Active voices.
    live: Vec<usize>,
    /// Voices without their copies.
    poly: usize,
    stack: usize,
    /// One voice that is not struck again while a key is down.
    legato: bool,
    /// One envelope alone ends the voices, and at once.
    closer: Option<u16>,
    glide: f32,
    detune: f32,
    spread: f32,
    /// Press order of the held keys, zero when up.
    held: [u64; 128],
    serial: u64,
    last: Option<f32>,
    /// What the next notes say, by key.
    touches: [Touch; 128],
    /// Some node reads them.
    touchy: bool,
    /// Movements of notes in the next block, and where they are for every key.
    moved: Vec<notes::Touch>,
    feels: [[f32; 5]; 128],
    bent: [u8; 128],
    /// Lanes that the patch takes from its Expression nodes, as bits. They are
    /// left to it. Of the others, pitch moves the note, and pressure, gain and
    /// pan set the level of its voices.
    own: u8,
    now: Now,
    /// Frames in the last run, for signals that arrive late.
    before: usize,
    times: usize,
    rates: Option<Box<[Rates; 2]>>,
    listens: bool,
    audio: Box<[Buf; 2]>,
    /// What modules hear of others, each source once.
    pub(super) sides: Vec<sides::Side>,
    board: Box<Board>,
    /// The keys of the project, for the modules that follow them.
    keys: Keys,
    /// Controllers that arrive in the next block: offset, channel, number and
    /// value.
    dials: Vec<(u16, u8, u8, u8)>,
    tap: Option<(Arc<Tap>, usize)>,
    /// The version before this one, on its way out.
    old: Option<Box<Engine>>,
    /// Who reads the values that it offers.
    offers: Vec<Offer>,
    fade: usize,
    spare: Vec<f32>,
    trash: Option<Producer<Box<Engine>>>,
    /// Next frame expected, once running. Only kept while anything moves.
    next: Option<u64>,
    moves: bool,
    /// It only sends to gear, so what comes in goes on as it is.
    passes: bool,
    /// Where it is connected.
    place: Option<gear::Place>,
}

/// Groups of nodes that hear each other, sources first.
fn groups(count: usize, plan: &Plan) -> Vec<(Vec<usize>, bool)> {
    let mut next = vec![vec![]; count];
    let mut alone = vec![true; count];
    for l in &plan.links {
        next[l.from].push(l.to);
        if l.late {
            // A late signal has to be read before it is written again.
            next[l.to].push(l.from);
            alone[l.to] &= l.from != l.to;
        }
    }
    // Tarjan's strongly connected components.
    struct Search<'a> {
        next: &'a [Vec<usize>],
        seen: Vec<usize>,
        low: Vec<usize>,
        stack: Vec<usize>,
        on: Vec<bool>,
        count: usize,
        out: Vec<Vec<usize>>,
    }
    impl Search<'_> {
        fn visit(&mut self, i: usize) {
            self.count += 1;
            (self.seen[i], self.low[i]) = (self.count, self.count);
            self.stack.push(i);
            self.on[i] = true;
            for k in 0..self.next[i].len() {
                let j = self.next[i][k];
                if self.seen[j] == 0 {
                    self.visit(j);
                    self.low[i] = self.low[i].min(self.low[j]);
                } else if self.on[j] {
                    self.low[i] = self.low[i].min(self.seen[j]);
                }
            }
            if self.low[i] == self.seen[i] {
                let at = self.stack.iter().rposition(|&j| j == i).unwrap_or(0);
                let group = self.stack.split_off(at);
                group.iter().for_each(|&j| self.on[j] = false);
                self.out.push(group);
            }
        }
    }
    let mut s = Search {
        next: &next,
        seen: vec![0; count],
        low: vec![0; count],
        stack: vec![],
        on: vec![false; count],
        count: 0,
        out: vec![],
    };
    for &i in &plan.order {
        if s.seen[i] == 0 {
            s.visit(i);
        }
    }
    let mut place = vec![0; count];
    for (k, &i) in plan.order.iter().enumerate() {
        place[i] = k;
    }
    let done = s.out.into_iter().rev();
    done.map(|mut g| {
        g.sort_by_key(|&i| place[i]);
        let looped = g.len() > 1 || !alone[g[0]];
        (g, looped)
    })
    .collect()
}
/// By node position, whether it has to work on both sides.
fn sides(p: &Patch, plan: &Plan, voiced: &[bool], pans: bool) -> Vec<bool> {
    // Copies of a wide stack and notes with a curve of pan are placed where
    // voices are summed.
    let spread = p.stack > 1 && p.spread > 0. || pans;
    let mut out: Vec<bool> = p
        .nodes
        .iter()
        .map(|n| match n.kind {
            Kind::Sample => n.sample.as_ref().is_some_and(|s| s.sides()),
            Kind::Colour => n.params[2] == 0.,
            _ if n.lines() > 1 => true,
            Kind::HzToPitch | Kind::PitchToHz => n.params[1] != 0.,
            k => k.stereo(),
        })
        .collect();
    loop {
        let mut again = false;
        for l in &plan.links {
            let panned = spread && voiced[l.from] && !voiced[l.to];
            let wide = panned || out[l.from] && !p.nodes[l.from].kind.flat(l.output);
            if wide && !out[l.to] && !p.nodes[l.to].kind.left_only() {
                (out[l.to], again) = (true, true);
            }
        }
        if !again {
            return out;
        }
    }
}

impl Engine {
    #[cfg(test)]
    pub fn new(patch: &Patch, bpm: impl Into<Bpm>) -> Result<Self> {
        Self::wide(patch, bpm, Rate::FILE, false)
    }
    /// `pans` makes room for notes that move from side to side, which costs
    /// work and changes nothing for others.
    pub fn wide(patch: &Patch, bpm: impl Into<Bpm>, rate: Rate, pans: bool) -> Result<Self> {
        let active = patch.active() || patch.reaches();
        Self::build(patch, (bpm.into(), rate), pans, active)
    }
    /// As a note effect, which takes notes and gives other ones. See `said`.
    pub fn speaking(patch: &Patch, bpm: impl Into<Bpm>, rate: Rate) -> Result<Self> {
        let mut out = Self::build(patch, (bpm.into(), rate), false, patch.speaks())?;
        for p in out.procs.iter_mut().filter(|p| p.kind.speaks()) {
            p.said = Vec::with_capacity(SAID);
        }
        Ok(out)
    }
    fn build(
        patch: &Patch,
        (bpm, own): (Bpm, Rate),
        pans: bool,
        active: bool,
    ) -> Result<Self> {
        patch.check()?;
        ensure!(bpm.micros() > 0, "Tempo must be above zero");
        let slots = patch.slots();
        let times = patch.oversample as usize;
        let rate = own.f32() * times as f32;
        let mut out = Self {
            rate: own,
            active,
            procs: vec![],
            groups: vec![],
            ends: vec![],
            outs: vec![],
            ins: Box::new([[[0.; N]; 2]; MAX_INS]),
            voices: vec![Voice::default(); slots],
            lanes: vec![Lane::SILENT; if active { slots } else { 0 }],
            silent: Box::new(Lane::SILENT),
            live: Vec::with_capacity(slots),
            poly: patch.voices as usize,
            stack: patch.stack as usize,
            legato: patch.legato && patch.voices == 1,
            closer: patch.closer(),
            glide: if patch.glide_ms > 0. {
                reach(patch.glide_ms, rate)
            } else {
                1.
            },
            detune: patch.detune / 1200.,
            spread: patch.spread,
            held: [0; 128],
            serial: 0,
            last: None,
            touches: [Touch::default(); 128],
            touchy: false,
            moved: Vec::with_capacity(if active { MOVES } else { 0 }),
            feels: [STILL; 128],
            bent: [0; 128],
            own: 0,
            now: Now {
                rate: own,
                frame: 0,
                start: 0.,
                part: 1. / times as f64,
                section: Section {
                    bpm,
                    to: bpm,
                    ..Section::default()
                },
                shift: times.trailing_zeros(),
                bpm,
                origin: (0., 0.),
                meter: 4.,
                bar: 0.,
                tempo: 0.,
                since: 0,
            },
            before: 1,
            times,
            rates: (times > 1).then(|| Box::new([Rates::new(), Rates::new()])),
            listens: false,
            audio: Box::new([[0.; N]; 2]),
            sides: vec![],
            board: Box::new(Board::NEW),
            keys: Keys::from([]),
            dials: Vec::with_capacity(if active { DIALS } else { 0 }),
            tap: None,
            old: None,
            offers: vec![],
            fade: 0,
            spare: vec![0.; BLOCK * 2],
            trash: None,
            next: None,
            moves: false,
            passes: !patch.active(),
            place: None,
        };
        if !active {
            return Ok(out);
        }
        let plan = patch.plan().context("Loop without a delay")?;
        let voiced = patch.voices_of(&plan);
        let stereo = sides(patch, &plan, &voiced, pans);
        let mut place = vec![0; patch.nodes.len()];
        let mut base = 0;
        for (group, looped) in groups(patch.nodes.len(), &plan) {
            let from = out.procs.len();
            for i in group {
                place[i] = out.procs.len();
                let n = &patch.nodes[i];
                let mut p = Self::proc(n, i, (voiced[i], stereo[i]), slots, (own, times), base);
                p.keeps = out.closer.is_none_or(|id| id == n.id);
                p.picture = patch.picture(n.id).filter(|_| n.kind.pictured() > 0);
                base += p.width * slots;
                out.procs.push(p);
            }
            out.groups.push((from, out.procs.len(), looped));
        }
        for l in &plan.links {
            let from = &mut out.procs[place[l.from]];
            from.used |= 1 << l.output;
            let wire = Wire {
                base: from.base + l.output * 2,
                width: from.width,
                voiced: from.voiced,
                mono: !from.stereo || from.flat & 1 << l.output != 0,
                input: l.input,
                amount: l.amount,
                late: l.late,
            };
            let note = from.kind == Kind::Note && l.output == 1
                // The one that a note patch begins with, on all channels.
                || from.kind == Kind::NoteIn && l.output == 0 && from.p[0] == 0.;
            let note = note && from.on && l.amount > GATE;
            let to = &mut out.procs[place[l.to]];
            if l.input == 0 {
                to.keyed = note && to.patched & 1 == 0;
            }
            to.patched |= 1 << l.input;
            to.wires.push(wire);
            if to.kind.reads().is_some() && l.input == to.kind.info().ins.len() {
                to.tape = Some(place[l.from]);
            }
        }
        for p in &mut out.procs {
            p.wires.sort_by_key(|w| w.input);
            p.keyed |= p.patched & 1 == 0;
            if p.kind == Kind::Expression && p.on {
                // Its outputs are pitch, pressure, timbre and pan.
                out.own |= p.used as u8 & 7 | (p.used as u8 >> 3 & 1) << 4;
                // Pressure on its own is the sixth.
                out.own |= (p.used as u8 >> 5 & 1) << 1;
            }
            if p.kind == Kind::NoteGain && p.on {
                out.own |= 1 << 3;
            }
            if p.kind == Kind::NoteIn && p.on {
                // Pressure, timbre, gain and pan follow gate, pitch, velocity
                // and channel. Its pitch has the bend in it already.
                out.own |= (p.used as u8 >> 4) << 1;
            }
        }
        let ends = plan.order.iter().map(|&i| place[i]);
        out.ends = ends
            .filter(|&i| out.procs[i].kind == Kind::Output)
            .collect();
        out.outs = vec![[0.; N]; base];
        let has = |k: Kind| patch.nodes.iter().any(|n| n.kind == k);
        out.listens = has(Kind::Input) || has(Kind::Sides);
        out.touchy = has(Kind::Expression) || has(Kind::NoteIn) || has(Kind::NoteGain);
        out.sides = sides::of(patch);
        for p in &mut out.procs {
            p.side = sides::which(patch, &out.sides, p.id);
        }
        Ok(out)
    }
    fn proc(
        n: &Node,
        lane: usize,
        (voiced, stereo): (bool, bool),
        slots: usize,
        (own, times): (Rate, usize),
        base: usize,
    ) -> Proc {
        let info = n.kind.info();
        run::prepare(n.kind);
        let rate = own.f32() * times as f32;
        let count = if voiced { slots } else { 1 };
        // A loop's end hears its partner through an input nobody sees.
        let hidden = usize::from(n.kind == Kind::Return || n.kind.reads().is_some());
        let mut normals: Vec<Normal> = info.ins.iter().map(|p| p.normal).collect();
        normals.resize(normals.len() + hidden, Normal::Fixed(0.));
        let outs = info.outs.len().max(1);
        Proc {
            id: n.id,
            kind: n.kind,
            on: n.on,
            tonal: n.tonal || n.kind.keyed(),
            voiced,
            keeps: true,
            stereo,
            seed: n.id as u64,
            p: (n.params.iter().zip(info.params))
                .map(|(v, s)| prepared(n.kind, s, *v, rate))
                // Behind the settings, as the engine only reads them there.
                .chain(n.ways.codes())
                .collect(),
            wires: vec![],
            patched: 0,
            used: 0,
            normals,
            base,
            width: outs * 2,
            flat: (0..outs).fold(0, |m, i| m | u32::from(n.kind.flat(i)) << i),
            follows: n.follows(),
            cells: vec![Cell::NEW; count],
            space: Space::new(n, count, times, own),
            fixed: run::Fixed::new(own, times),
            sample: n.sample.clone().filter(|_| n.kind == Kind::Sample),
            table: n.waves.as_ref().and_then(|w| w.table()),
            glides: Default::default(),
            gliding: 0,
            moving: vec![],
            keyed: false,
            tape: None,
            picture: None,
            said: vec![],
            probe: Probe::new(lane, n.id, n.kind),
            side: None,
            gear: gear::Gear::of(n),
        }
    }

    /// Follow a tempo change, as `sound::Rack::section` does. Optional while
    /// the whole session keeps the tempo given to `new`.
    pub(crate) fn section(&mut self, s: crate::session::Section) {
        if s.bpm.micros() > 0 {
            self.now.section = s;
            self.now.stand(s);
        }
        if let Some(old) = &mut self.old {
            old.section(s);
        }
    }

    /// Put curves on the settings of nodes. A setting that the patch is wired
    /// by stays as it is set.
    pub(in crate::audio) fn bind(&mut self, lines: impl IntoIterator<Item = Line>) {
        for line in lines {
            let Param::Node { node, param, .. } = line.param else {
                continue;
            };
            let param = param as usize;
            let found = self.procs.iter_mut().find(|p| p.id == node);
            if let Some(p) = found.filter(|p| !p.kind.settled(param) && param < p.p.len()) {
                p.moving.push(Moving {
                    param,
                    line,
                    whole: p.kind.info().params[param].whole(),
                    step: 0.,
                    to: p.p[param],
                });
                self.moves = true;
            }
        }
    }
    pub(in crate::audio) fn visit(&mut self, f: Visit) {
        for p in &mut self.procs {
            p.moving.iter_mut().for_each(|m| f(&mut m.line));
        }
        if let Some(old) = &mut self.old {
            old.visit(f);
        }
    }

    /// Silence every voice and tail, as after a seek. Allocates nothing.
    pub fn reset(&mut self) {
        self.bury();
        self.procs.iter_mut().for_each(Proc::reset);
        self.outs.fill([0.; N]);
        self.voices.fill(Voice::default());
        self.held = [0; 128];
        self.board.velocity = [0; 128];
        self.dials.clear();
        self.procs.iter_mut().for_each(|p| p.said.clear());
        (self.feels, self.bent) = ([STILL; 128], [0; 128]);
        self.moved.clear();
        self.serial = 0;
        self.last = None;
        self.now.since = 0;
        if let Some(r) = &mut self.rates {
            r.iter_mut().for_each(Rates::reset);
        }
    }

    /// Whether notes are still sounding, tails of delays aside.
    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }
    #[cfg(test)]
    pub(super) fn keys(&self) -> Vec<(bool, u8)> {
        self.voices.iter().map(|v| (v.active, v.key)).collect()
    }
    #[cfg(test)]
    pub(super) fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.procs.iter().flat_map(|p| &p.cells)
    }

    // ------------------------------------------------ changes while playing

    /// The rate that modules run at, and how long a setting takes there.
    fn fast(&self) -> (f32, usize) {
        let times = self.times;
        (self.rate.f32() * times as f32, self.rate.of(GLIDE) * times)
    }

    /// Write levels and traces of this patch while the editor watches `track`.
    pub fn attach(&mut self, tap: Arc<Tap>, track: usize) {
        self.tap = Some((tap, track));
    }
    /// Where versions go that have faded out, so that another thread can free
    /// them.
    pub fn discard_to(&mut self, trash: Producer<Box<Engine>>) {
        self.trash = Some(trash);
    }
    /// Move one setting without a step in the sound.
    pub fn tweak(&mut self, node: u16, param: usize, value: f32) {
        let (rate, frames) = self.fast();
        if let Some(p) = self.procs.iter_mut().find(|p| p.id == node) {
            if let Some(s) = p.kind.info().params.get(param) {
                if s.accepts(value) {
                    if let Some(m) = p.moving.iter_mut().find(|m| m.param == param) {
                        // Its curve comes first, if it has any points.
                        return m.line.move_rest(s.norm(value));
                    }
                    p.turn(param, prepared(p.kind, s, value, rate), frames);
                }
            }
        }
    }
    /// The same by the place within the range, for whoever follows a curve. The
    /// first of all values is there at once.
    pub fn dial_to(&mut self, node: u16, param: usize, norm: f32, first: bool) {
        let (rate, frames) = self.fast();
        let Some(p) = self.procs.iter_mut().find(|p| p.id == node) else {
            return;
        };
        if let Some(s) = p.kind.info().params.get(param) {
            let value = s.value(norm.clamp(0., 1.));
            if s.accepts(value) {
                let to = prepared(p.kind, s, value, rate);
                if first {
                    p.p[param] = to;
                    p.touched();
                } else {
                    p.turn(param, to, frames);
                }
            }
        }
    }
    /// Go on from the state of an earlier version: voices, envelopes, filters
    /// and delay lines of every node that is still there.
    pub fn adopt(&mut self, old: &mut Engine) {
        self.tap = old.tap.take().or(self.tap.take());
        self.trash = old.trash.take().or(self.trash.take());
        self.held = old.held;
        let tonal = self.board.tonal;
        self.board.clone_from(&old.board);
        self.board.tonal = tonal;
        self.serial = old.serial;
        self.last = old.last;
        self.touches = old.touches;
        (self.feels, self.bent) = (old.feels, old.bent);
        self.now.since = old.now.since;
        (self.now.bpm, self.now.origin) = (old.now.bpm, old.now.origin);
        (self.now.meter, self.now.bar) = (old.now.meter, old.now.bar);
        self.now.section = old.now.section;
        let place = self.place.take().or_else(|| old.place.clone());
        self.settle_in(place);
        if !self.active || !old.active {
            return;
        }
        let slots = self.voices.len().min(old.voices.len());
        if self.stack == old.stack {
            self.voices[..slots].copy_from_slice(&old.voices[..slots]);
            for v in &mut self.voices[..slots] {
                (v.offset, v.gain) = self::place(v.copy, self.stack, self.detune, self.spread);
            }
        }
        if (self.times, self.rate) != (old.times, old.rate) {
            return;
        }
        self.before = old.before;
        if let (Some(new), Some(old)) = (&mut self.rates, &old.rates) {
            new.clone_from(old);
        }
        // Curves go on from where they were, on the same settings.
        self.next = old.next;
        for p in &mut self.procs {
            let Some(o) = old
                .procs
                .iter_mut()
                .find(|o| (o.id, o.kind) == (p.id, p.kind))
            else {
                continue;
            };
            for m in &mut p.moving {
                p.p[m.param] = o.p[m.param];
                m.to = p.p[m.param];
                if let Some(old) = o.moving.iter_mut().find(|x| x.param == m.param) {
                    m.line.follow(&old.line);
                    (m.to, m.step) = (old.to, old.step);
                }
            }
        }
        for p in &mut self.procs {
            let same = |o: &&Proc| (o.id, o.kind, o.voiced) == (p.id, p.kind, p.voiced);
            let Some(o) = old.procs.iter().find(same) else {
                continue;
            };
            // What runs once for all voices has its state without any voice.
            let most = if p.voiced { slots } else { usize::MAX };
            let count = p.cells.len().min(o.cells.len()).min(most);
            p.cells[..count].copy_from_slice(&o.cells[..count]);
            p.space.copy(&o.space, count);
            if let (Some(new), Some(old)) = (&mut p.gear, &o.gear) {
                new.adopt(old);
            }
            for slot in 0..count {
                let (a, b) = (p.base + slot * p.width, o.base + slot * o.width);
                self.outs[a..a + p.width].copy_from_slice(&old.outs[b..b + o.width]);
            }
        }
    }
    /// Put `new` in the place of this version. The two cross over within 10 ms.
    /// Neither allocates nor frees anything.
    pub fn replace(&mut self, mut new: Box<Engine>) {
        self.bury();
        std::mem::swap(self, &mut *new);
        self.adopt(&mut new);
        // Whoever reads what the patch offers goes on with this version.
        std::mem::swap(&mut self.offers, &mut new.offers);
        self.seek_offers();
        (self.old, self.fade) = (Some(new), 0);
    }
    /// Hand over a version that is no longer heard.
    fn bury(&mut self) {
        if let Some(old) = self.old.take() {
            if let Some(trash) = &mut self.trash {
                // A full bin is emptied with every change, so this holds.
                let _ = trash.push(old);
            }
        }
    }

    /// Something in it uses a connector of the audio device.
    pub(in crate::audio) fn wired(&self) -> bool {
        let mut all = self.procs.iter().filter(|p| p.on && p.gear.is_some());
        all.any(|p| crate::audio::io::Jack::of_code(p.p[gear::PORT]).is_some())
            || self.sides.iter().any(|s| s.wired())
    }
    /// The modules that reach out of the computer.
    pub(super) fn geared(&self) -> impl Iterator<Item = u16> + '_ {
        let all = self.procs.iter().filter(|p| p.gear.is_some());
        all.map(|p| p.id)
    }
    pub(super) fn settle_in(&mut self, place: Option<gear::Place>) {
        if let Some(place) = &place {
            for p in &mut self.procs {
                if let Some(gear) = &mut p.gear {
                    gear.plug(p.kind, place.seat, p.id, &place.bay);
                }
            }
        }
        self.plug_sides(place.as_ref());
        self.place = place;
    }

    // --------------------------------------------- notes and controllers

    /// The channel of the next note on a key, from zero.
    pub fn channel(&mut self, key: u8, channel: u8) {
        self.board.next[key as usize & 127] = channel & 15;
        if let Some(old) = &mut self.old {
            old.channel(key, channel);
        }
    }
    /// A controller moves at an offset in the block that `process` gets next.
    /// They come in the order of their frames.
    pub fn control(&mut self, at: u16, channel: u8, cc: u8, value: u8) {
        if self.dials.len() < self.dials.capacity() {
            self.dials
                .push((at, channel & 15, cc & 127, value.min(127)));
        }
        if let Some(old) = &mut self.old {
            old.control(at, channel, cc, value);
        }
    }
    fn dial(&mut self, (_, channel, cc, value): (u16, u8, u8, u8)) {
        for row in [0, channel as usize + 1] {
            self.board.control[row][cc as usize] = value;
        }
    }
    /// Give the keys of the project to the modules that follow them.
    pub fn keyed(&mut self, keys: Keys) {
        if self.procs.iter().any(|p| p.tonal) {
            self.keys = keys;
        }
    }
    /// The key of the project from now on, for an engine without the others.
    pub fn hold_key(&mut self, key: Option<Key>) {
        self.board.tonal = key;
    }
    /// Other random choices than those of the same patch elsewhere.
    pub fn vary(&mut self, seed: u64) {
        for p in &mut self.procs {
            p.seed ^= seed & 0xffff;
        }
    }
    /// Nothing more comes in. What a note effect plays without a note of its
    /// own ends on this frame.
    pub fn close(&mut self, at: u64) {
        for p in self
            .procs
            .iter_mut()
            .filter(|p| p.kind.speaks() && !p.voiced)
        {
            p.on = false;
            if p.kind == Kind::NoteOut && p.cells[0].releasing(Kind::NoteOut) {
                p.said.push(Said {
                    at,
                    node: p.id,
                    slot: 0,
                    what: Saying::Off,
                });
            }
            p.cells[0] = Cell::NEW;
        }
    }
    /// Take what the patch has sent as a note effect, in the order of its
    /// frames and releases first.
    pub fn said(&mut self, out: &mut Vec<Said>) {
        out.clear();
        for p in &mut self.procs {
            let room = out.capacity() - out.len();
            out.extend(p.said.drain(..).take(room));
        }
        let rank = |s: &Said| {
            let act = match s.what {
                Saying::Off => 0,
                Saying::Control { .. } => 1,
                Saying::On { .. } => 2,
                Saying::Move { .. } => 3,
            };
            (s.at, act, s.node, s.slot)
        };
        out.sort_unstable_by_key(rank);
    }
    /// Values that the patch offers for others to follow, by the address of
    /// the module that offers them: the last one of the newest voice.
    #[cfg(test)]
    pub fn offered(&self) -> impl Iterator<Item = (u16, f32)> + '_ {
        let newest = self.live.iter().max_by_key(|&&s| self.voices[s].serial);
        let offers = |p: &&Proc| p.kind == Kind::ValueOut && p.on;
        self.procs.iter().filter(offers).map(move |p| {
            let slot = if p.voiced { newest.copied() } else { Some(0) };
            let last = self.before.max(1) - 1;
            (
                p.id,
                slot.map_or(0., |s| self.outs[p.base + s * p.width][last]),
            )
        })
    }

    /// Let somebody read a value that the patch offers, frame by frame: that of
    /// a module, or of the first one that offers any.
    pub fn overhear(&mut self, node: Option<u16>, ear: &Arc<Ear>) {
        self.offers.push(Offer {
            node,
            at: None,
            ear: ear.clone(),
        });
        self.seek_offers();
    }
    fn seek_offers(&mut self) {
        for o in &mut self.offers {
            let mine =
                |p: &Proc| p.kind == Kind::ValueOut && p.on && o.node.is_none_or(|id| p.id == id);
            // The oldest of them, in whatever order they run.
            let all = self.procs.iter().enumerate().filter(|(_, p)| mine(p));
            o.at = all.min_by_key(|(_, p)| p.id).map(|(i, _)| i);
        }
    }
    /// Pass on what is offered on so many frames, after a run or without one.
    fn offer(&mut self, frames: usize, ran: bool) {
        if self.offers.is_empty() {
            return;
        }
        let newest = self.live.iter().max_by_key(|&&s| self.voices[s].serial);
        for o in &self.offers {
            let out = o.at.filter(|_| ran).and_then(|at| {
                let p = &self.procs[at];
                let slot = if p.voiced { newest.copied()? } else { 0 };
                Some(&self.outs[p.base + slot * p.width])
            });
            for i in 0..frames {
                o.ear
                    .push(out.map_or(0., |x| safe(x[(i + 1) * self.times - 1])));
            }
        }
    }

    /// Say more about the next note on a key.
    pub fn touch(&mut self, key: u8, touch: Touch) {
        if let Some(t) = self.touches.get_mut(key as usize) {
            *t = touch;
        }
        if let Some(old) = &mut self.old {
            old.touch(key, touch);
        }
    }
    /// Change the expression of a note that sounds. The slide starts over.
    #[cfg(test)]
    pub fn express(&mut self, key: u8, touch: Touch) {
        for v in self.voices.iter_mut().filter(|v| v.gate && v.key == key) {
            (v.touch, v.age) = (touch, 0.);
        }
    }
    /// What held notes do in the block that `process` gets next, in the order
    /// of its frames.
    pub fn follow(&mut self, moves: &[notes::Touch]) {
        if !self.active {
            return;
        }
        let room = self.moved.capacity() - self.moved.len();
        self.moved
            .extend_from_slice(&moves[..moves.len().min(room)]);
        if let Some(old) = &mut self.old {
            old.follow(moves);
        }
    }
    fn feel(&mut self, t: notes::Touch) {
        let (key, lane) = (t.key as usize & 127, t.lane as usize);
        self.feels[key][lane] = t.value;
        self.bent[key] |= 1 << lane;
        // Steps in pitch leave no step in the wave, and a glide would come late.
        // What the patch takes for itself may set anything.
        let own = self.own & 1 << lane != 0;
        let glides = own || t.lane != crate::session::expression::Lane::Pitch;
        let frames = if glides { SMOOTH * self.times } else { 0 };
        for v in self.voices.iter_mut().filter(|v| v.gate && v.key == t.key) {
            // Where a note begins there is nothing to smooth.
            let frames = if v.age == 0. { 0 } else { frames };
            v.feel.head(lane, t.value, frames);
        }
    }
    /// Let go of a key at some speed, 0 to 1.
    #[cfg(test)]
    pub fn release(&mut self, key: u8, velocity: f32) {
        for v in self.voices.iter_mut().filter(|v| v.key == key) {
            v.release = velocity.clamp(0., 1.);
        }
        self.note(key, 0, 0);
    }
    fn note(&mut self, key: u8, velocity: u8, frame: u64) {
        if key > 127 {
            return;
        }
        let pitch = |key: u8| (key as f32 - 60.) / 12.;
        self.board.velocity[key as usize] = velocity.min(127);
        if velocity == 0 {
            self.held[key as usize] = 0;
            if self.poly == 1 {
                // One voice falls back to the newest key still down.
                let v = self.voices[0];
                let newest = (0..128u8).max_by_key(|&k| self.held[k as usize]);
                let newest = newest.filter(|&k| self.held[k as usize] > 0);
                if let (true, true, Some(k)) = (v.gate, v.key == key, newest) {
                    return self.move_on(k);
                }
            }
            for v in &mut self.voices {
                if v.key == key {
                    v.gate = false;
                }
            }
            return;
        }
        self.serial += 1;
        self.held[key as usize] = self.serial;
        self.board.channel[key as usize] = self.board.next[key as usize];
        (self.feels[key as usize], self.bent[key as usize]) = (STILL, 0);
        if self.legato {
            if self.voices[0].active && self.voices[0].gate {
                for v in &mut self.voices {
                    v.touch = self.touches[key as usize];
                    (v.channel, v.age) = (self.board.channel[key as usize], 0.);
                }
                self.touches[key as usize] = Touch::default();
                return self.move_on(key);
            }
            // Nothing to come from: the first note is where it is at once.
            self.last = Some(pitch(key));
            self.voices.iter_mut().for_each(|v| v.pitch = pitch(key));
        }
        for copy in 0..self.stack as u8 {
            self.start(key, velocity, copy, frame);
        }
        self.touches[key as usize] = Touch::default();
        self.last = Some(pitch(key));
    }
    /// The one voice goes on with another key that is down.
    fn move_on(&mut self, k: u8) {
        let to = (k as f32 - 60.) / 12.;
        let (feels, bent) = (self.feels[k as usize], self.bent[k as usize]);
        for v in &mut self.voices {
            v.key = k;
            v.target = to;
            // It moves on to where that key's curves are.
            for (lane, &to) in feels.iter().enumerate() {
                if (v.feel.bent | bent) & 1 << lane != 0 {
                    v.feel.head(lane, to, SMOOTH * self.times);
                }
            }
            v.feel.bent = bent;
        }
        self.last = Some(to);
    }
    fn start(&mut self, key: u8, velocity: u8, copy: u8, frame: u64) {
        let target = (key as f32 - 60.) / 12.;
        // The same key again, then a free voice, then the oldest released
        // one, then the oldest of all.
        let slot = (0..self.voices.len())
            .filter(|&i| copy == 0 || self.voices[i].serial != self.serial)
            .min_by_key(|&i| {
                let v = &self.voices[i];
                let rank = match (v.active, v.gate) {
                    (true, true) if v.key == key && v.copy == copy => 0,
                    (false, _) => 1,
                    (true, false) => 2,
                    (true, true) => 3,
                };
                (rank, v.serial)
            })
            .unwrap_or(0);
        if !self.voices[slot].active {
            for p in self.procs.iter_mut().filter(|p| p.voiced) {
                p.cells[slot] = Cell::NEW;
                p.space.clear(slot);
                self.outs[p.base + slot * p.width..][..p.width].fill([0.; N]);
            }
        }
        let v = &mut self.voices[slot];
        let (offset, gain) = place(copy, self.stack, self.detune, self.spread);
        *v = Voice {
            active: true,
            gate: true,
            again: v.active && v.gate,
            ending: false,
            key,
            velocity: velocity.min(127) as f32 / 127.,
            release: 0.5,
            random: random(1 << 20 | (copy as u64) << 8 | key as u64, self.rate.due(frame)),
            pitch: if v.active {
                v.pitch
            } else {
                self.last.unwrap_or(target)
            },
            target,
            // A stolen voice comes back up from wherever its fade was.
            life: if v.active { v.life } else { 1. },
            serial: self.serial,
            copy,
            offset,
            gain,
            touch: self.touches[key as usize],
            channel: self.board.channel[key as usize],
            feel: Feel::NONE,
            age: 0.,
        };
    }

    // ---------------------------------------------------------------- work

    /// Whether it plays notes, rather than treat the sound of its track.
    pub fn plays(&self) -> bool {
        self.active && !self.listens
    }
    /// Process interleaved stereo in place. `frame` is the timeline frame of
    /// the first pair. Events are (offset in this block, key, velocity) in
    /// playing order, with velocity zero for a release. Voices and tails carry
    /// across timeline jumps unless `reset` is called.
    pub fn process(&mut self, pcm: &mut [f32], events: &[(u16, u8, u8)], frame: u64) {
        let count = pcm.len() / 2 * 2;
        if count > self.spare.len() {
            self.bury();
        }
        let Some(mut old) = self.old.take() else {
            return self.play(pcm, events, frame);
        };
        let mut spare = std::mem::take(&mut self.spare);
        spare[..count].copy_from_slice(&pcm[..count]);
        old.play(&mut spare[..count], events, frame);
        self.play(pcm, events, frame);
        let long = self.rate.of(FADE);
        for (new, old) in pcm.chunks_exact_mut(2).zip(spare.chunks_exact(2)) {
            let gain = (self.fade as f32 / long as f32).min(1.);
            for ch in 0..2 {
                new[ch] = old[ch] + (new[ch] - old[ch]) * gain;
            }
            self.fade += 1;
        }
        self.spare = spare;
        self.old = Some(old);
        if self.fade >= long {
            self.bury();
        }
    }
    fn play(&mut self, pcm: &mut [f32], events: &[(u16, u8, u8)], frame: u64) {
        if !self.active {
            return self.offer(pcm.len() / 2, false);
        }
        let gear = self.procs.iter_mut().filter_map(|p| p.gear.as_mut());
        gear.for_each(|g| g.begin());
        self.now.pace();
        let mut events = events.iter().peekable();
        let (mut moved, mut dialled) = (0, 0);
        let frames = pcm.len() / 2;
        let grid = N / self.times;
        let mut i = 0;
        while i < frames {
            let at = frame.wrapping_add(i as u64);
            while let Some(&(_, key, velocity)) = events.next_if(|e| e.0 as usize <= i) {
                self.note(key, velocity, at);
            }
            while let Some(&t) = self.moved.get(moved).filter(|t| t.at as usize <= i) {
                moved += 1;
                self.feel(t);
            }
            while let Some(&d) = self.dials.get(dialled).filter(|d| d.0 as usize <= i) {
                dialled += 1;
                self.dial(d);
            }
            // Runs end at fixed frames, wherever the block began.
            let mut n = (frames - i).min(grid - (at % grid as u64) as usize);
            if !self.keys.is_empty() {
                let next = self.keys.partition_point(|k| k.0 <= at);
                self.board.tonal = self.keys[next.max(1) - 1].1;
                if let Some(k) = self.keys.get(next) {
                    n = n.min((k.0 - at) as usize);
                }
            }
            if let Some(e) = events.peek() {
                n = n.min(e.0 as usize - i);
            }
            if let Some(t) = self.moved.get(moved) {
                n = n.min(t.at as usize - i);
            }
            if let Some(d) = self.dials.get(dialled) {
                n = n.min(d.0 as usize - i);
            }
            if !self.calm() {
                n = 1;
            }
            if self.moves {
                n = n.min((TICK - at % TICK) as usize);
                let (first, jumped) = (self.next.is_none(), self.next != Some(at));
                if jumped || at.is_multiple_of(TICK) {
                    let rate = self.fast().0;
                    for p in self.procs.iter_mut().filter(|p| !p.moving.is_empty()) {
                        p.aim(at, first, jumped, rate);
                    }
                }
                self.next = Some(at + n as u64);
            }
            (self.now.frame, self.now.start) = (at, at as f64);
            self.now.turn(at);
            let whole = at.wrapping_add(n as u64).is_multiple_of(grid as u64);
            self.run(&mut pcm[i * 2..(i + n) * 2], whole);
            i += n;
        }
        self.moved.clear();
        while let Some(&d) = self.dials.get(dialled) {
            dialled += 1;
            self.dial(d);
        }
        self.dials.clear();
        // An offset past the end still counts, or a release could be lost.
        let end = frame.wrapping_add(frames as u64);
        for &(_, key, velocity) in events {
            self.note(key, velocity, end);
        }
    }
    /// What holds the released voice in a slot: nothing, an envelope for many
    /// more frames, one that may end on any frame, or one that is looked at
    /// from time to time.
    fn holds(&self, slot: usize) -> Hold {
        let (mut close, mut loose) = (false, false);
        for p in self.procs.iter().filter(|p| p.voiced && p.on && p.keeps) {
            if p.kind == Kind::Envelope && p.keyed && !p.moving.is_empty() {
                // Its release may get shorter at any time.
                close |= p.cells[slot].level > 0.;
            } else if p.kind == Kind::Envelope && p.keyed {
                let level = p.cells[slot].level;
                if level * (1. - p.p[3]).powi(N as i32) > 1.1e-4 {
                    return Hold::Long;
                }
                close |= level > 0.;
            } else {
                loose |= p.kind.holds();
            }
        }
        match (loose, close) {
            (true, _) => Hold::Loose,
            (_, true) => Hold::Close,
            _ => Hold::None,
        }
    }
    /// No voice may end on a frame that is not known yet.
    fn calm(&self) -> bool {
        let mut waits = self.voices.iter().enumerate();
        !waits.any(|(slot, v)| v.active && !v.gate && !v.ending && self.holds(slot) == Hold::Close)
    }

    /// Run the whole patch for up to `N` samples. `whole` marks the end of a
    /// full run, where loose voices are looked at.
    fn run(&mut self, pcm: &mut [f32], whole: bool) {
        let n = pcm.len() / 2 * self.times;
        self.listen(pcm);
        self.voice(n);
        for g in 0..self.groups.len() {
            let (from, to, looped) = self.groups[g];
            if looped {
                for i in 0..n {
                    for k in from..to {
                        self.node(k, i, i + 1);
                    }
                }
            } else if self.procs[from].gliding > 0 || self.procs[from].led() {
                for i in 0..n {
                    self.node(from, i, i + 1);
                }
            } else {
                self.node(from, 0, n);
            }
        }
        self.finish(whole);
        self.offer(pcm.len() / 2, true);
        if !self.passes {
            self.speak(pcm);
        }
        let gear = self.procs.iter_mut().filter_map(|p| p.gear.as_mut());
        gear.for_each(|g| g.end(pcm.len() / 2));
        self.show(n);
        self.before = n;
        self.now.since += n as u64;
    }
    /// Take in the track's own sound and the sidechain.
    fn listen(&mut self, pcm: &[f32]) {
        let times = self.times;
        if self.listens {
            for (i, f) in pcm.chunks_exact(2).enumerate() {
                for ch in 0..2 {
                    let x = safe(f[ch]);
                    match &mut self.rates {
                        Some(r) => r[ch].up(x, &mut self.audio[ch][i * times..][..times]),
                        None => self.audio[ch][i] = x,
                    }
                }
            }
        }
        self.sides
            .iter_mut()
            .for_each(|s| s.listen(pcm.len() / 2, times));
    }
    /// How far a voice fades in, and out, with every sample.
    fn fades(&self) -> (f32, f32) {
        let by = |n: usize| 1. / (self.rate.of(n) * self.times) as f32;
        (by(48), by(960))
    }
    /// Work out gates, glides and fades of the voices.
    fn voice(&mut self, n: usize) {
        self.live.clear();
        let (up, down) = self.fades();
        for slot in 0..self.voices.len() {
            if !self.voices[slot].active {
                continue;
            }
            self.live.push(slot);
            let mut v = self.voices[slot];
            if !v.gate && !v.ending {
                v.ending = self.holds(slot) == Hold::None;
            }
            let l = &mut self.lanes[slot];
            if v.pitch == v.target {
                l.pitch[..n].fill(v.pitch);
            } else {
                for y in &mut l.pitch[..n] {
                    super::part::glide(&mut v.pitch, v.target, self.glide);
                    *y = v.pitch;
                }
            }
            if self.stack > 1 {
                l.pitch[..n].iter_mut().for_each(|y| *y += v.offset);
            }
            l.gate[..n].fill(if v.gate { 1. } else { 0. });
            if v.again {
                l.gate[0] = 0.;
            }
            // The step after the last sample waits for `finish`.
            let full = v.life == 1. && !v.ending;
            if full {
                l.life[..n].fill(1.);
            }
            for (i, y) in l.life[..n].iter_mut().enumerate().filter(|_| !full) {
                if i > 0 {
                    v.life = if v.ending {
                        (v.life - if self.closer.is_some() { up } else { down }).max(0.)
                    } else {
                        (v.life + up).min(1.)
                    };
                }
                *y = v.life;
            }
            if self.touchy {
                let t = &v.touch;
                for i in 0..n {
                    let at = (v.age + i as f32) / self.times as f32;
                    let x = if t.frames > 0. {
                        (at / t.frames).min(1.)
                    } else {
                        1.
                    };
                    l.touch[0][i] = t.bend + t.slide * x;
                    l.touch[1][i] = t.pressure * x;
                    l.touch[2][i] = t.timbre;
                    l.touch[3][i] = t.pan;
                    l.lean[0][i] = 1. + t.level * x;
                    l.lean[1][i] = t.touch * x;
                }
                l.gain[..n].fill(1.);
            }
            v.age += n as f32;
            // Curves of pressure, gain and pan that the patch leaves alone.
            l.shaped = v.feel.bent & !self.own & 0b11010 != 0;
            if v.feel.bent != 0 {
                let (bent, own) = (v.feel.bent, self.own);
                for i in 0..n {
                    let [pitch, pressure, timbre, gain, pan] = v.feel.now;
                    if bent & !own & 1 != 0 {
                        l.pitch[i] += pitch / 12.;
                    }
                    let push = if own & 2 == 0 { pressure } else { 0. };
                    let level = if own & 8 == 0 { gain } else { 1. };
                    l.level[i] = level * (1. + push);
                    l.gain[i] = gain;
                    let pan_out = if own & 16 == 0 { pan } else { 0. };
                    l.sides[0][i] = 1. - pan_out.max(0.);
                    l.sides[1][i] = 1. + pan_out.min(0.);
                    let values = [pitch / 12., pressure, timbre, pan];
                    for (k, (lane, x)) in [0, 1, 2, 4].into_iter().zip(values).enumerate() {
                        if bent & 1 << lane != 0 {
                            l.touch[k][i] = x;
                        }
                    }
                    if bent & 2 != 0 {
                        (l.lean[0][i], l.lean[1][i]) = (1., pressure);
                    }
                    v.feel.step();
                }
            }
            l.open = v.gate;
            (l.velocity, l.release, l.random) = (v.velocity, v.release, v.random);
            l.number = slot as f32;
            l.place = spot(v.copy, self.stack);
            (l.copy, l.copies) = (v.copy as usize, self.stack);
            (l.channel, l.key, l.over) = (v.channel, v.key, v.ending);
            self.voices[slot] = v;
        }
    }
    /// See which voices end.
    fn finish(&mut self, whole: bool) {
        let (up, down) = self.fades();
        for k in 0..self.live.len() {
            let slot = self.live[k];
            let mut v = self.voices[slot];
            v.again = false;
            if !v.gate && !v.ending {
                // A released voice lives until its envelopes have closed.
                let look = whole || self.holds(slot) != Hold::Loose;
                v.ending = look && !self.procs.iter().any(|p| p.keeps && p.releasing(slot));
            }
            if v.ending {
                // 20 ms, for patches without an envelope on their level.
                v.life -= if self.closer.is_some() { up } else { down };
                v.active = v.life > 0.;
            } else {
                v.life = (v.life + up).min(1.);
            }
            self.voices[slot] = v;
        }
    }
    /// Add up the audio outputs.
    fn speak(&mut self, pcm: &mut [f32]) {
        let times = self.times;
        for (i, f) in pcm.chunks_exact_mut(2).enumerate() {
            for (ch, y) in f.iter_mut().enumerate() {
                let mut raw = [0.; 4];
                for (k, raw) in raw[..times].iter_mut().enumerate() {
                    for &e in &self.ends {
                        let p = &self.procs[e];
                        if p.on {
                            *raw += self.outs[p.base + ch * usize::from(p.stereo)][i * times + k];
                        }
                    }
                }
                *y = safe(match &mut self.rates {
                    Some(r) => r[ch].down(&raw[..times]),
                    None => raw[0],
                });
            }
        }
    }
    /// Tell the editor.
    fn show(&mut self, n: usize) {
        let Some((tap, track)) = &self.tap else {
            return;
        };
        if !tap.shows(*track) {
            return;
        }
        let newest = self.live.iter().max_by_key(|&&s| self.voices[s].serial);
        for p in &mut self.procs {
            let slot = if p.voiced { newest.copied() } else { Some(0) };
            if let (Some(k), Kind::Tuner) = (p.picture, p.kind) {
                let last = |c: usize| self.outs[p.base + c * 2][n.max(1) - 1];
                p.probe.numbers(tap, k, [last(1), last(2), last(3)]);
            } else if let Some(k) = p.picture {
                let count = p.kind.pictured();
                // The newest voice, or all of them.
                let all = p.kind == Kind::TwinScope && p.p[3] > 0.;
                let mut x = [[0.; N]; 4];
                for (c, x) in x.iter_mut().enumerate().take(count) {
                    let mut add = |slot: usize| {
                        let y = &self.outs[p.base + slot * p.width + c * 2];
                        (0..n).for_each(|i| x[i] += y[i]);
                    };
                    match (p.voiced && all, slot) {
                        (true, _) => self.live.iter().for_each(|s| add(*s)),
                        (_, Some(slot)) => add(slot),
                        _ => {}
                    }
                }
                let time = if p.kind == Kind::TwinScope {
                    p.p[0]
                } else {
                    0.
                };
                p.probe.picture(tap, k, &x[..count], n, time);
            }
            match slot {
                Some(slot) => {
                    let x = &self.outs[p.base + slot * p.width];
                    p.probe.write(tap, x, n);
                }
                None => p.probe.write(tap, &[0.; N], n),
            }
        }
    }

    /// Run one node for samples `a..b`, for every voice that needs it.
    fn node(&mut self, k: usize, a: usize, b: usize) {
        if self.procs[k].gliding > 0 {
            self.procs[k].step();
        }
        let rate = self.fast().0;
        if self.procs[k].led() {
            self.procs[k].lead(&self.now, a, rate);
        }
        let count = if self.procs[k].voiced {
            self.live.len()
        } else {
            1
        };
        if let Some(t) = self.procs[k].tape {
            // The line or recording is lent for the time being.
            self.procs[k].space = std::mem::replace(&mut self.procs[t].space, Space::None);
        }
        for j in 0..count {
            let slot = if self.procs[k].voiced {
                self.live[j]
            } else {
                0
            };
            self.gather(k, slot, a, b);
            let p = &mut self.procs[k];
            let lane = if p.voiced {
                &self.lanes[slot]
            } else {
                &self.silent
            };
            let io = Io {
                x: &self.ins,
                on: p.patched,
                a,
                b,
                chans: 1 + usize::from(p.stereo),
                slot,
                lane,
                now: &self.now,
                audio: &self.audio,
                key: p.side.and_then(|i| Some(&*self.sides.get(i)?.key)),
                board: &self.board,
                rate,
            };
            let outs = &mut self.outs[p.base + slot * p.width..][..p.width];
            if let Some(gear) = p.gear.as_mut().filter(|_| p.on) {
                gear.run(p.kind, &p.p, &io, outs);
            } else if p.on {
                p.run(&io, outs);
            } else {
                outs.iter_mut().for_each(|o| o[a..b].fill(0.));
                if !p.kind.generates() && !p.normals.is_empty() {
                    for (o, x) in outs.iter_mut().zip(&io.x[0]).take(io.chans) {
                        o[a..b].copy_from_slice(&x[a..b]);
                    }
                }
            }
            // Bounded here, sums of any inputs are finite too.
            for o in outs {
                o[a..b].iter_mut().for_each(|y| *y = safe(*y));
            }
        }
        if let Some(t) = self.procs[k].tape {
            self.procs[t].space = std::mem::replace(&mut self.procs[k].space, Space::None);
        }
    }
    /// Add up what reaches the inputs of a node.
    fn gather(&mut self, k: usize, slot: usize, a: usize, b: usize) {
        if matches!(self.procs[k].kind, Kind::Flatten | Kind::PitchVoltsOut) {
            return self.flatten(k, a, b);
        }
        let p = &self.procs[k];
        let chans = 1 + usize::from(p.stereo);
        let mut wires = p.wires.iter().peekable();
        for (input, normal) in p.normals.iter().enumerate() {
            let to = &mut self.ins[input][..chans];
            if p.patched & 1 << input == 0 {
                let x = match *normal {
                    Normal::Fixed(x) => x,
                    Normal::Param(i) => p.p[i as usize],
                    Normal::Pitch if p.follows && p.voiced => {
                        let pitch = &self.lanes[slot].pitch[a..b];
                        to.iter_mut().for_each(|y| y[a..b].copy_from_slice(pitch));
                        continue;
                    }
                    Normal::Gate if p.voiced => {
                        let gate = &self.lanes[slot].gate[a..b];
                        to.iter_mut().for_each(|y| y[a..b].copy_from_slice(gate));
                        continue;
                    }
                    Normal::Pitch | Normal::Gate => 0.,
                };
                to.iter_mut().for_each(|y| y[a..b].fill(x));
                continue;
            }
            to.iter_mut().for_each(|y| y[a..b].fill(0.));
            while let Some(w) = wires.next_if(|w| w.input == input) {
                for (ch, to) in to.iter_mut().enumerate() {
                    let from = w.base + if w.mono { 0 } else { ch };
                    if w.voiced && !p.voiced {
                        for &s in &self.live {
                            let x = &self.outs[from + s * w.width];
                            let lane = &self.lanes[s];
                            let life = &lane.life;
                            if lane.shaped {
                                let amount = w.amount * self.voices[s].gain[ch];
                                let level = |i: usize| {
                                    let side = if chans > 1 { lane.sides[ch][i] } else { 1. };
                                    amount * life[i] * lane.level[i] * side
                                };
                                if w.late {
                                    let last = if a == 0 { self.before } else { a };
                                    to[a] += x[last - 1] * level(a);
                                } else {
                                    (a..b).for_each(|i| to[i] += x[i] * level(i));
                                }
                                continue;
                            }
                            let amount = if self.stack > 1 {
                                w.amount * self.voices[s].gain[ch]
                            } else {
                                w.amount
                            };
                            if w.late {
                                let last = if a == 0 { self.before } else { a };
                                to[a] += x[last - 1] * (amount * life[a]);
                            } else {
                                for ((y, x), l) in
                                    to[a..b].iter_mut().zip(&x[a..b]).zip(&life[a..b])
                                {
                                    *y += x * (amount * l);
                                }
                            }
                        }
                    } else {
                        let s = if w.voiced { slot } else { 0 };
                        let x = &self.outs[from + s * w.width];
                        if w.late {
                            let last = if a == 0 { self.before } else { a };
                            to[a] += x[last - 1] * w.amount;
                        } else {
                            for (y, x) in to[a..b].iter_mut().zip(&x[a..b]) {
                                *y += x * w.amount;
                            }
                        }
                    }
                }
            }
        }
    }
}
impl Engine {
    /// The input of a node that makes one signal out of all voices, and the
    /// number of those in the place of a second input.
    fn flatten(&mut self, k: usize, a: usize, b: usize) {
        let p = &self.procs[k];
        let chans = 1 + usize::from(p.stereo);
        // A pitch that goes out is that of the newest voice.
        let out = p.kind == Kind::PitchVoltsOut;
        let how = if out { 0 } else { p.p[0] as u8 };
        let sung = !out || p.wires.iter().any(|w| w.voiced);
        for i in a..b {
            // A voice counts for as long as it can be heard, to the frame.
            let there = || {
                let live = self.live.iter().copied();
                live.filter(|&s| self.lanes[s].life[i] > 0.)
            };
            let newest = there().max_by_key(|&s| self.voices[s].serial);
            let count = there().count();
            // On its last frame before this one, for a late cable.
            let last = if i == 0 { self.before } else { i } - 1;
            for ch in 0..chans {
                let sum = |slot: Option<usize>| {
                    let mut y = 0.;
                    for w in p.wires.iter().filter(|w| w.voiced == slot.is_some()) {
                        let from = w.base + if w.mono { 0 } else { ch };
                        let x = &self.outs[from + slot.unwrap_or(0) * w.width];
                        y += x[if w.late { last } else { i }] * w.amount;
                    }
                    y
                };
                let voices = there().map(|s| (s, sum(Some(s))));
                let y = match how {
                    0 => newest.map_or(0., |s| sum(Some(s))),
                    1 => voices.map(|(s, y)| y * self.lanes[s].life[i]).sum(),
                    2 => voices.map(|v| v.1).sum::<f32>() / count.max(1) as f32,
                    3 => voices.map(|v| v.1).reduce(f32::min).unwrap_or(0.),
                    _ => voices.map(|v| v.1).reduce(f32::max).unwrap_or(0.),
                };
                self.ins[0][ch][i] = y + sum(None);
            }
            self.ins[1][0][i] = if sung { count as f32 } else { 1. };
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    None,
    Long,
    Close,
    Loose,
}
/// Place of a copy in its stack, from -1 to 1.
fn spot(copy: u8, stack: usize) -> f32 {
    if stack < 2 {
        0.
    } else {
        2. * copy as f32 / (stack - 1) as f32 - 1.
    }
}
/// How far a copy is out of tune, and how loud on either side.
fn place(copy: u8, stack: usize, detune: f32, spread: f32) -> (f32, Frame) {
    let at = spot(copy, stack);
    let pan = at * spread;
    let level = 1. / (stack as f32).sqrt();
    let sides = [(1. - pan).min(1.), (1. + pan).min(1.)];
    (at * detune, sides.map(|g| g * level))
}
