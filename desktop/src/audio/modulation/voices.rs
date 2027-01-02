// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement of its own for every note of a built-in instrument.
//!
//! What follows a note, such as an envelope or its velocity, is worked out
//! once more for each voice, with everything that hangs on it. The rest comes
//! from the track. A voice looks at its settings on ticks of its own life, so
//! its envelopes begin on the very frame it is struck.
//!
//! The collection's voices read their settings from a program. Before each of
//! their ticks a spare program is put where that voice has its settings. The
//! older instruments get their moving settings shifted instead.
use super::{
    kernel::{Moment, Struck},
    run::{Cells, Plan, Tide},
    rush::{Reach, Rush},
    Kind,
};
use crate::{
    audio::{
        automation::{Param, Place, Tone, TICK},
        even,
        instruments::{self, Program, Spot, MAX_VOICES},
    },
    session::{carried::Carry, Lane},
};
use std::sync::Arc;
pub mod guests;

/// Voices of a host, with those that are fading out.
const POOL: usize = MAX_VOICES * 2;

/// Which setting of a voice is moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seat {
    /// A setting of the collection's instruments.
    Spot(Spot),
    /// Pitch, level or place of the voice as a whole.
    Whole(Place),
    /// A setting of the older instruments.
    Tone(Tone),
    /// A parameter of a hosted instrument, by the plug-in's own number.
    Plug(u32),
}
/// Settings that are about how notes share voices, or about their sum.
const SHARED: [&str; 14] = [
    "voice.mode",
    "voice.count",
    "voice.glide",
    "voice.bend",
    "keys.count",
    "keys.bend",
    "kit.base",
    "kit.soft",
    "more.layers",
    "stack.voices",
    // What stands at each place of the parts synth.
    "osc.type",
    "filter.type",
    "filter_form.type",
    "amp_form.type",
];
/// The same for each pad, and what a drum is.
const KEPT: [&str; 6] = [".choke", ".mute", ".solo", ".model", ".later", ".latest"];
impl Seat {
    /// None for parameters that a whole track shares. Places in a layout are
    /// found by `within`.
    pub fn of(param: &Param) -> Option<Self> {
        match param {
            Param::Patch { kind, id } => {
                let shared = SHARED.contains(&id.as_str()) || KEPT.iter().any(|s| id.ends_with(s));
                let at = kind.layout().find(id).filter(|_| !shared)?;
                Some(Self::Spot(Spot::Value(at)))
            }
            Param::Zone { place, .. } => Some(Self::Spot(Spot::Zone(usize::MAX, *place))),
            Param::Voice(place) => Some(Self::Whole(*place)),
            Param::Instrument(t) => Some(Self::Tone(*t)),
            _ => None,
        }
    }
    /// The same on a certain track, if it has that setting.
    pub(super) fn within(self, l: &Lane, param: &Param) -> Option<Self> {
        match param {
            Param::Zone { place, .. } => {
                let at = crate::audio::automation::zone_at(l, param)?;
                Some(Self::Spot(Spot::Zone(at, *place)))
            }
            _ => Some(self),
        }
    }
}

/// Semitones up or down that a full swing moves the pitch of a voice, and the
/// highest factor for its level.
pub const PITCH: f32 = 24.;
pub const LEVEL: f32 = 2.;

