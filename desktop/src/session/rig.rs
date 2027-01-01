// SPDX-License-Identifier: GPL-3.0-or-later
//! Several instruments on one track, each with note effects and devices of its
//! own: layers that play together, a selector that gives each note to one of
//! them, four corners of a pad, a plain chain, and chains on the pads of a drum
//! machine.
//!
//! A cell holds a lane, the very thing that a track holds, so every part of the
//! program that knows a track's devices knows those of a cell. What a cell
//! leaves empty comes from around it: the notes, the clips that play them, the
//! swing, and the note effects ahead of the container. Curves stay with the
//! track and its clips, under addresses that lead through the cells, while
//! modulators may stand on any level.
//!
//! `cell` gives a lane as it would be if the cell were alone on the track. The
//! engine plays such lanes (`audio::rig`), and the editor shows them.
use super::{
    control::Book,
    notefx::nest::{DEEP, LAYERS},
    *,
};
use crate::audio::{
    automation::{self, Curve, Param},
    instruments::{KNOWN, PADS},
    rig as engine,
};

pub mod across;
mod edits;
mod moves;
mod parcel;
mod stored;
pub use {moves::Berth, parcel::Parcel};

/// Names are part of the file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// One instrument with chains ahead of it and behind it.
    Chain,
    Layers,
    Selector,
    /// Four of them, mixed by a point.
    Corners,
    /// They take the place of pads of the track's own drum machine.
    Pads,
    /// Struck by what the track plays itself, its clips or its own instrument.
    Replacer,
}
impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Chain,
        Self::Layers,
        Self::Selector,
        Self::Corners,
        Self::Pads,
        Self::Replacer,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Chain => "Instrument chain",
            Self::Layers => "Instrument layers",
            Self::Selector => "Instrument selector",
            Self::Corners => "XY instrument",
            Self::Pads => "Pad chains",
            Self::Replacer => "Replacer",
        }
    }
    /// How many cells it can have.
    pub fn room(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::Chain => 1..=1,
            Self::Corners => 4..=4,
            Self::Layers | Self::Selector | Self::Replacer => 0..=LAYERS,
            Self::Pads => 0..=PADS,
        }
    }
    /// Why no more cells go into a full one.
    pub fn full(self) -> &'static str {
        match self {
            Self::Chain => "This container holds one instrument. Wrap it in layers for more",
            Self::Corners => "This container has its four corners already",
            Self::Pads => "Every pad has a chain",
            _ => FULL,
        }
    }
    /// The track's own instrument or clips play beside it.
    pub fn beside(self) -> bool {
        matches!(self, Self::Pads | Self::Replacer)
    }
}

/// Keys and velocities that a cell answers to: lowest and highest key, softest
/// and loudest note.
pub const WHOLE: [u8; 4] = [0, 127, 1, 127];
// Only the newer editor shows these.
pub const EDGES: [&str; 4] = ["Lowest key", "Highest key", "Softest", "Loudest"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    /// Its lasting address in this container.
    pub id: u16,
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    pub on: bool,
    /// Deactivated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub bounds: [u8; 4],
    /// The pad it stands in for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<u8>,
    /// Its name, instrument, devices and modulators. The strip of this lane
    /// mixes it with the others.
    pub lane: Lane,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "stored::Read")]
pub struct Rig {
    pub kind: Kind,
    pub on: bool,
    /// Deactivated.
    pub off: bool,
    pub name: String,
    /// In plain units, in the order of `Rig::specs`.
    pub params: Vec<f32>,
    pub cells: Vec<Cell>,
    /// Highest address ever given.
    pub last: u16,
    /// Pages of remote controls, where they are not the usual one.
    pub remotes: Book,
}
fn yes() -> bool {
    true
}
fn is_on(x: &bool) -> bool {
    *x
}
fn whole() -> [u8; 4] {
    WHOLE
}
fn is_whole(x: &[u8; 4]) -> bool {
    *x == WHOLE
}

