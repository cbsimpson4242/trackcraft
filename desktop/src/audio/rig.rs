// SPDX-License-Identifier: GPL-3.0-or-later
//! Instrument containers in the engine. See `session::rig` for what they are.
//!
//! Every chain of a container is a source of its own, made from the lane that
//! the chain would be if it had the track to itself. It therefore plays notes,
//! follows curves and is moved by modulators, down to those of single voices,
//! by the very code that does this for tracks. In front of its own note effects
//! it has those of the track and a gate, which lets only its own notes through,
//! and which all chains work out alike.
//!
//! A chain reads the song as far ahead as its own devices need, as a track
//! does, so chains side by side are in step to the frame. All of them belong to
//! the track's unit of work, and nobody else ever waits for one.
//!
//! What stands on the track and reaches into a chain is copied into its lane:
//! curves, modulators and note effects. The copies have addresses of their own
//! there, and `Names` finds them while everything runs.
use super::{
    automation::{self, Line, Owner, Param, Visit},
    modulation::{self, Home},
    plugins::Tap as Ear,
    sound::{lin, pick, Grid, Spec, Unit, Wait},
    within::{self, Inner},
    *,
};
use crate::audio::exact::Exact;
use session::{
    notefx::{
        self,
        nest::{layer, select, LAYERS},
    },
    rig::{Kind, Rig},
    Session,
};
use std::borrow::Cow;

mod replace;
pub(super) mod sends;
use replace::{look, Replacer};

const WHOLE: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "",
};
const fn number(name: &'static str, min: f32, max: f32, default: f32) -> Spec {
    lin(name, min, max, default, Unit::Steps(&WHOLE))
}
const fn key(name: &'static str, default: f32) -> Spec {
    lin(name, 0., 127., default, Unit::Steps(&sound::KEYS))
}
const GAIN: Spec = lin("Gain", -60., 24., 0., Unit::Db);
/// How much of a container's settings its gates take, behind the first one.
const CHOICE: usize = select::MINE;
const PLAIN: &[Spec] = &[GAIN];
const SELECT: &[Spec] = &[
    GAIN,
    pick("Choose by", notefx::nest::MODES, 0),
    number("Layer", 1., LAYERS as f32, 1.),
    pick("Held notes", &["Finish", "Stop"], 0),
    number("Seed", 0., 999., 0.),
    key("First switch", 24.),
    // 128 to 130 are pressure, pitch bend and programs.
    number("Controller", 0., 130., 1.),
    pick("Free layers", notefx::nest::FREE, 0).later(),
    number("Notes each", 1., 32., 1.).later(),
];
const CORNERS: &[Spec] = &[
    GAIN,
    lin("X", 0., 1., 0.5, Unit::Percent),
    lin("Y", 0., 1., 0.5, Unit::Percent),
    pick("Blend", &["Linear", "Equal power"], 0),
];
pub fn specs(kind: Kind) -> &'static [Spec] {
    match kind {
        Kind::Chain | Kind::Layers | Kind::Pads => PLAIN,
        Kind::Selector => SELECT,
        Kind::Corners => CORNERS,
        Kind::Replacer => replace::SPECS,
    }
}
/// The keys and velocities of a chain, in the order of `Cell::bounds`.
pub const EDGES: [Spec; 4] = [
    key("Lowest key", 0.),
    key("Highest key", 127.),
    number("Softest", 1., 127., 1.),
    number("Loudest", 1., 127., 127.),
];
/// Whether a setting of the container on a lane is one of its gates', which
/// give notes to chains.
pub fn chooses(l: Option<&session::Lane>, k: u8) -> bool {
    let kind = l.and_then(|l| l.rig.as_ref()).map(|r| r.kind);
    kind == Some(Kind::Selector) && (1..=CHOICE).contains(&(k as usize))
}
/// Whether a chain has this, or only a track.
pub fn reaches(param: &Param) -> bool {
    !matches!(
        param.inmost(),
        Param::Room
            | Param::Sidechain(_)
            | Param::Insert { .. }
            | Param::Global(_)
            | Param::Groove(_)
    )
}

// ----------------------------------------------------------------------- names

/// What things on the track are called in the lane of one chain.
#[derive(Clone, Debug, Default)]
struct Names {
    cell: u16,
    /// The gate, and the chains it knows, whose layers follow it, each so far on.
    gate: u16,
    cells: Vec<(u16, u16)>,
    selects: bool,
    effects: Vec<(u16, u16)>,
    modulators: Vec<(u16, u16)>,
}
impl Names {
    /// Without a detour over the heap, since it runs beside the audio.
    fn find<'a>(&self, param: &'a Param) -> Option<Cow<'a, Param>> {
        let of = |all: &[(u16, u16)], id: u16| all.iter().find(|x| x.0 == id).map(|x| x.1);
        let own = match *param {
            Param::Within { cell, ref param } => {
                return (cell == self.cell).then_some(Cow::Borrowed(&**param));
            }
            Param::Notes {
                effect,
                kind,
                param,
            } => Param::Notes {
                effect: of(&self.effects, effect)?,
                kind,
                param,
            },
            Param::NoteNode {
                effect,
                node,
                kind,
                param,
            } => Param::NoteNode {
                effect: of(&self.effects, effect)?,
                node,
                kind,
                param,
            },
            Param::Modulator {
                modulator,
                kind,
                param,
            } => Param::Modulator {
                modulator: of(&self.modulators, modulator)?,
                kind,
                param,
            },
            Param::Route { modulator, route } => Param::Route {
                modulator: of(&self.modulators, modulator)?,
                route,
            },
            Param::Rig(k) if self.selects && (1..=CHOICE).contains(&(k as usize)) => Param::Notes {
                effect: self.gate,
                kind: notefx::Kind::Gate,
                param: k as u16 - 1,
            },
            Param::Edge { cell, edge } => {
                let at = self.cells.iter().find(|c| c.0 == cell)?.1;
                Param::Notes {
                    effect: self.gate + 1 + at,
                    kind: notefx::Kind::Layer,
                    param: layer::LOW as u16 + edge as u16,
                }
            }
            _ => return None,
        };
        Some(Cow::Owned(own))
    }
}

