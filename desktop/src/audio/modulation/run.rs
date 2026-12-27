// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators at work.
//!
//! A `Plan` has the modulators of one track or bus in an order that works
//! each out before it is needed. The `Engine` goes through it once for every
//! `TICK` frames of the performance and writes what comes out into a `Tide`.
//! Whoever reads a parameter finds the sum of its modulation there and adds
//! it to the knob or curve, so it acts in the same place and at the same rate
//! as automation. Between two ticks it moves in a straight line.
//!
//! Only its own track writes a tide, and what it needs of other tracks came
//! with the block before. Nothing here allocates or waits while it runs.
use super::{
    follow::{Ear, Listener},
    kernel::{Moment, State, Struck},
    voices::Seat,
    Home, Kind, Modulators, Part, AMOUNT,
};
use crate::{
    audio::{
        automation::{self, Line, Owner, Param, Visit, TICK},
        instruments::Lane,
        notes::Touch,
        sound::Spec,
        BLOCK,
    },
    session::{notefx::hash, Section, Session, RATE},
};
use std::sync::{
    atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed},
    Arc,
};

/// Ticks over which a setting that is moved by hand gets there.
const GLIDE: u32 = 30;
/// Most modulators whose outputs are shown.
pub const SHOWN: usize = super::MAX_MODULATORS;

// --------------------------------------------------------------------- plan