/// The cells that lead from a track to a place further in, by their addresses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Way([u16; DEEP]);
impl Way {
    pub fn new(path: &[u16]) -> Self {
        let mut out = Self::default();
        for (to, from) in out.0.iter_mut().zip(path) {
            *to = *from;
        }
        out
    }
    pub fn path(&self) -> &[u16] {
        let len = self.0.iter().position(|id| *id == 0);
        &self.0[..len.unwrap_or(DEEP)]
    }
    /// One cell further in.
    pub fn then(self, id: u16) -> Self {
        let mut out = self;
        if let Some(free) = out.0.iter_mut().find(|x| **x == 0) {
            *free = id;
        }
        out
    }
    /// A number for this place on a track, which is the track's own at its top.
    pub fn seat(self, track: usize) -> usize {
        let turn = |n: u64, id: &u16| (n ^ *id as u64).wrapping_mul(0x100_0000_01B3);
        match self.path() {
            [] => track,
            path => (path.iter().fold(track as u64 + 0x1_0000_0001, turn) >> 1) as usize,
        }
    }
    /// The container around, and the last cell. None on the track itself.
    pub fn out(self) -> Option<(Self, u16)> {
        let (last, before) = self.path().split_last()?;
        Some((Self::new(before), *last))
    }
}

const FULL: &str = "There is room for 32 instruments in one container";
pub const LIMIT: &str = "Instrument containers fit into each other up to 8 levels";

impl Cell {
    /// Whether these are settings an instrument in a container can have.
    fn valid(&self) -> bool {
        let l = &self.lane;
        let [low, high, soft, loud] = self.bounds;
        let bare = l.routing.valid()
            && l.clips.is_empty()
            && l.slots.is_none()
            && l.curves.is_empty()
            && l.sweeps.is_empty()
            && l.automation.is_empty()
            && l.pan_curve.is_empty()
            && l.notes.is_empty()
            && l.feed.is_none()
            && !l.has_appended_audio
            && l.effect_print.is_none()
            && !l.bus
            && !l.duck
            && l.fx == Fx::Dry
            && l.chain.is_empty()
            && l.midi == Default::default()
            && l.record == Default::default()
            && l.comment.is_empty()
            && !l.rest.track
            && l.strands.is_default();
        let plays = l.sequence.as_ref().is_some_and(|s| {
            s.notes.is_empty()
                && s.phrases.is_empty()
                && s.sample.is_none() && s.pads.is_empty() && s.valid()
        });
        self.id != 0
            && low.max(high) < 128
            && (1..128).contains(&soft)
            && (1..128).contains(&loud)
            && self.pad.is_none_or(|p| usize::from(p) < PADS)
            && l.name.chars().count() <= 80
            && bare
            && plays
            && (0.0..=2.0).contains(&l.volume)
            && (-1.0..=1.0).contains(&l.pan)
            && (30.0..=20000.0).contains(&l.cutoff)
            && l.valid_studio_settings()
            && l.modular.valid()
            && l.sound.valid()
            && l.valid_plugins()
            && l.modulation.valid()
            && l.rig.as_ref().is_none_or(|r| r.valid())
    }
    /// Neither switched off nor deactivated.
    pub fn plays(&self) -> bool {
        self.on && !self.off
    }
    pub fn title(&self) -> &str {
        match self.lane.name.as_str() {
            "" => "Layer",
            name => name,
        }
    }
}
impl Rig {
    pub fn new(kind: Kind) -> Self {
        let mut out = Self {
            kind,
            on: true,
            off: false,
            name: String::new(),
            params: engine::specs(kind).iter().map(|s| s.default).collect(),
            cells: vec![],
            last: 0,
            remotes: Book::default(),
        };
        for _ in 0..*kind.room().start() {
            out.add(Lane::cell(String::new()));
        }
        out
    }
    /// Neither switched off nor deactivated.
    pub fn plays(&self) -> bool {
        self.on && !self.off
    }
    pub fn specs(&self) -> &'static [crate::audio::sound::Spec] {
        engine::specs(self.kind)
    }
    pub fn title(&self) -> &str {
        match self.name.as_str() {
            "" => self.kind.name(),
            name => name,
        }
    }
    pub fn valid(&self) -> bool {
        let specs = self.specs();
        let fits = |(v, s): (&f32, &crate::audio::sound::Spec)| (s.min..=s.max).contains(v);
        self.params.len() == specs.len()
            && self.params.iter().zip(specs).all(fits)
            && self.name.chars().count() <= 80
            && self.kind.room().contains(&self.cells.len())
            && self.depth() <= DEEP
            && self.remotes.valid()
            && self.cells.iter().enumerate().all(|(i, c)| {
                let before = &self.cells[..i];
                c.id <= self.last
                    && before.iter().all(|x| x.id != c.id)
                    && c.pad.is_some() == (self.kind == Kind::Pads)
                    && (c.pad.is_none() || before.iter().all(|x| x.pad != c.pad))
                    && c.valid()
            })
    }
    /// How many containers fit into each other here, itself counted.
    pub fn depth(&self) -> usize {
        let inner = self.cells.iter().filter_map(|c| c.lane.rig.as_ref());
        1 + inner.map(|r| r.depth()).max().unwrap_or(0)
    }
    pub fn index(&self, id: u16) -> Option<usize> {
        self.cells.iter().position(|c| c.id == id)
    }
    pub fn cell(&self, id: u16) -> Option<&Cell> {
        self.cells.iter().find(|c| c.id == id)
    }
    pub fn cell_mut(&mut self, id: u16) -> Option<&mut Cell> {
        self.cells.iter_mut().find(|c| c.id == id)
    }
    /// Give a lane a place behind the others. The caller sees to it that there
    /// is room.
    pub fn add(&mut self, lane: Lane) -> u16 {
        self.last = self.last.saturating_add(1);
        self.cells.push(Cell {
            id: self.last,
            on: true,
            off: false,
            bounds: WHOLE,
            pad: None,
            lane,
        });
        self.last
    }
}