/// The gate of a container in front of chain `mine`.
fn gate(rig: &Rig, mine: usize, id: u16) -> notefx::Device {
    let mut out = notefx::Device::new(notefx::Kind::Gate);
    out.id = id;
    if rig.kind == Kind::Selector {
        for k in 0..CHOICE {
            out.put(k as u16, rig.params[k + 1].round() as i16);
        }
    }
    // No pad needs to know of the other chains, of which there may be very many.
    let lone = rig.kind == Kind::Pads;
    out.put(select::MINE as u16, if lone { 0 } else { mine as i16 });
    out.put(select::ALL as u16, i16::from(rig.kind != Kind::Selector));
    let all = rig.cells.iter().enumerate();
    let layers = all.filter(|(i, _)| !lone || *i == mine).map(|(i, c)| {
        let mut l = notefx::Device::layer(vec![]);
        (l.id, l.on) = (id + 1 + i as u16, c.on);
        for (k, v) in c.bounds.into_iter().enumerate() {
            l.put((layer::LOW + k) as u16, v.into());
        }
        l
    });
    out.chains = vec![notefx::Chain(layers.collect())];
    out
}
/// The key of a pad of the drum machine on this track.
fn pad_key(kit: Option<&instruments::Patch>, pad: u8) -> u8 {
    instruments::pad_key(kit.map_or(36, |k| k.base()), pad.into())
}
/// Let only the notes of one pad through, and those that choke it.
fn single(gate: &mut notefx::Device, rig: &Rig, mine: usize, kit: Option<&instruments::Patch>) {
    let Some(pad) = rig.cells[mine].pad else {
        return;
    };
    gate.put(select::PADS as u16, 1);
    for l in &mut gate.chains[0].0 {
        let key = pad_key(kit, pad) as i16;
        l.put(layer::LOW as u16, key);
        l.put(layer::HIGH as u16, key);
    }
    // Another instrument has no pads that choke each other.
    let Some(kit) = kit.filter(|k| k.kind == instruments::Kind::Drums) else {
        return;
    };
    let choke = |i: usize| kit.at(instruments::pad_place(i, instruments::CHOKING)) as u8;
    let group = choke(pad.into());
    if group > 0 {
        gate.steps = vec![Default::default(); 128];
        for i in (0..instruments::PADS).filter(|i| *i != pad as usize && choke(*i) == group) {
            gate.steps[pad_key(Some(kit), i as u8) as usize].velocity = 0;
        }
    }
}
/// The lane of a chain with everything on the track that reaches into it.
fn stage(outer: &session::Track, mine: usize) -> Result<(session::Lane, Names)> {
    let rig = outer.lane.rig.as_ref().context("No container")?;
    let id = rig.cells[mine].id;
    let plain = session::rig::cell(outer, id, &session::rig::way(id))?;
    let own = plain.sequence.as_ref().map(|s| s.fx.clone());
    let own = own.unwrap_or_default();
    // Everything from around gets an address behind those in the chain.
    let first = automation::note_ids(&plain).into_iter();
    let named = automation::named(&plain).filter_map(|p| match *p {
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => Some(effect),
        _ => None,
    });
    let gate_id = first.chain(named).max().unwrap_or(0) + 1;
    let base = gate_id + 1 + rig.cells.len() as u16;
    let around = automation::note_ids(&outer.lane);
    let list = &outer.lane.modulation.list;
    let last = plain.modulation.last;
    let names = Names {
        cell: id,
        gate: gate_id,
        cells: (rig.cells.iter().map(|c| c.id).zip(0..))
            .filter(|c| rig.kind != Kind::Pads || c.0 == id)
            .collect(),
        selects: rig.kind == Kind::Selector,
        effects: around.iter().copied().zip(base..).collect(),
        modulators: list.iter().map(|m| m.id).zip(last + 1..).collect(),
    };
    let way = |p: &Param| names.find(p).map(Cow::into_owned);
    let mut lane = session::rig::cell(outer, id, &way)?;
    let kit = outer.lane.sequence.as_ref();
    let mut fx = kit.map(|q| q.fx.clone()).unwrap_or_default();
    let kit = kit.and_then(|q| q.patch.as_deref());
    let mut ids = names.effects.iter();
    fx.each_mut(&mut |d| d.id = ids.next().map_or(0, |x| x.1));
    let mut own_gate = gate(rig, mine, gate_id);
    if rig.kind == Kind::Pads {
        single(&mut own_gate, rig, mine, kit);
    }
    fx.0.push(own_gate);
    fx.0.extend(own.0);
    if let Some(s) = &mut lane.sequence {
        s.fx = fx;
    }
    // Only what leads into this chain is worked out there again.
    let own = |p: &Param| matches!(p, Param::Modulator { .. } | Param::Route { .. });
    let leads = outer
        .lane
        .modulation
        .leading(|p| !own(p) && names.find(p).is_some());
    for mut m in leads.list {
        let find = |id: u16| names.modulators.iter().find(|x| x.0 == id).map(|x| x.1);
        m.id = find(m.id).unwrap_or(0);
        m.home = match m.home {
            Home::Notes(id) => {
                let new = names.effects.iter().find(|x| x.0 == id);
                new.map_or(Home::Track, |x| Home::Notes(x.1))
            }
            _ => Home::Track,
        };
        for input in m.fed_mut() {
            *input = input.and_then(|i| {
                let modulator = find(i.modulator)?;
                Some(modulation::Input { modulator, ..i })
            });
        }
        m.routes.retain_mut(|r| match way(&r.to) {
            Some(to) => {
                r.to = to;
                true
            }
            None => false,
        });
        lane.modulation.last = lane.modulation.last.max(m.id);
        lane.modulation.list.push(m);
    }
    Ok((lane, names))
}