pub(super) struct Unit {
    pub id: u16,
    pub kind: Kind,
    /// Position in the project's list.
    pub place: usize,
    /// Sets its random numbers apart from others.
    pub seed: u32,
    /// Its settings among all of them.
    pub first: usize,
    pub count: usize,
    pub inputs: [Option<(u16, u8)>; 2],
    /// Every note has one of its own.
    pub noted: bool,
    /// Routes lead to its settings.
    pub moved: bool,
}
pub(super) struct Setting {
    pub spec: &'static Spec,
    pub wires: Vec<u16>,
}
pub(super) struct Wire {
    pub from: u16,
    pub output: u8,
    pub to: Param,
    /// What moves its amount.
    pub wires: Vec<u16>,
    pub noted: bool,
    route: u16,
}
#[derive(Clone, Copy)]
pub(super) enum Step {
    Unit(u16),
    Wire(u16),
}
/// A parameter of the engine and the routes that reach it.
pub(super) struct Target {
    pub param: Param,
    pub wires: Vec<u16>,
    /// Every voice works it out for itself.
    pub seat: Option<Seat>,
}
/// Modulators ready to be worked out, for a track and for each of its voices.
pub struct Plan {
    pub(super) units: Vec<Unit>,
    pub(super) settings: Vec<Setting>,
    pub(super) wires: Vec<Wire>,
    pub(super) order: Vec<Step>,
    pub(super) targets: Vec<Target>,
    /// What a voice works out for itself, and what it takes from its track.
    pub(super) noted: Vec<Step>,
    pub(super) outs: Vec<u16>,
    pub(super) gives: Vec<u16>,
    /// Settings and amounts of what it works out, by their places in `Cells`.
    pub(super) bases: Vec<usize>,
    /// Resting values of every setting and amount, 0 to 1.
    pub(super) rest: Vec<f32>,
}
impl Plan {
    /// None if nothing is switched on. `alone` has every setting of an
    /// instrument moved by its voices, for where nothing else reads them.
    pub(super) fn new(s: &Session, owner: Owner, all: &Modulators, alone: bool) -> Option<Self> {
        let lane = match owner.host() {
            Owner::Track(i) => Some(&s.tracks.get(i)?.lane),
            _ => None,
        };
        let stands = |home: Home| match (lane, owner.host()) {
            (Some(l), _) => super::stands(l, home),
            (None, Owner::Bus(id)) => match home {
                Home::Track => true,
                Home::Module(m) => {
                    let bus = s.routing.bus(id);
                    bus.is_some_and(|b| b.effects.index_of(m).is_some())
                }
                _ => false,
            },
            _ => false,
        };
        let voiced = lane.is_some_and(|l| {
            let hosted = l.plugin.as_ref().is_some_and(|p| p.instrument()) && !l.bypass;
            !hosted
        });
        let on = |i: usize| all.list[i].on && stands(all.list[i].home);
        let known = |to: &Param| {
            automation::info(s, owner, to).is_some() && super::refusal(s, owner, to).is_none()
        };
        let mut out = Self {
            units: vec![],
            settings: vec![],
            wires: vec![],
            order: vec![],
            targets: vec![],
            noted: vec![],
            outs: vec![],
            gives: vec![],
            bases: vec![],
            rest: vec![],
        };
        let mut place = vec![None; all.list.len()];
        let order = all.order()?;
        // Everything is numbered first, as settings are named by routes that
        // come before them.
        for part in &order {
            let Part::Unit(i) = *part else { continue };
            if !on(i) {
                continue;
            }
            let m = &all.list[i];
            place[i] = Some(out.units.len() as u16);
            let input = |x: Option<super::Input>| {
                let x = x?;
                Some((place[all.index(x.modulator)?]?, x.output))
            };
            let inputs = m.inputs.map(input);
            out.units.push(Unit {
                id: m.id,
                kind: m.kind,
                place: i,
                seed: hash(m.id as u64, 0x5EED) as u32,
                first: out.settings.len(),
                count: m.params.len(),
                inputs,
                noted: m.noted(),
                moved: false,
            });
            for (v, spec) in m.params.iter().zip(m.kind.specs()) {
                out.settings.push(Setting {
                    spec,
                    wires: vec![],
                });
                out.rest.push(spec.norm(*v));
            }
        }
        let mut wired: Vec<Vec<Option<u16>>> = vec![];
        for (i, m) in all.list.iter().enumerate() {
            let from = place[i];
            wired.push(
                m.routes
                    .iter()
                    .map(|r| {
                        let from = from.filter(|_| r.on && known(&r.to))?;
                        out.wires.push(Wire {
                            from,
                            output: r.output,
                            to: r.to.clone(),
                            wires: vec![],
                            noted: false,
                            route: r.id,
                        });
                        out.rest.push(AMOUNT.norm(r.amount));
                        Some(out.wires.len() as u16 - 1)
                    })
                    .collect(),
            );
        }
        for part in order {
            match part {
                Part::Unit(i) => {
                    let Some(u) = place[i] else { continue };
                    let unit = &out.units[u as usize];
                    // Whatever a note moves is that note's own as well.
                    let settings = &out.settings[unit.first..][..unit.count];
                    let mut moved = settings.iter().flat_map(|x| &x.wires);
                    let noted = moved.any(|w| out.wires[*w as usize].noted);
                    let input = unit.inputs.iter().flatten();
                    let fed = input.clone().any(|x| out.units[x.0 as usize].noted);
                    // A follower hears the whole device, whoever moves it.
                    let whole = unit.kind == Kind::Follower;
                    out.units[u as usize].noted |= !whole && (noted || fed);
                    out.order.push(Step::Unit(u));
                }
                Part::Wire(i, k) => {
                    let Some(w) = wired[i][k] else { continue };
                    let wire = &out.wires[w as usize];
                    let moved = wire.wires.iter().any(|x| out.wires[*x as usize].noted);
                    let noted = moved || out.units[wire.from as usize].noted;
                    out.wires[w as usize].noted = noted;
                    out.order.push(Step::Wire(w));
                    match out.wires[w as usize].to.clone() {
                        Param::Modulator {
                            modulator, param, ..
                        } => {
                            let to = all.index(modulator).and_then(|j| place[j]);
                            if let Some(j) = to {
                                let unit = &mut out.units[j as usize];
                                unit.moved = true;
                                let at = unit.first + param as usize;
                                out.settings[at].wires.push(w);
                            }
                        }
                        Param::Route { modulator, route } => {
                            let to = all.index(modulator).and_then(|j| {
                                let all = &all.list[j].routes;
                                wired[j][all.iter().position(|r| r.id == route)?]
                            });
                            if let Some(j) = to {
                                out.wires[j as usize].wires.push(w);
                            }
                        }
                        param => match out.targets.iter_mut().find(|t| t.param == param) {
                            Some(t) => t.wires.push(w),
                            None => out.targets.push(Target {
                                param,
                                wires: vec![w],
                                seat: None,
                            }),
                        },
                    }
                }
            }
        }
        // Without targets nothing is heard, but the outputs can be watched.
        if out.units.is_empty() {
            return None;
        }
        if let Some(l) = lane.filter(|_| voiced) {
            out.share(l, alone);
        }
        Some(out)
    }
    /// Work out what each voice has to do for itself.
    fn share(&mut self, l: &crate::session::Lane, alone: bool) {
        let mut needed = vec![false; self.wires.len()];
        for t in &mut self.targets {
            let noted = t.wires.iter().any(|w| self.wires[*w as usize].noted);
            let always = alone || matches!(t.param, Param::Voice(_));
            t.seat = Seat::of(&t.param)
                .filter(|_| noted || always)
                .and_then(|seat| seat.within(l, &t.param));
            if t.seat.is_some() {
                t.wires.iter().for_each(|w| needed[*w as usize] = true);
            }
        }
        // Back from there, to everything of a note that leads to it.
        let mut units = vec![false; self.units.len()];
        let mut outs = vec![false; self.units.len()];
        let mut gives = vec![false; self.wires.len()];
        for step in self.order.iter().rev() {
            match *step {
                Step::Wire(w) => {
                    let wire = &self.wires[w as usize];
                    if !needed[w as usize] {
                        continue;
                    }
                    if !wire.noted {
                        gives[w as usize] = true;
                        continue;
                    }
                    let from = wire.from as usize;
                    if self.units[from].noted {
                        units[from] = true;
                    } else {
                        outs[from] = true;
                    }
                    for w in &wire.wires {
                        needed[*w as usize] = true;
                    }
                    self.bases.push(self.settings.len() + w as usize);
                }
                Step::Unit(u) => {
                    let unit = &self.units[u as usize];
                    if !units[u as usize] {
                        continue;
                    }
                    for x in unit.inputs.iter().flatten() {
                        if self.units[x.0 as usize].noted {
                            units[x.0 as usize] = true;
                        } else {
                            outs[x.0 as usize] = true;
                        }
                    }
                    for i in unit.first..unit.first + unit.count {
                        for w in &self.settings[i].wires {
                            needed[*w as usize] = true;
                        }
                        self.bases.push(i);
                    }
                }
            }
        }
        let list = |all: Vec<bool>| (0..all.len() as u16).filter(move |&i| all[i as usize]);
        self.outs = list(outs).collect();
        self.gives = list(gives).collect();
        self.noted = self
            .order
            .iter()
            .copied()
            .filter(|s| match *s {
                Step::Unit(u) => units[u as usize],
                Step::Wire(w) => needed[w as usize] && self.wires[w as usize].noted,
            })
            .collect();
    }
    /// Whether voices have anything to work out.
    pub(super) fn voiced(&self) -> bool {
        self.targets.iter().any(|t| t.seat.is_some())
    }
    /// Values in one tick of a tide: every target, and what voices take from
    /// their track.
    fn width(&self) -> usize {
        self.targets.len() + self.outs.len() * 2 + self.gives.len() + self.bases.len()
    }
    /// The place of a parameter in a tide.
    pub fn slot(&self, param: &Param) -> Option<usize> {
        let free = |t: &Target| t.param == *param && t.seat.is_none();
        self.targets.iter().position(free)
    }
    fn base(&self, param: &Param) -> Option<usize> {
        match param {
            Param::Modulator {
                modulator,
                kind,
                param,
            } => {
                let mut units = self.units.iter();
                let u = units.find(|u| (u.id, u.kind) == (*modulator, *kind))?;
                ((*param as usize) < u.count).then_some(u.first + *param as usize)
            }
            Param::Route { modulator, route } => {
                let mine =
                    |w: &Wire| (self.units[w.from as usize].id, w.route) == (*modulator, *route);
                let at = self.wires.iter().position(mine)?;
                Some(self.settings.len() + at)
            }
            _ => None,
        }
    }
    /// How far one unit can go beyond a full swing.
    pub(super) fn most(&self, w: u16) -> f32 {
        let wire = &self.wires[w as usize];
        let unit = &self.units[wire.from as usize];
        let swing = if unit.kind == Kind::Maths { 2. } else { 1. };
        let rest = self.rest[self.settings.len() + w as usize] * 2. - 1.;
        if wire.wires.is_empty() {
            rest.abs() * swing
        } else {
            swing
        }
    }
}