impl Lane {
    /// A cell with the plain synthesizer.
    pub fn cell(name: String) -> Self {
        Self {
            volume: 1.,
            sequence: Some(Sequence::new(120, 1)),
            ..Self::blank(name)
        }
    }
    /// This lane and those of every cell in it, the outer ones first.
    pub fn lanes(&self) -> Vec<&Lane> {
        fn walk<'a>(l: &'a Lane, out: &mut Vec<&'a Lane>) {
            out.push(l);
            for c in l.rig.iter().flat_map(|r| &r.cells) {
                walk(&c.lane, out);
            }
        }
        let mut out = vec![];
        walk(self, &mut out);
        out
    }
    /// The layers of the track's instrument alone, on every level.
    pub fn layers(&self) -> Vec<&Lane> {
        match self.rig {
            Some(_) => self.lanes().split_off(1),
            None => vec![],
        }
    }
    /// The same with the way to each, and whether everything around it is on.
    pub fn walk(&self) -> Vec<(Way, bool, &Lane)> {
        fn walk<'a>(l: &'a Lane, way: Way, on: bool, out: &mut Vec<(Way, bool, &'a Lane)>) {
            out.push((way, on, l));
            for r in l.rig.iter() {
                for c in &r.cells {
                    walk(&c.lane, way.then(c.id), on && r.plays() && c.plays(), out);
                }
            }
        }
        let mut out = vec![];
        walk(self, Way::default(), true, &mut out);
        out
    }
    pub fn lanes_mut(&mut self, f: &mut dyn FnMut(&mut Lane)) {
        f(self);
        for c in self.rig.iter_mut().flat_map(|r| &mut r.cells) {
            c.lane.lanes_mut(f);
        }
    }
    /// The lane at the end of a way through cells.
    pub fn within(&self, path: &[u16]) -> Option<&Lane> {
        match path {
            [] => Some(self),
            [id, rest @ ..] => self.rig.as_ref()?.cell(*id)?.lane.within(rest),
        }
    }
    pub fn within_mut(&mut self, path: &[u16]) -> Option<&mut Lane> {
        match path {
            [] => Some(self),
            [id, rest @ ..] => {
                let cell = self.rig.as_mut()?.cell_mut(*id)?;
                cell.lane.within_mut(rest)
            }
        }
    }
    /// The container that takes the place of the track's own instrument.
    pub fn rigged(&self) -> Option<&rig::Rig> {
        self.rig.as_deref().filter(|r| !r.kind.beside())
    }
}