/// The part of a plan that one voice works out, and its state.
#[derive(Clone)]
struct Own {
    cells: Cells,
    /// Frames of its life that have been worked out.
    age: u64,
    /// How far each seat is moved now, as a share of its range.
    shifts: Vec<f32>,
    /// Amounts of the routes that act on every frame, now and a tick ago, in
    /// the order of the routes.
    amounts: Vec<[f32; 2]>,
    /// So many looks take as long as one at the rate of files. Only every such
    /// one counts, and the others lie on the line between two of them, which
    /// `past` holds for each seat.
    fold: usize,
    past: Vec<[f32; 2]>,
    looks: u64,
}
impl Own {
    fn new(plan: &Plan) -> Self {
        Self {
            cells: Cells::new(plan),
            age: 0,
            shifts: vec![0.; plan.targets.len()],
            amounts: vec![[0.; 2]; quick(plan).count()],
            fold: plan.rate.fold(),
            past: vec![[0.; 2]; if plan.rate.fold() > 1 { plan.targets.len() } else { 0 }],
            looks: 0,
        }
    }
    /// Every look gives what there is at that moment.
    fn plain(mut self) -> Self {
        (self.fold, self.past) = (1, vec![]);
        self
    }
    fn reset(&mut self) {
        self.cells.begin();
        self.age = 0;
        self.looks = 0;
    }
    /// Take what the track has worked out for this moment.
    fn take(&mut self, plan: &Plan, tide: &Tide, tick: i64) -> Moment {
        let mut at = plan.targets.len();
        let mut next = || {
            at += 1;
            tide.get(tick, at - 1)
        };
        for n in &plan.outs {
            let u = &plan.units[*n as usize];
            for x in &mut self.cells.outs[u.out..u.out + u.outs] {
                *x = next();
            }
        }
        for n in &plan.gives {
            self.cells.gives[*n as usize] = next();
        }
        let mut moved = false;
        for n in &plan.bases {
            let v = next();
            moved |= std::mem::replace(&mut self.cells.bases[*n], v) != v;
        }
        if moved {
            self.cells.stir();
        }
        tide.moment(tick)
    }
    /// Be as old as `age`, at performance frame `frame`, and work out where
    /// everything is.
    fn look(&mut self, plan: &Plan, tide: &Tide, frame: i64, age: u64) {
        let now = self.take(plan, tide, tide.near(frame.div_euclid(TICK as i64)));
        let dt = age.saturating_sub(self.age) as f32;
        self.age = age;
        self.cells.work(plan, &plan.noted, &now, dt, dt);
        for (shift, t) in self.shifts.iter_mut().zip(&plan.targets) {
            if t.seat.is_some() {
                let all = t.wires.iter().map(|w| self.cells.gives[*w as usize]);
                *shift = all.sum();
            }
        }
        if self.fold > 1 {
            let n = (self.looks % self.fold as u64) as usize;
            for (shift, past) in self.shifts.iter_mut().zip(&mut self.past) {
                if n == 0 {
                    *past = [if self.looks == 0 { *shift } else { past[1] }, *shift];
                }
                *shift = even::between(past[0], past[1], n + 1, self.fold);
            }
            self.looks += 1;
        }
        for (x, (w, ..)) in self.amounts.iter_mut().zip(quick(plan)) {
            let now = self.cells.gives[w as usize];
            *x = [now, if age == 0 { now } else { x[0] }];
        }
    }
    /// Tell its modulators which note of the track this is.
    fn tell(&mut self, tide: &Tide, frame: i64, key: f32) {
        if let Some(tag) = tide.log.find(frame, key as u8) {
            self.cells.tell(tag);
        }
    }
    /// Be as old as `age` without looking.
    fn pass(&mut self, plan: &Plan, age: u64) {
        let dt = age.saturating_sub(self.age) as f32;
        self.cells.pass(plan, &plan.noted, &Moment::default(), dt);
        self.age = age;
    }
}

/// Routes that move something of a voice on every frame: which, the lane of the
/// sound they carry, and where they lead.
fn quick(plan: &Plan) -> impl Iterator<Item = (u16, usize, Reach)> + '_ {
    let all = plan.targets.iter().filter(|t| t.seat.is_some());
    all.flat_map(|t| &t.quick).filter_map(|w| {
        let wire = &plan.wires[*w as usize];
        let reach = wire.quick.filter(|r| *r != Reach::Line)?;
        let lane = plan.units[wire.from as usize].lane?;
        Some((*w, lane as usize, reach))
    })
}
/// Octaves over the whole range of a filter.
const OCTAVES: f32 = 9.965_784;