/// A chain as a track with that alone, its level on either side, and the pad
/// whose strip it has.
type Heard = (session::Track, [f32; 2], Option<usize>);
/// Each chain that can be heard in the container of a track.
pub(super) fn heard(t: &session::Track) -> Result<Vec<Heard>> {
    let Some(rig) = t
        .lane
        .rig
        .as_ref()
        .filter(|r| r.on && r.kind != Kind::Replacer)
    else {
        return Ok(vec![]);
    };
    let solo = rig.cells.iter().any(|c| c.on && c.lane.solo);
    let all = match rig.params[0] {
        db if db <= GAIN.min => 0.,
        db => 10f32.xpowf(db / 20.),
    };
    let mut out = vec![];
    for (i, c) in rig.cells.iter().enumerate().filter(|(_, c)| c.on) {
        let l = &c.lane;
        if l.mute || solo && !l.solo {
            continue;
        }
        let mut gain = l.volume as f32 * all;
        if rig.kind == Kind::Corners {
            let p = &rig.params;
            gain *= sound::nest::corners(p[1], p[2], p[3] >= 0.5)[i];
        }
        let pan = l.pan as f32;
        let sides = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
        let (lane, _) = stage(t, i)?;
        let track = session::Track { lane, ..t.clone() };
        out.push((track, sides, c.pad.map(usize::from)));
    }
    Ok(out)
}

// ---------------------------------------------------------------------- engine

/// The sound of a pad that others choke.
#[derive(Default)]
pub(super) struct Cut {
    shut: bool,
    /// How far it is closed.
    way: f32,
}
impl Cut {
    /// Frames in which it falls silent.
    pub fn fall(rate: Rate) -> u64 {
        rate.long(96)
    }
    /// Close and open where the gate has said so.
    pub fn run(&mut self, cuts: &[(u16, bool)], dst: &mut [f32], rate: Rate) {
        if cuts.is_empty() && !self.shut {
            return;
        }
        let mut next = cuts.iter().peekable();
        let step = 1. / Self::fall(rate) as f32;
        for (i, f) in dst.chunks_exact_mut(2).enumerate() {
            while let Some((_, shut)) = next.next_if(|c| c.0 as usize <= i) {
                self.shut = *shut;
                if !shut {
                    self.way = 0.;
                }
            }
            if self.shut {
                self.way = (self.way + step).min(1.);
                f.iter_mut().for_each(|x| *x *= 1. - self.way);
            }
        }
    }
}

