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
    carried::{self, Choir, Coming, Sounding},
    cues::{Log, Mouth, Roll},
    follow::{Ear, Listener},
    kernel::{Moment, State, Struck, Tag},
    kinds::{FEEDS, OUTS},
    round,
    eased, fine,
    rush::{self, Reach, Waves},
    voices::Seat,
    Home, Kind, Modulator, Modulators, Part, AMOUNT,
};
use crate::{
    audio::{
        automation::{self, Line, Owner, Param, Visit, TICK},
        even,
        instruments::Lane,
        modular::dsp::Table,
        notes::Touch,
        plugins::Opened,
        sound::Spec,
        before::{Heard, Inlet},
        routing::Key,
        BLOCK,
    },
    session::{self, notefx::hash, rate::Rate, rig::Way, Section, Session},
};
use std::sync::{
    atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed},
    Arc,
};

/// The way of a line, as a setting that nobody sees.
static WAY: Spec = super::pick("Way", &["Own", "Hold", "Smooth", "Other"], 0);
/// Ticks over which a setting that is moved by hand gets there, at the rate of
/// files.
const GLIDE: u32 = 30;
/// Most modulators whose outputs are shown.
pub const SHOWN: usize = super::MAX_MODULATORS + crate::session::carried::MAX_SETTINGS;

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
    /// The first of its values among all of them.
    pub out: usize,
    pub outs: usize,
    /// It takes others in, so it is worked out where all are looked at.
    pub fed: bool,
    /// Where its sound is kept frame by frame.
    pub lane: Option<u16>,
    pub inputs: [Option<(u16, u8)>; FEEDS],
    /// Every note has one of its own.
    pub noted: bool,
    /// Routes lead to its settings.
    pub moved: bool,
    /// The wavetable it reads, if it has one of its own.
    pub waves: Option<Arc<Table>>,
}
pub(super) struct Setting {
    pub spec: &'static Spec,
    /// Where it was put, of one that has to be there to the last bit.
    pub set: Option<f32>,
    /// Its curve is read where the tick ends.
    pub ahead: bool,
    pub wires: Vec<u16>,
    /// Those that go on around its ends.
    pub around: Vec<u16>,
}
pub(super) struct Wire {
    pub from: u16,
    pub output: u8,
    pub to: Param,
    /// What moves its amount.
    pub wires: Vec<u16>,
    pub noted: bool,
    /// It moves its target on every frame. Then only its amount is worked out
    /// on ticks.
    pub quick: Option<Reach>,
    /// The same for a wave that is worked out for every frame.
    pub fine: bool,
    /// The setting glides to it, and its amount was put here.
    pub eased: Option<f32>,
    /// What it moves reads the follower where the sound comes in, see `eased`.
    pub near: Option<u16>,
    /// It goes on around the ends of what it moves, which are so far apart.
    pub around: Option<f32>,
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
    /// The same for those that move it on every frame.
    pub quick: Vec<u16>,
    /// Those of `Plan::fine` that lead here.
    pub fine: Vec<u16>,
    /// Those that it glides to.
    pub eased: Vec<u16>,
    /// Those that go on around its ends, and how far apart these are.
    pub around: Vec<u16>,
    pub turn: f32,
    /// Every voice works it out for itself.
    pub seat: Option<Seat>,
}
/// Modulators ready to be worked out, for a track and for each of its voices.
pub struct Plan {
    pub(super) rate: Rate,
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
    /// Values that all units give together.
    values: usize,
    /// Routes that move the lines of a track on every frame.
    quick: Vec<u16>,
    /// Waves that are worked out for every frame.
    fine: Vec<fine::Fine>,
    /// Routes whose settings glide, and followers that are read where the sound
    /// comes in.
    eased: Vec<u16>,
    near: Vec<u16>,
    lanes: usize,
    /// Somebody asks which note of a track one is.
    tagged: bool,
}
/// The settings of a modulator as they are used. One that swings along with its
/// track or the song has its swing from there.
fn settled(s: &Session, lane: Option<&crate::session::Lane>, m: &Modulator) -> Vec<f32> {
    let mut p = m.params.clone();
    if m.kind == Kind::Swung {
        let groove = &s.play.groove;
        match m.param(5) as usize {
            1 => (p[3], p[4]) = (lane.map_or(0., |l| l.swing as f32 / 100.), 0.),
            2 => {
                let on = groove.on && groove.shuffle > 0;
                p[3] = if on { groove.shuffle as f32 / 100. } else { 0. };
                p[4] = f32::from(groove.rate >= 240);
            }
            _ => {}
        }
    }
    p
}
/// The curves of the project's groove for one that swings along with the song.
/// Its own settings do nothing meanwhile, so curves of theirs have no say.
fn swung(s: &Session, along: f32, u: &Unit, lines: &mut Vec<(usize, Line)>) {
    use automation::lilt::{held, Beat};
    if along as usize != 2 {
        return;
    }
    for (param, b) in [(3, Beat::Shuffle), (4, Beat::Step)] {
        let to = Param::Modulator {
            modulator: u.id,
            kind: u.kind,
            param,
        };
        if let Some(line) = held(s, b, to) {
            let at = u.first + param as usize;
            lines.retain(|l| l.0 != at);
            lines.push((at, line));
        }
    }
}
/// Whether some modulator swings along with the song, and so with its groove.
pub fn follows_groove(s: &Session) -> bool {
    let along = |all: &Modulators| {
        let mut all = all.list.iter();
        all.any(|m| m.kind == Kind::Swung && m.param(5) as usize == 2)
    };
    let lanes = s.tracks.iter().flat_map(|t| t.lane.lanes());
    let buses = s.routing.buses.iter().map(|b| &b.modulation);
    let all = lanes.map(|l| &l.modulation).chain(buses);
    all.chain([&s.routing.master.modulation]).any(along)
}
impl Plan {
    /// `GLIDE` at the rate of its frames.
    fn glide(&self) -> u32 {
        self.rate.of(GLIDE as usize) as u32
    }
    /// None if nothing is switched on. `alone` has every setting of an
    /// instrument moved by its voices, for where nothing else reads them.
    pub(super) fn new(s: &Session, owner: Owner, all: &Modulators, alone: bool) -> Option<Self> {
        let lane = match owner.host() {
            Owner::Track(i) => Some(&s.tracks.get(i)?.lane),
            _ => None,
        };
        let stands = |home: Home| match (lane, owner.host()) {
            (Some(l), _) => super::stands(l, home),
            (None, Owner::PROJECT) => home == Home::Track,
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
        let guest = lane.and_then(|l| l.plugin.as_ref().filter(|p| p.instrument() && !l.bypass));
        let on = |i: usize| all.list[i].on && stands(all.list[i].home);
        let known = |to: &Param| {
            automation::info(s, owner, to).is_some() && super::refusal(s, owner, to).is_none()
        };
        let mut out = Self {
            rate: s.rate,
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
            values: 0,
            quick: vec![],
            fine: vec![],
            eased: vec![],
            near: vec![],
            lanes: 0,
            tagged: false,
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
            let inputs = std::array::from_fn(|k| input(m.input(k)));
            let outs = m.kind.outputs().len();
            let lane_of = (m.kind == Kind::Signal).then(|| {
                out.lanes += 1;
                out.lanes as u16 - 1
            });
            out.values += outs;
            out.tagged |= matches!(
                m.kind,
                Kind::Sets | Kind::Count | Kind::Channel | Kind::Voice | Kind::Toggle
            ) || m.kind == Kind::Voicing;
            let params = settled(s, lane, m);
            out.units.push(Unit {
                out: out.values - outs,
                outs,
                fed: !m.kind.feeds().is_empty(),
                lane: lane_of,
                id: m.id,
                kind: m.kind,
                place: i,
                seed: match m.kind {
                    // Which of a note's curves is meant for it.
                    Kind::Carried => {
                        let to = m.routes.first().map(|r| &r.to);
                        to.and_then(session::carried::mark).unwrap_or(u32::MAX)
                    }
                    _ => hash(m.id as u64, 0x5EED) as u32,
                },
                first: out.settings.len(),
                count: m.params.len() + m.ways.codes().count(),
                inputs,
                noted: m.noted(),
                moved: false,
                waves: m.waves.as_ref().and_then(|w| w.table()),
            });
            // Older projects play to the bit as they did.
            let (gentle, ahead) = (eased::some(m), eased::all(m) && m.kind == Kind::Macro);
            if eased::near(m) && gentle {
                out.near.push(out.units.len() as u16 - 1);
            }
            for (v, spec) in params.iter().zip(m.kind.specs()) {
                out.settings.push(Setting {
                    spec,
                    set: gentle.then_some(*v),
                    ahead,
                    wires: vec![],
                    around: vec![],
                });
                out.rest.push(spec.norm(*v));
            }
            // Behind its settings, where the kernel reads them. Nothing has an
            // address for them.
            for v in m.ways.codes() {
                out.settings.push(Setting {
                    spec: &WAY,
                    set: None,
                    ahead: false,
                    wires: vec![],
                    around: vec![],
                });
                out.rest.push(WAY.norm(v));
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
                        let quick = m.kind == Kind::Signal;
                        let quick = quick.then(|| rush::reach(lane, &r.to)).flatten();
                        let info = || automation::info(s, owner, &r.to);
                        let around = (r.around && round::meets(&r.to))
                            .then(info)
                            .flatten()
                            .map(|i| round::turn(&i.scale));
                        let quick = quick.filter(|_| around.is_none());
                        let traced = fine::of(lane, m, r);
                        if let Some(down) = traced {
                            out.fine.push(fine::Fine {
                                wire: out.wires.len() as u16,
                                unit: from,
                                lane: out.lanes as u16,
                                down,
                            });
                            out.lanes += 1;
                        }
                        let free = quick.is_none() && around.is_none() && traced.is_none();
                        let gentle = r.eased && free && eased::meets(&r.to);
                        let near = out.near.iter().position(|n| *n == from).filter(|_| gentle);
                        out.wires.push(Wire {
                            eased: gentle.then_some(r.amount),
                            near: near.map(|n| n as u16),
                            from,
                            output: r.output,
                            to: r.to.clone(),
                            wires: vec![],
                            noted: false,
                            quick,
                            fine: traced.is_some(),
                            around,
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
                    let mut moved = settings
                        .iter()
                        .flat_map(|x| x.wires.iter().chain(&x.around));
                    let noted = moved.any(|w| out.wires[*w as usize].noted);
                    let input = unit.inputs.iter().flatten();
                    let fed = input.clone().any(|x| out.units[x.0 as usize].noted);
                    // A follower hears the whole device, whoever moves it.
                    let whole = unit.kind.whole();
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
                                let to = &mut out.settings[at];
                                match out.wires[w as usize].around {
                                    Some(_) => to.around.push(w),
                                    None => to.wires.push(w),
                                }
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
                        param => {
                            let quick = out.wires[w as usize].quick.is_some();
                            let around = out.wires[w as usize].around;
                            let mut known = out.targets.iter();
                            let at = known.position(|t| t.param == param);
                            let at = at.unwrap_or_else(|| {
                                out.targets.push(Target {
                                    param,
                                    wires: vec![],
                                    quick: vec![],
                                    fine: vec![],
                                    eased: vec![],
                                    around: vec![],
                                    turn: 1.,
                                    seat: None,
                                });
                                out.targets.len() - 1
                            });
                            let t = &mut out.targets[at];
                            t.turn = around.unwrap_or(t.turn);
                            if out.wires[w as usize].fine {
                                let at = out.fine.iter().position(|f| f.wire == w);
                                t.fine.extend(at.map(|i| i as u16));
                                continue;
                            }
                            let gentle = out.wires[w as usize].eased.is_some();
                            match (quick, around) {
                                _ if gentle => &mut t.eased,
                                (true, _) => &mut t.quick,
                                (_, Some(_)) => &mut t.around,
                                _ => &mut t.wires,
                            }
                            .push(w);
                        }
                    }
                }
            }
        }
        // Without targets nothing is heard, but the outputs can be watched.
        if out.units.is_empty() {
            return None;
        }
        if let Some(l) = lane {
            let always = alone && guest.is_none();
            out.share(l, always, guest.map(|p| p.has()));
        }
        let wires = 0..out.wires.len() as u16;
        let line = |w: &u16| out.wires[*w as usize].quick == Some(Reach::Line);
        out.quick = wires.clone().filter(line).collect();
        out.eased = wires.filter(|w| out.wires[*w as usize].eased.is_some()).collect();
        Some(out)
    }
    /// Work out what each voice has to do for itself. The notes of a hosted
    /// instrument only do so for parameters that it lets be moved for each.
    fn share(&mut self, l: &crate::session::Lane, alone: bool, guest: Option<&Opened>) {
        let mut needed = vec![false; self.wires.len()];
        for t in &mut self.targets {
            let mut all = t.wires.iter().chain(&t.quick).chain(&t.around);
            let noted = all.any(|w| self.wires[*w as usize].noted);
            // Single frames only reach the voices.
            let own = |w: &u16| self.wires[*w as usize].quick != Some(Reach::Line);
            let quick = t.quick.iter().any(own);
            let always = alone || quick || matches!(t.param, Param::Voice(_));
            t.seat = match (guest, &t.param) {
                (None, _) => Seat::of(&t.param)
                    .filter(|_| noted || always)
                    .and_then(|seat| seat.within(l, &t.param)),
                (Some(has), Param::Plugin { id, .. }) => {
                    let moves = noted && has.moves_notes(*id);
                    moves.then_some(Seat::Plug(*id))
                }
                _ => None,
            };
            if t.seat.is_some() {
                let all = t.wires.iter().chain(&t.quick);
                all.for_each(|w| needed[*w as usize] = true);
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
                    } else if wire.quick.is_none() {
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
                        let to = &self.settings[i];
                        for w in to.wires.iter().chain(&to.around) {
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
    /// Whether that is for the notes of a hosted instrument.
    pub fn hosts(&self) -> bool {
        let mut all = self.targets.iter();
        all.any(|t| matches!(t.seat, Some(Seat::Plug(_))))
    }
    /// Whether voices have anything to work out.
    pub(super) fn voiced(&self) -> bool {
        self.targets.iter().any(|t| t.seat.is_some())
    }
    /// Values in one tick of a tide: every target, and what voices take from
    /// their track.
    fn width(&self) -> usize {
        self.nears() + self.near.iter().map(|n| self.units[*n as usize].count).sum::<usize>()
    }
    /// The first place of what settings glide to, and the first one behind it,
    /// where the settings of near followers are.
    fn eases(&self) -> usize {
        self.quicks() + self.quick.len() + self.rounds().count()
    }
    fn nears(&self) -> usize {
        self.eases() + self.eased.len()
    }
    /// What a target glides to, in the order of the routes: the place of what
    /// each adds, or that of its amount and the follower that it goes with.
    fn eased_of(&self, target: usize) -> Glides {
        let first = self.eases();
        let all = self.targets[target].eased.iter();
        let place = |w: &u16| self.eased.iter().position(|x| x == w).unwrap_or(0);
        all.map(|w| (first + place(w), self.wires[*w as usize].near.map(usize::from))).collect()
    }
    /// Targets with routes that go on around their ends. Their sums come last.
    fn rounds(&self) -> impl Iterator<Item = (usize, &Target)> {
        let all = self.targets.iter().enumerate();
        all.filter(|(_, t)| !t.around.is_empty())
    }
    /// The first place of the amounts that act on every frame.
    fn quicks(&self) -> usize {
        let outs = self.outs.iter().map(|n| self.units[*n as usize].outs);
        self.targets.len() + outs.sum::<usize>() + self.gives.len() + self.bases.len()
    }
    /// The place of a parameter in a tide.
    pub fn slot(&self, param: &Param) -> Option<usize> {
        let free = |t: &Target| t.param == *param && t.seat.is_none();
        self.targets.iter().position(free)
    }
    /// The lanes that move a target on every frame, with the places of their
    /// amounts.
    fn quick_of(&self, target: usize) -> Arc<[(usize, usize)]> {
        let first = self.quicks();
        let all = self.targets[target].quick.iter();
        let all = all.filter_map(|w| {
            let at = self.quick.iter().position(|x| x == w)?;
            let unit = &self.units[self.wires[*w as usize].from as usize];
            Some((unit.lane? as usize, first + at))
        });
        all.collect()
    }
    /// The lanes with waves for a target, and which of them turn it down.
    fn fine_of(&self, target: usize) -> Arc<[(usize, bool)]> {
        let all = self.targets[target].fine.iter();
        all.map(|i| &self.fine[*i as usize]).map(|f| (f.lane as usize, f.down)).collect()
    }
    /// Where the sum of the routes of a target is that go on around its ends,
    /// among the early values too, and how far apart these are.
    fn round_of(&self, target: usize) -> Option<Round> {
        let at = self.rounds().position(|(i, _)| i == target)?;
        Some(Round {
            slot: self.quicks() + self.quick.len() + at,
            early: self.targets.len() + at,
            turn: self.targets[target].turn,
        })
    }
    /// Which near follower goes by this address, and where its settings are.
    fn near_of(&self, param: &Param) -> Option<(usize, usize, usize)> {
        let Param::Modulator { modulator, kind: Kind::Follower, .. } = param else {
            return None;
        };
        let count = |n: &u16| self.units[*n as usize].count;
        let at = self.near.iter().position(|n| self.units[*n as usize].id == *modulator)?;
        let before = self.near[..at].iter().map(count).sum::<usize>();
        Some((at, self.nears() + before, count(&self.near[at])))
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
                ((*param as usize) < u.kind.specs().len()).then_some(u.first + *param as usize)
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
    /// The place of a value of a unit among all of them.
    fn value(&self, unit: u16, output: u8) -> usize {
        let u = &self.units[unit as usize];
        u.out + (output as usize).min(u.outs - 1)
    }
    /// How far one unit can go beyond a full swing.
    pub(super) fn most(&self, w: u16) -> f32 {
        let wire = &self.wires[w as usize];
        let unit = &self.units[wire.from as usize];
        let swing = match unit.kind {
            Kind::Maths => 2.,
            Kind::Carried => self.rest[unit.first],
            _ => 1.,
        };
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
    rate: Rate,
    pub states: Vec<State>,
    /// Of all units one behind the other.
    pub outs: Vec<f32>,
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
            states: vec![State::at(plan.rate); plan.units.len()],
            rate: plan.rate,
            outs: vec![0.; plan.values],
            gives: vec![0.; plan.wires.len()],
            bases: plan.rest.clone(),
            norms: vec![f32::NAN; plan.settings.len()],
            plain: vec![0.; plan.settings.len()],
            still: vec![false; plan.units.len()],
        }
    }
    /// Nothing has happened yet.
    pub fn begin(&mut self) {
        self.states.fill(State::at(self.rate));
    }
    /// Some knob or curve has moved.
    pub fn stir(&mut self) {
        self.still.fill(false);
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
            if let Some(w) = setting.around.first() {
                let all = setting.around.iter().map(|w| self.gives[*w as usize]);
                let turn = plan.wires[*w as usize].around.unwrap_or(1.);
                v = round::wrap(v.clamp(0., 1.) + all.sum::<f32>(), turn);
            }
            if self.norms[i] != v {
                self.norms[i] = v;
                self.plain[i] = match setting.set {
                    Some(set) if v == plan.rest[i] => set,
                    _ => setting.spec.land(v),
                };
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
                    let input =
                        |x: Option<(u16, u8)>| x.map_or(0., |(i, o)| self.outs[plan.value(i, o)]);
                    if u.kind == Kind::Maths {
                        let two = [input(u.inputs[0]), input(u.inputs[1])];
                        let x = state.combine(p, two, since);
                        self.outs[u.out] = x.clamp(-16., 16.);
                        continue;
                    }
                    state.advance_on(u.waves.as_deref(), u.kind, p, now, dt, &[]);
                    if u.fed {
                        let x = u.inputs.map(input);
                        let wired = u.inputs.map(|x| x.is_some());
                        state.join(u.kind, p, &x, wired, now, u.seed);
                    }
                    let out = &mut self.outs[u.out..u.out + u.outs];
                    state.give_on(u.waves.as_deref(), u.kind, p, now, u.seed, out);
                }
                Step::Wire(n) => {
                    let w = &plan.wires[n as usize];
                    let mut a = self.bases[plan.settings.len() + n as usize];
                    for x in &w.wires {
                        a += self.gives[*x as usize];
                    }
                    let rest = plan.rest[plan.settings.len() + n as usize];
                    let amount = match w.eased {
                        Some(set) if a == rest => set,
                        _ => a.clamp(0., 1.) * 2. - 1.,
                    };
                    self.gives[n as usize] = match w.quick.is_some() || w.fine || w.near.is_some() {
                        true => amount,
                        false => self.outs[plan.value(w.from, w.output)] * amount,
                    };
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
                self.states[n as usize].advance_on(u.waves.as_deref(), u.kind, p, now, dt, &[]);
            }
        }
    }
    /// A key goes down, or the last one comes up.
    pub fn strike(&mut self, plan: &Plan, steps: &[Step], note: &Struck) {
        self.each(plan, steps, |s, u, p| s.strike(u.kind, p, note, u.seed));
    }
    /// What is known about the note besides.
    pub fn tell(&mut self, tag: Tag) {
        self.states.iter_mut().for_each(|s| s.tell(tag));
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
    /// From this place on the end of a tick is just what was worked out there.
    exact: usize,
    /// Timeline frame, beat and beats per frame of each tick.
    moments: Box<[[AtomicU64; 4]]>,
    width: usize,
    first: AtomicI64,
    last: AtomicI64,
    /// The performance frame where it began to be worked out, after the last
    /// jump, and what it came to there before any note. That is what notes find
    /// if they ask about anything earlier.
    since: AtomicI64,
    early: Box<[AtomicU32]>,
    /// So many ticks are as long as one at the rate of files.
    fold: i64,
    /// Places that go by every tick, as a device glides to what is there.
    glides: Box<[bool]>,
    pub(super) waves: Waves,
    /// What near followers heard, frame by frame.
    near: Waves,
    pub(super) log: Log,
}
impl Tide {
    fn new(plan: &Plan, frames: usize) -> Self {
        let width = plan.width();
        let ticks =
            (frames.div_ceil(TICK as usize) + 4 * BLOCK / TICK as usize).next_power_of_two();
        Self {
            exact: plan.eases(),
            data: (0..width * ticks).map(|_| AtomicU32::new(0)).collect(),
            moments: (0..ticks).map(|_| Default::default()).collect(),
            width,
            first: AtomicI64::new(0),
            last: AtomicI64::new(0),
            since: AtomicI64::new(0),
            early: (0..plan.targets.len() + plan.rounds().count())
                .map(|_| AtomicU32::new(0))
                .collect(),
            fold: plan.rate.fold() as i64,
            // The sheet of an older sound reads its macros so.
            glides: (0..width)
                .map(|slot| {
                    let to = plan.targets.get(slot).map(|t| t.param.inmost());
                    slot >= plan.eases() || matches!(to, Some(Param::Macro(_)))
                })
                .collect(),
            waves: Waves::new(plan.lanes, frames),
            near: Waves::new(plan.near.len(), frames),
            log: Log::new(plan.tagged),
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
        let [frame, beat, tempo, bend] = &self.moments[self.place(tick)];
        let get = |x: &AtomicU64| f64::from_bits(x.load(Relaxed));
        Moment {
            frame: get(frame),
            beat: get(beat),
            tempo: get(tempo),
            bend: get(bend),
        }
    }
    /// What it goes from and to in a tick. Only the ticks count that there are at
    /// the rate of files as well, and the others lie on the line between them: a
    /// jump that took less time would be a harder and brighter one.
    ///
    /// What a device glides to takes its time anyway, and is to be just what was
    /// worked out on each tick.
    fn around(&self, slot: usize, tick: i64) -> (f32, f32) {
        if self.glides[slot] {
            let get = |tick: i64| self.get(self.near(tick), slot);
            return (get(tick - 1), get(tick));
        }
        let get = |tick: i64| self.get(self.near(tick * self.fold), slot);
        let (at, n) = (tick.div_euclid(self.fold), tick.rem_euclid(self.fold) as usize);
        let (a, b) = (get(at - 1), get(at));
        let all = self.fold as usize;
        (even::between(a, b, n, all), even::between(a, b, n + 1, all))
    }
    /// The sum of modulation in a slot at a performance frame.
    pub fn at(&self, slot: usize, frame: i64) -> f32 {
        let (a, b) = self.around(slot, frame.div_euclid(TICK as i64));
        let part = frame.rem_euclid(TICK as i64) + 1;
        if a == b || part == TICK as i64 && slot >= self.exact {
            return b;
        }
        a + (b - a) * part as f32 / TICK as f32
    }
}
/// What goes on around the ends of a setting.
#[derive(Clone, Copy)]
struct Round {
    slot: usize,
    early: usize,
    /// How far apart the ends are.
    turn: f32,
}
/// Lines that a setting glides to, as `Plan::eased_of` gives them.
type Glides = Arc<[(usize, Option<usize>)]>;
/// What a line adds to its knob or curve.
#[derive(Clone)]
pub struct Sway {
    tide: Arc<Tide>,
    /// None if voices take care of all but single frames.
    slot: Option<usize>,
    /// Sounds that move it on every frame, each with the place of its amount.
    quick: Option<Arc<[(usize, usize)]>>,
    /// Waves that are there for every frame.
    fine: Option<Arc<[(usize, bool)]>>,
    around: Option<Round>,
    /// What a setting glides to, see `Plan::eased_of`.
    eased: Option<Glides>,
    /// For whoever plays a near follower: which one it is, and the first of its
    /// settings with their number.
    near_of: Option<(usize, usize, usize)>,
    /// The tick that was read last, with the values around it.
    near: (i64, f32, f32),
}
impl Sway {
    /// Sounds move it on every frame.
    pub fn rushes(&self) -> bool {
        self.quick.is_some() || self.fine.is_some()
    }
    /// Whether the setting glides to some of it.
    pub fn eases(&self) -> bool {
        self.eased.is_some()
    }
    /// A place of the setting with all that it glides to.
    pub fn eased(&self, v: f32, frame: i64) -> f32 {
        let all = self.eased.iter().flat_map(|e| e.iter());
        all.fold(v, |v, (slot, near)| {
            let x = self.tide.at(*slot, frame);
            v + near.map_or(x, |n| x * self.tide.near.raw(n, frame))
        })
    }
    /// The settings of the near follower on a frame, and what it gives.
    pub(super) fn settings(&self, frame: i64, out: &mut Vec<f32>) {
        out.clear();
        if let Some((_, first, count)) = self.near_of {
            let tick = self.tide.near(frame.div_euclid(TICK as i64));
            out.extend((first..first + count).map(|i| self.tide.get(tick, i)));
        }
    }
    pub(super) fn say(&self, frames: std::ops::Range<i64>, x: f32) {
        if let Some((n, ..)) = self.near_of {
            frames.for_each(|frame| self.tide.near.put(n, frame, x));
        }
    }
    /// Nothing was heard before, or what another one heard.
    pub(super) fn silent(&self) {
        if let Some((n, ..)) = self.near_of {
            self.tide.near.wipe(n);
        }
    }
    pub(in crate::audio) fn near_after(&self, old: &Self, end: i64) {
        if let (Some((to, ..)), Some((from, ..))) = (self.near_of, old.near_of) {
            self.tide.near.copy((to, end), &old.tide.near, from);
        }
    }
    /// What waves leave of a level that they turn down.
    #[inline]
    pub fn left(&self, frame: i64) -> f32 {
        let Some(all) = &self.fine else { return 1. };
        let down = all.iter().filter(|f| f.1);
        down.map(|f| 1. + self.tide.waves.at(f.0, frame)).product()
    }
    pub fn at(&self, frame: i64) -> f32 {
        let slow = self.slot.map_or(0., |slot| self.tide.at(slot, frame));
        slow + self.rush(frame)
    }
    /// Lead a value on by what goes around the ends of its range.
    #[inline]
    pub fn round(&self, v: f32, frame: i64) -> f32 {
        match self.around {
            Some(r) => round::wrap(v + self.tide.at(r.slot, frame), r.turn),
            None => v,
        }
    }
    /// The same as `past` does it.
    pub fn round_past(&self, v: f32, frame: i64) -> f32 {
        match self.around {
            Some(r) if frame < self.tide.since.load(Relaxed) => {
                let first = f32::from_bits(self.tide.early[r.early].load(Relaxed));
                round::wrap(v + first, r.turn)
            }
            _ => self.round(v, frame),
        }
    }
    /// The same for whoever asks ahead of the block that is worked out. From
    /// before the last jump it is what modulators begin with after it, however
    /// much of the time before is still known.
    pub fn past(&self, frame: i64) -> f32 {
        if frame < self.tide.since.load(Relaxed) {
            let first = |slot: usize| f32::from_bits(self.tide.early[slot].load(Relaxed));
            return self.slot.map_or(0., first);
        }
        self.at(frame)
    }
    #[inline]
    fn rush(&self, frame: i64) -> f32 {
        let waves = self.fine.iter().flat_map(|f| f.iter()).filter(|f| !f.1);
        let waves = waves.map(|f| self.tide.waves.at(f.0, frame)).sum::<f32>();
        let Some(all) = &self.quick else { return waves };
        let one = |&(lane, slot): &(usize, usize)| {
            self.tide.waves.at(lane, frame) * self.tide.at(slot, frame)
        };
        all.iter().map(one).sum::<f32>() + waves
    }
    /// The same for frames that are read one after another.
    #[inline]
    pub fn next(&mut self, frame: i64) -> f32 {
        let tick = frame.div_euclid(TICK as i64);
        if self.near.0 != tick {
            let (a, b) = self.slot.map_or((0., 0.), |slot| self.tide.around(slot, tick));
            self.near = (tick, a, b);
        }
        let (_, a, b) = self.near;
        let slow = a + (b - a) * (frame.rem_euclid(TICK as i64) + 1) as f32 / TICK as f32;
        match self.rushes() {
            true => slow + self.rush(frame),
            false => slow,
        }
    }
}

/// The latest outputs of the modulators that are on show.
pub struct Scope {
    /// See `mark`.
    watched: AtomicI64,
    values: Box<[[AtomicU32; OUTS]]>,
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
    /// Show the modulators of this track or bus from now on, or those of a
    /// chain of its instrument container.
    pub fn watch(&self, owner: Owner, way: Way) {
        let mark = match owner.host() {
            Owner::Track(i) => way.seat(i) as i64,
            owner => mark(owner),
        };
        if self.watched.swap(mark, Relaxed) != mark {
            self.values
                .iter()
                .flatten()
                .for_each(|v| v.store(0, Relaxed));
        }
    }
    /// Outputs of a modulator by its place in the project's list.
    #[cfg(test)]
    pub fn read(&self, place: usize) -> [f32; 2] {
        let all = self.all(place);
        [all[0], all[1]]
    }
    pub fn all(&self, place: usize) -> [f32; OUTS] {
        let some = self.values.get(place);
        some.map_or([0.; OUTS], |v| {
            std::array::from_fn(|i| f32::from_bits(v[i].load(Relaxed)))
        })
    }
}
/// Where a frame of the song is in time.
fn moment(section: &Section, frame: u64) -> Moment {
    let frame = frame as i64;
    let bend = section.bend();
    let section = section.here(frame.max(0) as u64);
    let tempo = section.bpm.f64() / (60. * section.rate.f64());
    let frame = frame as f64;
    Moment {
        frame,
        beat: section.beats + (frame - section.frame as f64) * tempo,
        tempo,
        bend,
    }
}
/// A number for each track and bus.
fn mark(owner: Owner) -> i64 {
    match owner.host() {
        Owner::Track(i) | Owner::Clip(i, _) => i as i64,
        Owner::Slot(..) => i64::MIN,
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
    /// What comes into the devices of a chain or a bus.
    Came,
}
const TAPS: usize = 5;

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
    /// Those of `Plan::fine`.
    amounts: Vec<fine::Amount>,
    ears: Vec<(u16, Listener)>,
    /// Knobs of the project that some of its units read, by their curves.
    knobs: Vec<(u16, Line)>,
    /// Units that follow the song, and its last frame.
    songs: Vec<u16>,
    end: f64,
    /// When fills are played, as `Play` has it.
    fill: u8,
    /// The notes of the track, and whether somebody else counts them.
    roll: Roll,
    counted: bool,
    taps: [Option<Arc<Ear>>; TAPS],
    modules: Vec<(u16, Arc<Ear>)>,
    /// Values of the track's patch, by module.
    offers: Vec<(Option<u16>, Arc<Ear>)>,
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
    /// Curves that notes and events carry, if there are any.
    choir: Option<Box<Choir>>,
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
        let mut out = Self::made(s, Owner::Track(0), &mut vec![], true)?;
        out.counted = true;
        Some(out)
    }
    fn made(s: &Session, owner: Owner, lines: &mut Vec<Line>, alone: bool) -> Option<Box<Self>> {
        let all = &*carried::extended(s, owner)?;
        if all.list.is_empty() {
            return None;
        }
        let plan = Plan::new(s, owner, all, alone)?;
        let own = |p: &Param| matches!(p, Param::Modulator { .. } | Param::Route { .. });
        let lines = automation::take(lines, own);
        let lines = lines
            .into_iter()
            .filter_map(|l| Some((plan.base(&l.param)?, l)));
        let mut lines: Vec<_> = lines.collect();
        for u in plan.units.iter().filter(|u| u.kind == Kind::Swung) {
            swung(s, all.list[u.place].param(5), u, &mut lines);
        }
        let mut taps: [Option<Arc<Ear>>; TAPS] = Default::default();
        let mut modules: Vec<(u16, Arc<Ear>)> = vec![];
        let mut ears = vec![];
        // One that hears the sound itself hears it where others hear its peaks.
        let waves = plan.units.iter().any(|u| u.lane.is_some());
        // A follower may take out what is too low or too high.
        let sides = plan.units.iter().any(|u| u.kind == Kind::Follower);
        let ear = || Arc::new(Ear::made(waves, sides));
        let mut offers = vec![];
        for (n, u) in plan.units.iter().enumerate() {
            let m = &all.list[u.place];
            if u.kind == Kind::Offered {
                // It is worked out after this, so a block old like a sound.
                let ear = Arc::new(Ear::new(false));
                offers.push((m.offered(), ear.clone()));
                ears.push((n as u16, Listener::new(ear, None, false)));
                continue;
            }
            if u.kind == Kind::VoltIn {
                ears.push((n as u16, Listener::of_gear(m.id)));
                continue;
            }
            if !u.kind.listens() {
                continue;
            }
            let listener = |ear, heard| Listener::new(ear, heard, u.kind == Kind::Signal);
            let track = |t: &crate::session::Track| m.key != 0 && t.lane.routing.id == m.key;
            if u.kind == Kind::Cue {
                let key = s.tracks.iter().position(track);
                ears.push((n as u16, Listener::of_notes(key)));
                continue;
            }
            let tap = match m.home {
                _ if m.param(0) >= 0.5 => match m.ear() {
                    Some(ear) if ear.key == Key::Own => Tap::Came,
                    from => {
                        let heard = from.and_then(|e| Heard::find(s, e));
                        let mut l = listener(ear(), heard);
                        l.inlet = from.and_then(|e| e.jack()).map(|j| (j, Inlet::default()));
                        ears.push((n as u16, l));
                        continue;
                    }
                },
                Home::Instrument | Home::Rig | Home::Notes(_) | Home::Player(_) => Tap::Played,
                Home::Patch => Tap::Patched,
                Home::Plugin => Tap::Hosted,
                Home::Track | Home::Insert(_) => Tap::Whole,
                Home::Module(id) => {
                    let known = modules.iter().find(|x| x.0 == id).map(|x| x.1.clone());
                    let ear = known.unwrap_or_else(|| {
                        modules.push((id, ear()));
                        modules[modules.len() - 1].1.clone()
                    });
                    ears.push((n as u16, listener(ear, None)));
                    continue;
                }
            };
            let ear = taps[tap as usize].get_or_insert_with(ear);
            ears.push((n as u16, listener(ear.clone(), None)));
        }
        let units = || plan.units.iter().enumerate();
        let mine = |kind: Kind| units().filter(move |(_, u)| u.kind == kind);
        let knob = |(n, u): (usize, &Unit)| {
            let param = Param::Global(all.list[u.place].param(0) as u8);
            (n as u16, Line::of(s, Owner::PROJECT, param))
        };
        let knobs = mine(Kind::Global).map(knob).collect();
        let songs = mine(Kind::Song).map(|(n, _)| n as u16).collect();
        let choir = Choir::new(s, owner, &plan);
        let feels = |u: &Unit| matches!(u.kind, Kind::Pressure | Kind::Timbre);
        Some(Box::new(Self {
            key: 0,
            lifts: [0; 128],
            coming: [0; 128],
            touch: [0.; 2],
            feels: plan.units.iter().any(feels),
            mark: mark(owner),
            tide: Arc::new(Tide::new(&plan, 0)),
            knobs,
            songs,
            end: s.course().max(1) as f64,
            fill: s.play.fill,
            roll: Roll::new(),
            counted: false,
            cells: Cells::new(&plan),
            glides: Vec::with_capacity(plan.rest.len()),
            amounts: vec![Default::default(); plan.fine.len()],
            plan: Arc::new(plan),
            lines,
            ears,
            taps,
            modules,
            offers,
            at: 0,
            next: None,
            since: 0.,
            resumed: false,
            held: 0,
            scope: None,
            choir,
        }))
    }
    /// Connect those that read a voltage to the device.
    pub(in crate::audio) fn plug(
        &mut self,
        owner: Owner,
        way: Way,
        bay: &crate::audio::io::bay::Bay,
    ) {
        for g in self.ears.iter_mut().filter_map(|e| e.1.gauge()) {
            g.plug(owner, way, bay);
        }
        for (jack, inlet) in self.ears.iter_mut().filter_map(|e| e.1.inlet.as_mut()) {
            inlet.plug(owner, way, *jack, bay);
        }
    }
    /// Followers that the sound devices play themselves, see `eased`.
    pub(in crate::audio) fn near(&self) -> impl Iterator<Item = eased::Near> + '_ {
        let all = self.plan.near.iter().map(|n| &self.plan.units[*n as usize]);
        all.map(|u| eased::Near::new(u.id, u.count, self.plan.rate))
    }
    /// Whether another track is listened to.
    pub fn tied(&self) -> bool {
        self.ears.iter().any(|e| e.1.key.is_some() || e.1.heard.is_some())
    }
    pub(in crate::audio) fn visit(&mut self, f: Visit) {
        self.lines.iter_mut().for_each(|(_, l)| f(l));
        self.knobs.iter_mut().for_each(|(_, l)| f(l));
    }
    /// The knobs of the project it reads.
    pub(in crate::audio) fn knobs(&mut self, f: Visit) {
        self.knobs.iter_mut().for_each(|(_, l)| f(l));
    }
    /// Keep as much of the past as someone reads who hears it `frames` late.
    /// Call it before anything is tied to the tide.
    pub fn reach(&mut self, frames: usize) {
        self.tide = Arc::new(Tide::new(&self.plan, frames));
    }
    /// Let a line follow this.
    pub(in crate::audio) fn tie(&self, line: &mut Line) {
        let plan = &self.plan;
        let at = plan.targets.iter().position(|t| t.param == line.param);
        let slot = plan.slot(&line.param);
        let quick = at.map(|at| plan.quick_of(at)).filter(|q| !q.is_empty());
        let fine = at.map(|at| plan.fine_of(at)).filter(|f| !f.is_empty());
        let around = at.and_then(|at| plan.round_of(at));
        let eased = at.map(|at| plan.eased_of(at)).filter(|e| !e.is_empty());
        let near_of = plan.near_of(&line.param);
        let some = slot.is_some() || quick.is_some() || fine.is_some() || around.is_some();
        let some = some || eased.is_some() || near_of.is_some();
        line.sway = some.then(|| Sway {
            tide: self.tide.clone(),
            slot,
            quick,
            fine,
            around,
            eased,
            near_of,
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
    /// Modules of the track's patch whose values are read.
    pub fn offers(&self) -> &[(Option<u16>, Arc<Ear>)] {
        &self.offers
    }
    /// Take in what was played at one of the taps.
    pub fn hear(&self, tap: Tap, pcm: &[f32]) {
        if let Some(ear) = &self.taps[tap as usize] {
            ear.write(pcm);
        }
    }
    /// What the source of a listener played in the last block.
    pub(in crate::audio) fn feed<'a>(&mut self, stem: impl Fn(Heard) -> &'a [f32]) {
        for (_, l) in &mut self.ears {
            if let Some(h) = l.heard {
                l.hear(stem(h));
            }
        }
    }
    /// The same for the notes of others.
    pub fn learn<'a>(&mut self, mouth: impl Fn(usize) -> Option<&'a Mouth>) {
        for (_, l) in self.ears.iter_mut().filter(|e| e.1.hears_notes()) {
            if let Some(m) = l.key.and_then(&mouth) {
                l.learn(m.words());
            }
        }
    }
    /// Tracks whose notes it listens to.
    pub fn eavesdrops(&self) -> impl Iterator<Item = usize> + '_ {
        let notes = self.ears.iter().filter(|e| e.1.hears_notes());
        notes.filter_map(|e| e.1.key)
    }
    /// What a unit gave last.
    #[cfg(test)]
    pub fn heard(&self, unit: usize) -> f32 {
        self.cells.outs[self.plan.units[unit].out]
    }
    pub fn show(&mut self, scope: Arc<Scope>) {
        self.scope = Some(scope);
    }
    /// It is in a chain of an instrument container.
    pub fn seated(&mut self, seat: usize) {
        self.mark = seat as i64;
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
            self.glides.push((at, norm, self.plan.glide()));
        }
    }
    /// Go on from the state of an earlier engine for the same track or bus.
    pub fn adopt(&mut self, old: &mut Self) {
        let (plan, was) = (self.plan.clone(), old.plan.clone());
        if plan.rate != was.rate {
            // Nothing that was counted in frames is right any more.
            return;
        }
        for (n, u) in plan.units.iter().enumerate() {
            let same = |o: &Unit| (o.id, o.kind) == (u.id, u.kind);
            let Some(m) = was.units.iter().position(same) else {
                continue;
            };
            self.cells.states[n] = old.cells.states[m];
            let o = &was.units[m];
            let outs = &old.cells.outs[o.out..o.out + o.outs];
            self.cells.outs[u.out..u.out + u.outs].copy_from_slice(outs);
            // The ways of lines behind the settings change at once.
            for i in 0..u.kind.specs().len() {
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
                    if let Some((new, old)) = plan.round_of(i).zip(was.round_of(j)) {
                        tide.put(tick, new.slot, past.get(tick, old.slot));
                    }
                }
            }
        }
        // A track that gets later asks for a while what was there before.
        let lend = |to: usize, from: usize| {
            (first..=last).for_each(|tick| tide.put(tick, to, past.get(tick, from)));
        };
        let route = |p: &Plan, w: &u16| {
            let w = &p.wires[*w as usize];
            (p.units[w.from as usize].id, w.route)
        };
        for (i, w) in plan.eased.iter().enumerate() {
            let before = was.eased.iter().position(|o| route(&was, o) == route(&plan, w));
            if let Some(j) = before {
                lend(plan.eases() + i, was.eases() + j);
            }
        }
        let mut to = plan.nears();
        for n in &plan.near {
            let u = &plan.units[*n as usize];
            let mut at = was.nears();
            for o in was.near.iter().map(|o| &was.units[*o as usize]) {
                if o.id == u.id {
                    (0..u.count.min(o.count)).for_each(|i| lend(to + i, at + i));
                }
                at += o.count;
            }
            to += u.count;
        }
        tide.first.store(first, Relaxed);
        tide.last.store(last, Relaxed);
        tide.since.store(past.since.load(Relaxed), Relaxed);
        tide.log.follow(&past.log);
        tide.waves.follow(&past.waves, |lane| {
            let new = plan.units.iter().find(|u| u.lane == Some(lane as u16))?;
            let mut all = was.units.iter();
            Some(all.find(|o| o.id == new.id)?.lane? as usize)
        });
        let of = |p: &Plan, f: &fine::Fine| {
            let (unit, wire) = (&p.units[f.unit as usize], &p.wires[f.wire as usize]);
            (unit.id, wire.route, f.down)
        };
        for (n, f) in plan.fine.iter().enumerate() {
            let mut before = was.fine.iter();
            if let Some(m) = before.position(|o| of(&was, o) == of(&plan, f)) {
                let lanes = (f.lane as usize, was.fine[m].lane as usize);
                self.tide.waves.lend(&past.waves, lanes);
                self.amounts[n] = old.amounts[m];
            }
        }
        self.roll = old.roll;
        (self.at, self.next, self.held) = (old.at, old.next, old.held);
        (self.key, self.touch, self.lifts) = (old.key, old.touch, old.lifts);
        self.since = old.since;
        self.resumed = old.next.is_some();
        self.scope = self.scope.take().or(old.scope.take());
        if let (Some(new), Some(old)) = (&mut self.choir, &old.choir) {
            new.follow(old);
        }
    }
    /// What was worked out up to frame `was` of the performance belongs ahead of
    /// frame `now` from here on. Of what came before, the last values are kept.
    pub fn move_on(&mut self, was: u64, now: u64) {
        let anew = crate::audio::live::carry::Anew { was, now };
        self.at = anew.at(self.at);
        self.next = self.next.map(|x| anew.at(x));
        let (tide, step) = (&self.tide, TICK as i64);
        let last = tide.last.load(Relaxed);
        let tick = (last * step + now as i64 - was as i64).div_euclid(step);
        for (i, x) in tide.moments[tide.place(last)].iter().enumerate() {
            tide.moments[tide.place(tick)][i].store(x.load(Relaxed), Relaxed);
        }
        for i in 0..tide.width {
            tide.put(tick, i, tide.get(last, i));
        }
        tide.first.store(tick, Relaxed);
        tide.last.store(tick, Relaxed);
        // Whoever looks further back finds these values, too.
        tide.since.store(i64::MIN, Relaxed);
        if self.plan.lanes > 0 {
            // A level that is turned down stays so.
            let fine = &self.plan.fine;
            tide.waves.stand(now as i64, |lane| fine.iter().any(|f| f.lane as usize == lane));
        }
        for lane in 0..self.plan.near.len() {
            tide.near.hold(lane, was as i64, now as i64);
        }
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
            self.glides.push((at, to, self.plan.glide()));
        }
    }
    fn reset(&mut self) {
        self.cells.begin();
        self.ears.iter_mut().for_each(|e| e.1.forget());
        self.held = 0;
        self.since = 0.;
        if !self.counted {
            self.roll = Roll::new();
        }
    }
    /// A key goes down at a performance frame, in front of the voice that plays
    /// it.
    fn count(&mut self, key: u8, channel: u8, at: u64) -> Tag {
        let tag = self.roll.on(key, channel);
        self.tide.log.put(at as i64, key, tag);
        tag
    }
    /// The same from whoever plays the notes, who knows their channel. For an
    /// engine that was made to be played by hand.
    pub(in crate::audio) fn meet(&mut self, key: u8, channel: u8, at: u64) {
        self.count(key, channel, at);
    }
    pub(in crate::audio) fn part(&mut self, key: u8) {
        self.roll.off(key);
    }
    fn note(&mut self, (_, key, velocity): (u16, u8, u8), frame: u64, at: u64) {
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
                stack: [0; 2],
                slice: [0.; 3],
                key: key as f32,
                velocity: velocity.min(127) as f32 / 127.,
                seed: hash(frame, key as u64) as u32,
                // The choir adds them up for the track.
                carry: Default::default(),
            };
            self.cells.strike(&plan, &plan.order, &struck);
            if plan.tagged {
                let tag = match self.counted {
                    true => self.tide.log.find(at as i64, key).unwrap_or_default(),
                    false => self.count(key, Tag::UNKNOWN, at),
                };
                self.cells.tell(tag);
            }
        } else if self.held & bit != 0 {
            self.held &= !bit;
            if !self.counted {
                self.roll.off(key);
            }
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
    /// Notes and events of the next span that carry curves.
    /// `song` is the performance frame where that begins, how far it is ahead of
    /// the timeline, and the tempo map.
    pub(in crate::audio) fn bring(
        &mut self,
        notes: &[Coming],
        events: &[Sounding],
        song: (u64, u64, &[Section]),
    ) {
        if let Some(c) = &mut self.choir {
            c.expect(notes, events, song);
        }
    }
    /// Whether any note or event brings curves.
    pub(in crate::audio) fn carries(&self) -> bool {
        self.choir.is_some()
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
    /// `at` is the performance frame of `from`.
    fn listen(&mut self, from: usize, to: usize, at: u64) {
        let waves = &self.tide.waves;
        for (n, l) in &mut self.ears {
            let u = &self.plan.units[*n as usize];
            self.cells.settle(&self.plan, *n as usize);
            let p = &self.cells.plain[u.first..u.first + u.count];
            if u.kind == Kind::Follower {
                l.between([p[4], p[5]], self.plan.rate, from, to);
            }
            let heard = &l.now[from..to];
            let state = &mut self.cells.states[*n as usize];
            if u.kind == Kind::Offered {
                if let Some(&v) = heard.last() {
                    state.supply(v);
                }
                continue;
            }
            match u.lane {
                Some(lane) => {
                    let put = |i: usize, x: f32| waves.put(lane as usize, at as i64 + i as i64, x);
                    state.wave(p, heard, put);
                }
                None => state.advance(u.kind, p, &Moment::default(), 0., heard),
            }
        }
        if self.plan.lanes > 0 {
            waves.done(at as i64 + (to - from) as i64);
        }
    }
    /// Write down waves that are worked out for every frame, from the last tick
    /// on.
    fn trace(&mut self, (from, to): (usize, usize), begin: u64, shift: u64, section: &Section) {
        let plan = self.plan.clone();
        for (f, amount) in plan.fine.iter().zip(&self.amounts) {
            let u = &plan.units[f.unit as usize];
            self.cells.settle(&plan, f.unit as usize);
            let p = &self.cells.plain[u.first..u.first + u.count];
            let state = &self.cells.states[f.unit as usize];
            let fade = state.faded(p[8]);
            let low = if p[6] >= 0.5 { 0. } else { -1. };
            let place = plan.settings.len() + f.wire as usize;
            let mut line = self.lines.iter_mut().find(|l| l.0 == place);
            for frame in begin + from as u64..begin + to as u64 {
                let song = frame.wrapping_sub(shift);
                let part = (frame % TICK + 1) as f32 / TICK as f32;
                let curve = line.as_mut().map(|l| l.1.at(song));
                let wave = state.trace(p, &moment(section, song), u.seed);
                let kept = fine::kept(amount.at(part, curve) * fade, wave, low, f.down);
                self.tide.waves.put(f.lane as usize, frame as i64, kept);
            }
        }
    }
    /// The performance is about to be worked out from this frame on, starting
    /// with the notes, which look at what came before.
    /// After a jump they find what modulators begin with, before any note and
    /// any sound.
    pub(in crate::audio) fn open(&mut self, begin: u64, shift: u64, section: &Section) {
        let again = self.resumed && self.next.is_some_and(|n| n > begin);
        if again || self.next == Some(begin) {
            return;
        }
        self.tide.since.store(begin as i64, Relaxed);
        self.reset();
        let now = moment(section, begin.wrapping_sub(shift));
        self.songs(&now, section);
        self.turned(begin.wrapping_sub(shift));
        let plan = self.plan.clone();
        self.cells.work(&plan, &plan.order, &now, 0., 0.);
        for (x, t) in self.tide.early.iter().zip(&plan.targets) {
            let all = t.wires.iter().map(|w| self.cells.gives[*w as usize]);
            x.store(all.sum::<f32>().to_bits(), Relaxed);
        }
        let early = self.tide.early.iter().skip(plan.targets.len());
        for (x, (_, t)) in early.zip(plan.rounds()) {
            let all = t.around.iter().map(|w| self.cells.gives[*w as usize]);
            x.store(all.sum::<f32>().to_bits(), Relaxed);
        }
    }
    /// Tell those that read the song where it is.
    fn songs(&mut self, now: &Moment, section: &Section) {
        for n in &self.songs {
            // Bars and beats count from the last change of the meter.
            let beats = now.beat - section.beats + section.lead;
            let bars = (section.bar - 1) as f64 + beats / section.measure();
            let beats = beats / section.unit();
            let share = (now.frame / self.end).clamp(0., 1.) as f32;
            let fill = match self.fill {
                n @ 0..=1 => n == 1,
                n => (bars.floor() as i64 + 1).rem_euclid(n as i64) == 0,
            };
            let state = &mut self.cells.states[*n as usize];
            let on = [!self.counted, fill];
            let bpm = now.tempo * 60. * section.rate.f64();
            state.place(share, bars, beats, bpm as f32, on);
        }
    }
    /// Put knobs that follow curves where they are at a frame of the song.
    fn turned(&mut self, frame: u64) {
        if !self.lines.is_empty() || !self.glides.is_empty() {
            self.cells.stir();
        }
        for (at, line) in &mut self.lines {
            let ahead = self.plan.settings.get(*at).is_some_and(|s| s.ahead);
            self.cells.bases[*at] = line.at(if ahead { frame | (TICK - 1) } else { frame });
        }
        // Values from outside of the modulators come in here, once in a tick.
        // What a patch offers has come by ear.
        for (n, line) in &mut self.knobs {
            let v = line.at(frame);
            self.cells.states[*n as usize].supply(v);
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
        if let Some(c) = self.choir.as_mut().filter(|_| fresh || jump && !resumed) {
            c.clear();
        }
        if fresh {
            self.reset();
            self.at = start;
            if self.plan.lanes > 0 {
                self.tide.waves.begin(start as i64);
            }
        } else if jump && !resumed && self.held != 0 {
            // The song goes on elsewhere, and its notes are struck again.
            self.held = 0;
            self.roll.clear();
            let plan = self.plan.clone();
            self.cells.lift(&plan, &plan.order, None);
        }
        self.next = Some(end);
        let moment = |at: u64| moment(section, at.wrapping_sub(shift));
        if let Some(c) = &mut self.choir {
            c.moved(moment(start).beat);
        }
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
                self.note(*e, at.wrapping_sub(shift), at);
                if let Some(c) = &mut self.choir {
                    match e.2 {
                        0 => c.lift(e.1, at),
                        _ => c.strike(e.1, e.0, at, moment(at).beat),
                    }
                }
            }
            if tick >= end {
                break;
            }
            let to = (tick - begin) as usize;
            self.trace((heard, to), begin, shift, section);
            self.listen(heard, to, begin + heard as u64);
            heard = to;
            let now = moment(tick);
            self.songs(&now, section);
            self.look(tick, shift, &now, fresh && tick == start);
            tick = (tick / TICK + 1) * TICK;
        }
        self.trace((heard, frames), begin, shift, section);
        self.listen(heard, frames, begin + heard as u64);
        if let Some(c) = &mut self.choir {
            c.done(moment(end).beat);
        }
        if let Some(scope) = &self.scope {
            if scope.watched.load(Relaxed) == self.mark {
                for (n, u) in plan.units.iter().enumerate() {
                    let own = &self.cells.outs[u.out..u.out + u.outs];
                    for (cell, v) in scope.values[u.place].iter().zip(own) {
                        cell.store(v.to_bits(), Relaxed);
                    }
                    if u.kind == Kind::Follower {
                        // Behind its value goes what its meter shows.
                        let p = &self.cells.plain[u.first..u.first + u.count];
                        let heard = self.cells.states[n].hears(p);
                        scope.values[u.place][1].store(heard.to_bits(), Relaxed);
                    }
                }
            }
        }
    }
    /// Work everything out for one tick and write it down.
    fn look(&mut self, frame: u64, shift: u64, now: &Moment, first: bool) {
        let plan = self.plan.clone();
        self.turned(frame.wrapping_sub(shift));
        if let Some(c) = &mut self.choir {
            c.give(&mut self.cells.states, frame, now.beat);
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
        let all = plan.rate.fold();
        let place = (tick as usize % all, all);
        for (f, amount) in plan.fine.iter().zip(&mut self.amounts) {
            let more = plan.wires[f.wire as usize].wires.iter();
            let more = more.map(|w| self.cells.gives[*w as usize]).sum();
            let base = self.cells.bases[plan.settings.len() + f.wire as usize];
            amount.step(base, more, first, place);
        }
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
        for (x, v) in place.iter().zip([now.frame, now.beat, now.tempo, now.bend]) {
            x.store(v.to_bits(), Relaxed);
        }
        let targets = plan.targets.iter().map(|t| {
            let all = t.wires.iter().map(|w| cells.gives[*w as usize]);
            all.sum::<f32>()
        });
        let outs = plan.outs.iter().flat_map(|n| {
            let u = &plan.units[*n as usize];
            cells.outs[u.out..u.out + u.outs].iter().copied()
        });
        let quick = plan.quick.iter().map(|n| cells.gives[*n as usize]);
        let gives = plan.gives.iter().map(|n| cells.gives[*n as usize]);
        let bases = plan.bases.iter().map(|n| cells.bases[*n]);
        let rounds = plan.rounds().map(|(_, t)| {
            let all = t.around.iter().map(|w| cells.gives[*w as usize]);
            all.sum::<f32>()
        });
        let all = targets.chain(outs).chain(gives).chain(bases).chain(quick);
        let eased = plan.eased.iter().map(|n| cells.gives[*n as usize]);
        let near = plan.near.iter().flat_map(|n| {
            let u = &plan.units[*n as usize];
            cells.plain[u.first..u.first + u.count].iter().copied()
        });
        let all = all.chain(rounds).chain(eased).chain(near);
        for (i, v) in all.enumerate() {
            tide.put(tick, i, v);
        }
    }
}
