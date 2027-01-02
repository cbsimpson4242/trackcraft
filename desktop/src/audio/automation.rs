// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation of every parameter in a project. A `Param` addresses one control
//! relative to the track or bus that owns it, a `Curve` is what a project
//! stores for it, and a `Line` its prepared runtime.
//!
//! Addresses name devices, modules and nodes by identity, never by position,
//! together with what kind of device is meant. A curve therefore follows its
//! device through any reordering, and one whose device is gone, or has become
//! something else, resolves to nothing: it is kept and does nothing.
//!
//! Values are stored from 0 to 1. `Scale` turns them into the parameter's own
//! unit. The older gain and pan envelopes stay in the lane's own fields in
//! plain units for as long as they fit there, so earlier projects keep both
//! their file format and their sound.
//!
//! A `Line` depends only on the timeline frame. Playback from anywhere, loops,
//! exports and stems therefore agree. It never allocates while it runs.
//!
//! While clips are launched, the curves they bring act where they are heard: a
//! line is told what its track plays, reads the launched clip's own curve and
//! goes back to the track's between clips. A printed performance has the same
//! clips in the arrangement, whose curves `laid` puts in the same places.
use super::{
    instruments,
    master::Master,
    modular,
    modulation::{self, run::Sway},
    plugins, rig, routing, sound, BLOCK,
};
use crate::audio::exact::Exact;
#[cfg(test)]
use crate::session::RATE;
use crate::session::{
    launcher::{road::Gauge, Lap, Motion, Rail},
    notefx::{self, Dial as NoteDial, Moving, What as Moves},
    tempo, Clip, Fx, Instrument, Lane, Rate, Section, Session, MAX_FRAMES,
};
use crate::lang::{known, own, say, Context};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::VecDeque, sync::Arc};
use trackcraft_native::dsp::{lowpass, Effect};
use trackcraft_native::glide::rounded;

#[path = "automation/twins.rs"]
pub mod twins;
#[path = "automation/dice.rs"]
pub mod dice;
pub mod lilt;
#[path = "automation/merge.rs"]
mod merge;
#[path = "automation/relative.rs"]
pub mod relative;
/// What automation clips of the launcher do to a line.
pub(crate) mod cover;
#[path = "automation/tempo.rs"]
pub mod song;
pub use dice::Dice;
use dice::{Pass, Throw};
use lilt::Beat;
pub use merge::{merged, merged_clip, soft};
pub use relative::Layer;

/// Most curves one track or bus can hold.
pub const MAX_CURVES: usize = 4096;
/// Processors with their own ramps read a line once in this many frames.
pub const TICK: u64 = 16;
/// Frames over which a held step or a jump in time is crossed, at the rate of
/// files.
pub const SOFT: u64 = 64;
/// The same at the rate of an engine. It is a whole number of ticks.
pub const fn crossing(rate: Rate) -> u64 {
    SOFT * rate.fold() as u64
}
/// How much of a step is left `since` frames after it, of those that it takes.
fn unfinished(since: u64, soft: u64) -> f32 {
    (soft - 1 - since) as f32 / soft as f32
}
/// Smaller steps than this between two curves are not crossed.
const STEP: f32 = 1. / SOFT as f32 / 4.;
/// Frames over which a control being moved reaches its new value, at the rate
/// of files.
const GLIDE: u64 = 480;

// ------------------------------------------------------------------- curves

/// How a curve travels from one point to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Hold,
    #[default]
    Linear,
    /// From -1, which leaves quickly and arrives slowly, to 1, the opposite.
    Curve(f32),
    /// Two such curves that meet halfway, the second one the other way round:
    /// from -1, which rests in the middle, to 1, which rests at both ends. The
    /// other numbers are the part of the whole way that this is, from 0 to 1,
    /// so that a way that is cut in two goes on as it was.
    Smooth(f32, f32, f32),
}
impl Shape {
    /// A curve amount, using the plain line where there is no bend.
    pub fn bent(amount: f32) -> Self {
        if amount.abs() < 0.005 {
            Shape::Linear
        } else {
            Shape::Curve(amount.clamp(-1., 1.))
        }
    }
    /// All of an S.
    pub fn smooth(amount: f32) -> Self {
        Shape::Smooth(amount.clamp(-1., 1.), 0., 1.)
    }
    pub fn amount(self) -> f32 {
        match self {
            Shape::Curve(c) | Shape::Smooth(c, ..) => c,
            _ => 0.,
        }
    }
    /// The same kind of way with more or less of a bend.
    pub fn turn(self, by: f32) -> Self {
        match self {
            Shape::Smooth(c, from, to) => Shape::Smooth((c + by).clamp(-1., 1.), from, to),
            other => Self::bent(other.amount() + by),
        }
    }
}
/// The curve family is closed under cutting: any part of one is another.
fn weight(amount: f32) -> f32 {
    (6. * amount).xexp2()
}
pub(super) fn ease(t: f32, amount: f32) -> f32 {
    t / (t + (1. - t) * weight(amount))
}
/// All of the way of an S, which is the same from both ends.
fn swing(t: f32, amount: f32) -> f32 {
    match t < 0.5 {
        true => ease(2. * t, amount) / 2.,
        false => 1. - ease(2. - 2. * t, amount) / 2.,
    }
}
/// How far a part of an S has come.
fn smooth(t: f32, amount: f32, from: f32, to: f32) -> f32 {
    let (a, b) = (swing(from, amount), swing(to, amount));
    match b - a {
        // Too short a part to be anything but straight.
        way if way < 1e-6 => t,
        way => ((swing(from + (to - from) * t, amount) - a) / way).clamp(0., 1.),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Wire", into = "Wire")]
pub struct Point {
    pub at: u64,
    /// 0 to 1 of the parameter's range.
    pub value: f32,
    /// The way to the next point.
    pub shape: Shape,
    /// How far from its value it may land on each pass.
    pub dice: Dice,
}
impl Point {
    pub fn new(at: u64, value: f32, shape: Shape) -> Self {
        let dice = Dice::None;
        Self {
            at,
            value,
            shape,
            dice,
        }
    }
}
/// Straight lines are by far the most common, and are stored without a shape.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Wire {
    Line(u64, f32),
    Bent(u64, f32, Shape),
    Random(u64, f32, Shape, Dice),
}
impl From<Wire> for Point {
    fn from(w: Wire) -> Self {
        match w {
            Wire::Line(at, value) => Self::new(at, value, Shape::Linear),
            Wire::Bent(at, value, shape) => Self::new(at, value, shape),
            Wire::Random(at, value, shape, dice) => Self {
                at,
                value,
                shape,
                dice,
            },
        }
    }
}
impl From<Point> for Wire {
    fn from(p: Point) -> Self {
        match (p.shape, p.dice) {
            (Shape::Linear, Dice::None) => Wire::Line(p.at, p.value),
            (shape, Dice::None) => Wire::Bent(p.at, p.value, shape),
            (shape, dice) => Wire::Random(p.at, p.value, shape, dice),
        }
    }
}

/// Automation of one parameter, stored with its track or bus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub param: Param,
    /// The parameter's name when it was last known, for one that is gone.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub points: Vec<Point>,
}

pub fn valid(curves: &[Curve]) -> bool {
    valid_to(MAX_FRAMES, curves)
}
/// The same with another last frame, for curves over what a clip contains.
pub fn valid_to(end: u64, curves: &[Curve]) -> bool {
    curves.len() <= MAX_CURVES
        && curves.iter().enumerate().all(|(i, c)| {
            c.label.chars().count() <= 200
                && c.param.sound()
                && curves[..i].iter().all(|x| x.param != c.param)
                && valid_points(end, &c.points)
        })
}
/// Whether points are in order, up to a last frame, and within their ranges.
pub fn valid_points(end: u64, points: &[Point]) -> bool {
    points.windows(2).all(|w| w[0].at < w[1].at)
        && points.iter().all(|p| {
            // Range checks also reject NaN.
            p.at <= end
                && (0. ..=1.).contains(&p.value)
                && p.dice.valid()
                && match p.shape {
                    Shape::Curve(c) => (-1. ..=1.).contains(&c),
                    Shape::Smooth(c, from, to) => {
                        (-1. ..=1.).contains(&c) && 0. <= from && from < to && to <= 1.
                    }
                    _ => true,
                }
        })
}

fn between(a: &Point, b: &Point, frame: u64) -> f32 {
    along(a, b, || (frame - a.at) as f32 / (b.at - a.at) as f32)
}
/// The value at a share of the way from one point to the next.
#[inline]
fn along(a: &Point, b: &Point, t: impl Fn() -> f32) -> f32 {
    match a.shape {
        Shape::Hold => a.value,
        Shape::Linear => a.value + (b.value - a.value) * t(),
        Shape::Curve(c) => a.value + (b.value - a.value) * ease(t(), c),
        Shape::Smooth(c, from, to) => a.value + (b.value - a.value) * smooth(t(), c, from, to),
    }
}
/// As `value`, also between two frames.
pub fn value_at(points: &[Point], at: f64) -> Option<f32> {
    let i = points.partition_point(|p| p.at as f64 <= at);
    match (i.checked_sub(1).map(|j| &points[j]), points.get(i)) {
        (Some(a), Some(b)) => Some(along(a, b, || {
            ((at - a.at as f64) / (b.at - a.at) as f64) as f32
        })),
        (Some(a), None) => Some(a.value),
        (None, b) => b.map(|b| b.value),
    }
}
/// Exact value at a frame. The ends extend to both sides.
pub fn value(points: &[Point], frame: u64) -> Option<f32> {
    let i = points.partition_point(|p| p.at <= frame);
    match (i.checked_sub(1).map(|j| &points[j]), points.get(i)) {
        (Some(a), Some(b)) => Some(between(a, b, frame)),
        (Some(a), None) => Some(a.value),
        (None, b) => b.map(|b| b.value),
    }
}
/// The same with held steps crossed over `SOFT` frames, as lines are played.
pub fn softened(points: &[Point], frame: u64) -> Option<f32> {
    let now = value(points, frame)?;
    let i = points.partition_point(|p| p.at <= frame);
    let mut rest = 0.;
    for j in (1..i).rev() {
        let since = frame - points[j].at;
        if since >= SOFT {
            break;
        }
        if points[j - 1].shape == Shape::Hold {
            let left = (SOFT - 1 - since) as f32 / SOFT as f32;
            rest += (points[j - 1].value - points[j].value) * left;
        }
    }
    Some(now + rest)
}
/// The points that decide what a curve is between two frames: those inside, and
/// what leads there and on. Nothing there changes, to the last bit.
pub fn around(points: &[Point], (from, to): (u64, u64)) -> &[Point] {
    let first = points.partition_point(|p| p.at <= from.saturating_sub(SOFT));
    let last = points.partition_point(|p| p.at < to);
    &points[first.saturating_sub(1)..(last + 1).min(points.len())]
}
/// Whether a curve moves between two frames, both included.
pub(crate) fn stirs(points: &[Point], (from, to): (u64, u64)) -> bool {
    let first = points.partition_point(|p| p.at <= from).saturating_sub(1);
    let last = points.partition_point(|p| p.at <= to);
    // What comes behind has no say where the last one before it holds.
    let held = last > first && points[last - 1].shape == Shape::Hold;
    let near = &points[first..(last + usize::from(!held)).min(points.len())];
    near.iter().any(|p| !p.level(&near[0]) || p.dice.some())
}
/// Add a point on the curve without changing it. Returns its position.
pub fn cut(points: &mut Vec<Point>, at: u64) -> Option<usize> {
    let i = match points.binary_search_by_key(&at, |p| p.at) {
        Ok(i) => return Some(i),
        Err(i) => i,
    };
    let here = value(points, at)?;
    let mut shape = Shape::Linear;
    let mut dice = Dice::None;
    if let (Some(a), Some(b)) = (i.checked_sub(1).map(|j| points[j]), points.get(i).copied()) {
        shape = a.shape;
        if a.dice.some() || b.dice.some() {
            let one = |p: Point, value| Point { value, ..p }.plain();
            dice = Dice::between(&a, &b, between(&one(a, 0.), &one(b, 1.), at));
        }
        if let Shape::Curve(c) = a.shape {
            // Both parts of the curve are curves of the same family.
            let t = (at - a.at) as f32 / (b.at - a.at) as f32;
            let k = weight(c);
            let middle = t + (1. - t) * k;
            points[i - 1].shape = Shape::bent((k / middle).xlog2() / 6.);
            shape = Shape::bent(middle.xlog2() / 6.);
        }
        if let Shape::Smooth(c, from, to) = a.shape {
            let t = (at - a.at) as f32 / (b.at - a.at) as f32;
            let middle = from + (to - from) * t;
            let part = |from, to| match from < to {
                true => Shape::Smooth(c, from, to),
                false => Shape::Linear,
            };
            points[i - 1].shape = part(from, middle);
            shape = part(middle, to);
        }
    } else if let Some(last) = points.last().filter(|_| i > 0) {
        (shape, dice) = (last.shape, last.dice);
    } else if let Some(first) = points.first() {
        dice = first.dice;
    }
    let here = Point::new(at, here, shape);
    points.insert(i, Point { dice, ..here });
    Some(i)
}

// --------------------------------------------------------------- parameters