/// Everything a host needs to give its voices movement of their own.
#[derive(Clone)]
pub struct Guide {
    /// A program under which no note ends before it may. It has the rules for
    /// sharing voices.
    pub wide: Program,
    pub crew: Crew,
}
#[derive(Clone)]
pub struct Crew {
    plan: Arc<Plan>,
    tide: Arc<Tide>,
    /// Clock of the host minus performance frames.
    ahead: i64,
    /// Clock at the first frame that is played next.
    clock: u64,
    spare: Program,
    next: Vec<f32>,
    /// The settings that are moved, by their targets, with how far they can be
    /// moved at most and where the program has them.
    seats: Vec<(usize, Spot, f32)>,
    rests: Vec<(f32, f32)>,
    wholes: Vec<(usize, Place)>,
    /// How far the pitch can fall, in semitones.
    fall: f32,
    voices: Vec<Own>,
    /// Some of them move on every frame.
    rushed: bool,
}
impl Guide {
    pub fn new(
        (plan, tide): &(Arc<Plan>, Arc<Tide>),
        program: &Program,
        ahead: i64,
    ) -> Option<Box<Self>> {
        let kind = program.kind()?;
        let mut seats = vec![];
        let mut wholes = vec![];
        let mut fall = 0f32;
        for (i, t) in plan.targets.iter().enumerate() {
            let all = t.wires.iter().chain(&t.quick);
            let most: f32 = all.map(|w| plan.most(*w)).sum();
            match (t.seat, &t.param) {
                (Some(Seat::Spot(spot)), Param::Patch { kind: k, .. }) if *k == kind => {
                    seats.push((i, spot, most));
                }
                (Some(Seat::Spot(spot)), Param::Zone { .. }) => seats.push((i, spot, most)),
                (Some(Seat::Whole(place)), _) => {
                    if place == Place::Tune {
                        fall += most * 2. * PITCH;
                    }
                    wholes.push((i, place));
                }
                _ => {}
            }
        }
        if seats.is_empty() && wholes.is_empty() {
            return None;
        }
        if instruments::chooses_tables(kind, seats.iter().map(|s| s.1)) {
            // A voice must not be the first to use one.
            instruments::warm();
        }
        let mut out = Box::new(Self {
            wide: program.clone(),
            crew: Crew {
                voices: vec![Own::new(plan); POOL],
                rushed: quick(plan).next().is_some(),
                plan: plan.clone(),
                tide: tide.clone(),
                ahead,
                clock: 0,
                spare: program.clone(),
                next: Vec::with_capacity(program.settings().len()),
                rests: vec![(f32::NAN, 0.); seats.len()],
                seats,
                wholes,
                fall: fall.min(PITCH),
            },
        });
        out.place(0, program);
        out.widen(program);
        Some(out)
    }
    /// Whether it was made for these modulators.
    pub fn serves(&self, (plan, _): &(Arc<Plan>, Arc<Tide>)) -> bool {
        Arc::ptr_eq(&self.crew.plan, plan)
    }
    /// Take on another version of the instrument.
    pub fn tune(&mut self, program: &Program) {
        self.wide = program.clone();
        self.crew.spare = program.clone();
        self.crew.rests.fill((f32::NAN, 0.));
    }
    /// The same with what another guide for these modulators brings, which goes
    /// back in its place.
    pub fn trade(&mut self, next: &mut Self) {
        std::mem::swap(&mut self.wide, &mut next.wide);
        std::mem::swap(&mut self.crew.spare, &mut next.crew.spare);
        self.wide.succeed(&mut next.wide);
        self.crew.spare.succeed(&mut next.crew.spare);
        self.crew.rests.fill((f32::NAN, 0.));
    }
    /// The host's clock is so far ahead of the performance from now on.
    pub fn move_to(&mut self, ahead: i64) {
        self.crew.ahead = ahead;
    }
    /// Frames that are played next begin here on the host's clock. The program
    /// may have been turned since.
    pub fn place(&mut self, clock: u64, program: &Program) {
        let c = &mut self.crew;
        c.clock = clock;
        let mut turned = false;
        for ((_, spot, _), rest) in c.seats.iter().zip(&mut c.rests) {
            let value = program.at(*spot);
            if rest.0 != value {
                *rest = (value, program.norm(*spot, value));
                turned = true;
            }
        }
        let mine = |i: usize| c.seats.iter().any(|x| x.1 == Spot::Value(i));
        if turned || !self.wide.near(program, mine) {
            self.widen(program);
        }
    }
    fn widen(&mut self, program: &Program) {
        let c = &mut self.crew;
        // Falls and releases at their longest, and samples at their slowest.
        let ends = c.seats.iter().zip(&c.rests);
        let ends = ends.map(|((_, spot, most), (_, rest))| {
            let reach = ((rest - most).max(0.), (rest + most).min(1.));
            (*spot, program.longest_at(*spot, *rest, reach))
        });
        self.wide.pose(program, &mut c.next, ends);
        self.wide.lower(c.fall);
    }
}
impl Crew {
    fn frame(&self, clock: u64) -> i64 {
        clock as i64 - self.ahead
    }
    /// A voice is struck in this place, at a frame on the clock.
    pub fn strike(&mut self, slot: usize, clock: u64, note: Struck, program: &Program) {
        let frame = self.frame(clock);
        let (plan, tide, v) = (&*self.plan, &*self.tide, &mut self.voices[slot]);
        v.reset();
        // Settings that the note does not move come before it.
        v.take(plan, tide, tide.near(frame.div_euclid(TICK as i64)));
        v.cells.strike(plan, &plan.noted, &note);
        v.tell(tide, frame, note.key);
        v.look(plan, tide, frame, 0);
        self.stand(slot, program);
    }
    /// Struck again at this age.
    pub fn again(&mut self, slot: usize, age: u64, note: Struck) {
        let frame = self.frame(self.clock);
        let (plan, v) = (&*self.plan, &mut self.voices[slot]);
        v.pass(plan, age);
        v.cells.strike(plan, &plan.noted, &note);
        v.tell(&self.tide, frame, note.key);
    }
    /// Pressure and timbre of a voice from here on.
    pub fn feel(&mut self, slot: usize, touch: [f32; 2]) {
        let states = &mut self.voices[slot].cells.states;
        states.iter_mut().for_each(|s| s.feel(touch));
    }
    /// How fast the key of a voice will come up.
    pub fn expect(&mut self, slot: usize, speed: f32) {
        let states = &mut self.voices[slot].cells.states;
        states.iter_mut().for_each(|s| s.expect(speed));
    }
    /// Going on with another key.
    pub fn slide(&mut self, slot: usize, key: f32) {
        let states = &mut self.voices[slot].cells.states;
        states.iter_mut().for_each(|s| s.slide(key));
    }
    /// The curves of that key take the place of those before.
    pub fn carry(&mut self, slot: usize, age: u64, c: &Carry) {
        let (plan, v) = (&*self.plan, &mut self.voices[slot]);
        v.pass(plan, age);
        for (state, u) in v.cells.states.iter_mut().zip(&plan.units) {
            if u.kind == Kind::Carried {
                state.carry(c, u.seed);
            }
        }
    }
    pub fn lift(&mut self, slot: usize, age: u64) {
        let (plan, v) = (&*self.plan, &mut self.voices[slot]);
        v.pass(plan, age);
        v.cells.lift(plan, &plan.noted, None);
    }
    /// A voice of this age plays `offset` frames after `place`. Puts the spare
    /// program where it has its settings, which are worked out anew if `tick`
    /// is set.
    pub fn turn(&mut self, slot: usize, age: u64, offset: usize, tick: bool, program: &Program) {
        if tick {
            let frame = self.frame(self.clock) + offset as i64;
            self.voices[slot].look(&self.plan, &self.tide, frame, age);
        }
        self.stand(slot, program);
    }
    fn stand(&mut self, slot: usize, program: &Program) {
        let shifts = &self.voices[slot].shifts;
        let all = self.seats.iter().zip(&self.rests);
        let all = all.map(|((i, spot, _), (_, rest))| (*spot, (rest + shifts[*i]).clamp(0., 1.)));
        self.spare.pose(program, &mut self.next, all);
    }
    /// The settings of the voice that was turned to last.
    pub fn program(&self) -> &Program {
        &self.spare
    }
    /// What single frames of a sound add to a voice on the next frames of its
    /// tick, `offset` after `place`. It is `phase` frames into the tick. False if
    /// there is nothing like that.
    pub fn rush(&self, slot: usize, offset: usize, phase: usize, out: &mut [Rush]) -> bool {
        if !self.rushed {
            return false;
        }
        let first = self.frame(self.clock) + offset as i64;
        out.fill(Rush::default());
        let all = quick(&self.plan).zip(&self.voices[slot].amounts);
        for ((_, lane, reach), [now, was]) in all {
            for (i, y) in out.iter_mut().enumerate() {
                let t = (phase + i + 1) as f32 / TICK as f32;
                let x = self.tide.waves.at(lane, first + i as i64) * (was + (now - was) * t);
                match reach {
                    Reach::Pitch => y.pitch += x * 2. * PITCH,
                    Reach::Cutoff => y.cutoff += x * OCTAVES,
                    // Around the level that the voice has anyway.
                    Reach::Level => y.level += x * LEVEL,
                    Reach::Pan => y.pan += x * 2.,
                    Reach::Position(o) => y.position[o as usize] += x,
                    Reach::Line => {}
                }
            }
        }
        for y in out {
            y.pitch = y.pitch.clamp(-PITCH, PITCH);
            y.level = y.level.max(0.);
        }
        true
    }
    /// Pitch in semitones, level and place that a voice has on top.
    pub fn whole(&self, slot: usize) -> [f32; 3] {
        let mut out = [0., 1., 0.];
        for (i, place) in &self.wholes {
            let shift = self.voices[slot].shifts[*i];
            match place {
                Place::Tune => out[0] = (shift * 2.).clamp(-1., 1.) * PITCH,
                Place::Gain => out[1] = ((0.5 + shift) * LEVEL).clamp(0., LEVEL),
                Place::Pan => out[2] = (shift * 2.).clamp(-1., 1.),
            }
        }
        out
    }
}