// -------------------------------------------------------------------- cells

/// Everything that changes while a plan is worked out.
#[derive(Clone)]
pub(super) struct Cells {
    pub states: Vec<State>,
    pub outs: Vec<[f32; 2]>,
    pub gives: Vec<f32>,
    /// Settings and amounts as the knob or curve has them, 0 to 1.
    pub bases: Vec<f32>,
    /// Settings in their own unit, and what they were worked out from.
    norms: Vec<f32>,
    plain: Vec<f32>,
    /// Units whose settings stay where they were worked out last.
    still: Vec<bool>,
}
impl Cells {
    pub fn new(plan: &Plan) -> Self {
        Self {
            states: vec![State::default(); plan.units.len()],
            outs: vec![[0.; 2]; plan.units.len()],
            gives: vec![0.; plan.wires.len()],
            bases: plan.rest.clone(),
            norms: vec![f32::NAN; plan.settings.len()],
            plain: vec![0.; plan.settings.len()],
            still: vec![false; plan.units.len()],
        }
    }
    /// Some knob or curve has moved.
    pub fn stir(&mut self) {
        self.still.fill(false);
    }
    pub fn settings(&self, u: &Unit) -> &[f32] {
        &self.plain[u.first..u.first + u.count]
    }
    /// Put the settings of a unit where their knobs and routes have them.
    #[inline]
    fn settle(&mut self, plan: &Plan, n: usize) {
        let u = &plan.units[n];
        if self.still[n] {
            return;
        }
        self.still[n] = !u.moved;
        for i in u.first..u.first + u.count {
            let setting = &plan.settings[i];
            let mut v = self.bases[i];
            for w in &setting.wires {
                v += self.gives[*w as usize];
            }
            if self.norms[i] != v {
                self.norms[i] = v;
                self.plain[i] = setting.spec.land(v);
            }
        }
    }
    /// Work everything in `steps` out for one moment, `dt` frames after the
    /// states were moved last. Maths are only ever looked at here, `since`
    /// frames after the last time.
    pub fn work(&mut self, plan: &Plan, steps: &[Step], now: &Moment, dt: f32, since: f32) {
        for step in steps {
            match *step {
                Step::Unit(n) => {
                    let u = &plan.units[n as usize];
                    self.settle(plan, n as usize);
                    let p = &self.plain[u.first..u.first + u.count];
                    let state = &mut self.states[n as usize];
                    if u.kind == Kind::Maths {
                        let input = |x: Option<(u16, u8)>| {
                            x.map_or(0., |(i, o)| self.outs[i as usize][o as usize & 1])
                        };
                        let x = state.combine(p, u.inputs.map(input), since);
                        self.outs[n as usize] = [x.clamp(-16., 16.), 0.];
                        continue;
                    }
                    state.advance(u.kind, p, now, dt, &[]);
                    self.outs[n as usize] = state.read(u.kind, p, now, u.seed);
                }
                Step::Wire(n) => {
                    let w = &plan.wires[n as usize];
                    let mut a = self.bases[plan.settings.len() + n as usize];
                    for x in &w.wires {
                        a += self.gives[*x as usize];
                    }
                    let amount = a.clamp(0., 1.) * 2. - 1.;
                    self.gives[n as usize] =
                        self.outs[w.from as usize][w.output as usize & 1] * amount;
                }
            }
        }
    }
    /// Move states on without looking at them.
    pub fn pass(&mut self, plan: &Plan, steps: &[Step], now: &Moment, dt: f32) {
        if dt <= 0. {
            return;
        }
        for step in steps {
            if let Step::Unit(n) = *step {
                let u = &plan.units[n as usize];
                let p = &self.plain[u.first..u.first + u.count];
                self.states[n as usize].advance(u.kind, p, now, dt, &[]);
            }
        }
    }
    /// A key goes down, or the last one comes up.
    pub fn strike(&mut self, plan: &Plan, steps: &[Step], note: &Struck) {
        self.each(plan, steps, |s, u, p| s.strike(u.kind, p, note, u.seed));
    }
    pub fn lift(&mut self, plan: &Plan, steps: &[Step], speed: Option<f32>) {
        self.each(plan, steps, |s, u, p| s.lift(u.kind, p, speed));
    }
    fn each(&mut self, plan: &Plan, steps: &[Step], f: impl Fn(&mut State, &Unit, &[f32])) {
        for step in steps {
            if let Step::Unit(n) = *step {
                let u = &plan.units[n as usize];
                // A note may come before anything was looked at.
                self.settle(plan, n as usize);
                let p = &self.plain[u.first..u.first + u.count];
                f(&mut self.states[n as usize], u, p);
            }
        }
    }
}

