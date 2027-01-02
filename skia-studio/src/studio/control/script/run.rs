// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries a script out. Every event has a number of steps and an amount of
//! memory that it may use, and is given up once it takes more. What happened
//! until then stays, and the next event starts afresh.
use crate::lang::{own, say};
use super::{
    super::{
        mapping::{self, Assembler, Grip},
        motors,
        places::{Aspect, Kind as Holds, Place, Spot},
        profile::Send,
    },
    device::{self, Move, Outlet, Point, To, Told},
    lang::*,
    tables::Func,
    Fault, Value, DEEPEST, LONGEST,
};
use crate::audio::exact::Exact;
use crate::session::{
    control::{Goal, Mapping, Reading, Signal, Source as From, Takeover},
    key, LiveMidi,
};
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::{Duration, Instant},
};

/// Steps of one event, and bytes it may ask for in all.
pub const STEPS: u32 = 100_000;
pub const BYTES: usize = 32 << 20;
/// Bytes that all variables together may keep.
pub const KEPT: usize = 4 << 20;
/// Calls and blocks within each other.
const DEPTH: u32 = 160;
const CALLS: u32 = 32;
const TIMERS: usize = 64;
/// Messages that one event may send.
const SENT: usize = 1024;
/// So many events that never end in so short a time, and the script is over.
pub const STRIKES: usize = 5;
pub const WITHIN: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_micros(33_333);

/// A number or a text in the path of a place.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Index {
    Num(i64),
    Text(Rc<str>),
}
/// Whatever is outside. An error is told with the line that asked.
pub trait World {
    /// None where there is no such track, device or pad now.
    fn read(&mut self, p: &'static Place, at: &[Index], a: Aspect) -> Result<Value, String>;
    fn write(
        &mut self,
        p: &'static Place,
        at: &[Index],
        a: Aspect,
        v: &Value,
    ) -> Result<(), String>;
    fn act(&mut self, p: &'static Place, at: &[Index], args: &[Value]) -> Result<(), String>;
}
/// What a script wants to be done elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// To the device, now.
    Bytes(Vec<u8>),
    /// To the device, after notes and clock.
    Later(Vec<u8>),
    Osc {
        to: Value,
        address: String,
        values: Vec<Value>,
    },
    Notify(String),
    Log(String),
}

/// State of one element of a control.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    value: f32,
    down: bool,
    pressure: f32,
    turned: Option<Instant>,
    /// The scope that has it for as long as it is down.
    owner: Option<usize>,
}
struct Timer {
    own: usize,
    args: Vec<Value>,
    due: Instant,
    every: Option<Duration>,
}
/// An element of something shown.
struct Lamp {
    outlet: Outlet,
    again: Option<Duration>,
    told: Option<(Told, Instant)>,
    /// Set by hand.
    own: Option<Value>,
}
/// Where the elements of a line are: all, or one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    All,
    One(usize),
}
impl Reach {
    fn has(self, at: usize) -> bool {
        match self {
            Self::All => true,
            Self::One(i) => i == at,
        }
    }
    fn each(self, count: usize) -> std::ops::Range<usize> {
        match self {
            Self::All => 0..count.max(1),
            Self::One(i) => i..i + 1,
        }
    }
}
/// `Which` of every line of a scope, worked out.
#[derive(Default)]
struct Reaches {
    binds: Vec<Reach>,
    rules: Vec<Reach>,
    handlers: Vec<Reach>,
}

/// A script at work.
pub struct Script {
    pub program: Rc<Program>,
    globals: Vec<Value>,
    assembler: Assembler,
    points: Vec<Point>,
    messages: Vec<(usize, Vec<Option<u8>>)>,
    held: Vec<Vec<Held>>,
    lamps: Vec<Vec<Lamp>>,
    reaches: Vec<Reaches>,
    grips: HashMap<(usize, usize, usize), Grip>,
    mode: Option<usize>,
    /// The page of each scope that has some.
    pages: BTreeMap<usize, usize>,
    timers: Vec<Timer>,
    /// Last values of `on change`, by scope, line and element.
    seen: HashMap<(usize, usize, usize), Value>,
    began: Instant,
    now: Instant,
    ticked: Option<Instant>,
    seed: u64,
    strikes: Vec<Instant>,
    /// It ran away too often and does nothing any more.
    pub over: bool,
    pub effects: Vec<Effect>,
    pub faults: Vec<Fault>,
}
enum Flow {
    On,
    Break,
    Continue,
    Return(Value),
}
type Res<T> = Result<T, Fault>;

/// One event being carried out.
struct Run<'a> {
    s: &'a mut Script,
    p: Rc<Program>,
    w: &'a mut dyn World,
    steps: u32,
    bytes: usize,
    depth: u32,
    calls: u32,
    /// Where it is now, for errors.
    line: u32,
}
/// There is nothing outside while a script is loaded.
struct Nowhere;
impl World for Nowhere {
    fn read(&mut self, _: &'static Place, _: &[Index], _: Aspect) -> Result<Value, String> {
        Err(say("The program can only be asked in handlers, functions and rules").into())
    }
    fn write(
        &mut self,
        p: &'static Place,
        at: &[Index],
        a: Aspect,
        _: &Value,
    ) -> Result<(), String> {
        self.read(p, at, a).map(|_| ())
    }
    fn act(&mut self, p: &'static Place, at: &[Index], _: &[Value]) -> Result<(), String> {
        self.read(p, at, Aspect::Value).map(|_| ())
    }
}