/// One note of an older instrument.
#[derive(Clone)]
pub struct Solo {
    /// Address of the plan it was made for.
    plan: usize,
    own: Own,
    note: Struck,
    fresh: bool,
    let_go: bool,
    /// How far its settings are moved on the last frame that was worked out.
    pub at: [f32; 5],
}
/// What the older instruments need for that.
#[derive(Clone)]
pub struct Older {
    plan: Arc<Plan>,
    tide: Arc<Tide>,
    seats: Vec<(usize, Tone)>,
}
impl Solo {
    /// Nothing about it was worked out yet.
    pub fn fresh(&self) -> bool {
        self.fresh
    }
    /// Its key has come up, and it does not know yet.
    pub fn holds(&self) -> bool {
        !self.let_go
    }
}
impl Older {
    pub fn new((plan, tide): &(Arc<Plan>, Arc<Tide>)) -> Option<Self> {
        let all = plan.targets.iter().enumerate();
        let seats: Vec<_> = all
            .filter_map(|(i, t)| match t.seat {
                Some(Seat::Tone(tone)) => Some((i, tone)),
                _ => None,
            })
            .collect();
        (!seats.is_empty()).then(|| Self {
            plan: plan.clone(),
            tide: tide.clone(),
            seats,
        })
    }
    /// Whether these are its modulators. They may be left from before an edit.
    pub fn serves(&self, s: &Solo) -> bool {
        s.own.shifts.len() == self.plan.targets.len() && s.plan == Arc::as_ptr(&self.plan) as usize
    }
    /// Modulators for a note, in the place of those of another one if there is
    /// one to spare.
    pub fn solo(&self, note: Struck, spare: Option<Box<Solo>>) -> Box<Solo> {
        if let Some(mut s) = spare.filter(|s| self.serves(s)) {
            s.own.reset();
            (s.note, s.fresh, s.let_go, s.at) = (note, true, false, [0.; 5]);
            return s;
        }
        Box::new(Solo {
            plan: Arc::as_ptr(&self.plan) as usize,
            own: Own::new(&self.plan),
            note,
            fresh: true,
            let_go: false,
            at: [0.; 5],
        })
    }
    /// How far each setting is moved for a note of this age at a performance
    /// frame, as a share of its range. Its key came up at age `gate`.
    pub fn look(&self, v: &mut Solo, frame: i64, age: u64, gate: u64) -> [f32; 5] {
        let (plan, tide) = (&*self.plan, &*self.tide);
        if std::mem::take(&mut v.fresh) {
            v.own
                .take(plan, tide, tide.near(frame.div_euclid(TICK as i64)));
            v.own.cells.strike(plan, &plan.noted, &v.note);
            v.own.tell(tide, frame - age as i64, v.note.key);
        }
        if age >= gate && !std::mem::replace(&mut v.let_go, true) {
            v.own.pass(plan, gate);
            v.own.cells.lift(plan, &plan.noted, None);
        }
        v.own.look(plan, tide, frame, age);
        let mut out = [0.; 5];
        for (i, tone) in &self.seats {
            out[*tone as usize] = v.own.shifts[*i];
        }
        out
    }
}