// --------------------------------------------------------------------- tide

/// What modulation came to at the last ticks of the performance.
pub struct Tide {
    data: Box<[AtomicU32]>,
    /// Timeline frame, beat and beats per frame of each tick.
    moments: Box<[[AtomicU64; 3]]>,
    width: usize,
    first: AtomicI64,
    last: AtomicI64,
}
impl Tide {
    fn new(width: usize, frames: usize) -> Self {
        let ticks =
            (frames.div_ceil(TICK as usize) + 4 * BLOCK / TICK as usize).next_power_of_two();
        Self {
            data: (0..width * ticks).map(|_| AtomicU32::new(0)).collect(),
            moments: (0..ticks).map(|_| Default::default()).collect(),
            width,
            first: AtomicI64::new(0),
            last: AtomicI64::new(0),
        }
    }
    fn place(&self, tick: i64) -> usize {
        tick as usize & (self.moments.len() - 1)
    }
    fn put(&self, tick: i64, i: usize, v: f32) {
        self.data[self.place(tick) * self.width + i].store(v.to_bits(), Relaxed);
    }
    /// The nearest tick that is still known.
    pub(super) fn near(&self, tick: i64) -> i64 {
        let last = self.last.load(Relaxed);
        let kept = last - self.moments.len() as i64 + 1;
        tick.min(last).max(kept.max(self.first.load(Relaxed)))
    }
    /// A value of a tick given by `near`.
    pub(super) fn get(&self, tick: i64, i: usize) -> f32 {
        f32::from_bits(self.data[self.place(tick) * self.width + i].load(Relaxed))
    }
    pub(super) fn moment(&self, tick: i64) -> Moment {
        let [frame, beat, tempo] = &self.moments[self.place(tick)];
        let get = |x: &AtomicU64| f64::from_bits(x.load(Relaxed));
        Moment {
            frame: get(frame),
            beat: get(beat),
            tempo: get(tempo),
        }
    }
    /// The sum of modulation in a slot at a performance frame.
    pub fn at(&self, slot: usize, frame: i64) -> f32 {
        let tick = frame.div_euclid(TICK as i64);
        let b = self.get(self.near(tick), slot);
        let a = self.get(self.near(tick - 1), slot);
        if a == b {
            return b;
        }
        a + (b - a) * (frame.rem_euclid(TICK as i64) + 1) as f32 / TICK as f32
    }
}
/// What a line adds to its knob or curve.
#[derive(Clone)]
pub struct Sway {
    tide: Arc<Tide>,
    slot: usize,
    /// The tick that was read last, with the values around it.
    near: (i64, f32, f32),
}
impl Sway {
    pub fn at(&self, frame: i64) -> f32 {
        self.tide.at(self.slot, frame)
    }
    /// The same for frames that are read one after another.
    #[inline]
    pub fn next(&mut self, frame: i64) -> f32 {
        let tick = frame.div_euclid(TICK as i64);
        if self.near.0 != tick {
            let get = |t: i64| self.tide.get(self.tide.near(t), self.slot);
            self.near = (tick, get(tick - 1), get(tick));
        }
        let (_, a, b) = self.near;
        a + (b - a) * (frame.rem_euclid(TICK as i64) + 1) as f32 / TICK as f32
    }
}