/// What `Param` is relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// By position.
    Track(usize),
    /// By identifier. The project itself is `PROJECT`.
    Bus(u16),
    /// A clip of a track, both by position. Its curves act on the track's
    /// parameters ahead of the fader, for as long as the clip plays, and take
    /// the place of the track's own curves there. A copy in a slot does the
    /// same while it is launched.
    Clip(usize, usize),
    /// An automation clip in a slot of a track or bus. Its curves move their
    /// settings, those of the strip as well, while it is launched. For whoever
    /// edits them, their times are frames of the clip.
    Slot(Rail, usize),
}
impl Owner {
    /// The project itself, under the number that no bus has: its tempo, the
    /// crossfader and the cue, and the knobs that all tracks share.
    pub const PROJECT: Self = Self::Bus(0);
    /// Whose parameters are meant.
    pub fn host(self) -> Self {
        match self {
            Owner::Clip(i, _) => Owner::Track(i),
            Owner::Slot(rail, _) => rail.owner(),
            owner => owner,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Knob {
    Amount,
    Feedback,
    Mix,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    Threshold,
    Ratio,
    Range,
    Attack,
    Release,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    Attack,
    Release,
    SecondSine,
    Interval,
    PhaseMod,
}

/// What moves in one zone of the sampler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Tune,
    Gain,
    Pan,
}
impl Place {
    pub const ALL: [Self; 3] = [Self::Tune, Self::Gain, Self::Pan];
}

/// One parameter of a track or bus. Names are part of the file format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Param {
    /// The gain and pan envelopes ahead of a track's devices.
    Gain,
    Pan,
    /// The mixer strip.
    Volume,
    Balance,
    Mute,
    /// The older shared room.
    Room,
    Tremolo,
    AutoPan,
    /// The send to this bus.
    Send(u16),
    Sidechain(Response),
    /// A filter, drive or delay in the track's device chain.
    Insert {
        device: u16,
        fx: Fx,
        knob: Knob,
    },
    /// A module of the track's sound, or of a bus's effects.
    Module {
        module: u16,
        kind: sound::Kind,
        param: u8,
    },
    Macro(u8),
    /// A node of the modular patch.
    Node {
        node: u16,
        kind: modular::Kind,
        param: u8,
    },
    /// A setting of a note effect, or of a step of its pattern, by the lasting
    /// identity of the effect. See `notefx::PATTERN`.
    Notes {
        effect: u16,
        kind: notefx::Kind,
        param: u16,
    },
    /// A node of the patch that a note effect is.
    NoteNode {
        effect: u16,
        node: u16,
        kind: modular::Kind,
        param: u8,
    },
    /// The built-in synthesizer, drums or sampler.
    Instrument(Tone),
    /// A setting of an instrument of the collection, by its lasting name.
    Patch {
        kind: instruments::Kind,
        id: String,
    },
    /// A setting of one zone of the sampler.
    Zone {
        zone: u16,
        place: Place,
    },
    /// A hosted plug-in's parameter by the plug-in's own identifiers.
    Plugin {
        plugin: String,
        id: u32,
    },
    /// The same of a plug-in among the sound devices, by the device's address.
    Hosted {
        module: u16,
        id: u32,
    },
    /// The same of a plug-in ahead of the instrument, by its position.
    Player {
        at: u8,
        id: u32,
    },
    /// A controller of the instrument outside that plays the track's notes.
    Control(u8),
    /// A setting of a modulator of the track or bus.
    Modulator {
        modulator: u16,
        kind: modulation::Kind,
        param: u8,
    },
    /// How far a route of a modulator reaches.
    Route {
        modulator: u16,
        route: u16,
    },
    /// Pitch, level or place of every voice of an instrument of the
    /// collection. It has no knob, and only modulators move it.
    Voice(Place),
    /// A knob of the project, by number.
    Global(u8),
    /// Tempo of the project. The points of its curve are those of the map.
    Tempo,
    /// Controls of the whole mix: the crossfader, the level of the cue, and
    /// how it shares an output with the mix.
    Crossfade,
    CueLevel,
    CueMix,
    /// The level of everything of a stem type, behind the faders of its members.
    Trim(crate::session::stemtypes::Type),
    /// Something in a chain of the track's instrument container, by the lasting
    /// address of the chain.
    Within {
        cell: u16,
        param: Box<Param>,
    },
    /// A setting of the container itself.
    Rig(u8),
    /// Which keys and velocities one of its chains answers to. See
    /// `session::rig::EDGES`.
    Edge {
        cell: u16,
        edge: u8,
    },
    /// One setting of the project's groove.
    Groove(Beat),
    /// What is laid over the value of another setting, also of one in a chain:
    /// this is always the outside of an address. See `relative`.
    Over(Layer, Box<Param>),
}
impl Param {
    /// Belongs to the project itself.
    pub fn project(&self) -> bool {
        use Param::{Crossfade, CueLevel, CueMix, Global, Groove, Tempo, Trim};
        matches!(
            self.base(),
            Global(_) | Groove(_) | Tempo | Crossfade | CueLevel | CueMix | Trim(_)
        )
    }
    /// Belongs to the mixer strip, after a bounce's tap.
    pub fn strip(&self) -> bool {
        matches!(
            self.base(),
            Param::Volume
                | Param::Balance
                | Param::Mute
                | Param::Room
                | Param::Send(_)
                | Param::Sidechain(_)
        )
    }
    /// Belongs to the instrument that plays the track's notes. Its settings
    /// are part of the rendered audio, so moving ones are played live.
    pub fn played(&self) -> bool {
        matches!(
            self.base(),
            Param::Instrument(_) | Param::Patch { .. } | Param::Zone { .. } | Param::Voice(_)
        )
    }
    /// The same setting in the chain at the end of a way.
    pub fn under(self, way: crate::session::rig::Way) -> Self {
        if let Param::Over(layer, of) = self {
            return Param::Over(layer, Box::new(of.under(way)));
        }
        let cells = way.path().iter().rev();
        cells.fold(self, |param, &cell| Param::Within {
            cell,
            param: Box::new(param),
        })
    }
    /// What it is called in the chain at the end of a way, if it is in there.
    pub fn past(&self, way: crate::session::rig::Way) -> Option<Cow<'_, Self>> {
        if let Param::Over(layer, of) = self {
            let own = of.past(way)?;
            return Some(Cow::Owned(own.kind(Some(*layer))));
        }
        let own = way.path().iter().try_fold(self, |p, id| match p {
            Param::Within { cell, param } if cell == id => Some(&**param),
            _ => None,
        });
        own.map(Cow::Borrowed)
    }
    /// The chain that it is in, and what it is called there. For a curve that
    /// is laid over a setting this is about the setting.
    pub fn split(&self) -> (crate::session::rig::Way, &Self) {
        let (mut way, mut own) = (crate::session::rig::Way::default(), self.base());
        while let Param::Within { cell, param } = own {
            (way, own) = (way.then(*cell), param);
        }
        (way, own)
    }
    /// What is meant at the end of a way through chains.
    pub fn inmost(&self) -> &Self {
        match self {
            Param::Within { param, .. } | Param::Over(_, param) => param.inmost(),
            param => param,
        }
    }
    /// One of the two curves every track has.
    pub fn envelope(&self) -> bool {
        matches!(self, Param::Gain | Param::Pan)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Taper {
    Lin,
    Log,
    /// Finer near the start, and reaching zero.
    Cube,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Gain,
    Pan,
    /// Between the sides of the crossfader.
    Cross,
    Switch,
    /// In hundredths.
    Percent,
    Db,
    Hz,
    Ms,
    Beats,
    Ratio,
    Semitones,
    Cents,
    Whole,
    Tempo,
    /// Up or down by a part of the whole range, or by so many steps.
    Offset,
    Paces,
    /// One of a few note lengths, by position.
    Named(&'static [(u32, &'static str)]),
    /// Whatever the plug-in calls it: its instance and parameter.
    Hosted(u64, u32),
}
/// Range, unit and taper of a parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    Sound(&'static sound::Spec),
    Node(&'static modular::Spec),
    Patch(&'static instruments::Param),
    Notes(&'static notefx::Spec),
    Own(Range),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    min: f64,
    max: f64,
    taper: Taper,
    unit: Unit,
    /// Number of discrete steps, zero for a continuous control.
    steps: u32,
}
const fn range(min: f64, max: f64, taper: Taper, unit: Unit) -> Scale {
    Scale::Own(Range {
        min,
        max,
        taper,
        unit,
        steps: 0,
    })
}
const FADER: Scale = range(0., 2., Taper::Lin, Unit::Gain);
const SIDES: Scale = range(-1., 1., Taper::Lin, Unit::Pan);
const PART: Scale = range(0., 1., Taper::Lin, Unit::Percent);
const CROSS: Scale = range(0., 1., Taper::Lin, Unit::Cross);
const SWITCH: Scale = Scale::Own(Range {
    min: 0.,
    max: 1.,
    taper: Taper::Lin,
    unit: Unit::Switch,
    steps: 1,
});
impl Scale {
    pub fn norm(&self, plain: f64) -> f32 {
        let r = match self {
            Scale::Sound(s) => return s.norm(plain as f32),
            Scale::Node(s) => return s.norm(plain as f32),
            Scale::Patch(p) => return p.norm(plain as f32),
            Scale::Notes(s) => return s.norm(plain as f32),
            Scale::Own(r) => r,
        };
        let v = plain.clamp(r.min, r.max);
        let n = match r.taper {
            _ if r.max <= r.min => 0.,
            Taper::Lin => (v - r.min) / (r.max - r.min),
            Taper::Log => (v / r.min).xln() / (r.max / r.min).xln(),
            Taper::Cube => ((v - r.min) / (r.max - r.min)).xcbrt(),
        };
        (n as f32).clamp(0., 1.)
    }
    pub fn plain(&self, norm: f32) -> f64 {
        let r = match self {
            Scale::Sound(s) => return s.land(norm) as f64,
            Scale::Node(s) => return s.value(norm) as f64,
            Scale::Patch(p) => return p.plain(norm) as f64,
            Scale::Notes(s) => return s.land(norm) as f64,
            Scale::Own(r) => r,
        };
        let mut n = norm.clamp(0., 1.) as f64;
        if r.steps > 0 {
            n = (n * r.steps as f64).round() / r.steps as f64;
        }
        let v = match r.taper {
            Taper::Lin => r.min + (r.max - r.min) * n,
            Taper::Log => r.min * (r.max / r.min).xpowf(n),
            Taper::Cube => r.min + (r.max - r.min) * n * n * n,
        };
        v.clamp(r.min, r.max)
    }
    /// Discrete steps from one end to the other, zero for a continuous control.
    pub fn steps(&self) -> u32 {
        match self {
            Scale::Sound(s) => s.steps(),
            Scale::Node(s) if s.whole() => (s.max - s.min) as u32,
            Scale::Node(_) => 0,
            Scale::Patch(p) if p.whole() => (p.max - p.min) as u32,
            Scale::Patch(_) => 0,
            Scale::Notes(s) => s.steps(),
            Scale::Own(r) => r.steps,
        }
    }
    /// The instance and parameter of a plug-in that this is the range of. What
    /// is typed for it only the plug-in understands.
    pub fn hosted(&self) -> Option<(u64, u32)> {
        match self {
            Scale::Own(Range {
                unit: Unit::Hosted(uid, id),
                ..
            }) => Some((*uid, *id)),
            _ => None,
        }
    }
    /// The value in the parameter's own unit.
    pub fn show(&self, norm: f32) -> String {
        let v = self.plain(norm);
        let r = match self {
            Scale::Sound(s) => return s.show(v as f32),
            Scale::Node(s) => return s.show(v as f32),
            Scale::Patch(p) => return p.show(v as f32),
            Scale::Notes(s) => return s.show(v as i16),
            Scale::Own(r) => r,
        };
        match r.unit {
            Unit::Gain if v < 0.001 => say("-inf dB").into(),
            // Avoid printing negative zero at unity.
            Unit::Gain => told!("{what:.1} dB", what = (200. * v.xlog10()).round() / 10. + 0.),
            Unit::Pan => match (v * 100.).round() as i32 {
                0 => say("C").into(),
                n if n < 0 => told!("{number} L", number = -n),
                n => told!("{number} R", number = n),
            },
            Unit::Cross => match (v * 200. - 100.).round() as i32 {
                0 => say("Middle").into(),
                n if n < 0 => format!("{} A", -n),
                n => format!("{n} B"),
            },
            Unit::Switch => say(if v >= 0.5 { "On" } else { "Off" }).into(),
            Unit::Percent => told!("{number:.0}%", number = v * 100.),
            Unit::Db => told!("{v:.1} dB", v),
            Unit::Hz if v >= 1000. => told!("{number:.2} kHz", number = v / 1000.),
            Unit::Hz => told!("{v:.0} Hz", v),
            Unit::Ms if v >= 1000. => told!("{number:.2} s", number = v / 1000.),
            Unit::Ms if v >= 100. => told!("{v:.0} ms", v),
            Unit::Ms => told!("{v:.1} ms", v),
            Unit::Beats => told!("{v:.2} beats", v),
            Unit::Ratio => told!("{v:.1}:1", v),
            Unit::Semitones => told!("{v:+.1} st", v),
            Unit::Cents => told!("{what:+.0} ct", what = v),
            Unit::Whole => told!("{v:.0}", v),
            Unit::Tempo => told!("{v:.2} BPM", v),
            Unit::Offset => relative::offset(v),
            Unit::Paces => relative::paces(v),
            Unit::Named(all) => all.get(v as usize).map_or("", |x| say(x.1)).into(),
            Unit::Hosted(uid, id) => match plugins::live::text(uid, id, v) {
                Some(text) => text,
                None if r.steps == 1 => say(if norm >= 0.5 { "On" } else { "Off" }).into(),
                None if r.steps > 0 => told!("{v:.0}", v),
                None => told!("{v:.3}", v),
            },
        }
    }
}

/// What an address resolves to in a project.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// The device, or the part of the mixer.
    pub group: String,
    pub name: String,
    pub scale: Scale,
}
impl Info {
    pub fn label(&self) -> String {
        format!("{} • {}", self.group, self.name)
    }
}

pub(super) fn plugin_scale(uid: u64, p: &plugins::Param) -> Scale {
    Scale::Own(Range {
        min: p.min,
        max: p.max,
        taper: Taper::Lin,
        unit: Unit::Hosted(uid, p.id),
        steps: p.steps,
    })
}
pub fn knob_scale(fx: Fx, knob: Knob) -> Option<(&'static str, Scale)> {
    use Taper::*;
    Some(match (fx, knob) {
        (Fx::Filter, Knob::Amount) => ("Cutoff", range(30., 20000., Log, Unit::Hz)),
        (Fx::Drive, Knob::Amount) => ("Drive", range(0., 24., Lin, Unit::Db)),
        (Fx::Delay, Knob::Amount) => ("Time", range(0.0625, 2., Lin, Unit::Beats)),
        (Fx::Delay, Knob::Feedback) => ("Feedback", range(0., 0.85, Lin, Unit::Percent)),
        (Fx::Delay, Knob::Mix) => ("Mix", PART),
        _ => return None,
    })
}
fn response_scale(r: Response) -> (&'static str, Scale) {
    use Taper::*;
    match r {
        Response::Threshold => ("Threshold", range(-60., 0., Lin, Unit::Db)),
        Response::Ratio => ("Ratio", range(1., 20., Log, Unit::Ratio)),
        Response::Range => ("Range", range(0., 60., Lin, Unit::Db)),
        Response::Attack => ("Attack", range(0.1, 200., Log, Unit::Ms)),
        Response::Release => ("Release", range(1., 2000., Log, Unit::Ms)),
    }
}
fn tone_scale(t: Tone) -> (&'static str, Scale) {
    use Taper::*;
    match t {
        Tone::Attack => ("Attack", range(0., 2000., Cube, Unit::Ms)),
        Tone::Release => ("Release", range(0., 5000., Cube, Unit::Ms)),
        Tone::SecondSine => ("Second sine", PART),
        Tone::Interval => ("Interval", range(-24., 24., Lin, Unit::Semitones)),
        Tone::PhaseMod => ("Phase mod", PART),
    }
}
/// An instrument setting in milliseconds, semitones or as a share of one.
pub fn tone(t: Tone, norm: f32) -> f64 {
    tone_scale(t).1.plain(norm)
}
const RESPONSES: [Response; 5] = [
    Response::Threshold,
    Response::Ratio,
    Response::Range,
    Response::Attack,
    Response::Release,
];
fn place_scale(p: Place) -> (&'static str, Scale) {
    use Taper::*;
    match p {
        Place::Tune => ("Tune", range(-1200., 1200., Lin, Unit::Cents)),
        Place::Gain => ("Gain", range(-60., 24., Lin, Unit::Db)),
        Place::Pan => ("Pan", SIDES),
    }
}
/// Where a setting of a zone is within its range.
pub(crate) fn placed(p: Place, value: f32) -> f32 {
    place_scale(p).1.norm(value as f64)
}
/// What modulators can do to a voice as a whole.
fn whole_scale(p: Place) -> (&'static str, Scale) {
    use Taper::*;
    let pitch = modulation::voices::PITCH as f64;
    match p {
        Place::Tune => ("Pitch", range(-pitch, pitch, Lin, Unit::Semitones)),
        Place::Gain => ("Level", FADER),
        Place::Pan => ("Pan", SIDES),
    }
}
/// The instrument of the collection that plays a lane's notes.
fn patch(l: &Lane) -> Option<&instruments::Patch> {
    let printed = l.has_appended_audio || l.effect_print.is_some();
    let s = l.sequence.as_ref().filter(|_| !printed)?;
    s.patch.as_deref()
}
/// The identity of every zone of a sampler, as `device_ids`.
fn zone_ids(l: &Lane, p: &instruments::Patch) -> Vec<u16> {
    let used = named(l).filter_map(|p| match *p {
        Param::Zone { zone, .. } => Some(zone),
        _ => None,
    });
    identities(p.zones.iter().map(|z| z.id), used)
}
/// The place of the zone that an address names.
pub(super) fn zone_at(l: &Lane, param: &Param) -> Option<usize> {
    match param {
        Param::Zone { zone: id, .. } => zone(l, *id),
        _ => None,
    }
}
fn zone(l: &Lane, id: u16) -> Option<usize> {
    let p = patch(l)?;
    zone_ids(l, p).iter().position(|&z| z == id)
}
/// The address of a setting of a sampler's zone, by position.
pub fn zone_param(l: &Lane, at: usize, place: Place) -> Option<Param> {
    let zone = *zone_ids(l, patch(l)?).get(at)?;
    Some(Param::Zone { zone, place })
}
/// What a pad of the drum machine is called, or a group of settings.
fn patch_group(p: &instruments::Patch, i: usize) -> String {
    let title = known(p.kind.layout().title(i)).words();
    match instruments::pad_at(p.kind, i) {
        Some((pad, _)) => match p.pad_name(pad) {
            Some(name) => told!("{title} {name}", title, name = own(&name)),
            None => title.into(),
        },
        None => title.into(),
    }
}
/// A knob is called after what it does for the sound on its pad.
fn patch_name(p: &instruments::Patch, i: usize) -> Option<String> {
    let knob = instruments::pad_at(p.kind, i).and_then(|(pad, k)| {
        let knob = instruments::knob_at(k)?;
        Some(p.pad_knobs(pad)[knob])
    });
    let knob = knob.or_else(|| p.knob_name(i));
    match knob {
        Some("-") => None,
        Some(name) => Some(say(name).into()),
        None => Some(say(p.kind.layout().param(i).name).into()),
    }
}
/// What the lane's own instrument reacts to.
fn tones(l: &Lane) -> &'static [Tone] {
    let printed = l.has_appended_audio || l.effect_print.is_some();
    match l.sequence.as_ref().filter(|_| !printed) {
        None => &[],
        Some(s) => match s.instrument {
            Instrument::Patch => &[],
            Instrument::Synth => &[
                Tone::Attack,
                Tone::Release,
                Tone::SecondSine,
                Tone::Interval,
                Tone::PhaseMod,
            ],
            Instrument::Drums => &[Tone::Release],
            Instrument::Sampler => &[Tone::Attack, Tone::Release],
        },
    }
}

/// The identity of every device in a chain. Devices get one stored when they
/// are first automated; until then it follows from their place.
pub fn device_ids(l: &Lane) -> Vec<u16> {
    let used = named(l).filter_map(|p| match *p {
        Param::Insert { device, .. } => Some(device),
        _ => None,
    });
    let homes = l.modulation.list.iter().filter_map(|m| match m.home {
        modulation::Home::Insert(id) => Some(id),
        _ => None,
    });
    let used = used.chain(homes);
    identities(l.chain.iter().map(|d| d.id), used)
}
/// The note effects of a lane, with those in others behind the one that holds
/// them.
fn effects(l: &Lane) -> Vec<&notefx::Device> {
    l.sequence.as_ref().map_or(vec![], |s| s.fx.all())
}
/// The identity of every note effect, as `device_ids`. No two are the same.
pub fn note_ids(l: &Lane) -> Vec<u16> {
    let used = named(l).filter_map(|p| match *p {
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => Some(effect),
        _ => None,
    });
    let homes = l.modulation.list.iter().filter_map(|m| match m.home {
        modulation::Home::Notes(id) => Some(id),
        _ => None,
    });
    let all = effects(l);
    let twice = |i: usize| all[..i].iter().any(|d| d.id == all[i].id);
    let own = (0..all.len()).map(|i| if twice(i) { 0 } else { all[i].id });
    identities(own, used.chain(homes))
}
/// Store them, so that they last.
pub fn settle_notes(l: &mut Lane) {
    let ids = note_ids(l);
    let mut ids = ids.into_iter();
    if let Some(s) = &mut l.sequence {
        s.fx.each_mut(&mut |d| d.id = ids.next().unwrap_or(d.id));
    }
}
/// Get a chain from elsewhere ready for a lane: nothing there takes one of its
/// effects for another one, and pages of remote controls go along.
pub fn rename_notes(l: &Lane, chain: &mut notefx::Chain) {
    let mut used = note_ids(l);
    used.extend(named(l).filter_map(|p| match *p {
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => Some(effect),
        _ => None,
    }));
    used.extend(l.modulation.list.iter().filter_map(|m| match m.home {
        modulation::Home::Notes(id) => Some(id),
        _ => None,
    }));
    chain.each_mut(&mut |d| {
        if d.id == 0 {
            return;
        }
        let id = (1..=u16::MAX).find(|id| !used.contains(id)).unwrap_or(0);
        used.push(id);
        d.id = id;
        let slots = d.remotes.0.iter_mut().flat_map(|p| p.slots.iter_mut());
        for s in slots.flatten() {
            if let Param::Notes { effect, .. } | Param::NoteNode { effect, .. } = &mut s.param {
                *effect = id;
            }
        }
    });
}
/// The place of the note effect that an address names.
fn effect_at(l: &Lane, id: u16) -> Option<usize> {
    note_ids(l).iter().position(|&d| d == id)
}
/// The address of a setting of a note effect, by position.
pub fn note_param(l: &Lane, at: usize, param: u16) -> Option<Param> {
    let d = *effects(l).get(at)?;
    d.setting(param)?;
    Some(Param::Notes {
        effect: note_ids(l)[at],
        kind: d.kind,
        param,
    })
}
/// The same for a node of the patch that one is.
pub fn note_node(l: &Lane, at: usize, node: u16, param: u8) -> Option<Param> {
    let p = effects(l).get(at)?.patch.as_ref()?.patch();
    let kind = p.node(node)?.kind;
    kind.info().params.get(param as usize)?;
    Some(Param::NoteNode {
        effect: note_ids(l)[at],
        node,
        kind,
        param,
    })
}
/// Which setting of a lane's note effects an address names, if it can move.
fn note_dial(l: &Lane, ids: &[u16], param: &Param) -> Option<NoteDial> {
    let place = |id: u16| ids.iter().position(|&x| x == id);
    match *param.base() {
        Param::Notes {
            effect,
            kind,
            param,
        } => {
            let device = place(effect)?;
            let d = &effects(l)[device];
            let can = d.kind == kind && d.setting(param).is_some() && !d.settled(param);
            can.then_some(NoteDial {
                device,
                what: Moves::Setting(param),
            })
        }
        Param::NoteNode {
            effect,
            node,
            kind,
            param,
        } => {
            let device = place(effect)?;
            let n = effects(l)[device].patch.as_ref()?.patch().node(node)?;
            let known = n.kind == kind && kind.info().params.len() > param.into();
            (known && !kind.settled(param.into())).then_some(NoteDial {
                device,
                what: Moves::Node(node, param),
            })
        }
        _ => None,
    }
}
/// The settings of a lane's note effects that move, on the track or in one of
/// its clips or slots.
pub(crate) fn note_dials(l: &Lane) -> Moving {
    if effects(l).is_empty() {
        return Moving::default();
    }
    let ids = note_ids(l);
    // Points may come and go while it plays, so a curve counts without any.
    let moved = stored(l).map(|c| &c.param).chain(modulation::reached(l));
    let mut out: Vec<NoteDial> = vec![];
    for dial in moved.filter_map(|p| note_dial(l, &ids, p)) {
        if effects(l)[dial.device].on && !out.contains(&dial) {
            out.push(dial);
        }
    }
    out.sort_unstable();
    Moving(out)
}
/// How far the note effects of a lane look ahead while modulators move them, in
/// sixteenths of a quarter's tick. An engine keeps what modulators did for this
/// long, so one that runs can only go on with as much or less.
pub fn note_ahead(l: &Lane) -> i64 {
    let ids = note_ids(l);
    match modulation::reached(l).any(|p| note_dial(l, &ids, p).is_some()) {
        true => l
            .sequence
            .as_ref()
            .map_or(0, |s| {
                // At the fastest tempo that one of its clips comes along.
                let flows = l.clips.iter().filter_map(|c| c.flow.as_ref());
                let all = flows.map(|f| f.range().1).fold(s.bpm.f64(), f64::max);
                s.fx.wait_until(&note_dials(l), all.into())
            }),
        false => 0,
    }
}
/// Whether the notes of a track, or what moves its note effects, differ, so
/// that others who listen to its chords have to look again.
pub fn notes_differ(old: &crate::session::Track, new: &crate::session::Track) -> bool {
    let curves = |t: &crate::session::Track| -> Vec<Curve> {
        let own =
            |c: &&Curve| matches!(c.param.base(), Param::Notes { .. } | Param::NoteNode { .. });
        stored(&t.lane).filter(own).cloned().collect()
    };
    let (a, b) = (&old.lane, &new.lane);
    a.sequence != b.sequence || a.clips != b.clips || curves(old) != curves(new)
}
/// Take the lines of a track's note effects, in the order of `note_dials`.
pub(super) fn note_lines(s: &Session, track: usize, lines: &mut Vec<Line>) -> Vec<Line> {
    let own = |p: &Param| matches!(p, Param::Notes { .. } | Param::NoteNode { .. });
    let mut mine = take(lines, own);
    let Some(l) = s.tracks.get(track).map(|t| &t.lane) else {
        return vec![];
    };
    let ids = note_ids(l);
    let line = |d: &NoteDial| {
        let at = mine
            .iter()
            .position(|x| note_dial(l, &ids, &x.param) == Some(*d));
        // One that is there for sure stands still at worst.
        at.map_or_else(|| Line::fixed(Param::Gain, 0., s.rate), |i| mine.swap_remove(i))
    };
    note_dials(l).0.iter().map(line).collect()
}
/// Where the settings of a track's note effects are in the arrangement, apart
/// from what modulators do, for whoever asks about its notes ahead of time.
pub(crate) struct Foreseen(Vec<Line>);
impl Foreseen {
    /// None if nothing of it moves.
    pub fn new(s: &Session, t: &crate::session::Track) -> Option<Self> {
        let track = s.tracks.iter().position(|o| std::ptr::eq(o, t))?;
        if note_dials(&t.lane).0.is_empty() {
            return None;
        }
        let mut all = lines(s, Owner::Track(track));
        Some(Self(note_lines(s, track, &mut all)))
    }
    /// The place of one of them at a frame of the timeline.
    pub fn at(&self, dial: usize, frame: u64) -> f32 {
        self.0.get(dial).map_or(0., |l| l.pure(frame))
    }
}
fn identities(ids: impl Iterator<Item = u16> + Clone, used: impl Iterator<Item = u16>) -> Vec<u16> {
    let mut last = ids.clone().chain(used).max().unwrap_or(0);
    ids.map(|id| {
        if id == 0 {
            last = last.saturating_add(1);
            last
        } else {
            id
        }
    })
    .collect()
}
/// Every clip a lane can play, in the arrangement and in its slots.
fn played(l: &Lane) -> impl Iterator<Item = &Clip> {
    l.clips.iter().chain(l.slots.iter().flatten().flatten())
}
/// Every curve stored with a lane and its clips.
fn stored(l: &Lane) -> impl Iterator<Item = &Curve> {
    let swept = crate::session::launcher::sweeps::curves(&l.sweeps);
    l.curves
        .iter()
        .chain(played(l).flat_map(|c| &c.curves))
        .chain(swept)
}
/// Every address that a curve or a modulator of a lane names, so that nothing
/// new takes the place of what one of them was meant for.
pub(crate) fn named(l: &Lane) -> impl Iterator<Item = &Param> {
    let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
    let shown = l.strands.params();
    // Nothing to look for where there are no devices or zones to tell apart.
    let any = !l.chain.is_empty() || l.sequence.is_some();
    let carried = if any { l.carried() } else { vec![] };
    stored(l)
        .map(|c| &c.param)
        .chain(routes.map(|r| &r.to))
        .chain(shown)
        .map(Param::base)
        .chain(carried)
}
/// The devices of a chain with their identities.
pub(crate) fn devices(l: &Lane) -> impl Iterator<Item = (u16, &crate::session::Device)> {
    device_ids(l).into_iter().zip(&l.chain)
}
/// Store the identity of the device an address names, so that it lasts.
pub fn settle(s: &mut Session, owner: Owner, param: &Param) {
    let param = param.base();
    if let Owner::Track(i) = owner.host() {
        if let Some(t) = s.tracks.get_mut(i) {
            settle_lane(&mut t.lane, param);
        }
    }
}
fn settle_lane(l: &mut Lane, param: &Param) {
    match param {
        Param::Within { cell, param } => {
            let cell = l.rig.as_mut().and_then(|r| r.cell_mut(*cell));
            if let Some(c) = cell {
                settle_lane(&mut c.lane, param);
            }
        }
        Param::Zone { zone, .. } => {
            let ids = patch(l).map(|p| zone_ids(l, p));
            let ids = ids.filter(|ids| ids.contains(zone)).unwrap_or_default();
            let patch = l.sequence.as_mut().and_then(|s| s.patch.as_mut());
            for (z, id) in patch.into_iter().flat_map(|p| &mut p.zones).zip(ids) {
                z.id = id;
            }
        }
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => {
            if effect_at(l, *effect).is_some() {
                settle_notes(l);
            }
        }
        Param::Insert { device, .. } => {
            let ids = device_ids(l);
            if ids.contains(device) {
                for (d, id) in l.chain.iter_mut().zip(ids) {
                    d.id = id;
                }
            }
        }
        _ => {}
    }
}
/// The device an address names. Zero is the single quick insert of old.
fn device(l: &Lane, id: u16) -> Option<usize> {
    device_ids(l).iter().position(|&d| d == id)
}