/// Frames in which a mute opens or closes, as on a track, at the rate of files.
const SOFT: usize = 240;
fn turned(l: &mut Line, at: u64, shift: u64) -> f32 {
    l.enter(at + shift, shift, &automation::Scene::Arrangement);
    l.at(at)
}
/// The strip that mixes a chain with the others.
pub(super) struct Strip {
    volume: Line,
    pan: Line,
    mute: Line,
    /// Another chain is on its own.
    hushed: bool,
    gate: Option<f32>,
    step: f32,
    side: f64,
    sides: [f64; 4],
}
impl Strip {
    fn new(l: &session::Lane, hushed: bool, lines: &mut Vec<Line>, rate: Rate) -> Self {
        let mute = if l.mute { 1. } else { 0. };
        Self {
            volume: automation::one(lines, Param::Volume, (l.volume / 2.) as f32, rate),
            pan: automation::one(lines, Param::Balance, ((l.pan + 1.) / 2.) as f32, rate),
            mute: automation::one(lines, Param::Mute, mute, rate),
            hushed,
            gate: None,
            step: 1. / rate.of(SOFT) as f32,
            side: f64::NAN,
            sides: [0.; 4],
        }
    }
    pub fn visit(&mut self, f: Visit) {
        [&mut self.volume, &mut self.pan, &mut self.mute]
            .into_iter()
            .for_each(f);
    }
    fn matrix(&mut self, at: u64, shift: u64) -> [f32; 4] {
        let volume = turned(&mut self.volume, at, shift) as f64 * 2.;
        let pan = turned(&mut self.pan, at, shift) as f64 * 2. - 1.;
        if self.side != pan {
            self.side = pan;
            self.sides = trackcraft_native::dsp::pan_matrix(pan, 2);
        }
        self.sides.map(|x| (x * volume) as f32)
    }
    /// Closed, and it stays so.
    fn shut(&self) -> bool {
        let muted = self.hushed || self.mute.still() && self.mute.rest() >= 0.5;
        muted && self.gate.is_none_or(|g| g == 0.)
    }
    fn open(&mut self, at: u64, shift: u64) -> f32 {
        self.mute
            .enter(at + shift, shift, &automation::Scene::Arrangement);
        let muted = self.hushed || self.mute.hard(at) >= 0.5;
        let to = if muted { 0. } else { 1. };
        let step = self.step;
        let gate = self.gate.map_or(to, |g| g + (to - g).clamp(-step, step));
        self.gate = Some(gate);
        gate
    }
}
/// One chain while it plays.
pub(super) struct Cell {
    pub id: u16,
    names: Names,
    pub source: Box<Source>,
    strip: Strip,
    /// Until those whose devices listen to other tracks are there, too.
    wait: Wait,
    /// Which corner of the pad it is.
    corner: usize,
    /// The pad of the drum machine whose strip it has.
    pad: Option<(usize, Option<[f32; 2]>)>,
    pub peak: f32,
    /// The highest since a meter looked last, and the sum of squares of each
    /// side, unless none has looked yet.
    pub loud: f32,
    pub power: Option<[f32; 2]>,
    outs: sends::Outs,
}
/// A container in the place of a track's instrument.
pub(super) struct Engine {
    pub cells: Vec<Cell>,
    gain: Line,
    point: Option<[Line; 2]>,
    power: bool,
    block: Vec<f32>,
    /// How late its sound is, since some of its devices wait for other tracks.
    pub late: usize,
    /// How much longer the devices behind it wait for a key than those inside,
    /// for the key of the channel and for each plug-in that listens.
    keys: Vec<(Option<Ear>, Wait)>,
    /// What the track plays itself goes on beside it.
    pub beside: bool,
    input: Vec<f32>,
    replacer: Option<Box<Replacer>>,
    /// What its layers send to buses.
    spouts: Vec<sends::Spout>,
}
impl Cell {
    pub fn parts(&mut self) -> (&mut Source, &mut Strip) {
        (&mut self.source, &mut self.strip)
    }
}
impl Engine {
    /// None if the track plays its notes by itself.
    pub fn new(
        s: &Session,
        track: usize,
        when: deck::When,
        map: &Arc<[session::Section]>,
        lines: &mut Vec<Line>,
    ) -> Result<Option<Self>> {
        let t = &s.tracks[track];
        let Some(rig) = &t.lane.rig else {
            return Ok(None);
        };
        let rest = |k: usize| rig.specs()[k].norm(rig.params[k]);
        let gain = automation::one(lines, Param::Rig(0), rest(0), s.rate);
        let corners = rig.kind == Kind::Corners;
        let mut across = |k: u8| automation::one(lines, Param::Rig(k), rest(k.into()), s.rate);
        let point = corners.then(|| [across(1), across(2)]);
        let mut out = Self {
            cells: vec![],
            gain,
            point,
            power: corners && rig.params[3] >= 0.5,
            block: vec![0.; BLOCK * 2],
            late: 0,
            keys: vec![],
            beside: rig.kind.beside(),
            input: vec![0.; if rig.kind.beside() { BLOCK * 2 } else { 0 }],
            replacer: None,
            spouts: sends::spouts(&t.lane),
        };
        if !rig.on {
            return Ok(Some(out));
        }
        if rig.kind == Kind::Replacer {
            out.replacer = Some(Box::new(Replacer::new(rig, lines, s.rate)));
        }
        let solo = rig.cells.iter().any(|c| c.on && c.lane.solo);
        let mut own = s.clone();
        for (i, c) in rig.cells.iter().enumerate().filter(|(_, c)| c.on) {
            let (lane, names) = stage(t, i)?;
            own.tracks[track].lane = lane;
            let made = || -> Result<Cell> {
                let owner = Owner::Track(track);
                let mut lines = automation::lines(&own, owner);
                let modulation = modulation::run::Engine::new(&own, owner, &mut lines);
                let lane = &own.tracks[track].lane;
                let strip = Strip::new(lane, solo && !lane.solo, &mut lines, s.rate);
                let outs = sends::Outs::new(c, &out.spouts, &mut lines, s.rate);
                let source = Source::made(&own, track, when.on(&own), map, (lines, modulation), true)?;
                Ok(Cell {
                    id: c.id,
                    names,
                    source,
                    strip,
                    wait: Wait::default(),
                    corner: i,
                    pad: c.pad.map(|p| (p.into(), None)),
                    peak: 0.,
                    loud: 0.,
                    power: None,
                    outs,
                })
            };
            out.cells
                .push(made().with_context(|| format!("In {}", c.title()))?);
        }
        if let Some(r) = &mut out.replacer {
            let mut cells = out.cells.iter();
            ensure!(
                !cells.any(|c| c.source.listens() || c.source.eared()),
                "Devices in a replacer cannot listen to another track"
            );
            let own = look(s.rate);
            let late = own + prompt(&mut out.cells, own);
            r.late(late);
            out.gain.behind(late);
            out.late = late;
        }
        Ok(Some(out))
    }
    /// The lines of the container itself.
    pub fn visit(&mut self, f: Visit) {
        f(&mut self.gain);
        self.point.iter_mut().flatten().for_each(&mut *f);
        self.replacer.iter_mut().for_each(|r| r.visit(f));
        self.cells.iter_mut().for_each(|c| c.outs.visit(f));
    }
    /// Lay the sound of all chains together for some frames of the timeline.
    pub fn play(
        &mut self,
        span: std::ops::Range<i64>,
        shift: u64,
        dst: &mut [f32],
        notes: Option<&notes::Notes>,
    ) -> Result<()> {
        let start = span.start as u64;
        if self.beside {
            self.input[..dst.len()].copy_from_slice(dst);
        }
        if let Some(r) = &mut self.replacer {
            r.listen(start, shift, dst);
            for c in &mut self.cells {
                c.source.all(&mut |s| s.given.extend_from_slice(&r.told));
            }
        }
        dst.fill(0.);
        self.dry(dst.len());
        for c in &mut self.cells {
            c.peak = 0.;
            let sides = c.pad.as_mut().zip(notes).map(|((pad, sides), notes)| {
                let now = notes.outlet(*pad);
                (sides.replace(now).unwrap_or(now), now)
            });
            if c.strip.shut() {
                continue;
            }
            let buf = &mut self.block[..dst.len()];
            buf.fill(0.);
            c.source.deck.shift = shift;
            c.source.begin_spouts(buf.len());
            c.source.read(span.clone(), buf)?;
            c.source.soft.run(buf);
            c.source.fill_spouts(buf.len());
            for (i, (y, x)) in dst.chunks_exact_mut(2).zip(buf.chunks_exact(2)).enumerate() {
                let at = start + i as u64;
                let m = c.strip.matrix(at, shift);
                let open = c.strip.open(at, shift);
                let mut z = [m[0] * x[0] + m[1] * x[1], m[2] * x[0] + m[3] * x[1]];
                z = z.map(|v| v * open);
                let mut way = sends::Way {
                    matrix: m,
                    sides: [1.; 2],
                    open,
                    part: 1.,
                    gate: open,
                };
                if let Some((a, b)) = sides {
                    // The strip of its pad, from one block to the next.
                    let t = (i + 1) as f32 * 2. / buf.len() as f32;
                    z = std::array::from_fn(|k| z[k] * (a[k] + (b[k] - a[k]) * t));
                    let pad = sends::pad([a, b], t);
                    (way.sides, way.open) = (pad.0, open * pad.1);
                }
                c.wait.run(&mut z);
                if let Some([across, up]) = &mut self.point {
                    let (x, y) = (across.at(at), up.at(at));
                    way.part = sound::nest::corners(x, y, self.power)[c.corner];
                    z = z.map(|v| v * way.part);
                }
                if !c.outs.is_empty() {
                    let inner = c.source.rig.as_ref();
                    c.outs
                        .run((i, at), [x[0], x[1]], inner, &way, &mut self.spouts);
                }
                y[0] += z[0];
                y[1] += z[1];
                c.peak = c.peak.max(z[0].abs()).max(z[1].abs());
                if let Some(sum) = &mut c.power {
                    sum[0] += z[0] * z[0];
                    sum[1] += z[1] * z[1];
                }
            }
            c.loud = c.loud.max(c.peak);
        }
        if !self.gain.still() || self.gain.rest() != GAIN.norm(0.) {
            for (i, y) in dst.chunks_exact_mut(2).enumerate() {
                let db = GAIN.value(self.gain.at(start + i as u64));
                let gain = if db <= GAIN.min {
                    0.
                } else {
                    10f32.xpowf(db / 20.)
                };
                y[0] *= gain;
                y[1] *= gain;
                Self::weigh(&mut self.spouts, i, gain);
            }
        }
        let input = self.input[..if self.beside { dst.len() } else { 0 }].chunks_exact(2);
        for (i, (y, x)) in dst.chunks_exact_mut(2).zip(input).enumerate() {
            let mut x = [x[0], x[1]];
            let mut wet = 1.;
            if let Some(r) = &mut self.replacer {
                r.dry.run(&mut x);
                wet = r.mix(start + i as u64);
                x = x.map(|x| x * (1. - wet));
                Self::weigh(&mut self.spouts, i, wet);
            }
            y[0] = y[0] * wet + x[0];
            y[1] = y[1] * wet + x[1];
        }
        Ok(())
    }
}