impl Script {
    /// Read a script and get it ready, with values for its settings.
    #[cfg(test)]
    pub fn load(text: &str, chosen: &BTreeMap<String, Value>) -> Res<Self> {
        Self::new(read(text)?, chosen)
    }
    pub fn new(program: Rc<Program>, chosen: &BTreeMap<String, Value>) -> Res<Self> {
        let now = Instant::now();
        let mut s = Self {
            globals: vec![Value::None; program.globals.len()],
            assembler: Assembler::default(),
            points: vec![],
            messages: vec![],
            held: vec![],
            lamps: vec![],
            reaches: vec![],
            grips: HashMap::new(),
            mode: program.modes().next().map(|m| m.0),
            pages: BTreeMap::new(),
            timers: vec![],
            seen: HashMap::new(),
            began: now,
            now,
            ticked: None,
            seed: 0x9e37_79b9_7f4a_7c15,
            strikes: vec![],
            over: false,
            effects: vec![],
            faults: vec![],
            program: program.clone(),
        };
        for set in &program.settings {
            let v = chosen.get(&set.name).filter(|v| set.fits(v));
            s.globals[set.slot] = v.unwrap_or(&set.first).clone();
        }
        for i in 0..program.scopes.len() {
            if let Some(first) = program.pages(i).next() {
                s.pages.insert(i, first.0);
            }
        }
        for c in &program.controls {
            s.held.push(vec![Held::default(); c.count.max(1)]);
        }
        let mut nowhere = Nowhere;
        let mut r = s.run(&mut nowhere);
        for (slot, e) in &program.first {
            let v = r.eval(e, &mut [])?;
            r.s.globals[*slot] = v;
        }
        drop(r);
        s.wire()?;
        for (i, c) in program.controls.iter().enumerate() {
            if let Source::Sysex(text) = &c.source {
                let p = super::pattern(text).map_err(|e| Fault::new(c.line, e))?;
                s.messages.push((i, p));
            }
        }
        s.kept()?;
        // What was said while loading goes nowhere.
        s.effects.clear();
        Ok(s)
    }
    /// Work out which message is which control. Nothing changes if that fails.
    fn wire(&mut self) -> Res<()> {
        let mut nowhere = Nowhere;
        let mut r = self.run(&mut nowhere);
        let points = r.points()?;
        let mut lamps = r.lamps(&points)?;
        let reaches = r.reaches()?;
        drop(r);
        // What was set by hand stays, and so does what the device shows if it
        // is told the same way.
        for (new, old) in lamps
            .iter_mut()
            .flatten()
            .zip(self.lamps.iter_mut().flatten())
        {
            new.own = old.own.take();
            if new.outlet == old.outlet {
                new.told = old.told.take();
            }
        }
        (self.points, self.lamps, self.reaches) = (points, lamps, reaches);
        Ok(())
    }
    fn run<'a>(&'a mut self, w: &'a mut dyn World) -> Run<'a> {
        Run {
            p: self.program.clone(),
            s: self,
            w,
            steps: STEPS,
            bytes: BYTES,
            depth: 0,
            calls: 0,
            line: 0,
        }
    }
    fn kept(&self) -> Res<()> {
        let mut sum = 0;
        for (i, v) in self.globals.iter().enumerate() {
            sum += v.size(KEPT);
            if sum > KEPT {
                let name = &self.program.globals[i];
                return Err(Fault::new(
                    1,
                    told!("The variables hold too much, {name} above all", name),
                ));
            }
        }
        Ok(())
    }
    /// Carry something out and note what went wrong.
    fn event(&mut self, w: &mut dyn World, f: impl FnOnce(&mut Run<'_>) -> Res<()>) {
        if self.over {
            return;
        }
        let mut r = self.run(w);
        let done = f(&mut r);
        if let Err(e) = done {
            self.fail(e);
        }
        if let Err(e) = self.kept() {
            // Whatever grew has to go, or every event after this fails too.
            for v in &mut self.globals {
                if v.size(KEPT) > KEPT / 16 {
                    *v = Value::None;
                }
            }
            self.fail(e);
        }
    }
    fn fail(&mut self, e: Fault) {
        if e.runaway {
            let now = self.now;
            self.strikes
                .retain(|t| now.saturating_duration_since(*t) < WITHIN);
            self.strikes.push(now);
            self.over = self.strikes.len() >= STRIKES;
        }
        if self.faults.len() < 64 {
            self.faults.push(e);
        }
        if self.over {
            self.faults.push(Fault::new(
                self.faults.last().map_or(1, |f| f.line),
                "The script never came to an end and was stopped. Load it again once it is mended",
            ));
        }
    }

    // ---------------------------------------------------------------- events

    pub fn start(&mut self, w: &mut dyn World, now: Instant) {
        (self.now, self.began) = (now, now);
        self.on(w, &Event::Start, &[]);
        if let Some(m) = self.mode {
            self.on(w, &Event::Mode(m, true), &[]);
        }
        // What is there now is no change.
        self.watches(w, false);
    }
    /// The last words, and every light out.
    pub fn stop(&mut self, w: &mut dyn World) {
        self.on(w, &Event::Stop, &[]);
        let program = self.program.clone();
        for (i, row) in self.lamps.iter_mut().enumerate() {
            let colors = program.shown[i].colors.map(|c| &program.colors[c]);
            for l in row.iter_mut() {
                let lit = l.told.take().is_some();
                if lit && l.outlet.kind != Shows::Motor {
                    if let Ok(t) = l.outlet.tell(&Value::None, colors) {
                        self.effects.push(Effect::Later(t.bytes));
                    }
                }
            }
        }
        self.over = true;
    }
    /// The same where there is no program to look at any more.
    pub fn leave(&mut self) {
        self.stop(&mut Nowhere);
        self.faults.clear();
    }
    /// Handlers of an event that no control is part of.
    fn on(&mut self, w: &mut dyn World, event: &Event, args: &[Value]) {
        let p = self.program.clone();
        for scope in self.active(w) {
            for h in p.scopes[scope]
                .handlers
                .iter()
                .filter(|h| h.event == *event)
            {
                self.event(w, |r| r.handle(&h.body, args));
            }
        }
    }
    /// The scopes that hold now, the first to be asked first.
    fn active(&mut self, w: &mut dyn World) -> Vec<usize> {
        let p = self.program.clone();
        let page = |s: &Self, i: usize| s.pages.get(&i).copied();
        let mut all = vec![];
        if let Some(m) = self.mode {
            all.extend(page(self, m));
            all.push(m);
        }
        all.extend(page(self, 0));
        all.push(0);
        let mut layers = vec![];
        for (i, s) in p.scopes.iter().enumerate().rev() {
            let Belongs::Layer(when) = &s.when else {
                continue;
            };
            if !all.contains(&s.within) {
                continue;
            }
            let mut on = false;
            self.event(w, |r| {
                on = r.eval(when, &mut [])?.yes();
                Ok(())
            });
            if on {
                layers.push(i);
            }
        }
        layers.extend(all);
        layers
    }
    /// Whether a scope says anything about an element.
    fn says(&self, scope: usize, control: usize, at: usize) -> bool {
        let (s, r) = (&self.program.scopes[scope], &self.reaches[scope]);
        let bound = s.binds.iter().zip(&r.binds);
        let mut bound = bound.filter(|(b, w)| b.control == control && w.has(at));
        let told = s.handlers.iter().zip(&r.handlers);
        let mut told =
            told.filter(|(h, w)| h.control.as_ref().is_some_and(|c| c.0 == control) && w.has(at));
        bound.next().is_some() || told.next().is_some()
    }
    /// A message of the device. True if it belongs to the script.
    pub fn hear(&mut self, m: LiveMidi, w: &mut dyn World, at: Instant) -> bool {
        self.now = at;
        let mut parts = std::mem::take(&mut self.assembler);
        let moves = self.moves(m, &mut parts);
        self.assembler = parts;
        let mut used = false;
        for i in 0..self.points.len() {
            let p = self.points[i];
            let held = &mut self.held[p.control][p.at];
            let mut found = p.lean(m).map(Move::Lean);
            for x in &moves {
                found = found.or(p.hear(x, at, &mut held.turned));
            }
            if let Some(m) = found {
                used |= self.moved(&p, m, w);
            }
        }
        used
    }
    /// Whether a message of the device turns nothing but knobs of the user's,
    /// with the modes and pages that are on now.
    pub fn turns_free(&mut self, m: LiveMidi, w: &mut dyn World, at: Instant) -> bool {
        let moves = self.moves(m, &mut self.assembler.clone());
        let mut free = false;
        for i in 0..self.points.len() {
            let p = self.points[i];
            let mut turned = self.held[p.control][p.at].turned;
            if !moves.iter().any(|x| p.hear(x, at, &mut turned).is_some()) {
                continue;
            }
            let all = self.active(w);
            let scope = all.into_iter().find(|s| self.says(*s, p.control, p.at));
            let Some(scope) = scope else {
                continue;
            };
            let binds = self.program.scopes[scope].binds.iter();
            for (b, which) in binds.zip(&self.reaches[scope].binds) {
                if b.control == p.control && which.has(p.at) {
                    if !matches!(b.to.place.spot, Spot::User(_)) {
                        return false;
                    }
                    free = true;
                }
            }
        }
        free
    }
    /// What a message means, together with those before it.
    fn moves(&self, m: LiveMidi, parts: &mut mapping::Assembler) -> Vec<mapping::Move> {
        let mut moves = vec![];
        // Four controllers choose the long number that others belong to. For a
        // script without long numbers they are buttons like the rest.
        let long = self
            .points
            .iter()
            .any(|p| matches!(p.signal, Signal::Nrpn(_)));
        match m {
            LiveMidi::Control {
                channel,
                control: control @ 98..=101,
                value,
            } if !long => moves.push(mapping::Move {
                channel: channel & 15,
                signal: Signal::Cc(control),
                value: mapping::Value::At(value.min(127) as f32 / 127., Some(value.min(127))),
            }),
            m => parts.feed(m, |x| moves.push(x)),
        }
        moves
    }
    /// An exclusive message. True if it belongs to the script.
    pub fn exclusive(&mut self, bytes: &[u8], w: &mut dyn World, at: Instant) -> bool {
        self.now = at;
        let mine = self.messages.iter().filter(|m| super::fits(&m.1, bytes));
        let mine: Vec<usize> = mine.map(|m| m.0).collect();
        for control in &mine {
            let list = bytes.iter().map(|b| Value::Num(*b as f64)).collect();
            let list = Value::list(list).unwrap_or_default();
            self.tell(w, *control, 0, &Event::Received, list);
        }
        !mine.is_empty()
    }
    /// Give an event to the handlers and bindings of the scope that has the
    /// control.
    fn tell(&mut self, w: &mut dyn World, control: usize, at: usize, e: &Event, v: Value) -> bool {
        let kept = matches!(e, Event::Released | Event::Leaned);
        let owner = self.held[control][at].owner.filter(|_| kept);
        let scope = match owner {
            Some(s) => Some(s),
            None => {
                let all = self.active(w);
                all.into_iter().find(|s| self.says(*s, control, at))
            }
        };
        match e {
            Event::Pressed => self.held[control][at].owner = scope,
            Event::Released => self.held[control][at].owner = None,
            _ => {}
        }
        let Some(scope) = scope else {
            return false;
        };
        let p = self.program.clone();
        let s = &p.scopes[scope];
        let args = [Value::from(at + 1), v.clone()];
        let takes = if *e == Event::Released { 1 } else { 2 };
        for (n, b) in s.binds.iter().enumerate() {
            if b.control == control && self.reaches[scope].binds[n].has(at) {
                self.event(w, |r| r.tie(scope, n, at, e, &v));
            }
        }
        for (n, h) in s.handlers.iter().enumerate() {
            let mine = h.control.as_ref().is_some_and(|c| c.0 == control);
            if mine && h.event == *e && self.reaches[scope].handlers[n].has(at) {
                self.event(w, |r| r.handle(&h.body, &args[..takes]));
            }
        }
        true
    }
    fn moved(&mut self, p: &Point, m: Move, w: &mut dyn World) -> bool {
        let button = matches!(p.kind, Kind::Button | Kind::Pad | Kind::Touch);
        let held = &mut self.held[p.control][p.at];
        let (event, v) = match m {
            Move::By(n) => (Event::Turned, n as f64),
            Move::Lean(x) => {
                held.pressure = x;
                if !held.down {
                    // Pressure of the channel belongs to the pads that are down.
                    return false;
                }
                (Event::Leaned, Value::from(x).num().unwrap_or(0.))
            }
            Move::At(x) => {
                held.value = x;
                let v = Value::from(x).num().unwrap_or(0.);
                if !button {
                    self.follow(p.control, p.at, x);
                    (Event::Moved, v)
                } else if x > 0. {
                    held.down = true;
                    (Event::Pressed, v)
                } else {
                    if !held.down {
                        return held.owner.is_some();
                    }
                    (held.down, held.pressure) = (false, 0.);
                    (Event::Released, 0.)
                }
            }
        };
        self.tell(w, p.control, p.at, &event, v.into())
    }
    /// A fader that was moved stands where it says, and is not sent there.
    fn follow(&mut self, control: usize, at: usize, x: f32) {
        let now = self.now;
        for (s, row) in self.program.shown.iter().zip(&mut self.lamps) {
            if s.control != Some(control) || s.kind != Shows::Motor || s.source.is_some() {
                continue;
            }
            let l = &mut row[at];
            let raw = l.outlet.low + (l.outlet.high - l.outlet.low) * x as f64;
            let told = Told {
                raw: raw.round() as u16,
                bytes: vec![],
            };
            l.told = Some((told, now));
        }
    }
    /// One of its settings was changed.
    pub fn set(&mut self, name: &str, v: &Value, w: &mut dyn World) {
        let p = self.program.clone();
        let Some(s) = p.settings.iter().find(|s| s.name == name && s.fits(v)) else {
            return;
        };
        let old = std::mem::replace(&mut self.globals[s.slot], v.clone());
        // Numbers of controls may be worked out from it.
        if let Err(e) = self.wire() {
            self.globals[s.slot] = old;
            self.fail(e);
            return;
        }
        self.on(w, &Event::Setting, &[]);
    }
    /// A network message from somewhere that is allowed.
    pub fn osc(
        &mut self,
        address: &str,
        values: &[Value],
        w: &mut dyn World,
        now: Instant,
    ) -> bool {
        self.now = now;
        let p = self.program.clone();
        let mut used = false;
        let list = Value::list(values.to_vec()).unwrap_or_default();
        for h in &p.scopes[0].handlers {
            let Event::Osc(pattern) = &h.event else {
                continue;
            };
            if super::super::net::osc::fits(pattern, address) {
                used = true;
                self.event(w, |r| r.handle(&h.body, &[address.into(), list.clone()]));
            }
        }
        used
    }
    /// Timers, changes in the program, and what the device shows.
    pub fn tick(&mut self, w: &mut dyn World, now: Instant) {
        self.now = now;
        let mut i = 0;
        // Those that are made meanwhile wait for the next time.
        let count = self.timers.len();
        let mut done = 0;
        while i < self.timers.len() && done < count {
            done += 1;
            if self.timers[i].due > now {
                i += 1;
                continue;
            }
            let own = self.timers[i].own;
            let args = self.timers[i].args.clone();
            match self.timers[i].every {
                Some(gap) => {
                    // Whatever was missed is not made up for.
                    let next = self.timers[i].due + gap;
                    self.timers[i].due = next.max(now);
                    i += 1;
                }
                None => {
                    self.timers.remove(i);
                }
            }
            let p = self.program.clone();
            self.event(w, |r| r.handle(&p.own[own].body, &args));
            i = i.min(self.timers.len());
        }
        if self
            .ticked
            .is_none_or(|t| now.saturating_duration_since(t) >= TICK)
        {
            let late = self.ticked.map_or(now, |t| t + TICK);
            // Keep to thirty a second, unless it fell behind.
            self.ticked = Some(if now.saturating_duration_since(late) > TICK {
                now
            } else {
                late
            });
            self.on(w, &Event::Tick, &[]);
        }
        self.watches(w, true);
        self.show(w);
    }
    fn watches(&mut self, w: &mut dyn World, tell: bool) {
        let p = self.program.clone();
        for scope in self.active(w) {
            for (n, x) in p.scopes[scope].watches.iter().enumerate() {
                for at in 0..x.count.max(1) {
                    if self.over {
                        return;
                    }
                    let index = Value::from(at + 1);
                    let mut v = None;
                    self.event(w, |r| {
                        let mut room = [index.clone(), Value::None];
                        v = Some(r.eval(&x.value, &mut room)?);
                        Ok(())
                    });
                    let Some(v) = v else { continue };
                    let old = self.seen.insert((scope, n, at), v.clone());
                    if tell && old.is_some_and(|old| old != v) {
                        self.event(w, |r| r.handle(&x.body, &[index, v]));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ show

    /// Tell the device whatever is not what it was.
    fn show(&mut self, w: &mut dyn World) {
        let p = self.program.clone();
        let mut want: Vec<Vec<Option<Value>>> =
            self.lamps.iter().map(|row| vec![None; row.len()]).collect();
        for scope in self.active(w) {
            for (n, rule) in p.scopes[scope].rules.iter().enumerate() {
                let reach = self.reaches[scope].rules[n];
                for at in reach.each(want[rule.shown].len()) {
                    if self.over || want[rule.shown][at].is_some() {
                        continue;
                    }
                    let mut v = Value::None;
                    self.event(w, |r| {
                        v = r.eval(&rule.value, &mut [Value::from(at + 1)])?;
                        Ok(())
                    });
                    want[rule.shown][at] = Some(v);
                }
            }
            for (n, b) in p.scopes[scope].binds.iter().enumerate() {
                let reach = self.reaches[scope].binds[n];
                for (i, s) in p.shown.iter().enumerate() {
                    if s.control != Some(b.control) {
                        continue;
                    }
                    for at in reach.each(want[i].len()) {
                        if self.over || want[i][at].is_some() {
                            continue;
                        }
                        let mut v = Value::None;
                        self.event(w, |r| {
                            v = r.shown(b, at)?;
                            Ok(())
                        });
                        want[i][at] = Some(v);
                    }
                }
            }
        }
        if self.over {
            return;
        }
        let now = self.now;
        for (i, row) in want.into_iter().enumerate() {
            let s = &p.shown[i];
            let colors = s.colors.map(|c| &p.colors[c]);
            for (at, v) in row.into_iter().enumerate() {
                let touched = s.touch.is_some_and(|t| self.held[t][at].down);
                let l = &mut self.lamps[i][at];
                let v = v.or_else(|| l.own.clone()).unwrap_or_default();
                let motor = l.outlet.kind == Shows::Motor;
                if motor && (touched || matches!(v, Value::None)) {
                    continue;
                }
                let t = match l.outlet.tell(&v, colors) {
                    Ok(t) => t,
                    Err(e) => {
                        let fault = Fault::new(s.line, e);
                        self.fail(fault);
                        continue;
                    }
                };
                // Motors that stand a hair beside are left in peace.
                let near = if l.outlet.to.wide() { 16 } else { 1 };
                let known = l.told.as_ref().is_some_and(|(old, when)| {
                    let same = if motor {
                        old.raw.abs_diff(t.raw) < near
                    } else {
                        old.bytes == t.bytes
                    };
                    let again = l.again.filter(|_| t.raw > 0);
                    same && again.is_none_or(|a| now.saturating_duration_since(*when) < a)
                });
                if !known {
                    self.effects.push(Effect::Later(t.bytes.clone()));
                    l.told = Some((t, now));
                }
            }
        }
    }
}

// ------------------------------------------------------------------ carry out

fn mapped(b: &Bind, takeover: Takeover, reading: Reading) -> Mapping {
    let from = From {
        port: String::new(),
        channel: None,
        signal: Signal::Cc(0),
    };
    let mut m = Mapping::new(from, Goal::Master);
    (m.takeover, m.reading, m.invert) = (b.takeover.unwrap_or(takeover), reading, b.invert);
    if let Some((low, high)) = b.part {
        (m.low, m.high) = (low, high);
    }
    m
}
impl Run<'_> {
    fn bad<T>(&self, text: impl Into<crate::lang::Said>) -> Res<T> {
        Err(Fault::new(self.line, text))
    }
    fn step(&mut self, n: usize) -> Res<()> {
        let n = n.min(u32::MAX as usize) as u32;
        if self.steps < n {
            self.steps = 0;
            return Err(Fault {
                line: self.line,
                text: told!("This never came to an end within {steps} steps and was given up", steps = STEPS),
                runaway: true,
            });
        }
        self.steps -= n;
        Ok(())
    }
    /// Pay for memory.
    fn take(&mut self, n: usize) -> Res<()> {
        if self.bytes < n {
            self.bytes = 0;
            return Err(Fault {
                line: self.line,
                text: say("This takes too much memory and was given up").into(),
                runaway: true,
            });
        }
        self.bytes -= n;
        self.step(n / 256)
    }
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > DEPTH {
            return self.bad("This goes too deep");
        }
        Ok(())
    }

    // --------------------------------------------------------------- loading

    /// A whole number for each element, worked out once.
    fn fixed(&mut self, e: &Expr, at: usize, low: i64, high: i64, what: &'static str) -> Res<i64> {
        self.line = e.line;
        let v = self.eval(e, &mut [Value::from(at + 1)])?;
        let n = v.num().filter(|n| n.fract() == 0.).map(|n| n as i64);
        match n.filter(|n| (low..=high).contains(n)) {
            Some(n) => Ok(n),
            None => self.bad(told!("{what} goes from {low} to {high}, and number {other} would be {third}", what, low, high, other = at + 1, third = v.show())),
        }
    }
    fn channel(&mut self, e: &Option<Expr>, at: usize) -> Res<Option<u8>> {
        let Some(e) = e else { return Ok(None) };
        let n = self.fixed(e, at, 1, 16, "A channel")?;
        Ok(Some(n as u8 - 1))
    }
    fn signal(&mut self, s: &Source, at: usize) -> Res<Option<Signal>> {
        Ok(Some(match s {
            Source::Cc(e) => Signal::Cc(self.fixed(e, at, 0, 119, "A controller")? as u8),
            Source::Fine(e) => Signal::Fine(self.fixed(e, at, 0, 31, "The first of a pair")? as u8),
            Source::Note(e) => Signal::Note(self.fixed(e, at, 0, 127, "A key")? as u8),
            Source::Nrpn(e) => Signal::Nrpn(self.fixed(e, at, 0, 16383, "A long number")? as u16),
            Source::Bend => Signal::Bend,
            Source::Pressure => Signal::Pressure,
            Source::Sysex(_) => return Ok(None),
        }))
    }
    fn points(&mut self) -> Res<Vec<Point>> {
        let p = self.p.clone();
        let mut out = vec![];
        for (control, c) in p.controls.iter().enumerate() {
            for at in 0..c.count.max(1) {
                self.steps = STEPS;
                self.line = c.line;
                let Some(signal) = self.signal(&c.source, at)? else {
                    break;
                };
                let channel = self.channel(&c.channel, at)?;
                self.line = c.line;
                out.push(Point {
                    control,
                    at,
                    channel,
                    signal,
                    kind: c.kind,
                    reading: c.reading,
                    accel: c.accel,
                    pressure: c.pressure,
                });
            }
        }
        // Two that mean the same message would both move at once.
        for (i, a) in out.iter().enumerate() {
            let same = |b: &&Point| {
                a.signal == b.signal
                    && (a.channel == b.channel || a.channel.is_none() || b.channel.is_none())
            };
            if let Some(b) = out[..i].iter().find(same) {
                let name = |p: &Point| self.p.controls[p.control].name.clone();
                self.line = self.p.controls[a.control].line;
                return self.bad(told!("{what} {other} sends the same as {third} {fourth}: {fifth}", what = name(a), other = a.at + 1, third = name(b), fourth = b.at + 1, fifth = a.signal.name()));
            }
        }
        Ok(out)
    }
    fn lamps(&mut self, points: &[Point]) -> Res<Vec<Vec<Lamp>>> {
        let p = self.p.clone();
        let mut out = vec![];
        for s in &p.shown {
            let mut row = vec![];
            for at in 0..s.count.max(1) {
                self.steps = STEPS;
                self.line = s.line;
                let channel = self.channel(&s.channel, at)?;
                let to = match &s.source {
                    Some(Source::Sysex(text)) => {
                        let all = device::template(text);
                        To::Bytes(all.map_err(|e| Fault::new(s.line, e))?)
                    }
                    Some(source) => {
                        let signal = self.signal(source, at)?.expect("no exclusive message");
                        To::Signal(Send { signal, channel })
                    }
                    None => {
                        let mine = |x: &&Point| s.control == Some(x.control) && x.at == at;
                        let x = points.iter().find(mine).expect("a control has its points");
                        To::Signal(Send {
                            signal: x.signal,
                            channel: channel.or(x.channel),
                        })
                    }
                };
                let most = if to.wide() { 16383 } else { 127 };
                let (low, high) = match &s.values {
                    Some((a, b)) => (
                        self.fixed(a, at, 0, most, "A value")?,
                        self.fixed(b, at, 0, most, "A value")?,
                    ),
                    None => (0, most),
                };
                let rest = match &s.rest {
                    Some(e) => self.fixed(e, at, 0, most, "A value")?,
                    None => 0,
                };
                let place = match &s.at {
                    Some(e) => self.fixed(e, at, 0, 127, "at")?,
                    None => at as i64,
                };
                row.push(Lamp {
                    outlet: Outlet {
                        kind: s.kind,
                        to,
                        low: low as f64,
                        high: high as f64,
                        rest: rest as f64,
                        at: place as u8,
                        index: at as u8,
                        width: s.width,
                    },
                    again: s.again.map(|ms| Duration::from_millis(ms.into())),
                    told: None,
                    own: None,
                });
            }
            out.push(row);
        }
        Ok(out)
    }
    fn reaches(&mut self) -> Res<Vec<Reaches>> {
        let p = self.p.clone();
        let mut out = vec![];
        for s in &p.scopes {
            let mut mine = Reaches::default();
            for b in &s.binds {
                mine.binds
                    .push(self.reach(&b.which, p.controls[b.control].count)?);
            }
            for r in &s.rules {
                mine.rules
                    .push(self.reach(&r.which, p.shown[r.shown].count)?);
            }
            for h in &s.handlers {
                mine.handlers.push(match &h.control {
                    Some((i, w)) => self.reach(w, p.controls[*i].count)?,
                    None => Reach::All,
                });
            }
            out.push(mine);
        }
        Ok(out)
    }
    fn reach(&mut self, w: &Which, count: usize) -> Res<Reach> {
        Ok(match w {
            Which::Single | Which::Each => Reach::All,
            Which::One(e) => {
                let n = self.fixed(e, 0, 1, count as i64, "The number of a control")?;
                Reach::One(n as usize - 1)
            }
        })
    }

    // -------------------------------------------------------------- bindings

    fn path(&mut self, p: &Path, room: &mut [Value]) -> Res<Vec<Index>> {
        let mut out = Vec::with_capacity(p.at.len());
        for e in &p.at {
            let v = self.eval(e, room)?;
            self.line = e.line;
            out.push(match v {
                Value::Num(n) if n.fract() == 0. && n.abs() < 1e15 => Index::Num(n as i64),
                Value::Text(t) => Index::Text(t),
                v => return self.bad(told!("A {what} is no number of a place", what = v.kind())),
            });
        }
        Ok(out)
    }
    fn read(&mut self, p: &Path, at: &[Index], a: Aspect) -> Res<Value> {
        self.step(8)?;
        let v = self.w.read(p.place, at, a);
        v.or_else(|e| self.bad(e))
    }
    fn write(&mut self, p: &Path, at: &[Index], a: Aspect, v: &Value) -> Res<()> {
        self.step(20)?;
        let done = self.w.write(p.place, at, a, v);
        done.or_else(|e| self.bad(e))
    }
    /// What a binding does with an event.
    fn tie(&mut self, scope: usize, n: usize, at: usize, e: &Event, v: &Value) -> Res<()> {
        let p = self.p.clone();
        let b = &p.scopes[scope].binds[n];
        let c = &p.controls[b.control];
        self.line = b.line;
        let mut room = [Value::from(at + 1)];
        let to = self.path(&b.to, &mut room)?;
        self.line = b.line;
        let x = v.num().unwrap_or(0.);
        let button = matches!(c.kind, Kind::Button | Kind::Pad | Kind::Touch);
        if *e == Event::Leaned {
            return Ok(());
        }
        if b.to.aspect == Aspect::Touch {
            let down = *e == Event::Pressed;
            return self.write(&b.to, &to, Aspect::Touch, &down.into());
        }
        match b.to.place.kind {
            Holds::Action(_) => {
                if *e == Event::Pressed {
                    self.step(20)?;
                    let done = self.w.act(b.to.place, &to, &[]);
                    return done.or_else(|e| self.bad(e));
                }
                Ok(())
            }
            Holds::Gate => self.write(&b.to, &to, Aspect::Value, &x.into()),
            Holds::Switch => {
                let now = self.read(&b.to, &to, Aspect::Value)?;
                if matches!(now, Value::None) {
                    return Ok(());
                }
                let want = match e {
                    Event::Turned => x > 0.,
                    Event::Moved => x > 0.5,
                    _ if b.hold => x > 0.,
                    Event::Pressed => !now.yes(),
                    _ => return Ok(()),
                };
                if (want != b.invert) == now.yes() && (b.hold || !button) {
                    return Ok(());
                }
                // Changing sides has no other way round.
                let want = want != (b.invert && (b.hold || !button));
                self.write(&b.to, &to, Aspect::Value, &want.into())
            }
            Holds::Setting | Holds::Number(..) => self.turn(scope, n, at, e, x, &to),
            Holds::Text | Holds::Color => Ok(()),
        }
    }
    /// A number that a control moves.
    fn turn(
        &mut self,
        scope: usize,
        n: usize,
        at: usize,
        e: &Event,
        x: f64,
        to: &[Index],
    ) -> Res<()> {
        let p = self.p.clone();
        let b = &p.scopes[scope].binds[n];
        let c = &p.controls[b.control];
        let Some(now) = self.read(&b.to, to, Aspect::Value)?.num() else {
            // Nothing is there. The control may be of use again later.
            return Ok(());
        };
        let (low, high, whole, steps) = match b.to.place.kind {
            Holds::Number(a, z, whole) => (a, z, whole, 0),
            _ => {
                let n = self.read(&b.to, to, Aspect::Steps)?.num().unwrap_or(0.);
                (0., 1., false, n as u32)
            }
        };
        let span = high - low;
        if *e == Event::Turned {
            let by = if b.invert { -x } else { x };
            let step = match &b.step {
                Some(e) => self.count(e, &mut [Value::from(at + 1)])?,
                None => 1.,
            };
            let one = match b.to.place.kind {
                Holds::Number(..) => step,
                // Speed must not skip a choice.
                _ if steps > 0 => step / steps as f64 / if by != 0. { by.abs() } else { 1. },
                _ => step / 128.,
            };
            let (a, z) = b.part.map_or((low, high), |(a, z)| {
                let (a, z) = (a.min(z) as f64, a.max(z) as f64);
                (low + span * a, low + span * z)
            });
            let v = (now + by * one).clamp(a, z);
            let v = if whole { v.round() } else { v };
            return self.write(&b.to, to, Aspect::Value, &v.into());
        }
        let reading = match c.kind {
            Kind::Knob | Kind::Fader | Kind::Strip => Reading::Absolute,
            _ if b.hold => Reading::Hold,
            _ => Reading::Toggle,
        };
        let m = mapped(b, c.takeover, reading);
        let place = if b.taper {
            motors::volume(x as f32)
        } else {
            x as f32
        };
        let norm = ((now - low) / span) as f32;
        let value = mapping::Value::At(place, None);
        let grip = self.s.grips.entry((scope, n, at)).or_default();
        let Some(v) = grip.turn(&m, value, norm, steps) else {
            return Ok(());
        };
        let v = low + v as f64 * span;
        let v = if whole { v.round() } else { v };
        self.write(&b.to, to, Aspect::Value, &v.into())
    }
    /// What the control of a binding shows of its place.
    fn shown(&mut self, b: &Bind, at: usize) -> Res<Value> {
        self.line = b.line;
        let mut room = [Value::from(at + 1)];
        let to = self.path(&b.to, &mut room)?;
        self.line = b.line;
        if matches!(b.to.place.kind, Holds::Action(_) | Holds::Gate) {
            return Ok(Value::None);
        }
        let v = self.read(&b.to, &to, b.to.aspect)?;
        let (low, high) = match b.to.place.kind {
            Holds::Number(a, z, _) => (a, z),
            _ => (0., 1.),
        };
        Ok(match v {
            Value::Bool(on) => (on != b.invert).into(),
            Value::Num(n) => {
                let m = mapped(b, Takeover::Jump, Reading::Absolute);
                let x = m.position(((n - low) / (high - low)) as f32);
                Value::from(if b.taper { motors::position(x) } else { x })
            }
            v => v,
        })
    }

    // ------------------------------------------------------------ statements

    fn handle(&mut self, body: &Body, args: &[Value]) -> Res<()> {
        self.body(body, args).map(|_| ())
    }
    fn body(&mut self, body: &Body, args: &[Value]) -> Res<Value> {
        let mut room = vec![Value::None; body.slots.max(body.takes).max(args.len())];
        room[..args.len()].clone_from_slice(args);
        self.take(room.len() * 16)?;
        match self.block(&body.block, &mut room)? {
            Flow::Return(v) => Ok(v),
            _ => Ok(Value::None),
        }
    }
    fn block(&mut self, all: &Block, room: &mut [Value]) -> Res<Flow> {
        self.deeper()?;
        for s in all {
            self.line = s.line;
            self.step(1)?;
            match self.statement(&s.st, s.line, room)? {
                Flow::On => {}
                other => {
                    self.depth -= 1;
                    return Ok(other);
                }
            }
        }
        self.depth -= 1;
        Ok(Flow::On)
    }
    fn count(&mut self, e: &Expr, room: &mut [Value]) -> Res<f64> {
        let v = self.eval(e, room)?;
        self.line = e.line;
        v.num().map_or_else(
            || self.bad(told!("Expected a number and got {what}", what = said(&v))),
            Ok,
        )
    }
    fn statement(&mut self, st: &St, line: u32, room: &mut [Value]) -> Res<Flow> {
        /// One round of a loop. True goes on.
        fn round(f: Flow) -> Result<bool, Flow> {
            match f {
                Flow::On | Flow::Continue => Ok(true),
                Flow::Break => Ok(false),
                other => Err(other),
            }
        }
        match st {
            St::Set(to, op, e) => {
                let mut v = self.eval(e, room)?;
                if let Some(op) = op {
                    let old = self.current(to, room)?;
                    self.line = line;
                    v = self.sum(*op, old, v)?;
                }
                self.line = line;
                self.give(to, v, room)?;
            }
            St::If(all, other) => {
                for (on, body) in all {
                    if self.eval(on, room)?.yes() {
                        return self.block(body, room);
                    }
                }
                return self.block(other, room);
            }
            St::While(on, body) => {
                while self.eval(on, room)?.yes() {
                    self.step(1)?;
                    match round(self.block(body, room)?) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(f) => return Ok(f),
                    }
                }
            }
            St::Repeat(n, body) => {
                let n = self.count(n, room)?;
                let mut i = 0.;
                while i < n {
                    i += 1.;
                    self.step(1)?;
                    match round(self.block(body, room)?) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(f) => return Ok(f),
                    }
                }
            }
            St::Count {
                slot,
                from,
                to,
                step,
                body,
            } => {
                let (a, z) = (self.count(from, room)?, self.count(to, room)?);
                let by = match step {
                    Some(e) => self.count(e, room)?,
                    None => 1.,
                };
                if by == 0. {
                    return self.bad("A step of 0 never gets there");
                }
                let mut n = 0u32;
                loop {
                    // Counted, so that parts of one do not add up to a slip.
                    let x = a + by * n as f64;
                    if by > 0. && x > z + 1e-9 || by < 0. && x < z - 1e-9 {
                        break;
                    }
                    n += 1;
                    self.step(1)?;
                    room[*slot] = x.into();
                    match round(self.block(body, room)?) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(f) => return Ok(f),
                    }
                }
            }
            St::Each(slot, e, body) => {
                let v = self.eval(e, room)?;
                let Value::List(list) = &v else {
                    return self.bad(told!("Expected a list and got {what}", what = said(&v)));
                };
                for x in &list.items {
                    self.step(1)?;
                    room[*slot] = x.clone();
                    match round(self.block(body, room)?) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(f) => return Ok(f),
                    }
                }
            }
            St::Break => return Ok(Flow::Break),
            St::Continue => return Ok(Flow::Continue),
            St::Return(e) => {
                return Ok(Flow::Return(match e {
                    Some(e) => self.eval(e, room)?,
                    None => Value::None,
                }))
            }
            St::Do(e) => {
                self.eval(e, room)?;
            }
            St::After {
                ms,
                again,
                own,
                args,
            } => {
                let ms = self.count(ms, room)?;
                let args = self.all(args, room)?;
                self.line = line;
                let least = if *again { 10. } else { 0. };
                if !(least..=3_600_000.).contains(&ms) {
                    return self.bad(told!("A time goes from {least} to 3600000 milliseconds", least));
                }
                if self.s.timers.len() >= TIMERS {
                    return self.bad("Too many calls are waiting. cancel forgets them");
                }
                let gap = Duration::from_secs_f64(ms / 1000.);
                self.s.timers.push(Timer {
                    own: *own,
                    args,
                    due: self.s.now + gap,
                    every: again.then_some(gap),
                });
            }
            St::Cancel(own) => self.s.timers.retain(|t| t.own != *own),
            St::Enter(e) => {
                let v = self.eval(e, room)?;
                self.line = line;
                let name = v.show();
                let Some(to) = self.p.modes().find(|m| m.1 == name).map(|m| m.0) else {
                    return self.bad(told!("There is no mode called {name}", name));
                };
                self.enter(to)?;
            }
            St::Turn(to) => self.page(to, room)?,
        }
        Ok(Flow::On)
    }
    fn enter(&mut self, to: usize) -> Res<()> {
        let from = self.s.mode;
        if from == Some(to) {
            return Ok(());
        }
        self.s.mode = Some(to);
        if let Some(from) = from {
            self.also(&Event::Mode(from, false))?;
        }
        self.also(&Event::Mode(to, true))
    }
    fn page(&mut self, to: &Turn, room: &mut [Value]) -> Res<()> {
        // The pages of the mode, or those outside of all modes.
        let p = self.p.clone();
        let mine = self.s.mode.filter(|m| p.pages(*m).next().is_some());
        let scope = mine.unwrap_or(0);
        let all: Vec<(usize, &str)> = p.pages(scope).collect();
        let Some(now) = self.s.pages.get(&scope).copied() else {
            return self.bad("There are no pages here");
        };
        let at = all.iter().position(|x| x.0 == now).unwrap_or(0);
        let n = all.len();
        let at = match to {
            Turn::Next => (at + 1) % n,
            Turn::Previous => (at + n - 1) % n,
            Turn::To(e) => {
                let name = self.eval(e, room)?.show();
                match all.iter().position(|x| x.1 == name) {
                    Some(i) => i,
                    None => return self.bad(told!("There is no page called {name} here", name)),
                }
            }
        };
        let to = all[at].0;
        if to == now {
            return Ok(());
        }
        self.s.pages.insert(scope, to);
        self.also(&Event::Page(now, false))?;
        self.also(&Event::Page(to, true))
    }
    /// Handlers that follow from what is being done.
    fn also(&mut self, e: &Event) -> Res<()> {
        let p = self.p.clone();
        for h in p.scopes[0].handlers.iter().filter(|h| h.event == *e) {
            self.calls += 1;
            if self.calls > CALLS {
                return self.bad("Modes and pages change each other without an end");
            }
            self.handle(&h.body, &[])?;
            self.calls -= 1;
        }
        Ok(())
    }
    fn current(&mut self, to: &Target, room: &mut [Value]) -> Res<Value> {
        let (mut v, at) = match to {
            Target::Local(i, at) => (room[*i].clone(), at),
            Target::Global(i, at) => (self.s.globals[*i].clone(), at),
            Target::Place(p) => {
                let at = self.path(p, room)?;
                return self.read(p, &at, p.aspect);
            }
            Target::Shown(..) => return Ok(Value::None),
        };
        for e in at {
            let i = self.eval(e, room)?;
            v = self.item(&v, &i)?;
        }
        Ok(v)
    }
    fn give(&mut self, to: &Target, v: Value, room: &mut [Value]) -> Res<()> {
        match to {
            Target::Local(i, at) if at.is_empty() => room[*i] = v,
            Target::Global(i, at) if at.is_empty() => self.s.globals[*i] = v,
            Target::Local(i, at) => {
                let at = self.all(at, room)?;
                let mut all = std::mem::take(&mut room[*i]);
                let done = self.put(&mut all, &at, v);
                room[*i] = all;
                done?;
            }
            Target::Global(i, at) => {
                let at = self.all(at, room)?;
                let mut all = std::mem::take(&mut self.s.globals[*i]);
                let done = self.put(&mut all, &at, v);
                self.s.globals[*i] = all;
                done?;
            }
            Target::Place(p) => {
                let at = self.path(p, room)?;
                self.write(p, &at, p.aspect, &v)?;
            }
            Target::Shown(i, at) => {
                let count = self.s.lamps[*i].len();
                let at = match at {
                    Some(e) => {
                        let v = self.eval(e, room)?;
                        self.nth(&v, count)?
                    }
                    None => 0,
                };
                self.s.lamps[*i][at].own = Some(v);
            }
        }
        Ok(())
    }
    /// The place of element n of so many.
    fn nth(&mut self, v: &Value, count: usize) -> Res<usize> {
        let n = v.num().filter(|n| n.fract() == 0.);
        match n.filter(|n| (1. ..=count as f64).contains(n)) {
            Some(n) => Ok(n as usize - 1),
            None => self.bad(told!("There is no number {what} among {count}", what = v.show(), count)),
        }
    }
    /// Change one item of a list, and of lists within it.
    fn put(&mut self, all: &mut Value, at: &[Value], v: Value) -> Res<()> {
        let Some((first, rest)) = at.split_first() else {
            *all = v;
            return Ok(());
        };
        let Value::List(list) = all else {
            return self.bad(told!("{what} has no items", what = said(all)));
        };
        let n = list.items.len();
        let i = match first.num() {
            Some(x) if x < 0. && x.fract() == 0. => Value::Num(n as f64 + 1. + x),
            _ => first.clone(),
        };
        let i = self.nth(&i, n)?;
        if Rc::strong_count(list) > 1 {
            self.take(n * 16)?;
        }
        let list = Rc::make_mut(list);
        self.put(&mut list.items[i], rest, v)?;
        list.depth = list.depth.max(list.items[i].depth() + 1);
        if list.depth > DEEPEST {
            list.items[i] = Value::None;
            return self.bad("Lists are nested too deep");
        }
        Ok(())
    }