fn sound_info(patch: &sound::Patch, word: &'static str, id: u16, kind: sound::Kind, k: u8) -> Option<Info> {
    let at = patch.index_of(id)?;
    let m = patch.module(at).filter(|m| m.kind == kind)?;
    let spec = m.kind.specs().get(k as usize)?;
    Some(Info {
        group: told!("{word} {at} {kind}", word, at = at + 1, kind = kind.name()),
        name: say(spec.name).into(),
        scale: Scale::Sound(spec),
    })
}
/// One parameter of a plug-in, in the group that the plug-in has it in.
fn hosted_info(host: &plugins::Plugin, id: u32) -> Option<Info> {
    let p = host.params().iter().find(|p| p.id == id)?;
    Some(Info {
        group: match p.group.trim_matches('/') {
            "" => host.name(),
            group => format!("{} {}", host.name(), group.replace('/', " ")),
        },
        name: p.name.clone(),
        scale: plugin_scale(host.uid(), p),
    })
}
fn module_host(p: &sound::Patch, id: u16) -> Option<&plugins::Plugin> {
    p.module(p.index_of(id)?)?.hosted.as_deref()
}
fn module_host_mut(p: &mut sound::Patch, id: u16) -> Option<&mut plugins::Plugin> {
    let at = p.index_of(id)?;
    p.module_mut(at)?.hosted.as_deref_mut()
}
fn send_info(s: &Session, sends: &[routing::Send], bus: u16) -> Option<Info> {
    sends.iter().find(|x| x.bus == bus)?;
    Some(Info {
        group: say("Sends").into(),
        name: told!("To {name}", name = s.routing.bus(bus)?.name),
        scale: FADER,
    })
}

/// What a project keeps as the name of a parameter, for the time when it is
/// gone. That is in English everywhere.
pub fn label(s: &Session, owner: Owner, param: &Param) -> Option<String> {
    crate::lang::plainly(|| info(s, owner, param).map(|i| i.label()))
}
/// The English group and name where the program speaks another language, so
/// that a search finds either.
pub fn other_name(s: &Session, owner: Owner, param: &Param) -> Option<String> {
    crate::lang::now()?;
    crate::lang::plainly(|| info(s, owner, param).map(|i| format!("{} {}", i.group, i.name)))
}
/// Describe a parameter, or None once it no longer exists. It is in the
/// language of the program.
pub fn info(s: &Session, owner: Owner, param: &Param) -> Option<Info> {
    if matches!(owner, Owner::Clip(..)) && param.strip() {
        return None;
    }
    if let Param::Over(layer, of) = param {
        return relative::info(s, owner, *layer, of);
    }
    let owner = owner.host();
    if let Param::Modulator { .. } | Param::Route { .. } = param {
        let all = modulation::all(s, owner)?;
        let mut out = modulation::info(all, param)?;
        if let (Param::Route { modulator, route }, true) = (param, crate::lang::now().is_some()) {
            // It keeps what it moves in English.
            let to = &all.get(*modulator)?.route(*route)?.to;
            out.name = info(s, owner, to).map_or(out.name, |i| i.label());
        }
        return Some(out);
    }
    let of = |group: &str, name: &str, scale| {
        Some(Info {
            group: known(group).words().into(),
            name: known(name).words().into(),
            scale,
        })
    };
    let l = match owner {
        Owner::Slot(..) => return None,
        Owner::Track(i) | Owner::Clip(i, _) => &s.tracks.get(i)?.lane,
        Owner::PROJECT => {
            return match param {
                Param::Tempo => Some(song::info()),
                Param::Crossfade => of("Master", "Crossfader", CROSS),
                Param::CueLevel => of("Master", "Cue level", FADER),
                Param::CueMix => of("Master", "Cue mix", PART),
                Param::Trim(t) => of("Stem types", &told!("{what} trim", what = t.name()), FADER),
                Param::Global(k) if (*k as usize) < modulation::kinds::KNOBS => {
                    of("Project", &s.globals.name(*k as usize), PART)
                }
                Param::Groove(b) => Some(b.info()),
                _ => None,
            }
        }
        Owner::Bus(id) => {
            let b = s.routing.bus(id)?;
            return match param {
                Param::Volume => of("Mixer", "Volume", FADER),
                Param::Balance => of("Mixer", "Pan", SIDES),
                Param::Mute => of("Mixer", "Mute", SWITCH),
                Param::Send(to) => send_info(s, &b.sends, *to),
                Param::Sidechain(r) => {
                    let (name, scale) = response_scale(*r);
                    of("Sidechain", name, scale)
                }
                Param::Module {
                    module,
                    kind,
                    param,
                } => sound_info(&b.effects, "Effect", *module, *kind, *param),
                Param::Hosted { module, id } => hosted_info(module_host(&b.effects, *module)?, *id),
                Param::Macro(n) if *n < 4 => of("Effects", &told!("Macro {number}", number = n + 1), PART),
                _ => None,
            };
        }
    };
    lane_info(s, l, param)
}
/// The same for what a track holds, or a chain on one.
fn lane_info(s: &Session, l: &Lane, param: &Param) -> Option<Info> {
    let of = |group: &str, name: &str, scale| {
        Some(Info {
            group: known(group).words().into(),
            name: known(name).words().into(),
            scale,
        })
    };
    match param {
        Param::Tempo => None,
        Param::Gain => of("Envelope", "Gain", FADER),
        Param::Pan => of("Envelope", "Pan", SIDES),
        Param::Volume => of("Mixer", "Volume", FADER),
        Param::Balance => of("Mixer", "Pan", SIDES),
        Param::Mute => of("Mixer", "Mute", SWITCH),
        Param::Room => of("Sends", "Room", PART),
        Param::Tremolo => of("Motion", "Tremolo", PART),
        Param::AutoPan => of("Motion", "Auto pan", PART),
        Param::Send(bus) => send_info(s, &l.routing.sends, *bus),
        Param::Sidechain(r) => {
            let (name, scale) = response_scale(*r);
            of("Sidechain", name, scale)
        }
        Param::Insert {
            device: id,
            fx,
            knob,
        } => {
            let (name, scale) = knob_scale(*fx, *knob)?;
            if *id == 0 {
                let quick = l.fx == *fx && *fx == Fx::Filter;
                return quick.then(|| of("Quick filter", name, scale))?;
            }
            let at = device(l, *id).filter(|&i| l.chain[i].fx == *fx)?;
            of(&told!("Device {at} {fx}", at = at + 1, fx = crate::lang::choice(&fx)), name, scale)
        }
        Param::Module {
            module,
            kind,
            param,
        } => sound_info(&l.sound, "Sound", *module, *kind, *param),
        Param::Macro(n) if *n < 4 => of("Sound", &told!("Macro {number}", number = n + 1), PART),
        Param::Macro(_) => None,
        Param::Node { node, kind, param } => {
            let at = l.modular.index_of(*node)?;
            let n = Some(&l.modular.nodes[at]).filter(|n| n.kind == *kind)?;
            let spec = n.kind.info().params.get(*param as usize)?;
            of(
                &match n.name.as_str() {
                    "" => told!("Patch {at} {kind}", at = at + 1, kind = kind.name()),
                    // A name of its own is easier to find.
                    name => told!("Patch {at} {name}", at = at + 1, name = crate::lang::own(name)),
                },
                spec.name,
                Scale::Node(spec),
            )
        }
        Param::Notes {
            effect,
            kind,
            param,
        } => {
            let at = effect_at(l, *effect)?;
            let d = Some(effects(l)[at]).filter(|d| d.kind == *kind)?;
            let (spec, _) = d.setting(*param)?;
            of(
                &told!("Notes {at} {kind}", at = at + 1, kind = kind.name()),
                &d.setting_name(*param)?,
                Scale::Notes(spec),
            )
        }
        Param::NoteNode {
            effect,
            node,
            kind,
            param,
        } => {
            let at = effect_at(l, *effect)?;
            let p = effects(l)[at].patch.as_ref()?.patch();
            let k = p.index_of(*node)?;
            let n = Some(&p.nodes[k]).filter(|n| n.kind == *kind)?;
            let spec = kind.info().params.get(*param as usize)?;
            let name = match n.name.as_str() {
                "" => kind.name(),
                name => name,
            };
            of(
                &told!("Notes {at} Patch {number} {name}", at = at + 1, number = k + 1, name = crate::lang::own(name)),
                spec.name,
                Scale::Node(spec),
            )
        }
        Param::Instrument(t) => {
            tones(l).iter().find(|x| *x == t)?;
            let (name, scale) = tone_scale(*t);
            of("Instrument", name, scale)
        }
        Param::Patch { kind, id } => {
            let p = patch(l).filter(|p| p.kind == *kind)?;
            let i = kind.layout().find(id)?;
            // A knob without a use on its pad keeps its letter.
            let name = patch_name(p, i);
            let name = name.as_deref().unwrap_or(kind.layout().param(i).name);
            of(
                &patch_group(p, i),
                name,
                Scale::Patch(kind.layout().param(i)),
            )
        }
        Param::Zone { zone: id, place } => {
            let at = zone(l, *id)?;
            let z = &patch(l)?.zones[at];
            let (name, scale) = place_scale(*place);
            of(
                told!("Zone {at} {name}", at = at + 1, name = z.name).trim_end(),
                name,
                scale,
            )
        }
        Param::Plugin { plugin, id } => {
            hosted_info(l.plugin.as_ref().filter(|p| p.id() == plugin)?, *id)
        }
        Param::Hosted { module, id } => hosted_info(module_host(&l.sound, *module)?, *id),
        Param::Player { at, id } => hosted_info(&l.players.get(*at as usize)?.plugin, *id),
        Param::Control(cc) => {
            external(l, *cc)?;
            let group = if l.midi.output.is_some() {
                "External"
            } else {
                "Controllers"
            };
            of(group, &control_name(*cc), CONTROL)
        }
        Param::Voice(place) => {
            patch(l)?;
            let (name, scale) = whole_scale(*place);
            of("Voices", name, scale)
        }
        Param::Modulator { .. } | Param::Route { .. } => modulation::info(&l.modulation, param),
        Param::Global(_) | Param::Groove(_) | Param::Over(..) => None,
        Param::Crossfade | Param::CueLevel | Param::CueMix | Param::Trim(_) => None,
        Param::Within { cell, param } => {
            let r = l.rig.as_ref().filter(|_| rig::reaches(param))?;
            let at = r.index(*cell)?;
            let i = lane_info(s, &r.cells[at].lane, param)?;
            Some(Info {
                group: told!("{title} {at} {group}", title = r.cells[at].title(), at = at + 1, group = i.group),
                ..i
            })
        }
        Param::Rig(k) => {
            let r = l.rig.as_ref()?;
            let spec = r.specs().get(*k as usize)?;
            of(r.title().text(), spec.name, Scale::Sound(spec))
        }
        Param::Edge { cell, edge } => {
            let r = l.rig.as_ref()?;
            let at = r.index(*cell)?;
            let spec = rig::EDGES.get(*edge as usize)?;
            let group = told!("{title} {at}", title = r.cells[at].title(), at = at + 1);
            of(&group, spec.name, Scale::Sound(spec))
        }
    }
}

/// Why a parameter cannot follow a curve, for the few that cannot: devices work
/// their latency, tables and files out before they play, and patches how their
/// nodes run.
pub fn fixed(s: &Session, owner: Owner, param: &Param) -> Option<&'static str> {
    if let Param::Over(layer, of) = param {
        return relative::refusal(s, owner, *layer, of);
    }
    let lane = match owner.host() {
        Owner::Slot(..) => return None,
        Owner::Track(i) | Owner::Clip(i, _) => &s.tracks.get(i)?.lane,
        Owner::Bus(id) => {
            let effects = || s.routing.bus(id).map(|b| &b.effects);
            return always(param).or_else(|| built(effects()?, param));
        }
    };
    lane_fixed(s, lane, param)
}
fn always(param: &Param) -> Option<&'static str> {
    if let Param::Modulator { kind, param, .. } = param {
        let spec = kind.specs().get(*param as usize)?;
        let why = "The modulator is built from this setting, so it cannot move while playing";
        return spec.fixed.then_some(why);
    }
    if let Param::Voice(_) = param {
        return Some("Only modulators move this, for each note by itself");
    }
    None
}
fn lane_fixed(s: &Session, l: &Lane, param: &Param) -> Option<&'static str> {
    match param {
        Param::Within { cell, param } => {
            let cell = l.rig.as_ref()?.cell(*cell)?;
            lane_fixed(s, &cell.lane, param)
        }
        Param::Node { node, kind, param } => {
            let n = l.modular.node(*node)?;
            let still = n.kind == *kind && kind.settled(*param as usize);
            still.then_some("The patch is wired by this setting, so it cannot move while playing")
        }
        Param::Notes { .. } | Param::NoteNode { .. } => {
            lane_info(s, l, param)?;
            let why = "The effect is built from this setting, so it cannot move while playing";
            note_dial(l, &note_ids(l), param).is_none().then_some(why)
        }
        _ => always(param).or_else(|| built(&l.sound, param)),
    }
}
fn built(patch: &sound::Patch, param: &Param) -> Option<&'static str> {
    let Param::Module {
        module,
        kind,
        param,
    } = param
    else {
        return None;
    };
    let m = patch.module(patch.index_of(*module)?)?;
    let still = m.kind == *kind && m.settled(*param as usize);
    still.then_some("The device is built from this setting, so it cannot move while playing")
}