/// Have chains play what they are given as soon as it comes, `base` frames
/// behind the song, and wait for the latest of them. Returns how late that is.
fn prompt(cells: &mut [Cell], base: usize) -> usize {
    let all: Vec<_> = cells.iter_mut().map(|c| c.source.prompt(base)).collect();
    let late = all.iter().copied().max().unwrap_or(0);
    for (c, own) in cells.iter_mut().zip(all) {
        c.wait = Wait::new(late - own);
        c.strip.visit(&mut |l| l.behind(base + own));
    }
    late
}

/// The notes and clips of a track again, for each chain that plays them.
pub(super) fn banks(
    s: &Session,
    track: usize,
    old: Option<&session::Track>,
    new: &session::Track,
) -> Result<Vec<performance::Bank>> {
    let Some(rig) = new.lane.rig_played().filter(|r| r.on) else {
        return Ok(vec![]);
    };
    let known = old.is_none_or(|t| t.lane.rig == new.lane.rig);
    ensure!(known, "Another container needs a new mix");
    let mut own = s.clone();
    let cells = rig.cells.iter().enumerate().filter(|(_, c)| c.on);
    cells
        .map(|(i, _)| {
            let with = |t: &session::Track| -> Result<session::Track> {
                Ok(session::Track {
                    lane: stage(t, i)?.0,
                    tape: None,
                    ..t.clone()
                })
            };
            let now = with(new)?;
            let was = old.map(with).transpose()?;
            own.tracks[track] = now.clone();
            let mut bank = performance::Bank::new(track, was.as_ref(), &now, &own)?;
            if rig.kind == Kind::Replacer {
                bank.open();
            }
            Ok(bank)
        })
        .collect()
}