    // ----------------------------------------------------------- expressions

    fn all(&mut self, all: &[Expr], room: &mut [Value]) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(all.len());
        for e in all {
            out.push(self.eval(e, room)?);
        }
        Ok(out)
    }
    fn list(&mut self, items: Vec<Value>) -> Res<Value> {
        self.take(32 + items.len() * 16)?;
        let n = items.len();
        match Value::list(items) {
            Some(v) => Ok(v),
            None if n > LONGEST => self.bad(told!("A list has at most {longest} items", longest = LONGEST)),
            None => self.bad("Lists are nested too deep"),
        }
    }
    fn text(&mut self, t: String) -> Res<Value> {
        self.take(32 + t.len())?;
        if t.len() > LONGEST && t.chars().count() > LONGEST {
            return self.bad(told!("A text has at most {longest} letters", longest = LONGEST));
        }
        Ok(Value::Text(t.into()))
    }
    fn eval(&mut self, e: &Expr, room: &mut [Value]) -> Res<Value> {
        self.step(1)?;
        self.deeper()?;
        let v = self.value(e, room)?;
        self.depth -= 1;
        Ok(v)
    }
    fn value(&mut self, e: &Expr, room: &mut [Value]) -> Res<Value> {
        Ok(match &e.ex {
            Ex::Lit(v) => v.clone(),
            Ex::Local(i) => room.get(*i).cloned().unwrap_or_default(),
            Ex::Global(i) => self.s.globals[*i].clone(),
            Ex::List(all) => {
                let items = self.all(all, room)?;
                self.line = e.line;
                self.list(items)?
            }
            Ex::Not(a) => (!self.eval(a, room)?.yes()).into(),
            Ex::Neg(a) => {
                let v = self.eval(a, room)?;
                self.line = e.line;
                match v.num() {
                    Some(n) => (-n).into(),
                    None => return self.bad(told!("{what} has no less than zero", what = said(&v))),
                }
            }
            Ex::And(a, b) => {
                let on = self.eval(a, room)?.yes();
                (on && self.eval(b, room)?.yes()).into()
            }
            Ex::Or(a, b) => {
                let on = self.eval(a, room)?.yes();
                (on || self.eval(b, room)?.yes()).into()
            }
            Ex::Bin(op, a, b) => {
                let (a, b) = (self.eval(a, room)?, self.eval(b, room)?);
                self.line = e.line;
                self.sum(*op, a, b)?
            }
            Ex::Item(list, i) => {
                let (list, i) = (self.eval(list, room)?, self.eval(i, room)?);
                self.line = e.line;
                self.item(&list, &i)?
            }
            // The other side is left alone, since it may make no sense.
            Ex::Call(f, args) if f.name == "choose" => {
                let first = self.eval(&args[0], room)?.yes();
                self.eval(&args[if first { 1 } else { 2 }], room)?
            }
            Ex::Call(f, args) => {
                let args = self.all(args, room)?;
                self.line = e.line;
                self.call(f, args)?
            }
            Ex::Nearest(table, color) => {
                let v = self.eval(color, room)?;
                let p = self.p.clone();
                let rgb = match &v {
                    Value::Text(t) => rgb(t),
                    _ => None,
                };
                let near = rgb.and_then(|c| device::nearest(&p.colors[*table], c));
                near.map_or(Value::None, |s| s.name.as_str().into())
            }
            Ex::Own(i, args) => {
                let args = self.all(args, room)?;
                self.line = e.line;
                self.calls += 1;
                if self.calls > CALLS {
                    return self.bad("Functions call each other without an end");
                }
                let p = self.p.clone();
                let v = self.body(&p.own[*i].body, &args)?;
                self.calls -= 1;
                v
            }
            Ex::Control(i, at, part) => {
                let count = self.s.held[*i].len();
                let at = match at {
                    Some(at) => {
                        let v = self.eval(at, room)?;
                        self.line = e.line;
                        self.nth(&v, count)?
                    }
                    None => 0,
                };
                let h = self.s.held[*i][at];
                match part {
                    Part::Value => h.value.into(),
                    Part::Down => h.down.into(),
                    Part::Pressure => h.pressure.into(),
                }
            }
            Ex::Place(p) => {
                let at = self.path(p, room)?;
                self.line = e.line;
                let v = self.read(p, &at, p.aspect)?;
                self.take(v.size(LONGEST))?;
                v
            }
            Ex::Act(p, args) => {
                let at = self.path(p, room)?;
                let args = self.all(args, room)?;
                self.line = e.line;
                self.step(20)?;
                let done = self.w.act(p.place, &at, &args);
                done.or_else(|e| self.bad(e))?;
                Value::None
            }
        })
    }
    fn item(&mut self, all: &Value, i: &Value) -> Res<Value> {
        let Some(n) = i.num().filter(|n| n.fract() == 0.) else {
            return self.bad(told!("{what} is no number of an item", what = said(i)));
        };
        let place = |len: usize| {
            let n = if n < 0. { len as f64 + 1. + n } else { n };
            (n >= 1. && n <= len as f64).then(|| n as usize - 1)
        };
        Ok(match all {
            Value::List(l) => {
                let at = place(l.items.len());
                at.map_or(Value::None, |i| l.items[i].clone())
            }
            Value::Text(t) => {
                self.step(t.len() / 64)?;
                let c = place(t.chars().count()).and_then(|i| t.chars().nth(i));
                c.map_or(Value::None, |c| c.to_string().into())
            }
            Value::None => Value::None,
            v => return self.bad(told!("{what} has no items", what = said(v))),
        })
    }
    fn sum(&mut self, op: Op, a: Value, b: Value) -> Res<Value> {
        use Op::*;
        if matches!(op, Eq | Ne) {
            let mut left = 50_000;
            let same = a.same(&b, &mut left);
            self.step((50_000 - left) / 8)?;
            if left == 0 && !same {
                return self.bad("These two are too long to compare");
            }
            return Ok((same == (op == Eq)).into());
        }
        if let (Value::Num(a), Value::Num(b)) = (&a, &b) {
            let (a, b) = (*a, *b);
            let v = match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Div | Rem if b == 0. => return self.bad("Nothing can be divided by 0"),
                Div => a / b,
                Rem => a.rem_euclid(b),
                Lt => return Ok((a < b).into()),
                Le => return Ok((a <= b).into()),
                Gt => return Ok((a > b).into()),
                Ge => return Ok((a >= b).into()),
                Eq | Ne => unreachable!(),
            };
            if !v.is_finite() {
                return self.bad("This number is too large");
            }
            return Ok(v.into());
        }
        match (op, &a, &b) {
            (Add, Value::List(x), Value::List(y)) => {
                let items = x.items.iter().chain(&y.items).cloned().collect();
                self.list(items)
            }
            (Add, Value::Text(_), _) | (Add, _, Value::Text(_)) => {
                let (mut t, b) = (a.show(), b.show());
                t.push_str(&b);
                self.text(t)
            }
            (Lt | Le | Gt | Ge, Value::Text(x), Value::Text(y)) => {
                self.step(x.len() / 64)?;
                let order = x.cmp(y);
                Ok(match op {
                    Lt => order.is_lt(),
                    Le => order.is_le(),
                    Gt => order.is_gt(),
                    _ => order.is_ge(),
                }
                .into())
            }
            _ => {
                let sign = match op {
                    Add => "+",
                    Sub => "-",
                    Mul => "*",
                    Div => "/",
                    Rem => "%",
                    _ => "the order of",
                };
                self.bad(told!("{sign} does not go with {what} and {other}", sign, what = said(&a), other = said(&b)))
            }
        }
    }

    // ------------------------------------------------------------- functions

    fn call(&mut self, f: &'static Func, args: Vec<Value>) -> Res<Value> {
        self.step(2)?;
        let num = |r: &Self, i: usize| match args.get(i) {
            Some(Value::Num(n)) => Ok(*n),
            Some(v) => r.bad(told!("{what} takes a number and gets {other}", what = f.name, other = said(v))),
            None => Ok(0.),
        };
        let whole = |r: &Self, i: usize| {
            let n = num(r, i)?;
            if n.fract() != 0. || n.abs() > 1e15 {
                return r.bad(told!("{what} takes a whole number and gets {n}", what = f.name, n));
            }
            Ok(n as i64)
        };
        let text = |r: &Self, i: usize| match args.get(i) {
            Some(Value::Text(t)) => Ok(t.clone()),
            v => r.bad(told!("{what} takes a text and gets {other}", what = f.name, other = v.map_or("nothing".into(), said))),
        };
        let list = |r: &Self, i: usize| match args.get(i) {
            Some(Value::List(l)) => Ok(l.clone()),
            v => r.bad(told!("{what} takes a list and gets {other}", what = f.name, other = v.map_or("nothing".into(), said))),
        };
        let first = args.first().cloned().unwrap_or_default();
        Ok(match f.name {
            "abs" => num(self, 0)?.abs().into(),
            "min" | "max" => {
                let all: Vec<Value> = match &first {
                    Value::List(l) if args.len() == 1 => l.items.clone(),
                    _ => args.clone(),
                };
                self.step(all.len() / 8)?;
                let mut out: Option<f64> = None;
                for v in &all {
                    let Some(n) = v.num() else {
                        return self.bad(told!("{what} takes numbers and gets {other}", what = f.name, other = said(v)));
                    };
                    out = Some(match out {
                        None => n,
                        Some(o) if f.name == "min" => o.min(n),
                        Some(o) => o.max(n),
                    });
                }
                out.map_or(Value::None, Value::Num)
            }
            "floor" => num(self, 0)?.floor().into(),
            "ceil" => num(self, 0)?.ceil().into(),
            "round" => {
                let by = 10f64.powi(whole(self, 1)?.clamp(0, 9) as i32);
                ((num(self, 0)? * by).round() / by).into()
            }
            "sqrt" => {
                let n = num(self, 0)?;
                if n < 0. {
                    return self.bad("There is no square root of less than 0");
                }
                n.sqrt().into()
            }
            "power" => {
                let n = num(self, 0)?.xpowf(num(self, 1)?);
                if !n.is_finite() {
                    return self.bad("This number is too large");
                }
                n.into()
            }
            "clamp" => {
                let (low, high) = (num(self, 1)?, num(self, 2)?);
                num(self, 0)?.min(high).max(low).into()
            }
            "scale" => {
                let (x, a, b) = (num(self, 0)?, num(self, 1)?, num(self, 2)?);
                let (c, d) = (num(self, 3)?, num(self, 4)?);
                if a == b {
                    return self.bad("The first range has no width");
                }
                (c + (x - a) / (b - a) * (d - c)).into()
            }
            "random" => {
                // Enough for blinking lights, and the same after each start.
                self.s.seed ^= self.s.seed << 13;
                self.s.seed ^= self.s.seed >> 7;
                self.s.seed ^= self.s.seed << 17;
                let x = (self.s.seed >> 11) as f64 / (1u64 << 53) as f64;
                match args.is_empty() {
                    true => x.into(),
                    false => {
                        let n = whole(self, 0)?.max(1) as f64;
                        ((x * n).floor() + 1.).min(n).into()
                    }
                }
            }
            "time" => {
                let t = self.s.now.saturating_duration_since(self.s.began);
                (t.as_micros() as f64 / 1000.).into()
            }
            "kind" => first.kind().into(),
            "number" => match &first {
                Value::Num(n) => (*n).into(),
                Value::Bool(b) => f64::from(*b).into(),
                Value::Text(t) => {
                    let n = t.trim().parse().ok().filter(|n: &f64| n.is_finite());
                    n.map_or(Value::None, Value::Num)
                }
                _ => Value::None,
            },
            "text" => match (&first, args.len()) {
                (Value::Num(n), 2) => {
                    let n = format!("{n:.*}", whole(self, 1)?.clamp(0, 9) as usize);
                    self.text(n)?
                }
                (v, _) => {
                    let t = v.show();
                    self.text(t)?
                }
            },
            "length" => match &first {
                Value::List(l) => l.items.len().into(),
                Value::Text(t) => t.chars().count().into(),
                Value::None => 0usize.into(),
                v => return self.bad(told!("{what} has no length", what = said(v))),
            },
            "part" => {
                let from = whole(self, 1)?.max(1) as usize - 1;
                let count = match args.len() {
                    3 => whole(self, 2)?.max(0) as usize,
                    _ => LONGEST,
                };
                match &first {
                    Value::List(l) => {
                        let items = l.items.iter().skip(from).take(count).cloned().collect();
                        self.list(items)?
                    }
                    Value::Text(t) => {
                        let t = t.chars().skip(from).take(count).collect();
                        self.text(t)?
                    }
                    v => return self.bad(told!("{what} has no parts", what = said(v))),
                }
            }
            "find" => match &first {
                Value::List(l) => {
                    let mut left = 50_000;
                    let at = l.items.iter().position(|x| x.same(&args[1], &mut left));
                    self.step((50_000 - left) / 8)?;
                    at.map_or(0, |i| i + 1).into()
                }
                Value::Text(t) => {
                    let what = args[1].show();
                    self.take(t.len())?;
                    t.find(&what)
                        .map_or(0, |i| t[..i].chars().count() + 1)
                        .into()
                }
                v => return self.bad(told!("Nothing is in {what}", what = said(v))),
            },
            "add" => {
                let l = list(self, 0)?;
                let mut items = l.items.clone();
                items.push(args[1].clone());
                self.list(items)?
            }
            "list" => {
                let n = whole(self, 0)?;
                if !(0..=LONGEST as i64).contains(&n) {
                    return self.bad(told!("A list has 0 to {longest} items", longest = LONGEST));
                }
                let x = args.get(1).cloned().unwrap_or_default();
                self.list(vec![x; n as usize])?
            }
            "range" => {
                let (a, b) = (whole(self, 0)?, whole(self, 1)?);
                if b - a >= LONGEST as i64 {
                    return self.bad(told!("A list has at most {longest} items", longest = LONGEST));
                }
                self.list((a..=b).map(|n| Value::Num(n as f64)).collect())?
            }
            "reverse" => {
                let l = list(self, 0)?;
                self.list(l.items.iter().rev().cloned().collect())?
            }
            "sort" => {
                let mut items = list(self, 0)?.items.clone();
                self.step(items.len() / 2)?;
                let rank = |v: &Value| matches!(v, Value::Text(_));
                items.sort_by(|a, b| match (a, b) {
                    (Value::Num(a), Value::Num(b)) => a.total_cmp(b),
                    (Value::Text(a), Value::Text(b)) => a.cmp(b),
                    _ => rank(a).cmp(&rank(b)),
                });
                self.list(items)?
            }
            "join" => {
                let l = list(self, 0)?;
                let between = args.get(1).map_or(String::new(), Value::show);
                let mut out = String::new();
                for (i, v) in l.items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(&between);
                    }
                    let t = v.show();
                    self.take(t.len() + between.len() + 8)?;
                    out.push_str(&t);
                }
                self.text(out)?
            }
            "split" => {
                let (t, by) = (text(self, 0)?, text(self, 1)?);
                let all: Vec<Value> = match by.is_empty() {
                    true => t.chars().map(|c| c.to_string().into()).collect(),
                    false => t.split(&*by).map(Value::from).collect(),
                };
                self.take(all.len() * 40)?;
                self.list(all)?
            }
            "upper" => {
                let t = text(self, 0)?.to_uppercase();
                self.text(t)?
            }
            "lower" => {
                let t = text(self, 0)?.to_lowercase();
                self.text(t)?
            }
            "fit" => {
                let n = whole(self, 1)?.clamp(0, LONGEST as i64) as usize;
                let t = first.show();
                let mut t: String = t.chars().take(n).collect();
                let short = n - t.chars().count();
                t.extend(std::iter::repeat_n(' ', short));
                self.text(t)?
            }
            "codes" => {
                let t = first.show();
                let n = t.chars().count();
                let all = device::codes(&t, n);
                self.list(all.into_iter().map(|b| Value::Num(b.into())).collect())?
            }
            "hex" => match &first {
                Value::List(_) => {
                    let all = self.bytes(&first)?;
                    let all: Vec<String> = all.iter().map(|b| format!("{b:02x}")).collect();
                    self.text(all.join(" "))?
                }
                _ => {
                    let all = self.bytes(&first)?;
                    self.list(all.into_iter().map(|b| Value::Num(b.into())).collect())?
                }
            },
            "both" | "either" | "differ" | "shift_bits" => {
                let (a, b) = (whole(self, 0)?, whole(self, 1)?);
                let most = 1i64 << 48;
                if a.abs() >= most || b.abs() >= most {
                    return self.bad("Bits are counted in numbers below 2 to the power of 48");
                }
                let v = match f.name {
                    "both" => a & b,
                    "either" => a | b,
                    "differ" => a ^ b,
                    _ if b.abs() >= 48 => 0,
                    _ if b < 0 => a >> -b,
                    _ => ((i128::from(a) << b) & i128::from(most - 1)) as i64,
                };
                (v as f64).into()
            }
            "taper" => Value::from(motors::volume(num(self, 0)? as f32)),
            "untaper" => Value::from(motors::position(num(self, 0)? as f32)),
            "key_name" => match u8::try_from(whole(self, 0)?).ok().filter(|k| *k < 128) {
                Some(k) => key::note_name(k, None).into(),
                None => Value::None,
            },
            "in_scale" => {
                let k = self.key(num(self, 1)?, &args[2])?;
                k.has(whole(self, 0)? as i32).into()
            }
            "scale_key" => {
                let k = self.key(num(self, 1)?, &args[2])?;
                let n = whole(self, 0)?.clamp(-10_000, 10_000) as i32;
                scale_key(&k, n)
            }
            "scale_names" => {
                let all = key::SCALES.iter().map(|s| Value::from(s.name)).collect();
                self.list(all)?
            }
            "grid_key" => {
                let (x, y) = (whole(self, 0)?, whole(self, 1)?);
                let start = whole(self, 2)?;
                if [x, y, start].iter().any(|n| n.abs() > 1000) {
                    return self.bad("This pad is too far out");
                }
                let (x, y, start) = (x as i32 - 1, y as i32 - 1, start as i32);
                let k = match text(self, 5)?.as_ref() {
                    "fourths" => start + x + 5 * y,
                    "thirds" => start + x + 4 * y,
                    "in_scale" => {
                        let k = self.key(num(self, 3)?, &args[4])?;
                        // Up from the first key of the scale at or above it.
                        let from = (start..start + 12).find(|n| k.has(*n)).unwrap_or(start);
                        k.nth(k.index(from) + x + 3 * y)
                    }
                    "drums" => {
                        let (bank, row) = (x.div_euclid(4), y.rem_euclid(4));
                        start + x.rem_euclid(4) + 4 * row + 16 * y.div_euclid(4) + 32 * bank
                    }
                    other => {
                        return self.bad(told!("There is no layout {other}. There are fourths, thirds, in_scale and drums", other = own(other)))
                    }
                };
                match (0..128).contains(&k) {
                    true => (k as f64).into(),
                    false => Value::None,
                }
            }
            "mode_name" => {
                let m = self.s.mode.map(|m| self.p.scopes[m].name.clone());
                m.map_or(Value::None, Value::from)
            }
            "page_name" | "page_number" => {
                let mine = self.s.mode.filter(|m| self.s.pages.contains_key(m));
                let scope = mine.unwrap_or(0);
                match self.s.pages.get(&scope) {
                    None => Value::None,
                    Some(at) if f.name == "page_name" => self.p.scopes[*at].name.clone().into(),
                    Some(at) => {
                        let n = self.p.pages(scope).position(|p| p.0 == *at);
                        n.map_or(Value::None, |n| Value::from(n + 1))
                    }
                }
            }
            "send" => {
                let all = self.bytes(&first)?;
                if !device::whole(&all) {
                    return self.bad(told!("These bytes are no whole messages: {what}", what = first.show().chars().take(60).collect::<String>()));
                }
                self.effect(Effect::Bytes(all))?;
                Value::None
            }
            "osc" => {
                let address = text(self, 1)?.to_string();
                self.effect(Effect::Osc {
                    to: first,
                    address,
                    values: args[2..].to_vec(),
                })?;
                Value::None
            }
            "notify" => {
                self.effect(Effect::Notify(first.show().chars().take(200).collect()))?;
                Value::None
            }
            "log" => {
                self.effect(Effect::Log(first.show().chars().take(400).collect()))?;
                Value::None
            }
            "refresh" => {
                self.s
                    .lamps
                    .iter_mut()
                    .flatten()
                    .for_each(|l| l.told = None);
                Value::None
            }
            other => return self.bad(told!("{other} is not there", other)),
        })
    }
    fn effect(&mut self, e: Effect) -> Res<()> {
        self.step(20)?;
        if self.s.effects.len() >= SENT {
            return self.bad("Too much is sent at once");
        }
        self.s.effects.push(e);
        Ok(())
    }
    fn bytes(&mut self, v: &Value) -> Res<Vec<u8>> {
        match v {
            Value::List(l) => {
                self.take(l.items.len())?;
                let mut out = Vec::with_capacity(l.items.len());
                for x in &l.items {
                    let n = x
                        .num()
                        .filter(|n| n.fract() == 0. && (0. ..=255.).contains(n));
                    let Some(n) = n else {
                        return self.bad(told!("{what} is no byte. Bytes go from 0 to 255", what = said(x)));
                    };
                    out.push(n as u8);
                }
                Ok(out)
            }
            Value::Text(t) => {
                self.take(t.len())?;
                let all = super::pattern(t).or_else(|e| self.bad(e))?;
                match all.into_iter().collect::<Option<Vec<u8>>>() {
                    Some(all) => Ok(all),
                    None => self.bad("?? cannot be sent"),
                }
            }
            v => self.bad(told!("Expected bytes and got {what}", what = said(v))),
        }
    }
    fn key(&mut self, root: f64, scale: &Value) -> Res<key::Key> {
        let name = scale.show();
        let same = |s: &key::Scale| {
            s.name.eq_ignore_ascii_case(&name) || s.short.eq_ignore_ascii_case(&name)
        };
        let Some(i) = key::SCALES.iter().position(same) else {
            return self.bad(told!("There is no scale called {name}", name));
        };
        Ok(key::Key::new(root.rem_euclid(12.) as u8, i as u8))
    }
}
/// Step 0 is the root in the lowest octave.
fn scale_key(k: &key::Key, n: i32) -> Value {
    let v = k.nth(n);
    match (0..128).contains(&v) {
        true => (v as f64).into(),
        false => Value::None,
    }
}
/// A value as an error names it.
fn said(v: &Value) -> String {
    match v {
        Value::None => "none".into(),
        Value::Text(t) => told!("the text \"{what}\"", what = t.chars().take(24).collect::<String>()),
        Value::List(l) => told!("a list of {what}", what = l.items.len()),
        Value::Bool(b) => told!("a switch that is {what}", what = if *b { "on" } else { "off" }),
        Value::Num(_) => v.show(),
    }
}