/// The latest outputs of the modulators that are on show.
pub struct Scope {
    /// See `mark`.
    watched: AtomicI64,
    values: Box<[[AtomicU32; 2]]>,
}
impl Default for Scope {
    fn default() -> Self {
        Self {
            watched: AtomicI64::new(i64::MIN),
            values: (0..SHOWN).map(|_| Default::default()).collect(),
        }
    }
}
impl Scope {
    /// Show the modulators of this track or bus from now on.
    pub fn watch(&self, owner: Owner) {
        if self.watched.swap(mark(owner), Relaxed) != mark(owner) {
            self.values
                .iter()
                .flatten()
                .for_each(|v| v.store(0, Relaxed));
        }
    }
    /// Outputs of a modulator by its place in the project's list.
    pub fn read(&self, place: usize) -> [f32; 2] {
        self.values.get(place).map_or([0.; 2], |v| {
            [0, 1].map(|i| f32::from_bits(v[i].load(Relaxed)))
        })
    }
}
/// A number for each track and bus.
fn mark(owner: Owner) -> i64 {
    match owner.host() {
        Owner::Track(i) | Owner::Clip(i, _) => i as i64,
        Owner::Bus(id) => -1 - id as i64,
    }
}

// ------------------------------------------------------------------- engine

/// What voices need to work out their own part.
pub type Voiced = (Arc<Plan>, Arc<Tide>);

/// Where a device's own sound is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// What the instrument plays, whoever plays it.
    Played,
    /// What comes out of the patch.
    Patched,
    /// What goes into a hosted effect.
    Hosted,
    /// The track or bus, ahead of its fader.
    Whole,
}
const TAPS: usize = 4;