/// Every parameter of a track or bus in signal order.
pub fn list(s: &Session, owner: Owner) -> Vec<Param> {
    gather(s, owner, false)
}
/// The same with what only older projects have, wherever it could be. Files for
/// other programs count all of it, and what was stored with one comes to tracks
/// that have none. The edit that brings it turns it over.
pub fn every(s: &Session, owner: Owner) -> Vec<Param> {
    gather(s, owner, true)
}
fn gather(s: &Session, owner: Owner, all: bool) -> Vec<Param> {
    if let Owner::Slot(rail, _) = owner {
        return gather(s, rail.owner(), all);
    }
    if let Owner::Clip(..) = owner {
        let mut out = gather(s, owner.host(), all);
        out.retain(|p| !p.strip());
        return out;
    }
    let mut out = vec![];
    fn sends(out: &mut Vec<Param>, sends: &[routing::Send]) {
        out.extend(sends.iter().map(|s| Param::Send(s.bus)));
    }
    fn modules(out: &mut Vec<Param>, p: &sound::Patch) {
        for m in (0..p.len()).filter_map(|i| p.module(i)) {
            out.extend((0..m.params.len()).map(|k| Param::Module {
                module: m.id,
                kind: m.kind,
                param: k as u8,
            }));
            let hosted = m.hosted.iter().flat_map(|h| h.params());
            out.extend(hosted.map(|x| Param::Hosted {
                module: m.id,
                id: x.id,
            }));
        }
    }
    // Those of older projects are there while something uses them.
    fn macros<'a>(out: &mut Vec<Param>, p: &sound::Patch, lie: impl Iterator<Item = &'a Param>, all: bool) {
        let lie: Vec<&Param> = lie.map(Param::base).collect();
        let used = |n: &u8| {
            let source = sound::Source::ALL[4 + *n as usize];
            let routed = p.routes.iter().any(|r| r.source == source);
            all && !p.is_empty() || routed || p.macros[*n as usize] != 0. || lie.contains(&&Param::Macro(*n))
        };
        out.extend((0..4).filter(used).map(Param::Macro));
    }
    match owner {
        Owner::PROJECT => {
            out.push(Param::Tempo);
            out.extend(Master::PARAMS);
            out.extend(super::trim::types(s).into_iter().map(Param::Trim));
            out.extend((0..modulation::kinds::KNOBS as u8).map(Param::Global));
            out.extend(Beat::ALL.map(Param::Groove));
        }
        Owner::Bus(id) => {
            let Some(b) = s.routing.bus(id) else {
                return out;
            };
            out.extend([Param::Volume, Param::Balance, Param::Mute]);
            sends(&mut out, &b.sends);
            out.extend(RESPONSES.map(Param::Sidechain));
            modules(&mut out, &b.effects);
            macros(&mut out, &b.effects, b.curves.iter().map(|c| &c.param), all);
        }
        Owner::Slot(..) => {}
        Owner::Track(i) | Owner::Clip(i, _) => {
            let Some(l) = s.tracks.get(i).map(|t| &t.lane) else {
                return out;
            };
            listed(l, &mut out, all);
        }
    }
    fn listed(l: &Lane, out: &mut Vec<Param>, all: bool) {
        {
            out.extend([
                Param::Gain,
                Param::Pan,
                Param::Volume,
                Param::Balance,
                Param::Mute,
            ]);
            // Those of older projects are there while something uses them.
            let used = |p: &Param| match p {
                Param::Room => l.send != 0.,
                Param::Tremolo => l.depth != 0.,
                _ => l.pan_depth != 0.,
            };
            let old = [Param::Room, Param::Tremolo, Param::AutoPan];
            let lies = |p: &Param| all || used(p) || params(l).into_iter().any(|q| q.base() == p);
            let old = old.into_iter().filter(lies);
            let (room, motion): (Vec<_>, Vec<_>) = old.partition(|p| *p == Param::Room);
            out.extend(room);
            sends(out, &l.routing.sends);
            out.extend(motion);
            // With a container in its place, the track's own one is silent.
            let plays = l.rigged().is_none();
            if plays {
                out.extend(tones(l).iter().copied().map(Param::Instrument));
            }
            if let Some(p) = patch(l).filter(|_| plays) {
                // Pads without a sound come once they have one.
                let mut known = (usize::MAX, false);
                let used = |i: &usize| {
                    if let Some((pad, _)) = instruments::pad_at(p.kind, *i) {
                        if known.0 != pad {
                            known = (pad, p.pad_name(pad).is_some());
                        }
                        if !known.1 {
                            return false;
                        }
                    }
                    patch_name(p, *i).is_some()
                };
                let layout = p.kind.layout();
                out.extend((0..layout.len()).filter(used).map(|i| Param::Patch {
                    kind: p.kind,
                    id: layout.id(i),
                }));
                let zones = zone_ids(l, p).into_iter();
                out.extend(
                    zones.flat_map(|zone| Place::ALL.map(|place| Param::Zone { zone, place })),
                );
            }
            if let Some(r) = &l.rig {
                out.extend((0..r.specs().len() as u8).map(Param::Rig));
                for c in &r.cells {
                    let edges = 0..rig::EDGES.len() as u8;
                    out.extend(edges.map(|edge| Param::Edge { cell: c.id, edge }));
                    let mut own = vec![];
                    listed(&c.lane, &mut own, all);
                    own.extend(modulation::list(&c.lane.modulation));
                    own.retain(rig::reaches);
                    out.extend(own.into_iter().map(|p| Param::Within {
                        cell: c.id,
                        param: Box::new(p),
                    }));
                }
            }
            let ids = note_ids(l).into_iter().zip(effects(l));
            for (effect, d) in ids {
                out.extend(d.settings().map(|param| Param::Notes {
                    effect,
                    kind: d.kind,
                    param,
                }));
                let nodes = d.patch.iter().flat_map(|p| &p.patch().nodes);
                for n in nodes {
                    out.extend((0..n.params.len()).map(|k| Param::NoteNode {
                        effect,
                        node: n.id,
                        kind: n.kind,
                        param: k as u8,
                    }));
                }
            }
            for (at, p) in l.players.iter().enumerate() {
                out.extend(p.plugin.params().iter().map(|x| Param::Player {
                    at: at as u8,
                    id: x.id,
                }));
            }
            if let Some(p) = &l.plugin {
                out.extend(p.params().iter().map(|x| Param::Plugin {
                    plugin: p.id().into(),
                    id: x.id,
                }));
            }
            out.extend(controls(l).iter().map(|c| Param::Control(c.0)));
            for n in &l.modular.nodes {
                out.extend((0..n.params.len()).map(|k| Param::Node {
                    node: n.id,
                    kind: n.kind,
                    param: k as u8,
                }));
            }
            modules(out, &l.sound);
            macros(out, &l.sound, params(l).into_iter(), all);
            let quick = (l.fx == Fx::Filter).then_some((0, Fx::Filter));
            let chain = device_ids(l).into_iter().zip(l.chain.iter().map(|d| d.fx));
            for (device, fx) in quick.into_iter().chain(chain) {
                let knobs = [Knob::Amount, Knob::Feedback, Knob::Mix];
                let knobs = knobs.into_iter().filter(|k| knob_scale(fx, *k).is_some());
                out.extend(knobs.map(|knob| Param::Insert { device, fx, knob }));
            }
            out.extend(RESPONSES.map(Param::Sidechain));
        }
    }
    out.extend(
        modulation::all(s, owner)
            .into_iter()
            .flat_map(modulation::list),
    );
    out
}

fn response_of(d: &routing::Dynamics, r: Response) -> f32 {
    match r {
        Response::Threshold => d.threshold_db,
        Response::Ratio => d.ratio,
        Response::Range => d.range_db,
        Response::Attack => d.attack_ms,
        Response::Release => d.release_ms,
    }
}
/// A sidechain setting in its own unit.
pub(super) fn response(r: Response, norm: f32) -> f32 {
    response_scale(r).1.plain(norm) as f32
}
pub(super) fn response_mut(d: &mut routing::Dynamics, r: Response) -> &mut f32 {
    match r {
        Response::Threshold => &mut d.threshold_db,
        Response::Ratio => &mut d.ratio,
        Response::Range => &mut d.range_db,
        Response::Attack => &mut d.attack_ms,
        Response::Release => &mut d.release_ms,
    }
}

/// Where the control itself stands, 0 to 1, whatever its curve does.
pub fn read(s: &Session, owner: Owner, param: &Param) -> Option<f32> {
    let scale = info(s, owner, param)?.scale;
    if let Param::Over(layer, _) = param {
        return Some(layer.neutral());
    }
    if *param == Param::Tempo {
        return Some(song::read(s));
    }
    if let Param::Modulator { .. } | Param::Route { .. } = param {
        let plain = modulation::value(modulation::all(s, owner)?, param)?;
        return Some(scale.norm(*plain as f64));
    }
    let hosted = |p: &plugins::Plugin, id: u32| {
        let p = p.params().iter().find(|p| p.id == id)?;
        Some(p.value)
    };
    let sound = |p: &sound::Patch, id: u16, k: u8| {
        let m = p.module(p.index_of(id)?)?;
        m.params.get(k as usize).map(|v| *v as f64)
    };
    let send = |sends: &[routing::Send], bus: u16| {
        let s = sends.iter().find(|s| s.bus == bus)?;
        Some(s.level as f64)
    };
    let plain = match owner.host() {
        Owner::PROJECT => match param {
            Param::Global(k) => s.globals.value(*k as usize) as f64,
            Param::Groove(b) => s.play.groove.setting(*b),
            param => s.routing.master.value(param)? as f64,
        },
        Owner::Bus(id) => {
            let b = s.routing.bus(id)?;
            match param {
                Param::Volume => b.gain as f64,
                Param::Balance => b.pan as f64,
                Param::Mute => b.mute.into(),
                Param::Send(to) => send(&b.sends, *to)?,
                Param::Sidechain(r) => response_of(&b.dynamics, *r) as f64,
                Param::Module { module, param, .. } => sound(&b.effects, *module, *param)?,
                Param::Hosted { module, id } => hosted(module_host(&b.effects, *module)?, *id)?,
                Param::Macro(n) => b.effects.macros[*n as usize] as f64,
                _ => return None,
            }
        }
        Owner::Slot(..) => return None,
        Owner::Track(i) | Owner::Clip(i, _) => {
            let mut l = &s.tracks.get(i)?.lane;
            let mut param = param;
            while let Param::Within { cell, param: inner } = param {
                l = &l.rig.as_ref()?.cell(*cell)?.lane;
                param = inner;
            }
            match param {
                Param::Gain => 1.,
                Param::Pan => 0.,
                Param::Volume => l.volume,
                Param::Balance => l.pan,
                Param::Mute => l.mute.into(),
                Param::Room => l.send,
                Param::Tremolo => l.depth as f64,
                Param::AutoPan => l.pan_depth as f64,
                Param::Send(to) => send(&l.routing.sends, *to)?,
                Param::Sidechain(r) => response_of(&l.routing.dynamics, *r) as f64,
                Param::Insert { device: 0, .. } => l.cutoff,
                Param::Insert {
                    device: id, knob, ..
                } => {
                    let d = &l.chain[device(l, *id)?];
                    match knob {
                        Knob::Amount => d.amount,
                        Knob::Feedback => d.feedback / 100.,
                        Knob::Mix => d.mix / 100.,
                    }
                }
                Param::Module { module, param, .. } => sound(&l.sound, *module, *param)?,
                Param::Macro(n) => l.sound.macros[*n as usize] as f64,
                Param::Node { node, param, .. } => {
                    let n = &l.modular.nodes[l.modular.index_of(*node)?];
                    *n.params.get(*param as usize)? as f64
                }
                Param::Notes { effect, param, .. } => {
                    effects(l)[effect_at(l, *effect)?].at(*param)?.into()
                }
                Param::NoteNode {
                    effect,
                    node,
                    param,
                    ..
                } => {
                    let p = effects(l)[effect_at(l, *effect)?].patch.as_ref()?;
                    *p.patch().node(*node)?.params.get(*param as usize)? as f64
                }
                Param::Instrument(t) => {
                    let s = l.sequence.as_ref()?;
                    match t {
                        Tone::Attack => s.attack.into(),
                        Tone::Release => s.release.into(),
                        Tone::SecondSine => s.osc_mix as f64 / 100.,
                        Tone::Interval => s.osc_interval.into(),
                        Tone::PhaseMod => s.fm as f64 / 100.,
                    }
                }
                Param::Patch { id, .. } => patch(l)?.get(id)? as f64,
                Param::Zone { zone: id, place } => {
                    let z = &patch(l)?.zones[zone(l, *id)?];
                    match place {
                        Place::Tune => z.cents.into(),
                        Place::Gain => z.gain.into(),
                        Place::Pan => z.pan.into(),
                    }
                }
                Param::Plugin { id, .. } => hosted(l.plugin.as_ref()?, *id)?,
                Param::Hosted { module, id } => hosted(module_host(&l.sound, *module)?, *id)?,
                Param::Player { at, id } => hosted(&l.players.get(*at as usize)?.plugin, *id)?,
                Param::Control(cc) => external(l, *cc)?.1.into(),
                Param::Voice(Place::Gain) => 1.,
                Param::Voice(_) => 0.,
                Param::Modulator { .. } | Param::Route { .. } => {
                    *modulation::value(&l.modulation, param)? as f64
                }
                Param::Rig(k) => *l.rig.as_ref()?.params.get(*k as usize)? as f64,
                Param::Edge { cell, edge } => {
                    let cell = l.rig.as_ref()?.cell(*cell)?;
                    (*cell.bounds.get(*edge as usize)?).into()
                }
                Param::Within { .. } | Param::Over(..) => return None,
                Param::Global(_) | Param::Groove(_) | Param::Tempo => return None,
                Param::Crossfade | Param::CueLevel | Param::CueMix | Param::Trim(_) => {
                    return None
                }
            }
        }
    };
    Some(scale.norm(plain))
}