impl Track {
    /// Leave out samples that no instrument on this track plays, those of the
    /// chains in a container among them.
    pub(crate) fn compact_bank(&mut self) -> Result<()> {
        let mut used: Vec<u16> = vec![];
        self.lane.lanes_mut(&mut |l| {
            let patch = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
            used.extend(patch.iter().flat_map(|p| p.samples()));
        });
        used.sort_unstable();
        used.dedup();
        let some = used.iter().map(|&i| self.bank.get(i as usize).cloned());
        let bank: Option<bank::Bank> = some.collect();
        self.bank = bank.context("Missing sample")?;
        self.lane.lanes_mut(&mut |l| {
            if let Some(p) = l.sequence.as_mut().and_then(|q| q.patch.as_mut()) {
                p.renumber(|i| used.binary_search(&i).unwrap_or(0) as u16);
            }
        });
        Ok(())
    }
}

/// Curves under the addresses they have further in, as far as they lead there.
pub(crate) fn led(curves: &[Curve], way: &dyn Fn(&Param) -> Option<Param>) -> Vec<Curve> {
    let own = |c: &Curve| {
        Some(Curve {
            param: c.param.through(way)?,
            ..c.clone()
        })
    };
    curves.iter().filter_map(own).collect()
}
/// What cell `id` would be as the lane of its track. `way` leads from addresses
/// on the track to those in the cell.
pub(crate) fn cell(outer: &Track, id: u16, way: &dyn Fn(&Param) -> Option<Param>) -> Result<Lane> {
    let rig = outer.lane.rig.as_ref();
    let cell = rig.and_then(|r| r.cell(id));
    let mut lane = cell.context("This layer is gone")?.lane.clone();
    let mut own = lane
        .sequence
        .take()
        .context("This layer has no instrument")?;
    // A track with audio has none to give.
    if let Ok(around) = outer.sequence() {
        own = Sequence {
            bpm: around.bpm,
            bars: around.bars,
            notes: around.notes,
            phrases: around.phrases,
            seed: around.seed,
            straight: around.straight,
            ..own
        };
    }
    lane.sequence = Some(own);
    lane.swing = outer.lane.swing;
    lane.routing.id = outer.lane.routing.id;
    lane.follow = outer.lane.follow;
    lane.curves = led(&outer.lane.curves, way);
    lane.strands = outer.lane.strands.clone();
    let turn = |p: &mut Param| p.through(way).map(|own| *p = own).is_some();
    lane.strands.rename(turn);
    let clip = |c: &Clip| Clip {
        curves: led(&c.curves, way),
        ..c.clone()
    };
    lane.clips = outer.lane.clips.iter().map(clip).collect();
    let slots = outer.lane.slots.as_ref();
    lane.slots = slots.map(|all| all.iter().map(|c| c.as_ref().map(clip)).collect());
    let sweep = |s: &launcher::Sweep| launcher::Sweep {
        curves: led(&s.curves, way),
        ..s.clone()
    };
    let sweeps = outer.lane.sweeps.iter();
    lane.sweeps = sweeps.map(|s| s.as_ref().map(sweep)).collect();
    // The curves of its events lead in here like any other.
    lane.rename_carried(turn);
    automation::settle_notes(&mut lane);
    Ok(lane)
}
/// The plain way into a cell.
pub(crate) fn way(id: u16) -> impl Fn(&Param) -> Option<Param> {
    move |p| match p {
        Param::Within { cell, param } if *cell == id => Some((**param).clone()),
        _ => None,
    }
}
/// A bit for each pad of the drum machine that has a chain which is on.
pub(crate) fn chained(l: &Lane) -> u128 {
    let rig = l.rig.as_ref().filter(|r| r.plays() && r.kind == Kind::Pads);
    let pads = rig.into_iter().flat_map(|r| &r.cells).filter(|c| c.plays());
    pads.filter_map(|c| c.pad.filter(|p| usize::from(*p) < PADS))
        .fold(0, |all, p| all | 1 << p)
}
impl Lane {
    /// Nothing in here listens to other tracks or sends to buses any more, on
    /// any level, as they are not known.
    pub fn forget_others(&mut self) {
        self.taps_mut(&mut |t| *t = None);
        self.lanes_mut(&mut |l| {
            l.modular.relisten(|_| 0);
            if let Some(q) = &mut l.sequence {
                q.fx.relisten(|_| 0);
            }
            l.routing.sends.clear();
            l.modulation.repoint(|_| None, |_| None);
        });
    }
}