fn cells_of<'a>(rigs: impl Iterator<Item = &'a Engine>) -> impl Iterator<Item = &'a Cell> {
    rigs.flat_map(|r| &r.cells)
}
impl Source {
    /// Every chain inside, on any level.
    pub(super) fn inner(&mut self) -> impl Iterator<Item = &mut Cell> {
        self.rig.iter_mut().flat_map(|r| &mut r.cells)
    }
    /// Do the same to this and every source inside of it.
    pub(super) fn all(&mut self, f: &mut dyn FnMut(&mut Source)) {
        f(self);
        for c in self.inner() {
            c.source.all(f);
        }
    }
    /// The same with the way to each of them.
    pub(super) fn each(&mut self, way: Way, f: &mut dyn FnMut(Way, &mut Source)) {
        f(way, self);
        for c in self.inner() {
            c.source.each(way.then(c.id), f);
        }
    }
    /// The peak of a layer or pad since the last look, and its average in a
    /// block of `n` frames that has just been played.
    pub(super) fn look(&mut self, who: &Inner, n: usize) -> Option<(f32, f32)> {
        let path = who.way.path();
        let (peak, sum) = match who.pad {
            Some(pad) => {
                let notes = self.within(path)?.notes.as_mut()?;
                notes.look(pad.into())?
            }
            None => {
                let (id, outer) = path.split_last()?;
                let c = self.within(outer)?.inner().find(|c| c.id == *id)?;
                let sum = c.power.replace([0.; 2]).unwrap_or_default();
                (std::mem::take(&mut c.loud), sum)
            }
        };
        Some((peak, within::mean(sum, n)))
    }
    /// The one at the end of a way.
    pub(super) fn within(&mut self, path: &[u16]) -> Option<&mut Source> {
        let Some((id, rest)) = path.split_first() else {
            return Some(self);
        };
        let c = self.inner().find(|c| c.id == *id)?;
        c.source.within(rest)
    }
    fn prompt(&mut self, base: usize) -> usize {
        (self.base, self.prompt) = (base, true);
        self.notes.iter_mut().for_each(|n| n.open());
        self.rack.tie(true);
        let mut inner = 0;
        if let Some(rig) = &mut self.rig {
            if rig.replacer.is_none() {
                rig.late = prompt(&mut rig.cells, base);
                let late = base + rig.late;
                rig.visit(&mut |l| l.behind(late));
            }
            inner = rig.late;
        }
        let host = self.host.as_ref().map_or(0, plugins::Host::latency);
        inner + self.rack.latency() + host as usize
    }
    /// How much further ahead a replacer has the track read.
    pub(super) fn lag(&self) -> usize {
        let rig = self.rig.iter().find(|r| r.replacer.is_some());
        rig.map_or(0, |r| r.late)
    }
    /// A plug-in or a receiver in here hears another track.
    fn eared(&self) -> bool {
        let mut cells = self.rig.iter().flat_map(|r| &r.cells);
        self.rack.eared() || cells.any(|c| c.source.eared())
    }
    /// Any device in here stands for hardware.
    pub(super) fn outboards(&self) -> bool {
        self.rack.outboard()
            || self.synth.wired()
            || self.asides().any(|a| a.wired())
            || cells_of(self.rig.iter()).any(|c| c.source.outboards())
    }
    /// A replacer in here plays hardware, so the track cannot be read ahead.
    pub(super) fn prompts(&self) -> bool {
        let rig = self.rig.iter().filter(|r| r.replacer.is_some());
        cells_of(rig).any(|c| c.source.outboards())
    }
    /// Latency of a hosted effect behind the sound devices.
    pub(super) fn behind(&self) -> usize {
        let host = self.host.as_ref().filter(|_| !self.instrument);
        host.map_or(0, plugins::Host::latency) as usize
    }
    /// How late the container gives its sound: this much more than a key, where
    /// a device in it listens to one, and this much in any case. Devices that
    /// listen, or stand behind something that hears another track, cannot be
    /// read ahead.
    pub(super) fn tardy(&self) -> (Option<usize>, usize) {
        let rig = self.rig.iter().filter(|r| r.replacer.is_none());
        cells_of(rig).fold((None, 0), |(a, b), c| {
            let (x, y) = c.source.delays();
            (a.max(x), b.max(y))
        })
    }
    fn delays(&self) -> (Option<usize>, usize) {
        let (keyed, tied) = self.tardy();
        let (rack, effect) = (self.rack.latency() + self.lag(), self.behind());
        let listens = self.rack.listens() || self.rack.eared();
        let keyed = keyed.or(listens.then_some(0));
        let tied = match tied > 0 || self.tied() {
            true => tied + rack,
            false => 0,
        };
        (keyed.map(|a| a + rack + effect), tied)
    }
    /// Hold every device in here back as it needs while keys are `base` late,
    /// and the chains until the last of them is there.
    pub(super) fn line_inner(&mut self, base: usize) {
        let (keyed, tied) = self.tardy();
        let late = keyed.map_or(0, |a| base + a).max(tied);
        let lag = self.lag();
        let Some(rig) = &mut self.rig else { return };
        let own = rig.replacer.is_none();
        // A replacer is late by itself, and so is the key for what is behind.
        let late = if own { late } else { base + lag };
        if own {
            rig.late = late;
        }
        let ears = self.rack.ears().map(Some);
        let more = late.saturating_sub(base);
        rig.keys = match late > 0 && more > 0 {
            true => ears.chain([None]).map(|e| (e, Wait::new(more))).collect(),
            false => vec![],
        };
        if !own {
            return;
        }
        for c in &mut rig.cells {
            let own = c.source.hold_back(base);
            c.wait = Wait::new(late - own);
            c.strip.visit(&mut |l| l.behind(own));
        }
        rig.visit(&mut |l| l.behind(late));
    }
    /// The same for a chain. Returns how late it is.
    fn hold_back(&mut self, base: usize) -> usize {
        let (keyed, tied) = self.delays();
        let late = keyed.map_or(0, |a| base + a).max(tied);
        let base = base + self.behind();
        self.line_inner(base);
        let listens = self.rack.listens() || self.rack.eared();
        let inner = self.rig.as_ref().map_or(0, |r| r.late);
        let hold = if listens {
            base.saturating_sub(inner)
        } else {
            0
        };
        self.rack.hold(hold);
        self.rack.tie(late > 0);
        late
    }
    /// Any device in here uses the key of the channel.
    pub(super) fn listens(&self) -> bool {
        let mut cells = self.rig.iter().flat_map(|r| &r.cells);
        self.rack.listens() || cells.any(|c| c.source.listens())
    }
    /// The key of the channel for the next block, or what a plug-in hears.
    pub(super) fn hear_key(&mut self, ear: Option<Ear>, key: &[f32]) {
        for c in self.inner() {
            c.source.hear_key(ear, key);
        }
        let mut late = [0f32; BLOCK * 2];
        let waits = self.rig.iter_mut().flat_map(|r| &mut r.keys);
        let key = match waits.into_iter().find(|w| w.0 == ear) {
            Some((_, wait)) => {
                let late = &mut late[..key.len()];
                late.copy_from_slice(key);
                wait.run(late);
                &*late
            }
            None => key,
        };
        match ear {
            None => self.rack.hear(key),
            Some(ear) => {
                let found = self.rack.ears().position(|x| x == ear);
                if let Some(n) = found {
                    self.rack.listen(n, key);
                }
            }
        }
    }
    /// How late the plug-ins and devices of the chains are, in all. Where that
    /// changes the track goes on at another moment.
    pub(super) fn tardiness(&mut self) -> usize {
        let own = |s: &Source| {
            let host = s.host.as_ref().map_or(0, plugins::Host::latency);
            s.rack.latency() + host as usize
        };
        let cells = self.inner();
        cells.map(|c| own(&c.source) + c.source.tardiness()).sum()
    }
    /// How far ahead of the mix anything here reads the song.
    pub(super) fn foremost(&self) -> u64 {
        let cells = self.rig.iter().flat_map(|r| &r.cells);
        self.ahead() + cells.map(|c| c.source.foremost()).max().unwrap_or(0)
    }
    /// Reach the running lines of one parameter, wherever they are.
    pub(super) fn reach(&mut self, param: &Param, f: &mut dyn FnMut(&mut Line)) {
        let mut own = |l: &mut Line| {
            if l.param == *param {
                f(l);
            }
        };
        self.visit(&mut own);
        for c in self.inner() {
            let Some(p) = c.names.find(param) else {
                continue;
            };
            c.strip.visit(&mut |l| {
                if l.param == *p {
                    f(l);
                }
            });
            c.source.reach(&p, f);
        }
        // Another curve may have to follow what is launched.
        self.told = None;
    }
    /// Move a setting or an amount of a modulator, or a strip without a curve.
    pub(super) fn tweak(&mut self, param: &Param, norm: f32) {
        if let Some(m) = &mut self.modulation {
            m.tweak(param, norm);
        }
        for c in self.inner() {
            let Some(p) = c.names.find(param) else {
                continue;
            };
            c.strip.visit(&mut |l| {
                if l.param == *p {
                    l.move_rest(norm);
                }
            });
            c.source.tweak(&p, norm);
        }
        let own = matches!(param, Param::Rig(_) | Param::Within { .. });
        if let Some(rig) = self.rig.as_mut().filter(|_| own) {
            rig.visit(&mut |l| {
                if l.param == *param {
                    l.move_rest(norm);
                }
            });
        }
    }
    /// Note that a block is finished, whether it was heard or not.
    pub(super) fn catch_up(&mut self, now: u64) {
        let now = now + self.ahead();
        self.deck.catch_up(now);
        for c in self.inner() {
            c.source.catch_up(now);
        }
        self.guests.iter_mut().for_each(|g| g.source.catch_up(now));
    }
    /// Devices that `new` does not have any more go in the next block, and where it
    /// waits otherwise for a key the sound ends softly. True if anything does.
    pub(super) fn part(&mut self, new: &mut Source) -> bool {
        let mut any = self.rack.part(&new.rack) | self.rack.finish_held(&new.rack);
        for c in self.inner() {
            if let Some(n) = new.inner().find(|n| n.id == c.id) {
                any |= c.source.part(&mut n.source);
            }
        }
        any
    }
    /// Go on from the source that a graph before this one had here.
    pub(super) fn adopt(&mut self, old: &mut Source) {
        self.adopt_at(old, None);
    }
    /// The same where the performance of the other one has ended, see
    /// `live::carry`: of its clips nothing goes on then.
    pub(super) fn adopt_at(&mut self, old: &mut Source, anew: Option<live::carry::Anew>) {
        let taps = self.external.iter_mut().chain(&mut self.outboard);
        taps.for_each(|tap| tap.adopted = true);
        if anew.is_none() {
            std::mem::swap(&mut self.deck, &mut old.deck);
            let (fresh, deck) = (&mut old.deck, &mut self.deck);
            deck.quantum = fresh.quantum;
            deck.give_back(fresh);
            let (slots, follow) = fresh.surrender();
            deck.play = fresh.play;
            let clips = (&mut old.clips, &self.clips[..]);
            deck.restretch(slots, follow, (&mut old.reel, &self.reel), clips);
        }
        if let (Some(new), Some(old)) = (&mut self.modulation, &mut old.modulation) {
            new.adopt(old);
            if let Some(anew) = anew {
                new.move_on(anew.was, anew.now);
            }
        }
        if self.mouth.is_some() && old.mouth.is_some() {
            std::mem::swap(&mut self.mouth, &mut old.mouth);
            self.mouth.iter_mut().for_each(|m| m.resume());
        }
        self.keep_hand(old, anew);
        // No jump follows, so nobody tells the devices what is held.
        let straight = self.next.is_some();
        if straight {
            self.rack.straight(&mut old.rack);
        }
        let whole = self.handed && self.rack.go_on(&mut old.rack);
        if !whole && !self.rack.take_over(&mut old.rack) {
            self.soft.begin(self.rack.delay() + BLOCK);
        }
        if straight {
            let notes = self.notes.as_ref();
            self.rack.recall(&old.rack, &mut |k| notes.into_iter().for_each(|n| n.each_down(k)));
        }
        // A rack that goes on still speaks to the old followers.
        for (id, ear) in self.modulation.iter().flat_map(|m| m.modules()) {
            self.rack.overhear(*id, ear);
        }
        // Curves go on from where they are, on the same parameters.
        self.synth.adopt(&mut old.synth);
        let mut lines = vec![];
        old.visit(&mut |l| lines.push(std::mem::replace(l, l.blank())));
        self.visit(&mut |l| automation::follow(l, &mut lines));
        if anew.is_none() {
            self.keep_guests(old);
        }
        if let (Some(new), Some(old)) = (&mut self.raw, &mut old.raw) {
            if new.wait.frames() == old.wait.frames() {
                std::mem::swap(&mut new.wait, &mut old.wait);
            }
        }
        if let (Some(new), Some(old)) = (&mut self.given_key, &mut old.given_key) {
            for (new, old) in new.iter_mut().zip(&mut old[..]) {
                if new.wait.frames() == old.wait.frames() {
                    std::mem::swap(&mut new.wait, &mut old.wait);
                }
            }
        }
        self.adopt_spouts(old);
        let inserts = self.inserts.iter_mut().zip(&mut old.inserts);
        inserts.for_each(|(new, old)| new.follow(old));
        let Some(rig) = &mut self.rig else { return };
        for (ear, wait) in &mut rig.keys {
            let mut before = old.rig.iter_mut().flat_map(|r| &mut r.keys);
            if let Some((_, o)) = before.find(|o| o.0 == *ear) {
                wait.adopt(o, 0);
            }
        }
        for c in &mut rig.cells {
            let mut before = old.rig.iter_mut().flat_map(|r| &mut r.cells);
            if let Some(o) = before.find(|o| o.id == c.id) {
                let mut lines = vec![];
                o.strip
                    .visit(&mut |l| lines.push(std::mem::replace(l, l.blank())));
                c.strip.visit(&mut |l| automation::follow(l, &mut lines));
                c.strip.gate = o.strip.gate;
                c.wait.adopt(&mut o.wait, 0);
                c.outs.adopt(&mut o.outs);
                c.source.adopt_at(&mut o.source, anew);
            } else if anew.is_none() {
                // It joins what the track is playing.
                c.source.join(&self.deck);
            }
        }
    }
    /// Play what a deck does from now on.
    fn join(&mut self, deck: &deck::Deck) {
        self.all(&mut |s| {
            let (slots, follow) = s.deck.surrender();
            s.deck = deck.beside();
            s.deck.install(slots, follow, None, None, false);
        });
    }
}

#[cfg(test)]
#[path = "rig/tests.rs"]
pub(crate) mod tests;