/// Where a control is kept.
enum Slot<'a> {
    Double(&'a mut f64),
    /// In hundredths.
    Percent(&'a mut f64),
    Single(&'a mut f32),
    Switch(&'a mut bool),
    Word(&'a mut u16),
    Share(&'a mut u8),
    Signed(&'a mut i8),
    Cents(&'a mut i16),
    Patch(&'a mut instruments::Patch, usize),
    Plugin(&'a mut plugins::Plugin, u32),
    Data(&'a mut u8),
    Notes(&'a mut notefx::Device, u16),
    /// A node by position, and its setting.
    Program(&'a mut notefx::Program, usize, usize),
    Groove(&'a mut notefx::Groove, Beat),
}
impl Slot<'_> {
    fn put(self, v: f64) -> Result<()> {
        match self {
            Slot::Double(x) => *x = v,
            Slot::Percent(x) => *x = v * 100.,
            Slot::Single(x) => *x = v as f32,
            Slot::Switch(x) => *x = v >= 0.5,
            Slot::Word(x) => *x = v.round() as u16,
            Slot::Share(x) => *x = (v * 100.).round() as u8,
            Slot::Signed(x) => *x = v.round() as i8,
            Slot::Cents(x) => *x = v.round() as i16,
            Slot::Patch(p, i) => p.put(i, v as f32),
            Slot::Plugin(p, id) => p.set(id, v)?,
            Slot::Data(x) => *x = v.round() as u8,
            Slot::Notes(d, k) => d.put(k, v.round() as i16),
            Slot::Program(p, at, k) => {
                p.set(at, k, v as f32);
            }
            Slot::Groove(g, b) => g.put(b, v),
        }
        Ok(())
    }
    /// Take over the very number another one has.
    fn copy(self, from: Slot) {
        match (self, from) {
            (Slot::Double(a), Slot::Double(b)) => *a = *b,
            (Slot::Percent(a), Slot::Percent(b)) => *a = *b,
            (Slot::Single(a), Slot::Single(b)) => *a = *b,
            (Slot::Switch(a), Slot::Switch(b)) => *a = *b,
            (Slot::Word(a), Slot::Word(b)) => *a = *b,
            (Slot::Share(a), Slot::Share(b)) => *a = *b,
            (Slot::Signed(a), Slot::Signed(b)) => *a = *b,
            (Slot::Cents(a), Slot::Cents(b)) => *a = *b,
            (Slot::Data(a), Slot::Data(b)) => *a = *b,
            (Slot::Groove(a, k), Slot::Groove(b, _)) => a.put(k, b.setting(k)),
            (Slot::Patch(a, i), Slot::Patch(b, _)) => a.put(i, b.at(i)),
            (Slot::Notes(a, i), Slot::Notes(b, _)) => {
                if let Some(v) = b.at(i) {
                    a.put(i, v);
                }
            }
            (Slot::Program(a, i, k), Slot::Program(b, j, _)) => {
                a.set(i, k, b.patch().nodes[j].params[k]);
            }
            (Slot::Plugin(a, id), Slot::Plugin(b, _)) => {
                if let Some(p) = b.params().iter().find(|p| p.id == id) {
                    let _ = a.set(id, p.value);
                }
            }
            _ => {}
        }
    }
}
fn module_slot(p: &mut sound::Patch, id: u16, k: u8) -> Option<Slot<'_>> {
    let at = p.index_of(id)?;
    let m = p.module_mut(at)?;
    m.params.get_mut(k as usize).map(Slot::Single)
}
fn send_slot(sends: &mut [routing::Send], bus: u16) -> Option<Slot<'_>> {
    let s = sends.iter_mut().find(|s| s.bus == bus)?;
    Some(Slot::Single(&mut s.level))
}
fn bus_slot<'a>(b: &'a mut routing::Bus, param: &Param) -> Option<Slot<'a>> {
    Some(match param {
        Param::Volume => Slot::Single(&mut b.gain),
        Param::Balance => Slot::Single(&mut b.pan),
        Param::Mute => Slot::Switch(&mut b.mute),
        Param::Send(to) => return send_slot(&mut b.sends, *to),
        Param::Sidechain(r) => Slot::Single(response_mut(&mut b.dynamics, *r)),
        Param::Module { module, param, .. } => {
            return module_slot(&mut b.effects, *module, *param);
        }
        Param::Hosted { module, id } => {
            Slot::Plugin(module_host_mut(&mut b.effects, *module)?, *id)
        }
        Param::Macro(n) => Slot::Single(b.effects.macros.get_mut(*n as usize)?),
        Param::Modulator { .. } | Param::Route { .. } => {
            return modulation::value_mut(&mut b.modulation, param).map(Slot::Single);
        }
        _ => return None,
    })
}
fn master_slot<'a>(m: &'a mut Master, param: &Param) -> Option<Slot<'a>> {
    match param {
        Param::Modulator { .. } | Param::Route { .. } => {
            modulation::value_mut(&mut m.modulation, param).map(Slot::Single)
        }
        param => m.value_mut(param).map(Slot::Single),
    }
}
fn lane_slot<'a>(l: &'a mut Lane, param: &Param) -> Option<Slot<'a>> {
    Some(match param {
        Param::Gain | Param::Pan | Param::Voice(_) => return None,
        Param::Global(_) | Param::Groove(_) => return None,
        Param::Tempo | Param::Over(..) => return None,
        Param::Crossfade | Param::CueLevel | Param::CueMix | Param::Trim(_) => return None,
        Param::Modulator { .. } | Param::Route { .. } => {
            return modulation::value_mut(&mut l.modulation, param).map(Slot::Single);
        }
        Param::Volume => Slot::Double(&mut l.volume),
        Param::Balance => Slot::Double(&mut l.pan),
        Param::Mute => Slot::Switch(&mut l.mute),
        Param::Room => Slot::Double(&mut l.send),
        Param::Tremolo => Slot::Single(&mut l.depth),
        Param::AutoPan => Slot::Single(&mut l.pan_depth),
        Param::Send(to) => return send_slot(&mut l.routing.sends, *to),
        Param::Sidechain(r) => Slot::Single(response_mut(&mut l.routing.dynamics, *r)),
        Param::Insert { device: 0, .. } => Slot::Double(&mut l.cutoff),
        Param::Insert {
            device: id, knob, ..
        } => {
            let at = device(l, *id)?;
            let d = &mut l.chain[at];
            match knob {
                Knob::Amount => Slot::Double(&mut d.amount),
                Knob::Feedback => Slot::Percent(&mut d.feedback),
                Knob::Mix => Slot::Percent(&mut d.mix),
            }
        }
        Param::Module { module, param, .. } => {
            return module_slot(&mut l.sound, *module, *param);
        }
        Param::Macro(n) => Slot::Single(l.sound.macros.get_mut(*n as usize)?),
        Param::Node { node, param, .. } => {
            let at = l.modular.index_of(*node)?;
            Slot::Single(l.modular.nodes[at].params.get_mut(*param as usize)?)
        }
        Param::Notes { effect, param, .. } => {
            let at = effect_at(l, *effect)?;
            let d = l.sequence.as_mut()?.fx.get_mut(at)?;
            d.setting(*param)?;
            Slot::Notes(d, *param)
        }
        Param::NoteNode {
            effect,
            node,
            param,
            ..
        } => {
            let at = effect_at(l, *effect)?;
            let p = l.sequence.as_mut()?.fx.get_mut(at)?.patch.as_mut()?;
            let i = p.patch().index_of(*node)?;
            p.patch().nodes[i].params.get(*param as usize)?;
            Slot::Program(p, i, *param as usize)
        }
        Param::Instrument(t) => {
            let s = l.sequence.as_mut()?;
            match t {
                Tone::Attack => Slot::Word(&mut s.attack),
                Tone::Release => Slot::Word(&mut s.release),
                Tone::SecondSine => Slot::Share(&mut s.osc_mix),
                Tone::Interval => Slot::Signed(&mut s.osc_interval),
                Tone::PhaseMod => Slot::Share(&mut s.fm),
            }
        }
        Param::Patch { kind, id } => {
            let p = l.sequence.as_mut()?.patch.as_mut()?;
            Slot::Patch(p, kind.layout().find(id)?)
        }
        Param::Zone { zone: id, place } => {
            let at = zone(l, *id)?;
            let z = &mut l.sequence.as_mut()?.patch.as_mut()?.zones[at];
            match place {
                Place::Tune => Slot::Cents(&mut z.cents),
                Place::Gain => Slot::Single(&mut z.gain),
                Place::Pan => Slot::Single(&mut z.pan),
            }
        }
        Param::Plugin { id, .. } => Slot::Plugin(l.plugin.as_mut()?, *id),
        Param::Hosted { module, id } => Slot::Plugin(module_host_mut(&mut l.sound, *module)?, *id),
        Param::Player { at, id } => Slot::Plugin(&mut l.players.get_mut(*at as usize)?.plugin, *id),
        Param::Control(cc) => {
            let all = match &mut l.midi.output {
                Some(out) => &mut out.controls,
                None => &mut l.plugin.as_mut()?.controls,
            };
            let found = all.iter_mut().find(|c| c.0 == *cc);
            Slot::Data(&mut found?.1)
        }
        Param::Within { cell, param } => {
            return lane_slot(&mut l.rig.as_mut()?.cell_mut(*cell)?.lane, param);
        }
        Param::Rig(k) => Slot::Single(l.rig.as_mut()?.params.get_mut(*k as usize)?),
        Param::Edge { cell, edge } => {
            let cell = l.rig.as_mut()?.cell_mut(*cell)?;
            Slot::Data(cell.bounds.get_mut(*edge as usize)?)
        }
    })
}

/// The controllers that whatever plays the notes is sent.
fn controls(l: &Lane) -> &[(u8, u8)] {
    match (&l.midi.output, &l.plugin) {
        (Some(out), _) => &out.controls,
        (None, Some(p)) if p.instrument() => &p.controls,
        _ => &[],
    }
}
fn project_slot<'a>(s: &'a mut Session, param: &Param) -> Option<Slot<'a>> {
    match param {
        Param::Global(k) => {
            let knob = s.globals.knob_mut(*k as usize)?;
            Some(Slot::Single(&mut knob.value))
        }
        Param::Groove(b) => Some(Slot::Groove(&mut s.play.groove, *b)),
        param => master_slot(&mut s.routing.master, param),
    }
}
fn external(l: &Lane, cc: u8) -> Option<&(u8, u8)> {
    controls(l).iter().find(|c| c.0 == cc)
}
/// Name of a controller, with those that are messages of their own.
pub fn control_name(cc: u8) -> String {
    match cc {
        128 => say("Channel pressure").into(),
        129 => say("Pitch bend").into(),
        130 => say("Program").into(),
        cc => format!("CC {cc}"),
    }
}
/// A controller has 128 steps.
const CONTROL: Scale = Scale::Own(Range {
    min: 0.,
    max: 127.,
    taper: Taper::Lin,
    unit: Unit::Whole,
    steps: 127,
});

/// Move the control itself. The envelopes have none.
///
/// Instrument settings are rendered into the track's audio, so the caller has
/// to render the sequence again before a change to one is heard.
pub fn write(s: &mut Session, owner: Owner, param: &Param, norm: f32) -> Result<()> {
    let scale = info(s, owner, param)
        .context("This parameter no longer exists")?
        .scale;
    ensure!(norm.is_finite(), "Parameters must be finite");
    if *param == Param::Tempo {
        return song::write(s, norm);
    }
    settle(s, owner, param);
    let slot = match owner.host() {
        Owner::Track(i) | Owner::Clip(i, _) => lane_slot(&mut s.tracks[i].lane, param),
        Owner::Slot(..) => None,
        Owner::PROJECT => project_slot(s, param),
        Owner::Bus(id) => {
            let at = s.routing.index(id).context("Choose a bus")?;
            bus_slot(&mut s.routing.buses[at], param)
        }
    };
    slot.map_or(Ok(()), |x| x.put(scale.plain(norm)))
}
/// Give one control the exact setting it has in another session.
pub fn restore(s: &mut Session, from: &Session, owner: Owner, param: &Param) {
    match owner.host() {
        Owner::Slot(..) => {}
        Owner::Track(i) | Owner::Clip(i, _) => {
            let (Some(to), Some(t)) = (s.tracks.get_mut(i), from.tracks.get(i)) else {
                return;
            };
            let mut old = t.lane.clone();
            if let (Some(a), Some(b)) = (lane_slot(&mut to.lane, param), lane_slot(&mut old, param))
            {
                a.copy(b);
            }
        }
        Owner::PROJECT => {
            if let Param::Global(k) = param {
                let value = from.globals.value(*k as usize);
                if let Some(knob) = s.globals.knob_mut(*k as usize) {
                    knob.value = value;
                }
                return;
            }
            if let Param::Groove(b) = param {
                let value = from.play.groove.setting(*b);
                return s.play.groove.put(*b, value);
            }
            let mut old = from.routing.master.clone();
            let to = master_slot(&mut s.routing.master, param);
            if let (Some(a), Some(b)) = (to, master_slot(&mut old, param)) {
                a.copy(b);
            }
        }
        Owner::Bus(id) => {
            let (Some(at), Some(b)) = (s.routing.index(id), from.routing.bus(id)) else {
                return;
            };
            let mut old = b.clone();
            let to = &mut s.routing.buses[at];
            if let (Some(a), Some(b)) = (bus_slot(to, param), bus_slot(&mut old, param)) {
                a.copy(b);
            }
        }
    }
}
/// Set the knob of a device in a copy of a lane, for showing it.
pub fn set_device(l: &mut Lane, param: &Param, norm: f32) {
    if let Param::Insert { fx, knob, .. } = param {
        if let (Some((_, scale)), Some(slot)) = (knob_scale(*fx, *knob), lane_slot(l, param)) {
            let _ = slot.put(scale.plain(norm));
        }
    }
}
/// The address of a knob on a device of the chain, by position.
pub fn device_param(l: &Lane, at: usize, knob: Knob) -> Option<Param> {
    let fx = l.chain.get(at)?.fx;
    knob_scale(fx, knob)?;
    Some(Param::Insert {
        device: device_ids(l)[at],
        fx,
        knob,
    })
}

// ------------------------------------------------------------------ storage

/// Curves of one owner. Those of the project are kept in two places.
#[derive(Clone, Copy)]
pub struct Curves<'a>(&'a [Curve], &'a [Curve]);
impl<'a> Curves<'a> {
    pub fn iter(self) -> impl Iterator<Item = &'a Curve> {
        self.0.iter().chain(self.1)
    }
    #[cfg(test)]
    pub fn len(self) -> usize {
        self.0.len() + self.1.len()
    }
}
impl std::ops::Index<usize> for Curves<'_> {
    type Output = Curve;
    fn index(&self, i: usize) -> &Curve {
        let own = self.0.len();
        self.0.get(i).unwrap_or_else(|| &self.1[i - own])
    }
}
/// Curves stored with a track or bus, without the two older envelopes.
pub fn curves(s: &Session, owner: Owner) -> Curves<'_> {
    let list: &[Curve] = match owner {
        Owner::Track(i) => s.tracks.get(i).map_or(&[], |t| &t.lane.curves),
        Owner::PROJECT => return Curves(&s.routing.master.curves, &s.globals.curves),
        Owner::Bus(id) => s.routing.bus(id).map_or(&[], |b| &b.curves),
        Owner::Clip(i, j) => {
            let clip = s.tracks.get(i).and_then(|t| t.lane.clips.get(j));
            clip.map_or(&[], |c| &c.curves)
        }
        Owner::Slot(rail, j) => s.sweep(rail, j).map_or(&[], |x| &x.curves),
    };
    Curves(list, &[])
}
/// The list that has the curve of a parameter, or would get it.
pub(crate) fn curves_mut<'a>(
    s: &'a mut Session,
    owner: Owner,
    param: &Param,
) -> Option<&'a mut Vec<Curve>> {
    match owner {
        Owner::Track(i) => s.tracks.get_mut(i).map(|t| &mut t.lane.curves),
        Owner::PROJECT => Some(match param.base() {
            Param::Global(_) | Param::Groove(_) => &mut s.globals.curves,
            _ => &mut s.routing.master.curves,
        }),
        Owner::Bus(id) => {
            let at = s.routing.index(id)?;
            Some(&mut s.routing.buses[at].curves)
        }
        Owner::Clip(i, j) => Some(&mut s.tracks.get_mut(i)?.lane.clips.get_mut(j)?.curves),
        Owner::Slot(rail, j) => Some(&mut s.sweep_mut(rail, j)?.curves),
    }
}
/// The older envelope fields as points.
fn older(l: &Lane, param: &Param) -> Vec<Point> {
    let shape = if l.stepped {
        Shape::Hold
    } else {
        Shape::Linear
    };
    let (points, scale) = match param {
        Param::Gain => (&l.automation, FADER),
        _ => (&l.pan_curve, SIDES),
    };
    points
        .iter()
        .map(|&(at, v)| Point::new(at, scale.norm(v as f64), shape))
        .collect()
}
/// The part of a clip's curve that the clip shows, in source frames. The
/// curve is cut where it goes on beyond one end, or at both ends if asked.
fn shown(c: &Clip, points: &[Point], ends: bool) -> Vec<Point> {
    part(points, (c.offset, c.offset + c.len.max(1) - 1), ends)
}
/// The points between two frames, both included, with one at either end.
pub(crate) fn within(points: &[Point], span: (u64, u64)) -> Vec<Point> {
    part(points, span, true)
}
/// Of points at the same frame only the last one is left.
pub(crate) fn keep_last(points: &mut Vec<Point>) {
    points.reverse();
    points.dedup_by_key(|p| p.at);
    points.reverse();
}
/// Points whose places were worked out anew, where some may have met. A step is
/// two points with a frame between them: what the line arrives at and what it
/// goes on from. So of those that met the last one stays there and the first
/// one goes a frame ahead, if there is room for it.
pub(crate) fn unmet(points: &mut Vec<Point>) {
    part_ways(points, |p| (&mut p.at, p.value));
}
/// The same for a line of plain values.
pub(crate) fn unmet_line(points: &mut Vec<(u64, f32)>) {
    part_ways(points, |p| (&mut p.0, p.1));
}
fn part_ways<P: Copy>(points: &mut Vec<P>, seen: impl Fn(&mut P) -> (&mut u64, f32)) {
    let see = |p: &P| {
        let mut p = *p;
        let (at, value) = seen(&mut p);
        (*at, value)
    };
    if points.windows(2).all(|p| see(&p[0]).0 < see(&p[1]).0) {
        return;
    }
    let old = std::mem::take(points);
    for met in old.chunk_by(|a, b| see(a).0 == see(b).0) {
        let (mut first, last) = (met[0], met[met.len() - 1]);
        let (at, value) = see(&last);
        let ahead = at.checked_sub(1);
        let free = |a: &u64| points.last().is_none_or(|p| see(p).0 < *a);
        if let Some(a) = ahead.filter(|a| see(&first).1 != value && free(a)) {
            *seen(&mut first).0 = a;
            points.push(first);
        }
        points.push(last);
    }
}
fn part(points: &[Point], (first, last): (u64, u64), ends: bool) -> Vec<Point> {
    let mut out = points.to_vec();
    if ends || points.first().is_some_and(|p| p.at < first) {
        cut(&mut out, first);
    }
    if ends || points.last().is_some_and(|p| p.at > last) {
        cut(&mut out, last);
    }
    out.retain(|p| (first..=last).contains(&p.at));
    out
}
/// A clip's curves for other source frames, as after a stretch: every point
/// goes where its sound went. `f` is only asked about frames the clip shows,
/// and never goes back.
pub fn remap(c: &Clip, f: impl Fn(u64) -> u64) -> Vec<Curve> {
    let mut out = c.curves.clone();
    for curve in &mut out {
        let mut points = shown(c, &curve.points, false);
        points.iter_mut().for_each(|p| p.at = f(p.at));
        unmet(&mut points);
        curve.points = points;
    }
    out
}
/// The same for a clip that turned around: `f` gives the frame where each one
/// plays now, and never goes forward.
pub fn mirror(c: &Clip, f: impl Fn(u64) -> u64) -> Vec<Curve> {
    let mut out = c.curves.clone();
    for curve in &mut out {
        curve.points = turned(&shown(c, &curve.points, false), &f);
    }
    out
}
/// Points in the opposite order, with every way between two of them walked
/// from its other end.
pub(crate) fn turned(points: &[Point], f: impl Fn(u64) -> u64) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate().rev() {
        let at = f(p.at);
        let before = i.checked_sub(1).map(|j| points[j]);
        let shape = match before.map_or(p.shape, |b| b.shape) {
            Shape::Curve(c) => Shape::bent(-c),
            Shape::Smooth(c, from, to) => Shape::Smooth(c, 1. - to, 1. - from),
            shape => shape,
        };
        out.push(Point { at, shape, ..*p });
        // A held value stood before its step and now follows it.
        let stands = |b: &Point| b.shape == Shape::Hold && !b.level(p);
        if let Some(b) = before.filter(|b| stands(b) && f(b.at) > at + 1) {
            out.push(Point { at: at + 1, ..b });
        }
    }
    out.dedup_by_key(|p| p.at);
    out
}
/// The curves of one clip that takes the place of everything a track's clips
/// do between two frames. It begins at frame `at` of its source and sounds the
/// same: where one of the old clips had a curve and another had none, the new
/// one repeats what the track's own curve or control gives there.
pub fn gathered(s: &Session, track: usize, (from, to): (u64, u64), at: u64) -> Vec<Curve> {
    let Some(l) = s.tracks.get(track).map(|t| &t.lane) else {
        return vec![];
    };
    let inside = |c: &&Clip| c.heard() && !c.trails() && c.start < to && c.end() > from;
    let clips: Vec<&Clip> = l.clips.iter().filter(inside).collect();
    let mut out: Vec<Curve> = vec![];
    for curve in clips.iter().flat_map(|c| &c.curves) {
        if curve.points.is_empty() || out.iter().any(|x| x.param == curve.param) {
            continue;
        }
        let mut points = laid(s, track, &curve.param).unwrap_or_else(|| {
            // Nothing takes this parameter now, but its points are kept.
            let own = clips.iter().filter_map(|c| {
                let x = c.curves.iter().find(|x| x.param == curve.param)?;
                Some((c, l.cycle(c).lay(c, &x.points)))
            });
            let mut all: Vec<Point> = own
                .flat_map(|(c, points)| {
                    let place = |p: Point| Point {
                        at: c.start + p.at - c.offset,
                        ..p
                    };
                    points.into_iter().map(place)
                })
                .collect();
            all.sort_by_key(|p| p.at);
            all.dedup_by_key(|p| p.at);
            all
        });
        cut(&mut points, from);
        cut(&mut points, to - 1);
        points.retain(|p| (from..to).contains(&p.at));
        points.iter_mut().for_each(|p| p.at = at + p.at - from);
        out.push(Curve {
            points,
            ..curve.clone()
        });
    }
    out
}
/// End one stretch of points where the next one begins on the frame after. A
/// step between them is a held one, so it is crossed softly.
pub(crate) fn join(points: &mut [Point], next: &[Point]) {
    if let (Some(a), Some(b)) = (points.last_mut(), next.first()) {
        // Dice may make a step of anything.
        let thrown = a.dice.some() || b.dice.some();
        let step = (a.value - b.value).abs() > STEP || thrown && !a.level(b);
        a.shape = if step { Shape::Hold } else { Shape::Linear };
    }
}
/// A clip's own curve as it is heard in a part of the timeline, with every
/// repeat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// None where there are too many rounds to tell apart.
    pub points: Option<Vec<Point>>,
    /// Where the clip starts over.
    pub turns: Vec<u64>,
    /// From here on everything is a repeat.
    pub again: Option<u64>,
}
/// How a curve goes through a clip of a track between two frames of the
/// timeline, unless more than `most` rounds are there.
pub fn heard(
    l: &Lane,
    c: &Clip,
    param: &Param,
    (from, to): (u64, u64),
    most: usize,
) -> Option<Heard> {
    let curve = c.curves.iter().find(|x| x.param == *param)?;
    let back = |x: u64| c.start + x - c.offset;
    let cycle = l.cycle(c);
    let again = cycle.window(c).last().map(|r| back(r.to));
    let mut rounds = cycle.rounds(c);
    let first = rounds.first().map(|r| r.at);
    rounds.retain(|r| back(r.to) > from && back(r.at) < to);
    let turns = rounds.iter().filter(|r| Some(r.at) != first);
    let turns = turns.map(|r| back(r.at)).collect();
    let points = (rounds.len() <= most).then(|| {
        let mut all = cycle.through(&rounds, &curve.points);
        all.iter_mut().for_each(|p| p.at = back(p.at));
        all
    });
    Some(Heard {
        points,
        turns,
        again: again.filter(|at| cycle.repeats() && *at < c.end()),
    })
}
/// Where the points are for a frame of the timeline: a clip that repeats has
/// them where each place is played for the first time.
pub fn home(s: &Session, owner: Owner, at: u64) -> u64 {
    let Owner::Clip(i, j) = owner else {
        return at;
    };
    let lane = s.tracks.get(i).map(|t| &t.lane);
    match lane.and_then(|l| Some((l, l.clips.get(j)?))) {
        Some((l, c)) if (c.start..c.end()).contains(&at) => {
            c.start + l.cycle(c).home(c, c.offset + at - c.start) - c.offset
        }
        _ => at,
    }
}
/// The first and the last place for points of a clip that repeats.
pub fn bounds(s: &Session, owner: Owner) -> Option<(u64, u64)> {
    if let Owner::Slot(rail, j) = owner {
        return Some((0, s.sweep(rail, j)?.frames((s.bpm, s.rate))));
    }
    let Owner::Clip(i, j) = owner else {
        return None;
    };
    let l = &s.tracks.get(i)?.lane;
    let c = l.clips.get(j)?;
    let cycle = l.cycle(c);
    let end = cycle.window(c).last()?.to;
    cycle
        .repeats()
        .then(|| (c.start, c.start + end - c.offset - 1))
}
/// A track's curve with those of its clips laid over it, if any has one.
fn laid(s: &Session, track: usize, param: &Param) -> Option<Vec<Point>> {
    let t = s.tracks.get(track)?;
    let l = &t.lane;
    let has = |c: &Clip| {
        let mut all = c.curves.iter();
        all.any(|x| x.param == *param && !x.points.is_empty())
    };
    if !l.clips.iter().any(has) {
        return None;
    }
    // A clip of notes that another one covers is over there, and so is its
    // curve.
    let mut clips = l
        .clips
        .iter()
        .zip(t.clip_ends())
        .filter(|(c, end)| c.heard() && c.len > 0 && !c.trails() && *end > c.start)
        .filter_map(|(c, end)| {
            let curve = c.curves.iter().find(|x| x.param == *param)?;
            (!curve.points.is_empty()).then_some((c, end, curve))
        })
        .peekable();
    clips.peek()?;
    let owner = Owner::Track(track);
    let rest = read(s, owner, param)?;
    // What clips lay over a value comes on top of what the track does itself.
    let mut out = match param {
        Param::Over(..) => vec![],
        _ => points(s, owner, param).unwrap_or_default(),
    };
    for (c, end, curve) in clips {
        if out.is_empty() {
            out.push(Point::new(c.start.max(1) - 1, rest, Shape::Linear));
        }
        // Clips mostly come in order, so what lies after one is short.
        let head = c.start.checked_sub(1).and_then(|at| cut(&mut out, at));
        let after = cut(&mut out, end).unwrap_or(out.len());
        let tail = out.split_off(after);
        out.truncate(head.map_or(0, |i| i + 1));
        let mut inner = match end == c.end() {
            true => l.cycle(c).lay(c, &curve.points),
            false => {
                let c = c.slice(0, end)?;
                l.cycle(&c).lay(&c, &curve.points)
            }
        };
        for p in &mut inner {
            p.at = c.start + p.at - c.offset;
        }
        join(&mut out, &inner);
        join(&mut inner, &tail);
        out.extend(inner);
        out.extend(tail);
    }
    Some(out)
}
/// The points of a curve, or None if there is no such curve. A track always
/// has its gain and pan envelopes. Times are on the timeline, whoever has it.
pub fn points(s: &Session, owner: Owner, param: &Param) -> Option<Vec<Point>> {
    if let Owner::Slot(rail, j) = owner {
        return s.sweep(rail, j)?.points(param, (s.bpm, s.rate));
    }
    if let Owner::Clip(i, j) = owner {
        let l = &s.tracks.get(i)?.lane;
        let c = l.clips.get(j)?;
        let curve = c.curves.iter().find(|x| x.param == *param)?;
        // Of one that repeats, the first time that each place is played.
        let cycle = l.cycle(c);
        let window = cycle.window(c);
        let mut out = match &window[..] {
            // Nobody is shown points that nobody made, but where a stretch in
            // the middle of the clip needs them at its ends.
            [r] if cycle.repeats() => {
                let mut out = part(&curve.points, (r.from, r.last), false);
                out.iter_mut().for_each(|p| p.at = r.at + p.at - r.from);
                out
            }
            _ if cycle.repeats() => cycle.through(&window, &curve.points),
            _ => shown(c, &curve.points, false),
        };
        for p in &mut out {
            p.at = c.start + p.at - c.offset;
        }
        return Some(out);
    }
    if (owner, param) == (Owner::PROJECT, &Param::Tempo) {
        return Some(song::points(s));
    }
    if let Some(c) = curves(s, owner).iter().find(|c| c.param == *param) {
        return Some(c.points.clone());
    }
    match owner {
        Owner::Track(i) if param.envelope() => Some(older(&s.tracks.get(i)?.lane, param)),
        _ => None,
    }
}
/// Store a curve, adding it if needed. Where automation clips lie in its lane,
/// it goes into them.
pub fn store(s: &mut Session, owner: Owner, param: &Param, points: Vec<Point>) -> Result<()> {
    if s.absorb(owner, param, &points)? {
        return Ok(());
    }
    store_whole(s, owner, param, points)
}
/// The same without regard to what the curve is made of.
pub(crate) fn store_whole(
    s: &mut Session,
    owner: Owner,
    param: &Param,
    mut points: Vec<Point>,
) -> Result<()> {
    if (owner, param) == (Owner::PROJECT, &Param::Tempo) {
        return song::store(s, &points);
    }
    if let Owner::Slot(rail, j) = owner {
        let sweep = s.sweep(rail, j).context("Select an automation clip")?;
        points = sweep.kept(param, points, (s.bpm, s.rate));
    }
    if let Owner::Clip(i, j) = owner {
        ensure!(!param.strip(), "The mixer's curves belong to the track");
        let lane = s.tracks.get(i).map(|t| &t.lane);
        let (lane, c) = lane
            .and_then(|l| Some((l, l.clips.get(j)?)))
            .context("Select a clip")?;
        let old = c.curves.iter().find(|x| x.param == *param);
        // What the clip does not show stays as it is.
        points.retain(|p| (c.start..c.end()).contains(&p.at));
        for p in &mut points {
            p.at = c.offset + p.at - c.start;
        }
        let cycle = lane.cycle(c);
        cycle.back(&mut points);
        let seen = cycle.window(c);
        let range = |p: &Point| seen.iter().any(|r| (r.from..=r.last).contains(&p.at));
        let hidden = old.iter().flat_map(|c| &c.points);
        points.extend(hidden.filter(|p| !range(p)));
        points.sort_by_key(|p| p.at);
    }
    if let (Owner::Track(i), true) = (owner, param.envelope()) {
        let l = &mut s.tracks.get_mut(i).context("Choose a track")?.lane;
        if store_older(l, param, &points) {
            l.curves.retain(|c| c.param != *param);
            return Ok(());
        }
        match param {
            Param::Gain => l.automation.clear(),
            _ => l.pan_curve.clear(),
        }
    }
    settle(s, owner, param);
    let label = label(s, owner, param);
    let list = curves_mut(s, owner, param).context("Choose a track or bus")?;
    match list.iter_mut().find(|c| c.param == *param) {
        Some(c) => {
            c.points = points;
            if let Some(label) = label {
                c.label = label;
            }
        }
        None => {
            ensure!(
                list.len() < MAX_CURVES,
                "This is as many curves as fit here"
            );
            let label = label.context("This parameter no longer exists")?;
            list.push(Curve {
                param: param.clone(),
                label: label.chars().take(200).collect(),
                points,
            });
        }
    }
    Ok(())
}
/// Use the older fields if they can say the same thing: both envelopes share
/// one switch between straight and held.
fn store_older(l: &mut Lane, param: &Param, points: &[Point]) -> bool {
    let other = match param {
        Param::Gain => l.pan_curve.len(),
        _ => l.automation.len(),
    };
    if dice::diced(points) {
        return false;
    }
    // The last point leads nowhere, so its shape only matters on its own.
    let (Some(last), lead) = (points.last(), &points[..points.len().saturating_sub(1)]) else {
        match param {
            Param::Gain => l.automation.clear(),
            _ => l.pan_curve.clear(),
        }
        return true;
    };
    let shape = match lead.first() {
        Some(p) => p.shape,
        None if other > 1 => {
            if l.stepped {
                Shape::Hold
            } else {
                Shape::Linear
            }
        }
        None => last.shape,
    };
    let stepped = shape == Shape::Hold;
    if matches!(shape, Shape::Curve(_) | Shape::Smooth(..))
        || lead.iter().any(|p| p.shape != shape)
        || (other > 1 && stepped != l.stepped)
    {
        return false;
    }
    let (list, scale) = match param {
        Param::Gain => (&mut l.automation, FADER),
        _ => (&mut l.pan_curve, SIDES),
    };
    let old = std::mem::take(list);
    *list = points
        .iter()
        .map(|p| {
            // Keep the exact old number where nothing moved.
            let same = old
                .binary_search_by_key(&p.at, |o| o.0)
                .ok()
                .map(|i| old[i].1)
                .filter(|v| scale.norm(*v as f64) == p.value);
            // New numbers are kept short, as they always were.
            let plain = (scale.plain(p.value) * 1e6).round() / 1e6;
            (p.at, same.unwrap_or(plain as f32))
        })
        .collect();
    l.stepped = stepped;
    true
}
/// Drop a curve. The envelopes stay, but empty, and the tempo stays the first
/// one.
pub fn remove(s: &mut Session, owner: Owner, param: &Param) {
    s.drop_blocks(owner, param);
    if (owner, param) == (Owner::PROJECT, &Param::Tempo) {
        let _ = song::store(s, &[]);
        return;
    }
    if let Some(list) = curves_mut(s, owner, param) {
        list.retain(|c| c.param != *param);
    }
    if let (Owner::Track(i), true) = (owner, param.envelope()) {
        if let Some(t) = s.tracks.get_mut(i) {
            match param {
                Param::Gain => t.lane.automation.clear(),
                _ => t.lane.pan_curve.clear(),
            }
        }
    }
}
/// What a hand did to a parameter during a performance, without a break and
/// within one round of a loop. It is on the track's curve already. A print
/// needs to know when that was.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub owner: Owner,
    pub param: Param,
    /// How far the performance was ahead of the timeline.
    pub shift: u64,
    /// First and last timeline frame, and the movement between them.
    pub from: u64,
    pub to: u64,
    pub trail: Vec<Point>,
    /// The whole curve before and after.
    pub before: Vec<Point>,
    pub curve: Vec<Point>,
}
/// Put what a hand did into the printed clips of a track that have a curve of
/// their own there. Theirs would come first, but it was the hand that was
/// heard. The slots they come from keep what they have.
pub fn handed(clips: &mut [Clip], track: usize, written: &[Written]) {
    // A relative curve of the track is heard along with that of a clip.
    let own = |w: &&Written| w.owner == Owner::Track(track) && w.param.layer().is_none();
    for w in written.iter().filter(own) {
        let (from, to) = (w.from + w.shift, w.to + w.shift + 1);
        for c in clips.iter_mut().filter(|c| !c.trails()) {
            let (a, b) = (from.max(c.start), to.min(c.end()));
            let (start, offset) = (c.start, c.offset);
            let mine = |x: &&mut Curve| x.param == w.param && !x.points.is_empty();
            let Some(curve) = c.curves.iter_mut().find(mine).filter(|_| a < b) else {
                continue;
            };
            let place = |at: u64| offset + at - start;
            let mut hand = w.trail.clone();
            hand.iter_mut().for_each(|p| p.at += w.shift);
            cut(&mut hand, a);
            cut(&mut hand, b - 1);
            hand.retain(|p| (a..b).contains(&p.at));
            hand.iter_mut().for_each(|p| p.at = place(p.at));
            let all = &mut curve.points;
            if let Some(before) = place(a).checked_sub(1) {
                cut(all, before);
            }
            let after = cut(all, place(b)).unwrap_or(all.len());
            let tail = all.split_off(after);
            all.retain(|p| p.at < place(a));
            join(all, &hand);
            join(&mut hand, &tail);
            all.extend(hand);
            all.extend(tail);
        }
    }
}
/// Write out the curves of tracks and buses for a loop that is written out in
/// `laps` rounds up to `end`. Behind it they go on as before. A round sounds
/// with what had been `written` by its end.
pub fn unroll(s: &mut Session, lap: Lap, laps: u64, end: u64, written: &[Written]) -> Result<()> {
    let tracks = (0..s.tracks.len()).map(Owner::Track);
    let buses = s.routing.buses.iter().map(|b| Owner::Bus(b.id));
    let owners: Vec<_> = tracks.chain(buses).chain([Owner::PROJECT]).collect();
    let gauge = Gauge::new(s.chosen, Some(lap));
    let part = |points: &[Point], (from, to): (u64, u64), shift: u64| {
        let mut out = points.to_vec();
        cut(&mut out, from);
        cut(&mut out, to - 1);
        out.retain(|p| (from..to).contains(&p.at));
        out.iter_mut().for_each(|p| p.at += shift);
        dice::on_pass(&mut out, gauge.passed(shift));
        out
    };
    for owner in owners {
        let mut params: Vec<_> = curves(s, owner).iter().map(|c| c.param.clone()).collect();
        if matches!(owner, Owner::Track(_)) {
            for p in [Param::Gain, Param::Pan] {
                if !params.contains(&p) {
                    params.push(p);
                }
            }
        }
        for param in params {
            let old = points(s, owner, &param).unwrap_or_default();
            let mine = |w: &&Written| w.owner == owner && w.param == param;
            let hands: Vec<_> = written.iter().filter(mine).collect();
            // One value all the way is the same in every round.
            let still = |p: &Point| p.value == old[0].value && !p.dice.some();
            if hands.is_empty() && old.iter().all(still) {
                continue;
            }
            let round = |shift: u64| match hands.iter().rev().find(|w| w.shift <= shift) {
                Some(w) => &w.curve,
                None => hands.first().map_or(&old, |w| &w.before),
            };
            let mut all: Vec<Point> = vec![];
            for k in 0..laps {
                let shift = k * lap.len();
                let from = if k == 0 { 0 } else { lap.from };
                let next = part(round(shift), (from, lap.to.min(end - shift)), shift);
                join(&mut all, &next);
                all.extend(next);
            }
            if end < s.end() {
                let next = part(&old, (end, MAX_FRAMES), 0);
                join(&mut all, &next);
                all.extend(next);
            }
            // The first frame only needs a point if the curve has one there.
            let first = old.first().map(|p| p.at);
            if first.is_some_and(|at| at > 0) {
                all.retain(|p| Some(p.at) >= first);
            }
            // Rounds that differ are not the blocks that they were made of.
            s.drop_blocks(owner, &param);
            store(s, owner, &param, all)?;
        }
    }
    Ok(())
}
/// Split curves at a bounce's tap: what is printed, and what the new track's
/// mixer strip takes over.
#[cfg(test)]
pub fn printed(curves: &[Curve]) -> (Vec<Curve>, Vec<Curve>) {
    curves.iter().cloned().partition(|c| !c.param.strip())
}