/// The modulators of one track or bus while it plays.
pub struct Engine {
    mark: i64,
    plan: Arc<Plan>,
    tide: Arc<Tide>,
    cells: Cells,
    /// Curves of settings and amounts, by their places in `Cells`.
    lines: Vec<(usize, Line)>,
    /// Settings on their way to where a hand has put them: place, goal and
    /// ticks left.
    glides: Vec<(usize, f32, u32)>,
    ears: Vec<(u16, Listener)>,
    taps: [Option<Arc<Ear>>; TAPS],
    modules: Vec<(u16, Arc<Ear>)>,
    /// Performance frame the states have come to, and the next one expected.
    at: u64,
    next: Option<u64>,
    /// Frames since maths were last looked at.
    since: f32,
    /// Goes on from an engine that was replaced.
    resumed: bool,
    held: u128,
    /// The key that was struck last, with its pressure and timbre, and whether
    /// anything asks for those.
    key: u8,
    touch: [f32; 2],
    feels: bool,
    /// How fast each key comes up, where a note or a keyboard has said so.
    lifts: [u8; 128],
    /// The same for notes that are about to be struck.
    coming: [u8; 128],
    scope: Option<Arc<Scope>>,
}
impl Engine {
    /// None if there is nothing to do. Takes the curves of modulators.
    pub(in crate::audio) fn new(
        s: &Session,
        owner: Owner,
        lines: &mut Vec<Line>,
    ) -> Option<Box<Self>> {
        Self::made(s, owner, lines, false)
    }
    /// For an instrument that is played by hand, apart from the mix.
    pub(in crate::audio) fn alone(s: &Session) -> Option<Box<Self>> {
        Self::made(s, Owner::Track(0), &mut vec![], true)
    }
    fn made(s: &Session, owner: Owner, lines: &mut Vec<Line>, alone: bool) -> Option<Box<Self>> {
        let all = super::all(s, owner)?;
        if all.list.is_empty() {
            return None;
        }
        let plan = Plan::new(s, owner, all, alone)?;
        let own = |p: &Param| matches!(p, Param::Modulator { .. } | Param::Route { .. });
        let lines = automation::take(lines, own);
        let lines = lines
            .into_iter()
            .filter_map(|l| Some((plan.base(&l.param)?, l)));
        let lines: Vec<_> = lines.collect();
        let mut taps: [Option<Arc<Ear>>; TAPS] = Default::default();
        let mut modules: Vec<(u16, Arc<Ear>)> = vec![];
        let mut ears = vec![];
        for (n, u) in plan.units.iter().enumerate() {
            if u.kind != Kind::Follower {
                continue;
            }
            let m = &all.list[u.place];
            if m.param(0) >= 0.5 {
                let track = |t: &crate::session::Track| m.key != 0 && t.lane.routing.id == m.key;
                let key = s.tracks.iter().position(track);
                ears.push((n as u16, Listener::new(Arc::new(Ear::new()), key)));
                continue;
            }
            let tap = match m.home {
                Home::Instrument | Home::Notes(_) | Home::Player(_) => Tap::Played,
                Home::Patch => Tap::Patched,
                Home::Plugin => Tap::Hosted,
                Home::Track | Home::Insert(_) => Tap::Whole,
                Home::Module(id) => {
                    let known = modules.iter().find(|x| x.0 == id).map(|x| x.1.clone());
                    let ear = known.unwrap_or_else(|| {
                        modules.push((id, Arc::new(Ear::new())));
                        modules[modules.len() - 1].1.clone()
                    });
                    ears.push((n as u16, Listener::new(ear, None)));
                    continue;
                }
            };
            let ear = taps[tap as usize].get_or_insert_with(|| Arc::new(Ear::new()));
            ears.push((n as u16, Listener::new(ear.clone(), None)));
        }
        let feels = |u: &Unit| matches!(u.kind, Kind::Pressure | Kind::Timbre);
        Some(Box::new(Self {
            key: 0,
            lifts: [0; 128],
            coming: [0; 128],
            touch: [0.; 2],
            feels: plan.units.iter().any(feels),
            mark: mark(owner),
            tide: Arc::new(Tide::new(plan.width(), 0)),
            cells: Cells::new(&plan),
            glides: Vec::with_capacity(plan.rest.len()),
            plan: Arc::new(plan),
            lines,
            ears,
            taps,
            modules,
            at: 0,
            next: None,
            since: 0.,
            resumed: false,
            held: 0,
            scope: None,
        }))
    }
    /// Whether another track is listened to.
    pub fn tied(&self) -> bool {
        self.ears.iter().any(|e| e.1.key.is_some())
    }
    pub(in crate::audio) fn visit(&mut self, f: Visit) {
        self.lines.iter_mut().for_each(|(_, l)| f(l));
    }
    /// Keep as much of the past as someone reads who hears it `frames` late.
    /// Call it before anything is tied to the tide.
    pub fn reach(&mut self, frames: usize) {
        self.tide = Arc::new(Tide::new(self.plan.width(), frames));
    }
    /// Let a line follow this.
    pub(in crate::audio) fn tie(&self, line: &mut Line) {
        let slot = self.plan.slot(&line.param);
        line.sway = slot.map(|slot| Sway {
            tide: self.tide.clone(),
            slot,
            near: (i64::MIN, 0., 0.),
        });
    }
    /// What voices need to work out their own part.
    pub fn voices(&self) -> Option<Voiced> {
        let some = self.plan.voiced();
        some.then(|| (self.plan.clone(), self.tide.clone()))
    }
    /// Sound devices somebody listens to.
    pub fn modules(&self) -> &[(u16, Arc<Ear>)] {
        &self.modules
    }
    /// Take in what was played at one of the taps.
    pub fn hear(&self, tap: Tap, pcm: &[f32]) {
        if let Some(ear) = &self.taps[tap as usize] {
            ear.write(pcm);
        }
    }
    /// What the track of a listener played in the last block.
    pub fn feed<'a>(&mut self, stem: impl Fn(usize) -> &'a [f32]) {
        for (_, l) in &mut self.ears {
            if let Some(k) = l.key {
                l.hear(stem(k));
            }
        }
    }
    /// What a unit gave last.
    #[cfg(test)]
    pub fn heard(&self, unit: usize) -> f32 {
        self.cells.outs[unit][0]
    }
    pub fn show(&mut self, scope: Arc<Scope>) {
        self.scope = Some(scope);
    }
    /// Move a setting or an amount without preparing anything.
    pub(in crate::audio) fn tweak(&mut self, param: &Param, norm: f32) {
        let Some(at) = self.plan.base(param) else {
            return;
        };
        if let Some((_, l)) = self.lines.iter_mut().find(|l| l.0 == at) {
            // Its curve comes first, if it has any points.
            return l.move_rest(norm);
        }
        let steps = match self.plan.settings.get(at) {
            Some(s) => s.spec.steps() > 0,
            None => false,
        };
        self.glides.retain(|g| g.0 != at);
        if steps {
            self.cells.bases[at] = norm;
            self.cells.stir();
        } else {
            self.glides.push((at, norm, GLIDE));
        }
    }
    /// Go on from the state of an earlier engine for the same track or bus.
    pub fn adopt(&mut self, old: &mut Self) {
        let (plan, was) = (self.plan.clone(), old.plan.clone());
        for (n, u) in plan.units.iter().enumerate() {
            let same = |o: &Unit| (o.id, o.kind) == (u.id, u.kind);
            let Some(m) = was.units.iter().position(same) else {
                continue;
            };
            self.cells.states[n] = old.cells.states[m];
            self.cells.outs[n] = old.cells.outs[m];
            for i in 0..u.count {
                let (new, old) = (u.first + i, old.cells.bases[was.units[m].first + i]);
                self.glide(new, old);
            }
        }
        for (n, w) in plan.wires.iter().enumerate() {
            let id = plan.units[w.from as usize].id;
            let same = |o: &Wire| (was.units[o.from as usize].id, o.route) == (id, w.route);
            let before = was.wires.iter().position(same);
            // A new route grows from nothing.
            let before = before.map_or(0.5, |m| old.cells.bases[was.settings.len() + m]);
            self.glide(plan.settings.len() + n, before);
        }
        for (n, l) in &mut self.ears {
            let id = plan.units[*n as usize].id;
            let mut ears = old.ears.iter();
            if let Some((_, o)) = ears.find(|(m, _)| was.units[*m as usize].id == id) {
                l.follow(o);
            }
        }
        // What was heard a moment ago stays as it was.
        let (tide, past) = (&self.tide, &old.tide);
        let last = past.last.load(Relaxed);
        let room = tide.moments.len().min(past.moments.len()) as i64;
        let first = past.near(last - room + 1);
        for tick in first..=last {
            for (new, old) in tide.moments[tide.place(tick)]
                .iter()
                .zip(&past.moments[past.place(tick)])
            {
                new.store(old.load(Relaxed), Relaxed);
            }
            for i in 0..tide.width {
                tide.put(tick, i, 0.);
            }
            for (i, t) in plan.targets.iter().enumerate() {
                let old = was.targets.iter().position(|o| o.param == t.param);
                if let Some(j) = old {
                    tide.put(tick, i, past.get(tick, j));
                }
            }
        }
        tide.first.store(first, Relaxed);
        tide.last.store(last, Relaxed);
        (self.at, self.next, self.held) = (old.at, old.next, old.held);
        (self.key, self.touch, self.lifts) = (old.key, old.touch, old.lifts);
        self.since = old.since;
        self.resumed = old.next.is_some();
        self.scope = self.scope.take().or(old.scope.take());
    }
    fn glide(&mut self, at: usize, from: f32) {
        let to = self.cells.bases[at];
        let steps = self
            .plan
            .settings
            .get(at)
            .is_some_and(|s| s.spec.steps() > 0);
        if from != to && !steps {
            self.cells.bases[at] = from;
            self.glides.push((at, to, GLIDE));
        }
    }
    fn reset(&mut self) {
        self.cells.states.fill(State::default());
        self.held = 0;
        self.since = 0.;
    }
    fn note(&mut self, (_, key, velocity): (u16, u8, u8), frame: u64) {
        let bit = 1u128 << (key & 127);
        let plan = self.plan.clone();
        if velocity > 0 {
            self.held |= bit;
            (self.key, self.touch) = (key, [0.; 2]);
            let k = key as usize & 127;
            self.lifts[k] = std::mem::take(&mut self.coming[k]);
            let struck = Struck {
                touch: self.touch,
                lift: None,
                key: key as f32,
                velocity: velocity.min(127) as f32 / 127.,
                seed: hash(frame, key as u64) as u32,
            };
            self.cells.strike(&plan, &plan.order, &struck);
        } else if self.held & bit != 0 {
            self.held &= !bit;
            // Whoever comes last ends it for the track.
            let speed = std::mem::take(&mut self.lifts[key as usize & 127]);
            if self.held == 0 {
                let speed = (speed > 0).then_some(speed as f32 / 127.);
                self.cells.lift(&plan, &plan.order, speed);
            }
        }
    }
    /// Notes of the next span whose keys will come up at a known speed, by
    /// place, key and speed.
    pub(in crate::audio) fn expect(&mut self, lifts: &[(u16, u8, u8)]) {
        for &(_, key, speed) in lifts {
            self.coming[key as usize & 127] = speed;
        }
    }
    /// A key that is down is about to come up this fast.
    pub(in crate::audio) fn lifting(&mut self, key: u8, speed: u8) {
        self.lifts[key as usize & 127] = speed;
    }
    /// A held note is pressed harder, or a finger slides along its key.
    fn touched(&mut self, t: &Touch) {
        let i = match t.lane {
            Lane::Pressure => 0,
            Lane::Timbre => 1,
            _ => return,
        };
        if t.key == self.key {
            self.touch[i] = t.value;
            let states = &mut self.cells.states;
            states.iter_mut().for_each(|s| s.feel(self.touch));
        }
    }
    /// Followers hear every frame, whenever they are looked at.
    fn listen(&mut self, from: usize, to: usize) {
        for (n, l) in &mut self.ears {
            let u = &self.plan.units[*n as usize];
            self.cells.settle(&self.plan, *n as usize);
            let p = &self.cells.plain[u.first..u.first + u.count];
            let heard = &l.now[from..to];
            self.cells.states[*n as usize].advance(u.kind, p, &Moment::default(), 0., heard);
        }
    }
    /// Work out the performance frames of a span inside one tempo section.
    /// `shift` is how far they are ahead of the timeline, and `events` are the
    /// track's notes by their place in the span, with how they are touched.
    pub(in crate::audio) fn run(
        &mut self,
        (begin, end): (u64, u64),
        shift: u64,
        section: &Section,
        (events, touches): (&[(u16, u8, u8)], &[Touch]),
        jump: bool,
    ) {
        let frames = (end - begin) as usize;
        self.ears.iter_mut().for_each(|e| e.1.listen(frames));
        let mut start = begin;
        if let Some(next) = self.next.filter(|n| self.resumed && *n > begin) {
            // Devices with a latency are run up again after an edit. That much
            // has been worked out before, and is still known.
            if next >= end {
                self.resumed = next > end;
                return;
            }
            start = next;
        }
        let on = self.next == Some(start);
        let resumed = std::mem::take(&mut self.resumed) && on;
        let fresh = !on;
        if fresh {
            self.reset();
            self.at = start;
        } else if jump && !resumed && self.held != 0 {
            // The song goes on elsewhere, and its notes are struck again.
            self.held = 0;
            let plan = self.plan.clone();
            self.cells.lift(&plan, &plan.order, None);
        }
        self.next = Some(end);
        let moment = |at: u64| {
            let frame = at.wrapping_sub(shift) as i64;
            let section = section.here(frame.max(0) as u64);
            let tempo = section.bpm.f64() / (60. * RATE as f64);
            let frame = frame as f64;
            Moment {
                frame,
                beat: section.beats + (frame - section.frame as f64) * tempo,
                tempo,
            }
        };
        let plan = self.plan.clone();
        let mut heard = (start - begin) as usize;
        let skipped = heard;
        let past = |e: &&(u16, u8, u8)| (e.0 as usize) < skipped;
        let mut events = events.iter().skip_while(past).peekable();
        let touches = if self.feels { touches } else { &[] };
        let past = |t: &&Touch| (t.at as usize) < skipped;
        let mut touches = touches.iter().skip_while(past).peekable();
        let mut tick = if fresh {
            start
        } else {
            start.next_multiple_of(TICK)
        };
        loop {
            let until = tick.min(end);
            loop {
                // Attacks come ahead of how they are touched.
                let next = events.peek().map(|e| e.0);
                let due =
                    |t: &&Touch| begin + t.at as u64 <= until && next.is_none_or(|at| t.at < at);
                if let Some(t) = touches.next_if(due) {
                    let at = begin + t.at as u64;
                    let dt = (at - self.at.min(at)) as f32;
                    self.cells.pass(&plan, &plan.order, &moment(at), dt);
                    (self.at, self.since) = (at, self.since + dt);
                    self.touched(t);
                    continue;
                }
                let Some(e) = events.next_if(|e| begin + e.0 as u64 <= until) else {
                    break;
                };
                let at = begin + e.0 as u64;
                let again = resumed && at == start && e.2 > 0;
                if again && self.held & 1 << (e.1 & 127) != 0 {
                    // It sounded in the engine before this one already.
                    continue;
                }
                let dt = (at - self.at.min(at)) as f32;
                self.cells.pass(&plan, &plan.order, &moment(at), dt);
                (self.at, self.since) = (at, self.since + dt);
                self.note(*e, at.wrapping_sub(shift));
            }
            if tick >= end {
                break;
            }
            let to = (tick - begin) as usize;
            self.listen(heard, to);
            heard = to;
            self.look(tick, shift, &moment(tick), fresh && tick == start);
            tick = (tick / TICK + 1) * TICK;
        }
        self.listen(heard, frames);
        if let Some(scope) = &self.scope {
            if scope.watched.load(Relaxed) == self.mark {
                for (u, out) in plan.units.iter().zip(&self.cells.outs) {
                    for (cell, v) in scope.values[u.place].iter().zip(out) {
                        cell.store(v.to_bits(), Relaxed);
                    }
                }
            }
        }
    }
    /// Work everything out for one tick and write it down.
    fn look(&mut self, frame: u64, shift: u64, now: &Moment, first: bool) {
        let plan = self.plan.clone();
        if !self.lines.is_empty() || !self.glides.is_empty() {
            self.cells.stir();
        }
        for (at, line) in &mut self.lines {
            self.cells.bases[*at] = line.at(frame.wrapping_sub(shift));
        }
        let bases = &mut self.cells.bases;
        self.glides.retain_mut(|(at, to, left)| {
            bases[*at] += (*to - bases[*at]) / *left as f32;
            *left -= 1;
            if *left == 0 {
                bases[*at] = *to;
            }
            *left > 0
        });
        let dt = (frame - self.at.min(frame)) as f32;
        self.cells
            .work(&plan, &plan.order, now, dt, self.since + dt);
        (self.at, self.since) = (frame, 0.);
        let tick = (frame / TICK) as i64;
        self.write(tick, now);
        if first {
            self.write(tick - 1, now);
            self.tide.first.store(tick - 1, Relaxed);
        }
        self.tide.last.store(tick, Relaxed);
    }
    fn write(&self, tick: i64, now: &Moment) {
        let (plan, tide, cells) = (&*self.plan, &*self.tide, &self.cells);
        let place = &tide.moments[tide.place(tick)];
        for (x, v) in place.iter().zip([now.frame, now.beat, now.tempo]) {
            x.store(v.to_bits(), Relaxed);
        }
        let targets = plan.targets.iter().map(|t| {
            let all = t.wires.iter().map(|w| cells.gives[*w as usize]);
            all.sum::<f32>()
        });
        let outs = plan.outs.iter().flat_map(|n| cells.outs[*n as usize]);
        let gives = plan.gives.iter().map(|n| cells.gives[*n as usize]);
        let bases = plan.bases.iter().map(|n| cells.bases[*n]);
        for (i, v) in targets.chain(outs).chain(gives).chain(bases).enumerate() {
            tide.put(tick, i, v);
        }
    }
}