// ------------------------------------------------------------------ runtime

/// The points of a curve ready for playback, and whether they are in the
/// plain units and with the hard steps of the older envelopes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// The track's curve with those of its clips laid over it.
    points: Vec<Point>,
    plain: bool,
    /// The track's curve alone, if some clip on it or in its slots has a curve
    /// that takes its place.
    own: Option<Vec<Point>>,
    /// The same of what the clips of a track lay over a setting themselves.
    clips: Option<Box<Data>>,
    /// The seed of the project, if anything here has dice.
    seed: Option<u32>,
}
impl Data {
    /// The same for an engine that runs at `rate`, from a project's.
    pub fn at_rate(mut self, rate: Rate) -> Self {
        if rate != Rate::FILE {
            let own = self.own.iter_mut().flatten();
            self.points.iter_mut().chain(own).for_each(|p| p.at = rate.long(p.at));
            self.clips = self.clips.map(|c| Box::new(c.at_rate(rate)));
        }
        self
    }
    /// For a curve that is switched off, below what clips of the launcher do.
    pub fn off(s: &Session, owner: Owner, param: &Param) -> Self {
        Self {
            seed: cover::swept(s, owner, param).then(|| s.play.throws()),
            ..Self::default()
        }
    }
    pub fn of(s: &Session, owner: Owner, param: &Param) -> Self {
        let mut out = Self::bare(s, owner, param);
        // What clips of the launcher do to it may come to have some later.
        if random(s, owner, param) || cover::swept(s, owner, param) {
            out.seed = Some(s.play.throws());
            if let Some(c) = &mut out.clips {
                c.seed = out.seed;
            }
        }
        out
    }
    fn bare(s: &Session, owner: Owner, param: &Param) -> Self {
        let owner = owner.host();
        if let Param::Over(..) = param {
            return Self::over(s, owner, param);
        }
        if let Owner::Track(i) = owner {
            let has = |c: &Clip| {
                let mut all = c.curves.iter();
                all.any(|x| x.param == *param && !x.points.is_empty())
            };
            if s.tracks.get(i).is_some_and(|t| played(&t.lane).any(has)) {
                let own = points(s, owner, param).unwrap_or_default();
                return Self {
                    points: laid(s, i, param).unwrap_or_else(|| own.clone()),
                    own: Some(own),
                    ..Self::default()
                };
            }
        }
        if let Some(c) = curves(s, owner).iter().find(|c| c.param == *param) {
            return Self {
                points: c.points.clone(),
                ..Self::default()
            };
        }
        let (Owner::Track(i), true) = (owner, param.envelope()) else {
            return Self::default();
        };
        if cover::swept(s, owner, param) {
            // The clips of the launcher count from 0 to 1.
            return Self {
                points: points(s, owner, param).unwrap_or_default(),
                ..Self::default()
            };
        }
        let Some(l) = s.tracks.get(i).map(|t| &t.lane) else {
            return Self::default();
        };
        let shape = if l.stepped {
            Shape::Hold
        } else {
            Shape::Linear
        };
        let list = match param {
            Param::Gain => &l.automation,
            _ => &l.pan_curve,
        };
        Self {
            points: list
                .iter()
                .map(|&(at, v)| Point::new(at, v, shape))
                .collect(),
            plain: true,
            ..Self::default()
        }
    }
}

/// Whether a curve of a setting has points with a range, that of its owner or
/// one of the owner's clips, also of those with automation alone.
pub fn random(s: &Session, owner: Owner, param: &Param) -> bool {
    let mine = |c: &Curve| c.param == *param && dice::diced(&c.points);
    let owner = owner.host();
    curves(s, owner).iter().any(mine)
        || crate::session::launcher::sweeps::curves(s.sweeps(Rail::of(owner))).any(mine)
        || track_of(s, owner).is_some_and(|l| played(l).any(|c| c.curves.iter().any(mine)))
}

/// What a track plays from some moment on, as its lines see it.
#[derive(Clone)]
pub(super) enum Scene {
    Arrangement,
    /// Nothing, or a clip that is silent.
    Rest,
    /// A clip launched on performance frame `at` from position `entry`.
    Clip {
        clip: Arc<Clip>,
        motion: Motion,
        at: u64,
        entry: u64,
    },
}
#[derive(Clone)]
enum What {
    Laid,
    Own,
    Clip {
        clip: Arc<Clip>,
        curve: usize,
        motion: Motion,
        at: u64,
        entry: u64,
    },
}
/// Which points are read from performance frame `from` on.
#[derive(Clone)]
struct Run {
    from: u64,
    /// Performance minus timeline frames.
    shift: u64,
    what: What,
}
/// Performance frames over which one curve is read straight on.
#[derive(Clone, Copy)]
struct Stretch {
    from: u64,
    to: u64,
    /// Position of the run.
    run: usize,
    /// The run's clip is over, and the track's own curve is back.
    over: bool,
    /// Frame of the curve, minus performance frame.
    off: i64,
    pass: Pass,
}
impl Stretch {
    fn frame(&self, at: u64) -> u64 {
        (at as i64 + self.off).max(0) as u64
    }
}
/// Runs remembered, for notes that were struck a while ago.
const RUNS: usize = 64;

/// A parameter on the audio side: its curve, unless a hand is on it.
pub struct Line {
    pub param: Param,
    /// That of the engine which reads it.
    rate: Rate,
    data: Data,
    /// Used while there are no points.
    rest: f32,
    touch: Option<f32>,
    /// Position of the last point passed, plus one.
    seat: usize,
    /// Performance frame and result of the last reading.
    last: Option<(i64, f32)>,
    /// The curve or the hand has changed since.
    moved: bool,
    /// Distance still to be covered after a jump, over `left` of `total`.
    gap: f32,
    left: u64,
    total: u64,
    /// What the track has played since something was launched. Without any,
    /// frames are read on the timeline.
    runs: VecDeque<Run>,
    shift: u64,
    /// How late the signal is where this line acts, behind devices with a
    /// latency. Whoever reads the line gives the frame it is reading now, and
    /// gets the value that belongs to the sound it is working on.
    lag: u64,
    /// The performance frame where the timeline started over, and how far that
    /// had been ahead before.
    wrap: Option<(u64, u64)>,
    /// The stretch read last.
    here: Option<Stretch>,
    /// What modulators add.
    pub(super) sway: Option<Sway>,
    /// What is laid over the value, ahead of that.
    over: relative::Overlay,
    /// What automation clips of the launcher do to it, if there are any.
    cover: Option<Box<cover::Cover>>,
}
impl Line {
    pub fn new(param: Param, data: Data, rest: f32, rate: Rate) -> Self {
        Self {
            param,
            rate,
            data,
            rest,
            touch: None,
            seat: 0,
            last: None,
            moved: false,
            gap: 0.,
            left: 0,
            total: 1,
            runs: VecDeque::new(),
            shift: 0,
            lag: 0,
            wrap: None,
            here: None,
            sway: None,
            over: Default::default(),
            cover: None,
        }
        .ready()
    }
    /// A line in the place of one that is taken out.
    pub(super) fn blank(&self) -> Self {
        Self::fixed(Param::Gain, self.rest, self.rate)
    }
    /// Make room, so that a performance takes nothing from the heap.
    fn ready(mut self) -> Self {
        if self.data.own.is_some() {
            self.runs.reserve(RUNS);
        }
        self
    }
    /// A control without a curve, which may still move.
    pub fn fixed(param: Param, rest: f32, rate: Rate) -> Self {
        Self::new(param, Data::default(), rest, rate)
    }
    /// Frames over which it crosses a step.
    fn soft_over(&self) -> u64 {
        crossing(self.rate)
    }
    /// The line for a parameter that may or may not have a curve.
    pub(super) fn of(s: &Session, owner: Owner, param: Param) -> Self {
        let data = Data::of(s, owner, &param);
        let over = relative::Overlay::of(s, owner, &param);
        let swept = cover::swept(s, owner, &param);
        let rest = match (&param, data.plain) {
            (Param::Gain, true) => 1.,
            (Param::Pan, true) => 0.,
            _ => read(s, owner, &param).unwrap_or(0.),
        };
        Self {
            over,
            ..Self::new(param, data, rest, s.rate).covered(swept.then(|| s.play.throws()))
        }
    }
    /// Neither moving nor able to move by itself.
    pub fn still(&self) -> bool {
        self.data.points.is_empty()
            && self.data.own.is_none()
            && self.touch.is_none()
            && self.left == 0
            && !self.moved
            && self.sway.is_none()
            && self.over.is_empty()
            && self.cover.is_none()
    }
    pub fn rest(&self) -> f32 {
        self.rest
    }
    /// Single frames of a sound move it.
    pub(super) fn rushes(&self) -> bool {
        self.sway.as_ref().is_some_and(Sway::rushes)
    }
    /// Modulators add something.
    pub fn sways(&self) -> bool {
        self.sway.is_some()
    }
    /// The setting glides to some of what modulators give.
    pub(super) fn eases(&self) -> bool {
        self.sway.as_ref().is_some_and(Sway::eases)
    }
    /// Where a value of this line goes with what it glides to, on a frame.
    pub(super) fn eased(&self, v: f32, frame: u64) -> f32 {
        self.sway.as_ref().map_or(v, |s| s.eased(v, self.heard(frame)))
    }
    /// The signal reaches this line so many frames after it was read.
    pub(super) fn behind(&mut self, frames: usize) {
        self.lag = frames as u64;
        self.over.each(|l| l.behind(frames));
    }
    pub(super) fn late(&self) -> usize {
        self.lag as usize
    }
    /// A value of the curve or knob with what modulators add at a performance
    /// frame. The sum stays within the range.
    fn swayed(&self, v: f32, frame: i64) -> f32 {
        match &self.sway {
            Some(sway) => {
                let v = self.within_range(v, sway.at(frame));
                sway.round(self.lowered(v, sway.left(frame)), frame)
            }
            None => v,
        }
    }
    /// A level that waves have turned down. Its range begins at silence.
    fn lowered(&self, v: f32, left: f32) -> f32 {
        match left == 1. {
            true => v,
            false => (v * left).clamp(0., if self.data.plain { 2. } else { 1. }),
        }
    }
    fn within_range(&self, v: f32, add: f32) -> f32 {
        match (&self.param, self.data.plain) {
            (Param::Gain, true) => (v + 2. * add).clamp(0., 2.),
            (_, true) => (v + 2. * add).clamp(-1., 1.),
            _ => (v + add).clamp(0., 1.),
        }
    }
    pub fn set(&mut self, data: Data) {
        if data.plain != self.data.plain {
            // Carry on in the other units.
            let turn = |v: f32| match (&self.param, data.plain) {
                (Param::Gain, true) => v * 2.,
                (Param::Gain, false) => v / 2.,
                (_, true) => v * 2. - 1.,
                (_, false) => (v + 1.) / 2.,
            };
            self.rest = turn(self.rest);
            self.touch = self.touch.map(turn);
            self.last = self.last.map(|(at, v)| (at, turn(v)));
        }
        if data.own.is_none() {
            self.settle();
        }
        if let (Some(cover), Some(seed)) = (&mut self.cover, data.seed) {
            cover.reseed(seed);
        }
        self.data = data;
        self.seat = 0;
        self.here = None;
        self.moved = true;
    }
    /// Back to the timeline.
    fn settle(&mut self) {
        self.runs.clear();
        self.here = None;
    }
    /// The track plays this from performance frame `at` on, which is `shift`
    /// ahead of the timeline.
    pub(super) fn enter(&mut self, at: u64, shift: u64, scene: &Scene) {
        self.over.each(|l| l.enter(at, shift, scene));
        let old = self.shift;
        if self.data.own.is_none() || self.runs.is_empty() && matches!(scene, Scene::Arrangement) {
            if shift != old {
                // No jump, but the end of the loop next to its beginning.
                (self.shift, self.wrap) = (shift, Some((at, old)));
            }
            return;
        }
        let what = match scene {
            Scene::Arrangement => What::Laid,
            Scene::Rest => What::Own,
            Scene::Clip {
                clip,
                motion,
                at,
                entry,
            } => {
                let mut all = clip.curves.iter();
                let mine = |c: &Curve| c.param == self.param && !c.points.is_empty();
                match all.position(mine).filter(|_| !clip.silent) {
                    Some(curve) => What::Clip {
                        clip: clip.clone(),
                        curve,
                        motion: *motion,
                        at: *at,
                        entry: *entry,
                    },
                    None => What::Own,
                }
            }
        };
        if self.runs.is_empty() {
            // Until here the arrangement was read on the timeline.
            let mut laid = |from, shift| {
                self.runs.push_back(Run {
                    from,
                    shift,
                    what: What::Laid,
                });
            };
            match self.wrap.take() {
                Some((at, before)) => {
                    laid(0, before);
                    laid(at, old);
                }
                None => laid(0, old),
            }
        }
        self.here = None;
        let same = |r: &Run| match (&r.what, &what) {
            (What::Laid, What::Laid) | (What::Own, What::Own) => r.shift == shift,
            (
                What::Clip {
                    clip: a,
                    at: x,
                    entry: p,
                    ..
                },
                What::Clip {
                    clip: b,
                    at: y,
                    entry: q,
                    ..
                },
            ) => Arc::ptr_eq(a, b) && (x, p) == (y, q),
            _ => false,
        };
        self.shift = shift;
        if shift != old {
            self.wrap = Some((at, old));
        }
        if self.runs.back().is_some_and(same) {
            return;
        }
        while self.runs.back().is_some_and(|r| r.from >= at && at > 0) {
            self.runs.pop_back();
        }
        if self.runs.len() == RUNS {
            self.runs.pop_front();
        }
        self.runs.push_back(Run {
            from: at,
            shift,
            what,
        });
    }
    fn stretch(&self, at: u64) -> Stretch {
        let run = self.runs.partition_point(|r| r.from <= at).max(1) - 1;
        let r = &self.runs[run];
        let end = self.runs.get(run + 1).map_or(u64::MAX, |r| r.from);
        let from = if run == 0 { 0 } else { r.from };
        let flat = |from, over, shift: u64| Stretch {
            from,
            to: end,
            run,
            over,
            off: -(shift as i64),
            pass: Pass::heard(shift, self.rate),
        };
        let What::Clip {
            clip,
            motion,
            at: began,
            entry,
            ..
        } = &r.what
        else {
            return flat(from, false, r.shift);
        };
        let age = at.saturating_sub(*began);
        if motion.at(*entry, age).is_none() {
            let from = (*began + clip.len - *entry).max(from);
            // The arrangement below may have started over since.
            return match self.wrap {
                Some((wrap, before)) if at < wrap => Stretch {
                    to: end.min(wrap),
                    ..flat(from, true, before)
                },
                Some((wrap, _)) => flat(from.max(wrap), true, self.shift),
                None => flat(from, true, self.shift),
            };
        }
        let round = motion.turn((*entry, *entry, 0), age);
        let start = began + age - round.since;
        let to = start + round.to - round.from;
        let (first, at, last) = if at < to {
            (start, clip.offset + round.from, to)
        } else {
            // The odd frame that keeps a loop in time repeats the last one.
            (to, clip.offset + round.to - 1, to + 1)
        };
        Stretch {
            from: first.max(from),
            to: last.min(end),
            run,
            over: false,
            off: at as i64 - first as i64,
            pass: Pass::heard(*began, self.rate).and(Pass::turn(round.cycle as u64)),
        }
    }
    fn read(&self, s: &Stretch) -> &[Point] {
        match &self.runs[s.run].what {
            What::Clip { clip, curve, .. } if !s.over => &clip.curves[*curve].points,
            What::Laid => &self.data.points,
            _ => self.data.own.as_deref().unwrap_or(&[]),
        }
    }
    /// The value in a stretch, as `exact`.
    fn plainly(&self, s: &Stretch, at: u64) -> f32 {
        dice::value_on(self.read(s), s.frame(at), self.throw(s.pass)).unwrap_or(self.rest)
    }
    /// As `soft`, for a performance frame: every step within the curves and
    /// between them is crossed as it will be once they are printed.
    fn roam(&self, mut s: Stretch, at: u64, hard: bool) -> f32 {
        let now = self.plainly(&s, at);
        if hard {
            return now;
        }
        let soft = self.soft_over();
        let left = |since: u64| unfinished(since, soft);
        let mut rest = 0.;
        loop {
            let p = self.read(&s);
            let t = self.throw(s.pass);
            let first = s.frame(s.from);
            let i = p.partition_point(|p| p.at <= s.frame(at.min(s.to - 1)));
            for j in (1..i).rev() {
                let since = (at as i64 + s.off - p[j].at as i64) as u64;
                if p[j].at <= first || since >= soft {
                    break;
                }
                if p[j - 1].shape == Shape::Hold {
                    rest += (p[j - 1].thrown(t) - p[j].thrown(t)) * left(since);
                }
            }
            let since = at - s.from;
            if s.from == 0 || since >= soft {
                return now + rest;
            }
            let before = self.stretch(s.from - 1);
            let step = self.plainly(&before, s.from - 1) - self.plainly(&s, s.from);
            if step.abs() > STEP {
                rest += step * left(since);
            }
            s = before;
        }
    }
    /// Whoever reads points on some pass.
    #[inline]
    fn throw(&self, pass: Pass) -> Throw {
        let seed = self.data.seed.unwrap_or(0);
        Throw { seed, pass }
    }
    /// The same for a frame of the performance that is read on the timeline.
    #[inline]
    fn at_lap(&self, at: i64) -> Throw {
        match self.data.seed {
            Some(_) => self.throw(Pass::heard(self.ahead(at), self.rate)),
            None => Throw::default(),
        }
    }
    /// Performance frame of a timeline frame, once something was launched.
    fn moment(&self, frame: i64) -> Option<u64> {
        let on = !self.runs.is_empty();
        on.then(|| (frame + self.shift as i64).max(0) as u64)
    }
    /// Performance frame of the sound that is here while `frame` is read.
    pub(super) fn heard(&self, frame: u64) -> i64 {
        frame.wrapping_add(self.shift).wrapping_sub(self.lag) as i64
    }
    /// Timeline frame of a performance frame, in the lap it belongs to.
    fn timeline(&self, at: i64) -> u64 {
        at.wrapping_sub(self.ahead(at) as i64).max(0) as u64
    }
    /// How far the performance was ahead of the timeline there.
    fn ahead(&self, at: i64) -> u64 {
        match self.wrap {
            Some((wrap, before)) if at < wrap as i64 => before,
            _ => self.shift,
        }
    }
    /// Hold this value, 0 to 1, until released with None.
    pub fn touch(&mut self, value: Option<f32>) {
        let value = value.map(|v| match (&self.param, self.data.plain) {
            (Param::Gain, true) => v * 2.,
            (Param::Pan, true) => v * 2. - 1.,
            _ => v,
        });
        if self.touch != value {
            if value.is_none() {
                self.let_go();
            }
            self.touch = value;
            self.moved = true;
        }
    }
    /// The control itself was moved.
    pub fn move_rest(&mut self, rest: f32) {
        if self.rest != rest {
            self.let_go();
            self.rest = rest;
            self.moved = true;
        }
    }
    /// Continue from another line for the same parameter without a click.
    pub fn follow(&mut self, old: &Line) {
        let lost = self.over.follow(old);
        if self.data.plain == old.data.plain {
            // Modulation that has come or gone is made up for on the way.
            let plain = if self.data.plain { 2. } else { 1. };
            let add = |l: &Line, at| l.sway.as_ref().map_or(0., |s| s.at(at) * plain);
            self.last = old
                .last
                .map(|(at, v)| (at, self.in_units(v, &lost) + add(old, at) - add(self, at)));
            if self.data.own.is_some() {
                self.runs.clear();
                self.runs.extend(old.runs.iter().cloned());
            }
            (self.shift, self.wrap, self.here) = (old.shift, old.wrap, None);
            self.gap = old.gap;
            self.left = old.left;
            self.total = old.total;
            self.touch = old.touch;
            self.moved = true;
            self.follow_cover(old);
            if self.rest != old.rest {
                self.let_go();
            }
        }
    }
    fn seat(&mut self, frame: u64) -> usize {
        let p = &self.data.points;
        let fits = |i: usize| {
            i.checked_sub(1).is_none_or(|j| p[j].at <= frame)
                && p.get(i).is_none_or(|p| p.at > frame)
        };
        if !fits(self.seat) {
            self.seat = if self.seat < p.len() && fits(self.seat + 1) {
                self.seat + 1
            } else {
                p.partition_point(|p| p.at <= frame)
            };
        }
        self.seat
    }
    /// The curve alone at a frame, whose last point passed is `i - 1`.
    fn exact(&self, i: usize, frame: u64, t: Throw) -> f32 {
        let p = &self.data.points;
        match (i.checked_sub(1).map(|j| &p[j]), p.get(i)) {
            (Some(a), Some(b)) => match a.dice.some() || b.dice.some() {
                true => between(&a.cast(t), &b.cast(t), frame),
                false => between(a, b, frame),
            },
            (Some(a), None) => a.thrown(t),
            (None, Some(b)) => b.thrown(t),
            (None, None) => self.rest,
        }
    }
    /// As `exact`, crossing held steps over `SOFT` frames. `at` is the frame in
    /// the performance.
    fn soft(&self, i: usize, frame: u64, at: i64) -> f32 {
        let t = self.at_lap(at);
        let now = self.exact(i, frame, t);
        let p = &self.data.points;
        if self.data.plain {
            return now;
        }
        // What is left of every step taken a moment ago.
        let mut rest = self.around(at);
        let soft = self.soft_over();
        for j in (1..i).rev() {
            let since = frame - p[j].at;
            if since >= soft {
                break;
            }
            if p[j - 1].shape == Shape::Hold {
                rest += (p[j - 1].thrown(t) - p[j].thrown(t)) * unfinished(since, soft);
            }
        }
        now + rest
    }
    /// The same for the step from the end of a loop to its beginning.
    fn around(&self, now: i64) -> f32 {
        let Some((at, old)) = self.wrap else {
            return 0.;
        };
        let since = now.wrapping_sub(at as i64) as u64;
        let soft = self.soft_over();
        if since >= soft || self.data.points.is_empty() {
            return 0.;
        }
        let read = |frame, shift| {
            let t = self.throw(Pass::heard(shift, self.rate));
            dice::value_on(&self.data.points, frame, t).unwrap_or(self.rest)
        };
        let step = read((at - 1).saturating_sub(old), old) - read(at - self.shift, self.shift);
        if step.abs() > STEP {
            step * (soft - 1 - since) as f32 / soft as f32
        } else {
            0.
        }
    }
    /// The curves without regard to a hand on them or to where playback was.
    pub fn pure(&self, frame: u64) -> f32 {
        self.laid_over(self.alone(frame), |l| l.pure(frame))
    }
    fn alone(&self, frame: u64) -> f32 {
        let i = self.data.points.partition_point(|p| p.at <= frame);
        self.soft(i, frame, frame.wrapping_add(self.shift) as i64)
    }
    /// Where the value is meant to be at any frame, in any order. A performance
    /// may have begun before the timeline did.
    pub fn aim(&self, frame: i64) -> f32 {
        self.aim_since(frame, frame)
    }
    /// The same with modulation as it was at an earlier frame. Of what comes
    /// only curves are known beforehand.
    pub fn aim_since(&self, frame: i64, known: i64) -> f32 {
        let base = self.base(frame);
        self.swayed(base, known.wrapping_add(self.shift as i64))
    }
    /// The same by performance frames, for whoever asks about a moment ago or
    /// soon: modulation is that of `late` frames before, and none from ahead of
    /// where it began.
    pub(super) fn aim_at(&self, at: i64, late: u64) -> f32 {
        let led = || self.lead_at(at, false);
        let base = self.touch.or_else(led).unwrap_or_else(|| {
            let now = at.max(0) as u64;
            if self.runs.is_empty() {
                let frame = self.timeline(at);
                let i = self.data.points.partition_point(|p| p.at <= frame);
                self.soft(i, frame, at)
            } else {
                self.roam(self.stretch(now), now, false)
            }
        });
        let base = self.laid_over(base, |l| l.aim_at(at, late));
        match &self.sway {
            Some(sway) => {
                let at = at - late as i64;
                sway.round_past(self.within_range(base, sway.past(at)), at)
            }
            None => base,
        }
    }
    fn base(&self, frame: i64) -> f32 {
        let led = || self.lead_at(frame.wrapping_add(self.shift as i64), false);
        let v = self.touch.or_else(led);
        let v = v.unwrap_or_else(|| match self.moment(frame) {
            Some(at) => self.roam(self.stretch(at), at, false),
            None => self.alone(frame.max(0) as u64),
        });
        self.laid_over(v, |l| l.base(frame))
    }
    fn goal(&mut self, now: i64, hard: bool) -> f32 {
        if let Some(v) = self.touch {
            return v;
        }
        if let Some(v) = self.lead_at(now, hard) {
            return v;
        }
        if !self.runs.is_empty() {
            let at = now.max(0) as u64;
            let near = |s: &Stretch| (s.from..s.to).contains(&at);
            let s = self.here.filter(near).unwrap_or_else(|| self.stretch(at));
            self.here = Some(s);
            return self.roam(s, at, hard);
        }
        let frame = self.timeline(now);
        let i = self.seat(frame);
        if hard {
            self.exact(i, frame, self.at_lap(now))
        } else {
            self.soft(i, frame, now)
        }
    }
    /// Value at a frame. Frames are read in order; anything else is a jump.
    pub fn at(&mut self, frame: u64) -> f32 {
        self.run(frame, false)
    }
    /// As `at` for receivers with their own smoothing: held steps are exact.
    pub fn hard(&mut self, frame: u64) -> f32 {
        self.run(frame, true)
    }
    /// It has no curve to follow, and stands where its knob is. Most lines that
    /// modulators move are like this.
    fn idle(&self) -> bool {
        self.data.points.is_empty()
            && self.runs.is_empty()
            && self.cover.as_ref().is_none_or(|c| c.is_empty())
            && self.touch.is_none()
            && !self.moved
            && self.left == 0
            && self.last.is_some_and(|(_, v)| v == self.rest)
    }
    fn run(&mut self, frame: u64, hard: bool) -> f32 {
        let now = self.heard(frame);
        let v = if self.idle() {
            self.last = Some((now, self.rest));
            self.rest
        } else {
            self.bare(frame, hard)
        };
        let v = match self.over.is_empty() {
            true => v,
            false => {
                let with = self.over.next(frame, hard);
                self.with(v, with)
            }
        };
        match &mut self.sway {
            Some(sway) => {
                let add = sway.next(now);
                let sway = self.sway.as_ref();
                let v = self.within_range(v, add);
                let v = self.lowered(v, sway.map_or(1., |s| s.left(now)));
                sway.map_or(v, |s| s.round(v, now))
            }
            None => v,
        }
    }
    /// The same without modulation.
    fn bare(&mut self, frame: u64, hard: bool) -> f32 {
        let now = self.heard(frame);
        let goal = self.goal(now, hard);
        let Some((then, value)) = self.last else {
            self.last = Some((now, goal));
            self.moved = false;
            self.left = 0;
            return goal;
        };
        // Going back counts as a long way ahead.
        let step = now.wrapping_sub(then) as u64;
        if step == 0 && !self.moved {
            return value;
        }
        if self.moved {
            self.moved = false;
            let glide = self.rate.long(GLIDE);
            (self.gap, self.left, self.total) = (value - goal, glide, glide);
        } else if step > BLOCK as u64 {
            // The older envelopes always jumped with the transport.
            let all = self.soft_over();
            let soft = if self.data.plain || hard { 0 } else { all };
            (self.gap, self.left, self.total) = (value - goal, soft, all);
        } else {
            self.left = self.left.saturating_sub(step);
        }
        if self.gap == 0. {
            self.left = 0;
        }
        let out = if self.left == 0 {
            goal
        } else {
            goal + self.gap * self.left as f32 / self.total as f32
        };
        self.last = Some((now, out));
        out
    }
    /// Value in plain units for the envelopes and strips.
    fn within(&mut self, frame: u64, low: f32, high: f32) -> f32 {
        let v = self.at(frame);
        if self.data.plain {
            v
        } else {
            low + v * (high - low)
        }
    }
    /// A point stands exactly here, or a held value ends on the next frame.
    /// Receivers that draw their own lines between values need both.
    pub fn corner(&mut self, frame: u64) -> bool {
        if self.over.corner(frame) {
            return true;
        }
        if self.touch.is_some() {
            return false;
        }
        let now = self.heard(frame);
        if let Some(found) = self.lead_corner(now) {
            return found;
        }
        if !self.runs.is_empty() {
            let at = now.max(0) as u64;
            let s = self.stretch(at);
            let (p, here) = (self.read(&s), s.frame(at));
            let i = p.partition_point(|p| p.at <= here);
            let held = i > 0 && p[i - 1].shape == Shape::Hold;
            return s.from == at
                || s.to == at + 1
                || i > 0 && p[i - 1].at == here
                || held && p.get(i).is_some_and(|b| b.at == here + 1);
        }
        let frame = self.timeline(now);
        let i = self.seat(frame);
        let p = &self.data.points;
        let here = i.checked_sub(1).is_some_and(|j| p[j].at == frame);
        let held = || i > 0 && p[i - 1].shape == Shape::Hold;
        here || p.get(i).is_some_and(|b| b.at == frame + 1 && held())
    }
}

fn track_of(s: &Session, owner: Owner) -> Option<&Lane> {
    match owner {
        Owner::Track(i) => s.tracks.get(i).map(|t| &t.lane),
        _ => None,
    }
}
/// Every curve of a track or bus that has something to act on.
pub(super) fn lines(s: &Session, owner: Owner) -> Vec<Line> {
    let mut params: Vec<&Param> = vec![];
    for c in curves(s, owner).iter() {
        if !params.contains(&c.param.base()) {
            params.push(c.param.base());
        }
    }
    // Those that notes and events move are among them.
    let moved = modulation::carried::extended(s, owner);
    let routes = moved.iter().flat_map(|m| &m.list);
    for r in routes.filter(|m| m.on).flat_map(|m| &m.routes) {
        let own = matches!(r.to, Param::Modulator { .. } | Param::Route { .. });
        if r.on && !own && !params.contains(&&r.to) {
            params.push(&r.to);
        }
    }
    if let Some(l) = track_of(s, owner) {
        for p in played(l).flat_map(|c| &c.curves).map(|c| c.param.base()) {
            if !params.contains(&p) {
                params.push(p);
            }
        }
    }
    let swept = s.sweeps(Rail::of(owner));
    for c in crate::session::launcher::sweeps::curves(swept) {
        if !params.contains(&c.param.base()) {
            params.push(c.param.base());
        }
    }
    params
        .into_iter()
        .filter(|p| !p.envelope() && info(s, owner, p).is_some())
        .filter(|p| matches!(p, Param::Voice(_)) || fixed(s, owner, p).is_none())
        .map(|p| Line::of(s, owner, p.clone()))
        .collect()
}
/// The settings of a track's own instrument move, on the track or in one of
/// its clips or slots, so its rendered audio is not what is heard.
pub fn plays_live(s: &Session, track: usize) -> bool {
    s.tracks.get(track).is_some_and(|t| moves(&t.lane))
}
/// Parameters that a lane, its clips or its slots have curves for.
pub fn params(l: &Lane) -> Vec<&Param> {
    let mut out: Vec<&Param> = vec![];
    for c in stored(l) {
        if !out.contains(&&c.param) {
            out.push(&c.param);
        }
    }
    out
}
/// Curves of tracks and buses with other points in `new`.
pub fn changed(old: &Session, new: &Session) -> Vec<(Owner, Param)> {
    let tracks = (0..new.tracks.len()).map(Owner::Track);
    let buses = new.routing.buses.iter().map(|b| Owner::Bus(b.id));
    let mut out = vec![];
    for owner in tracks.chain(buses).chain([Owner::PROJECT]) {
        let mut all: Vec<_> = curves(new, owner).iter().map(|c| c.param.clone()).collect();
        if matches!(owner, Owner::Track(_)) {
            all.extend([Param::Gain, Param::Pan]);
        }
        // With other dice every range lands elsewhere.
        let again = |now: &Option<Vec<Point>>| {
            old.play.throws() != new.play.throws() && now.as_ref().is_some_and(|p| dice::diced(p))
        };
        all.retain(|p| {
            let now = points(new, owner, p);
            points(old, owner, p) != now || again(&now)
        });
        out.extend(all.into_iter().map(|p| (owner, p)));
    }
    if old.play.throws() != new.play.throws() {
        // So do those of clips in slots, which the lines hear of like this.
        for rail in new.swept() {
            for c in crate::session::launcher::sweeps::curves(new.sweeps(rail)) {
                let one = (rail.owner(), c.param.clone());
                if !out.contains(&one) {
                    out.push(one);
                }
            }
        }
    }
    out
}
/// The same for a lane, whichever session it belongs to.
pub fn moves(l: &Lane) -> bool {
    stored(l).any(|c| !c.points.is_empty() && played_here(l, &c.param)) || modulation::plays_live(l)
}
/// Whether the lane's own instrument has this setting.
pub(super) fn played_here(l: &Lane, p: &Param) -> bool {
    match p.base() {
        Param::Instrument(t) => tones(l).contains(t),
        Param::Patch { kind, id } => {
            patch(l).is_some_and(|p| p.kind == *kind) && kind.layout().find(id).is_some()
        }
        Param::Zone { zone: id, .. } => zone(l, *id).is_some(),
        Param::Voice(_) => patch(l).is_some(),
        _ => false,
    }
}
/// How long a note of a track can ring after its key while its settings move,
/// if they do.
pub fn ring(s: &Session, track: usize) -> Result<Option<u64>> {
    if !plays_live(s, track) {
        return Ok(None);
    }
    let t = &s.tracks[track];
    let seq = t.sequence()?;
    Ok(Some(match seq.program(&t.bank, s.rate, &s.sections())? {
        Some(p) => {
            let spots = dials(s, track, lines(s, Owner::Track(track)));
            p.longest(&spots.iter().map(|d| d.1).collect::<Vec<_>>())
        }
        None => seq.reach(s.rate),
    }))
}
/// Take the lines one processor is responsible for.
pub(super) fn take(lines: &mut Vec<Line>, mut wanted: impl FnMut(&Param) -> bool) -> Vec<Line> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        if wanted(&lines[i].param) {
            out.push(lines.remove(i));
        } else {
            i += 1;
        }
    }
    out
}
/// The line for one parameter, standing still if it has no curve.
pub(super) fn one(lines: &mut Vec<Line>, param: Param, rest: f32, rate: Rate) -> Line {
    let at = lines.iter().position(|l| l.param == param);
    at.map_or_else(|| Line::fixed(param, rest, rate), |i| lines.remove(i))
}
/// The settings of a track's own instrument, in the order of `Tone`.
pub(super) fn tone_lines(s: &Session, track: usize, lines: &mut Vec<Line>) -> [Line; 5] {
    [
        Tone::Attack,
        Tone::Release,
        Tone::SecondSine,
        Tone::Interval,
        Tone::PhaseMod,
    ]
    .map(|t| {
        let param = Param::Instrument(t);
        let rest = read(s, Owner::Track(track), &param).unwrap_or_else(|| {
            // Not used by this instrument, but never a surprise.
            tone_scale(t).1.norm(0.)
        });
        one(lines, param, rest, s.rate)
    })
}
/// The moving settings of an instrument of the collection, with the places they
/// belong to in its patch.
pub(super) fn dials(s: &Session, track: usize, lines: Vec<Line>) -> Vec<(Line, instruments::Spot)> {
    let Some(l) = s.tracks.get(track).map(|t| &t.lane) else {
        return vec![];
    };
    let spot = |x: &Line| match &x.param {
        Param::Patch { kind, id } => kind.layout().find(id).map(instruments::Spot::Value),
        Param::Zone { zone: id, place } => Some(instruments::Spot::Zone(zone(l, *id)?, *place)),
        _ => None,
    };
    let all = lines.into_iter();
    all.filter_map(|x| Some((spot(&x)?, x)))
        .map(|(spot, x)| (x, spot))
        .collect()
}
/// A setting of a sampler's zone in its own unit.
pub(crate) fn place(p: Place, norm: f32) -> f32 {
    place_scale(p).1.plain(norm) as f32
}
/// Hand the state of a processor's lines to those of its replacement.
pub(super) fn follow<'a>(new: &mut Line, old: impl IntoIterator<Item = &'a mut Line>) {
    if let Some(old) = old.into_iter().find(|o| o.param == new.param) {
        new.follow(old);
    }
}
pub type Visit<'a> = &'a mut dyn FnMut(&mut Line);

/// Gain and pan ahead of a track's devices, with its tremolo and auto pan.
pub(super) struct Envelope {
    gain: Line,
    pan: Line,
    tremolo: Line,
    sweep: Line,
    radians_per_beat: f64,
    lag: u64,
}
impl Envelope {
    pub fn new(s: &Session, track: usize, lines: &mut Vec<Line>) -> Self {
        let owner = Owner::Track(track);
        let l = &s.tracks[track].lane;
        Self {
            gain: Line::of(s, owner, Param::Gain),
            pan: Line::of(s, owner, Param::Pan),
            tremolo: one(lines, Param::Tremolo, l.depth, s.rate),
            sweep: one(lines, Param::AutoPan, l.pan_depth, s.rate),
            radians_per_beat: std::f64::consts::TAU / l.period as f64,
            lag: 0,
        }
    }
    /// What arrives here was read so many frames ago.
    pub fn behind(&mut self, frames: usize) {
        self.lag = frames as u64;
        self.visit(&mut |l| l.behind(frames));
    }
    pub fn late(&self) -> u64 {
        self.lag
    }
    pub fn visit(&mut self, f: Visit) {
        [
            &mut self.gain,
            &mut self.pan,
            &mut self.tremolo,
            &mut self.sweep,
        ]
        .into_iter()
        .for_each(f);
    }
    /// `start` is the frame read now, and `section` the one of the sound.
    pub fn process(&mut self, dst: &mut [f32], start: u64, section: Section) {
        let motion = [&self.tremolo, &self.sweep];
        let modulated = motion.iter().any(|l| !l.still() || l.rest() != 0.);
        if self.gain.still() && self.pan.still() && !modulated {
            return;
        }
        let plain = section.steady() && section.exact == section.frame as f64;
        for (i, pair) in dst.chunks_exact_mut(2).enumerate() {
            let frame = start + i as u64;
            let mut gain = self.gain.within(frame, 0., 2.);
            let mut pan = self.pan.within(frame, -1., 1.);
            if modulated {
                // Absolute phase keeps seeks and loop wraps locked to the song.
                let here = frame as f64 - (section.frame + self.lag) as f64;
                let beats = match plain {
                    true => section.beats + here * section.bpm.f64() / (60. * section.rate.f64()),
                    false => section.beat_at(frame as f64 - self.lag as f64),
                };
                let wave = (beats * self.radians_per_beat).xsin() as f32;
                gain *= 1. - self.tremolo.at(frame) * (1. - wave) * 0.5;
                pan = (pan + self.sweep.at(frame) * wave).clamp(-1., 1.);
            }
            pair[0] *= gain * (1. - pan.max(0.));
            pair[1] *= gain * (1. + pan.min(0.));
        }
    }
}

/// Beats, feedback and mix of a delay without settings.
const QUICK: [f64; 3] = [0.75, 0.32, 0.24];
/// Seconds that the longest of the older delays takes at the slowest tempo.
const DELAY: u32 = 6;

/// Values that move in a straight line across each tick.
struct Ramp<const N: usize> {
    from: [f64; N],
    to: [f64; N],
}
impl<const N: usize> Ramp<N> {
    fn new(v: [f64; N]) -> Self {
        Self { from: v, to: v }
    }
    fn next(&mut self, v: [f64; N]) {
        self.from = std::mem::replace(&mut self.to, v);
    }
    /// `t` runs up to and including 1.
    fn at(&self, t: f64) -> [f64; N] {
        std::array::from_fn(|i| {
            let (a, b) = (self.from[i], self.to[i]);
            if a == b {
                b
            } else {
                a + (b - a) * t
            }
        })
    }
}

/// The filters, drives and delays of a track whose settings move. They leave
/// the mixer and run just ahead of it, with the same processing.
struct Insert {
    rate: Rate,
    /// How far the delay time glides with every frame.
    glide: f64,
    effect: Effect,
    knobs: [Line; 3],
    scales: [Option<Scale>; 3],
    /// Filter coefficients; drive; or feedback and mix.
    ramp: Ramp<5>,
    /// Where the delay time is heading, in frames.
    goal: f64,
    /// Seconds per beat, and where they follow a tempo that changes.
    beat: f64,
    map: Option<Arc<[Section]>>,
    next: Option<u64>,
}
impl Insert {
    fn targets(&mut self, frame: u64) -> [f64; 5] {
        let mut v = [0.; 3];
        for (i, v) in v.iter_mut().enumerate() {
            if let Some(scale) = self.scales[i] {
                *v = scale.plain(self.knobs[i].at(frame));
            }
        }
        match &self.effect {
            Effect::Filter { .. } => {
                let (b, a) = lowpass(v[0], 1., self.rate.f64());
                [b[0], b[1], b[2], a[0], a[1]]
            }
            Effect::Drive { .. } => [10f64.xpowf(v[0] / 20.), 0., 0., 0., 0.],
            Effect::Delay { .. } => {
                if let Some(map) = &self.map {
                    self.beat = 60. / tempo::at(map, frame).speed(frame as f64);
                }
                self.goal = ((v[0] * self.beat).min(DELAY as f64) * self.rate.f64()).max(self.rate.of(128) as f64);
                [v[1], v[2], 0., 0., 0.]
            }
        }
    }
    fn run(&mut self, dst: &mut [f32], start: u64) {
        let still = self.map.is_none() || !matches!(self.effect, Effect::Delay { .. });
        if still && self.knobs.iter().all(Line::still) {
            self.effect.process(dst, 2);
            self.next = Some(start + dst.len() as u64 / 2);
            return;
        }
        for (i, pair) in dst.chunks_exact_mut(2).enumerate() {
            let frame = start + i as u64;
            let jumped = self.next != Some(frame);
            if jumped || frame.is_multiple_of(TICK) {
                let targets = self.targets(frame | (TICK - 1));
                self.ramp.next(targets);
                if self.next.is_none() {
                    self.ramp = Ramp::new(targets);
                }
            }
            let v = self.ramp.at((frame % TICK + 1) as f64 / TICK as f64);
            match &mut self.effect {
                Effect::Filter { b, a, .. } => {
                    *b = [v[0], v[1], v[2]];
                    *a = [v[3], v[4]];
                }
                Effect::Drive { pre, .. } => *pre = v[0],
                Effect::Delay {
                    feedback,
                    mix,
                    delay,
                    ..
                } => {
                    (*feedback, *mix) = (v[0], v[1]);
                    if self.next.is_none() {
                        *delay = self.goal;
                    }
                    // Time changes glide, as moving a tape head would.
                    *delay += (self.goal - *delay) * self.glide;
                    if (self.goal - *delay).abs() < 1e-3 {
                        *delay = self.goal;
                    }
                }
            }
            self.effect.step(pair, 2);
            self.next = Some(frame + 1);
        }
    }
}
/// With what goes into them in the next block, from one gain to another.
pub(super) struct Inserts(Vec<Insert>, Option<[f32; 2]>);
impl Inserts {
    /// None leaves the devices to the mixer. `effects` prepares the enabled
    /// ones with their identities.
    pub fn new(
        lane: &Lane,
        effects: impl FnOnce() -> Vec<(u16, Fx, Effect)>,
        map: &[Section],
        lines: &mut Vec<Line>,
    ) -> Option<Self> {
        let mut mine = take(lines, |p| matches!(p, Param::Insert { .. }));
        // The mixer keeps every delay at one tempo.
        let steady = map.iter().all(|s| s.steady() && s.bpm == map[0].bpm);
        let beat = 60. / map[0].bpm.f64();
        let rate = map[0].rate;
        let map: Option<Arc<[Section]>> = (!steady).then(|| map.into());
        let delays = lane.chain.iter().any(|d| d.enabled && d.fx == Fx::Delay);
        let delays = delays || lane.fx == Fx::Delay;
        // The mixer has no place behind them for clips that skip them.
        let skipped = lane.skips();
        if mine.is_empty() && !(delays && map.is_some()) && !skipped {
            return None;
        }
        let list = effects().into_iter().map(|(id, fx, mut effect)| {
            let knobs = [Knob::Amount, Knob::Feedback, Knob::Mix];
            let scales = knobs.map(|k| knob_scale(fx, k).map(|x| x.1));
            let d = device(lane, id).filter(|_| id != 0).map(|i| &lane.chain[i]);
            let quick = match fx {
                // The quick one has no settings, only those it is made with.
                Fx::Delay if map.is_some() => QUICK,
                _ => [lane.cutoff, 0., 0.],
            };
            let plain = d.map_or(quick, |d| [d.amount, d.feedback / 100., d.mix / 100.]);
            let knobs = std::array::from_fn(|k| {
                let param = Param::Insert {
                    device: id,
                    fx,
                    knob: knobs[k],
                };
                one(&mut mine, param, scales[k].map_or(0., |s| s.norm(plain[k])), rate)
            });
            if let Effect::Delay { buf, .. } = &mut effect {
                // Room for any time a curve may ask for, now or later.
                buf.fill(vec![0.; rate.usize() * DELAY as usize + 4]);
            }
            Insert {
                rate,
                glide: rate.eased(0.001),
                effect,
                knobs,
                scales,
                ramp: Ramp::new([0.; 5]),
                goal: 0.,
                beat,
                map: map.clone(),
                next: None,
            }
        });
        Some(Self(list.collect(), None))
    }
    /// What others still hold sounds on in these.
    pub fn follow(&mut self, old: &mut Self) {
        for (new, old) in self.0.iter_mut().zip(&mut old.0) {
            new.effect.follow(&mut old.effect);
        }
    }
    pub fn visit(&mut self, f: Visit) {
        for i in &mut self.0 {
            i.knobs.iter_mut().for_each(&mut *f);
        }
    }
    pub fn process(&mut self, dst: &mut [f32], start: u64) {
        if let Some([from, to]) = self.1.take() {
            let frames = dst.len() / 2;
            for (i, f) in dst.chunks_exact_mut(2).enumerate() {
                let gain = rounded(from + (to - from) * (i + 1) as f32 / frames as f32);
                f.iter_mut().for_each(|x| *x *= gain);
            }
        }
        for i in &mut self.0 {
            i.run(dst, start);
        }
    }
    pub fn brim(&mut self, gains: Option<[f32; 2]>) {
        self.1 = gains;
    }
}

// ----------------------------------------------------------- hosted plug-ins

/// One parameter of a hosted plug-in with a curve.
pub(super) struct Dial {
    pub id: u32,
    line: Line,
    scale: Scale,
    sent: Option<f64>,
}
impl Dial {
    pub fn new(line: Line, params: &[plugins::Param]) -> Option<Self> {
        let (Param::Plugin { id, .. } | Param::Hosted { id, .. } | Param::Player { id, .. }) =
            line.param
        else {
            return None;
        };
        let p = params.iter().find(|p| p.id == id)?;
        Some(Self {
            id,
            line,
            scale: plugin_scale(0, p),
            sent: None,
        })
    }
    pub fn line(&mut self) -> &mut Line {
        &mut self.line
    }
    /// The next value is sent whether or not it changed.
    pub fn renew(&mut self) {
        self.sent = None;
    }
    /// Whatever has to be told to the plug-in at a frame. The last one of a
    /// block counts, as a line drawn between values cannot leave the block.
    pub fn change(&mut self, frame: u64, last: bool) -> Option<f64> {
        let corner = self.line.corner(frame);
        if self.sent.is_some() && !corner && !last && !frame.is_multiple_of(TICK) {
            return None;
        }
        let v = self.scale.plain(self.line.hard(frame));
        if self.sent == Some(v) && !corner {
            return None;
        }
        self.sent = Some(v);
        Some(v)
    }
}

#[cfg(test)]
mod tests;
