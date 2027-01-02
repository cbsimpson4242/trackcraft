// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effects that hold other ones: layers side by side, a selector that
//! gives each note to one of them, and a plain group.
//!
//! A layer is a device as well, with a lasting identity and settings of its
//! own, so everything about it has an address that stays when others come, go
//! or move. Devices are counted from the outside in and from first to last,
//! and that number is their place for whoever counts them.
//!
//! The same selector stands ahead of every instrument in a container and lets
//! through only what is meant for that one, so all of them agree on it without
//! asking each other. See `session::rig`.
use super::*;

/// Most layers in one container, and most containers in each other.
pub const LAYERS: usize = 32;
pub const DEEP: usize = 8;

pub const MODES: &[&str] = &[
    "By hand",
    "In turn",
    "Random",
    "Key range",
    "Velocity",
    "Key switch",
    "Controller",
];
/// How a selector chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// By its own setting, which may move.
    Hand,
    Turn,
    Random,
    Keys,
    Velocity,
    Switch,
    Controller,
    /// None at all: every layer plays.
    All,
    /// By who has room for another note: the first of them, or the next one
    /// behind the one before.
    First,
    Next,
}
/// These go before the older ways, as a setting of their own, so automation of
/// those reads as before.
pub const FREE: &[&str] = &["Off", "First free", "Next free"];
impl Mode {
    fn of(v: i16) -> Self {
        use Mode::*;
        [Hand, Turn, Random, Keys, Velocity, Switch, Controller]
            .get(v as usize)
            .copied()
            .unwrap_or(Hand)
    }
}
pub mod select {
    pub const MODE: usize = 0;
    pub const LAYER: usize = 1;
    pub const HELD: usize = 2;
    pub const SEED: usize = 3;
    pub const SWITCH: usize = 4;
    pub const CONTROL: usize = 5;
    pub const FREE: usize = 6;
    pub const ROOM: usize = 7;
    /// Only ahead of an instrument: the one that is meant.
    pub const MINE: usize = 8;
    /// Whether it chooses at all.
    pub const ALL: usize = 9;
    /// They are the pads of a drum machine.
    pub const PADS: usize = 10;
}
pub mod layer {
    pub const VELOCITY: usize = 0;
    pub const MUTE: usize = 1;
    pub const SOLO: usize = 2;
    pub const LOW: usize = 3;
    pub const HIGH: usize = 4;
    pub const SOFT: usize = 5;
    pub const LOUD: usize = 6;
}
pub const SELECT: &[Spec] = &[
    choice("Choose by", MODES),
    spec("Layer", (1, LAYERS as i16), 1, 1, Show::Number),
    choice("Held notes", &["Finish", "Stop"]),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    spec("First switch", (0, 127), 24, 1, Show::Key),
    // As everywhere, 128 to 130 are pressure, pitch bend and programs.
    spec("Controller", (0, 130), 1, 1, Show::Number),
    choice("Free layers", FREE),
    spec("Notes each", (1, 32), 1, 1, Show::Number),
];
const GATE: &[Spec] = &[
    SELECT[0],
    SELECT[1],
    SELECT[2],
    SELECT[3],
    SELECT[4],
    SELECT[5],
    SELECT[6],
    SELECT[7],
    spec("Mine", (0, LAYERS as i16), 0, 1, Show::Number),
    choice("All", OFF_ON),
    choice("Pads", OFF_ON),
];
/// What it sends besides notes where another pad chokes the one behind it, as
/// the number of a controller. The value is one where that plays again.
pub const CUT: u8 = 255;
/// The key that the chain of a pad plays.
const ROOT: u8 = 60;
pub const LAYER: &[Spec] = &[
    percent("Velocity", (0, 200), 100),
    choice("Mute", OFF_ON),
    choice("Solo", OFF_ON),
    spec("Lowest key", (0, 127), 0, 1, Show::Key),
    spec("Highest key", (0, 127), 127, 1, Show::Key),
    spec("Softest", (1, 127), 1, 1, Show::Number),
    spec("Loudest", (1, 127), 127, 1, Show::Number),
];
const GROUP: &[Spec] = &[percent("Velocity", (0, 200), 100)];

pub(super) fn specs(kind: Kind) -> &'static [Spec] {
    match kind {
        Kind::Layers | Kind::Group => GROUP,
        Kind::Selector => SELECT,
        Kind::Layer => LAYER,
        Kind::Gate => GATE,
        _ => &[],
    }
}
impl Kind {
    /// It holds other effects.
    pub fn holds(self) -> bool {
        matches!(
            self,
            Self::Layers | Self::Selector | Self::Group | Self::Layer | Self::Gate
        )
    }
    /// What it holds are layers.
    pub fn layered(self) -> bool {
        matches!(self, Self::Layers | Self::Selector | Self::Gate)
    }
}

// -------------------------------------------------------------------- the tree

impl Device {
    /// A layer with some effects.
    pub fn layer(devices: Vec<Device>) -> Self {
        Self {
            chains: vec![Chain(devices)],
            ..Self::new(Kind::Layer)
        }
    }
    /// The devices right inside of it.
    pub fn inside(&self) -> &[Device] {
        self.chains.first().map_or(&[], |c| &c.0)
    }
    pub fn inside_mut(&mut self) -> Option<&mut Vec<Device>> {
        if self.kind.holds() && self.chains.is_empty() {
            self.chains.push(Chain::default());
        }
        self.chains.first_mut().map(|c| &mut c.0)
    }
    /// How many devices this is, with everything inside.
    pub fn count(&self) -> usize {
        1 + self.inside().iter().map(Self::count).sum::<usize>()
    }
    /// How many containers deep it goes, where layers do not count.
    fn depth(&self) -> usize {
        let inner = self.inside().iter().map(Self::depth).max().unwrap_or(0);
        inner + usize::from(self.kind.holds() && self.kind != Kind::Layer)
    }
    /// Its own name, or that of its kind.
    pub fn title(&self) -> &str {
        match self.name.as_str() {
            "" => self.kind.name(),
            name => name,
        }
    }
    /// What layer `i` is called.
    pub fn numbered(&self, i: usize) -> String {
        match self.name.as_str() {
            "" => format!("{} {}", self.kind.name(), i + 1),
            name => name.into(),
        }
    }
    pub(super) fn holds_well(&self) -> bool {
        let layered = self.kind.layered();
        self.chains.len() == usize::from(self.kind.holds())
            && self.name.chars().count() <= 80
            && (!layered || self.inside().len() <= LAYERS)
            && self
                .inside()
                .iter()
                .all(|d| (d.kind == Kind::Layer) == layered && d.kind != Kind::Gate && d.valid())
    }
}
impl Chain {
    /// What to say when no more fit.
    pub fn full() -> String {
        format!("There is room for {MAX_DEVICES} note effects on a track")
    }
    /// Every device, those in others behind the one that holds them.
    pub fn all(&self) -> Vec<&Device> {
        fn walk<'a>(list: &'a [Device], out: &mut Vec<&'a Device>) {
            for d in list {
                out.push(d);
                walk(d.inside(), out);
            }
        }
        let mut out = vec![];
        walk(&self.0, &mut out);
        out
    }
    pub fn get(&self, at: usize) -> Option<&Device> {
        self.all().get(at).copied()
    }
    pub fn get_mut(&mut self, at: usize) -> Option<&mut Device> {
        let (list, i) = locate(&mut self.0, at)?;
        list.get_mut(i)
    }
    pub fn each_mut(&mut self, f: &mut dyn FnMut(&mut Device)) {
        for d in &mut self.0 {
            f(d);
            d.chains.iter_mut().for_each(|c| c.each_mut(f));
        }
    }
    /// The devices on this level with their places among all.
    pub(super) fn placed(&self, first: usize) -> impl Iterator<Item = (usize, &Device)> {
        self.0.iter().scan(first, |at, d| {
            let here = *at;
            *at += d.count();
            Some((here, d))
        })
    }
    /// Whether there is room for one more device.
    pub fn takes(&self) -> bool {
        self.all().iter().filter(|d| d.kind != Kind::Layer).count() < MAX_DEVICES
    }
    pub(super) fn holds_well(&self) -> bool {
        // Layers cost nothing by themselves.
        let real = self.all().iter().filter(|d| d.kind != Kind::Layer).count();
        real <= MAX_DEVICES
            && self.0.iter().all(|d| d.kind != Kind::Layer)
            && self.0.iter().map(Device::depth).max().unwrap_or(0) <= DEEP
    }
}
/// The list that a device is in, and its place there.
pub fn locate(list: &mut Vec<Device>, at: usize) -> Option<(&mut Vec<Device>, usize)> {
    let mut left = at;
    let mut found = None;
    for (i, d) in list.iter().enumerate() {
        if left < d.count() {
            found = Some(i);
            break;
        }
        left -= d.count();
    }
    let i = found?;
    if left == 0 {
        return Some((list, i));
    }
    locate(&mut list[i].chains.first_mut()?.0, left - 1)
}

/// What holds for the longest of some layers, or a whole group.
pub(super) fn longest(d: &Device, at: usize, f: &dyn Fn(&Chain, usize) -> Time) -> Time {
    if !d.kind.layered() {
        return d.chains.first().map_or(0, |c| f(c, at + 1));
    }
    let layers = d.chains.iter().flat_map(|c| c.placed(at + 1));
    let on = layers.filter(|(_, l)| l.plays());
    on.flat_map(|(i, l)| l.chains.first().map(|c| f(c, i + 1)))
        .max()
        .unwrap_or(0)
}

// ------------------------------------------------------------------ the engine

/// Time between two looks at a layer that is chosen by hand, for notes that
/// have to stop as soon as it changes.
const POLL: Time = 16 * SUB;
/// Notes that one container keeps account of.
const KNOWN: usize = HELD;

/// Settings that may move, of a container or of one of its layers.
struct Knobs {
    v: [i16; select::PADS + 1],
    dials: Option<Box<Dials>>,
}
impl Knobs {
    fn new(d: &Device, at: usize, moving: &Moving) -> Self {
        Self {
            v: std::array::from_fn(|i| {
                if i < d.kind.specs().len() {
                    d.get(i)
                } else {
                    0
                }
            }),
            dials: Dials::new(d, at, moving),
        }
    }
    fn look(&mut self, t: Time, turn: Option<Reading>) {
        if let (Some(d), Some(turn)) = (&mut self.dials, turn) {
            if d.look(t, turn) {
                let own = d.device.kind.specs().len();
                for (i, v) in self.v.iter_mut().enumerate().take(own) {
                    *v = d.device.get(i);
                }
            }
        }
    }
}
struct Branch {
    on: bool,
    knobs: Knobs,
    stages: Vec<Stage>,
    /// It is quicker than the slowest one by this much, and waits for it.
    shift: Time,
    later: more::Later,
    from: Vec<Event>,
    to: Vec<Event>,
}
pub(super) struct Nest {
    kind: Kind,
    place: u64,
    seed: u64,
    late: Time,
    knobs: Knobs,
    layers: Vec<Branch>,
    /// Only what is meant for this one is let through.
    mine: Option<usize>,
    /// By a switch or a controller.
    chosen: usize,
    count: u64,
    /// Who has which of the notes that sound.
    known: Vec<(u64, u32)>,
    seen: Option<Time>,
    /// Keys that choke this one, by a bit for each, and whether one has.
    chokes: u128,
    choked: bool,
}
impl Nest {
    pub fn new(d: &Device, at: usize, seed: u64, bpm: Bpm, clock: &Clock, moving: &Moving) -> Self {
        let unit = clock.most();
        let wait = wait(d, at, moving, unit);
        let chain = |c: Option<&Chain>, first: usize| {
            let c = c.cloned().unwrap_or_default();
            let shift = wait - c.wait_at(first, moving, unit);
            let stages = stages(&c, first, seed, bpm, clock.later(shift), moving);
            (shift, stages)
        };
        let room = d.chains.iter().map(rows::room).fold(QUEUE, usize::max);
        let branch =
            |on: bool, d: Option<(&Device, usize)>, (shift, stages): (Time, Vec<Stage>)| {
                let still = Device::new(Kind::Layer);
                let (d, at) = d.unwrap_or((&still, usize::MAX));
                Branch {
                    on,
                    knobs: Knobs::new(d, at, moving),
                    stages,
                    shift,
                    later: more::Later::new(),
                    from: Vec::with_capacity(room),
                    to: Vec::with_capacity(room),
                }
            };
        let layers = if d.kind.layered() {
            let layers = d.chains.iter().flat_map(|c| c.placed(at + 1));
            let layers = layers.take(LAYERS);
            let make = |(i, l): (usize, &Device)| {
                branch(l.plays(), Some((l, i)), chain(l.chains.first(), i + 1))
            };
            layers.map(make).collect()
        } else {
            vec![branch(true, None, chain(d.chains.first(), at + 1))]
        };
        Self {
            kind: d.kind,
            place: at as u64 + 1,
            seed,
            late: clock.late,
            knobs: Knobs::new(d, at, moving),
            layers,
            mine: (d.kind == Kind::Gate).then(|| d.get(select::MINE) as usize),
            chosen: 0,
            count: 0,
            known: Vec::with_capacity(KNOWN),
            seen: None,
            chokes: match d.kind {
                Kind::Gate => (0..d.steps.len().min(128))
                    .filter(|i| d.steps[*i].velocity == 0)
                    .fold(0, |all, i| all | 1 << i),
                _ => 0,
            },
            choked: false,
        }
    }
    pub fn stages(&mut self) -> impl Iterator<Item = &mut Stage> {
        self.layers.iter_mut().flat_map(|l| &mut l.stages)
    }
    pub fn stages_ref(&self) -> impl Iterator<Item = &Stage> {
        self.layers.iter().flat_map(|l| &l.stages)
    }
    pub fn reset(&mut self) {
        for l in &mut self.layers {
            l.stages.iter_mut().for_each(Stage::reset);
            l.later.clear();
        }
        self.known.clear();
        (self.chosen, self.count, self.seen) = (0, 0, None);
        self.choked = false;
    }
    pub fn idle(&self) -> bool {
        let quiet = |l: &Branch| l.later.empty() && l.stages.iter().all(Stage::idle);
        self.layers.iter().all(quiet)
    }
    fn mode(&self) -> Mode {
        let chooses = match self.kind {
            Kind::Selector => true,
            Kind::Gate => self.knobs.v[select::ALL] == 0,
            _ => false,
        };
        match self.knobs.v[select::FREE] {
            1 if chooses => return Mode::First,
            2 if chooses => return Mode::Next,
            _ => {}
        }
        match self.kind {
            Kind::Selector => Mode::of(self.knobs.v[select::MODE]),
            Kind::Gate if self.knobs.v[select::ALL] == 0 => Mode::of(self.knobs.v[select::MODE]),
            _ => Mode::All,
        }
    }
    fn look(&mut self, t: Time, turn: Option<Reading>) {
        self.knobs.look(t - self.late, turn);
        for l in &mut self.layers {
            l.knobs.look(t - self.late, turn);
        }
    }
    fn within(l: &Branch, e: &Event) -> bool {
        let v = &l.knobs.v;
        (v[layer::LOW]..=v[layer::HIGH]).contains(&(e.key as i16))
            && (v[layer::SOFT]..=v[layer::LOUD]).contains(&(e.velocity as i16))
    }
    fn hand(&self) -> usize {
        let last = self.layers.len().max(1) - 1;
        (self.knobs.v[select::LAYER].max(1) as usize - 1).min(last)
    }
    /// The layers that a note goes to, or none if it only chooses one.
    fn choose(&mut self, e: &Event) -> Option<u32> {
        let n = self.layers.len();
        if self.kind == Kind::Group {
            return Some(1);
        }
        if n == 0 {
            return Some(0);
        }
        let mode = self.mode();
        let one = match mode {
            Mode::Hand => self.hand(),
            Mode::Turn => {
                self.count += 1;
                ((self.count - 1) % n as u64) as usize
            }
            Mode::Random => {
                let own = self.knobs.v[select::SEED] as u64;
                below(hash(hash(self.seed, own), e.id), n as u64) as usize
            }
            Mode::Switch => {
                let first = self.knobs.v[select::SWITCH] as usize;
                if (first..first + n).contains(&(e.key as usize)) {
                    self.chosen = e.key as usize - first;
                    return None;
                }
                self.chosen
            }
            Mode::Controller => self.chosen,
            Mode::Keys | Mode::Velocity => {
                let v = |l: &Branch| {
                    let v = &l.knobs.v;
                    match mode {
                        Mode::Keys => (v[layer::LOW], v[layer::HIGH], e.key as i16),
                        _ => (v[layer::SOFT], v[layer::LOUD], e.velocity as i16),
                    }
                };
                let fits = |l: &Branch| {
                    let (a, b, x) = v(l);
                    (a..=b).contains(&x)
                };
                match self.layers.iter().position(fits) {
                    Some(i) => i,
                    None => return Some(0),
                }
            }
            Mode::First | Mode::Next => return Some(self.free(mode == Mode::Next, e)),
            Mode::All => {
                let solo = |l: &Branch| l.on && l.knobs.v[layer::SOLO] != 0;
                let some = self.mine.is_none() && self.layers.iter().any(solo);
                let mut mask = 0;
                for (i, l) in self.layers.iter().enumerate() {
                    let heard = l.knobs.v[layer::MUTE] == 0 && (!some || solo(l));
                    if (heard || self.mine.is_some()) && Self::within(l, e) {
                        mask |= 1 << i;
                    }
                }
                return Some(mask);
            }
        };
        Some(1 << one)
    }
    /// The first layer that takes the note and has room for it, from the start or
    /// from behind the one before. Where all are full it is the one with the
    /// fewest notes. A note takes its room until its key comes up.
    fn free(&mut self, next: bool, e: &Event) -> u32 {
        let n = self.layers.len();
        let room = self.knobs.v[select::ROOM].max(1) as usize;
        let from = if next { self.count as usize } else { 0 };
        let mut best: Option<(usize, usize)> = None;
        for i in (0..n).map(|k| (from + k) % n) {
            if !self.layers[i].on || !Self::within(&self.layers[i], e) {
                continue;
            }
            let held = self.known.iter().filter(|k| k.1 >> i & 1 != 0).count();
            if held < room {
                best = Some((i, held));
                break;
            }
            if best.is_none_or(|b| held < b.1) {
                best = Some((i, held));
            }
        }
        let Some((i, _)) = best else { return 0 };
        self.count = i as u64 + 1;
        1 << i
    }
    /// End what sounds elsewhere, if it shall not finish there.
    fn stop_others(&mut self, t: Time, mask: u32) {
        // Whoever asks for a free layer wants the others to go on.
        let one = !matches!(self.mode(), Mode::All | Mode::First | Mode::Next);
        let stops = one && self.knobs.v[select::HELD] == 1;
        if !stops {
            return;
        }
        for i in (0..self.known.len()).rev() {
            let (id, had) = self.known[i];
            if had & mask != had {
                self.send(Event::off(t, id), had & !mask);
                self.known[i].1 &= mask;
                if self.known[i].1 == 0 {
                    self.known.remove(i);
                }
            }
        }
    }
    fn send(&mut self, e: Event, mask: u32) {
        let level = self.knobs.v[0];
        for (i, l) in self.layers.iter_mut().enumerate() {
            let mine = self.mine.is_none_or(|m| m == i);
            if mask & (1 << i) == 0 || !l.on || !mine {
                continue;
            }
            let mut e = e;
            if e.act == Act::On && self.mine.is_none() {
                let own = l.knobs.v[layer::VELOCITY];
                let all = if self.kind == Kind::Selector {
                    100
                } else {
                    level
                };
                let own = if self.kind == Kind::Group { 100 } else { own };
                if (own, all) != (100, 100) {
                    let v = e.velocity as f32 * own as f32 * all as f32 / 1e4;
                    e.velocity = loud(v);
                }
            }
            if l.shift == 0 {
                if l.from.len() < QUEUE {
                    l.from.push(e);
                }
                continue;
            }
            e.at += l.shift;
            match e.act {
                Act::On if l.later.room() => l.later.on(e),
                Act::On => {}
                Act::Off => l.later.off(e.at, e.id),
                _ => l.later.pass(e),
            }
        }
    }
    /// What the gate of a pad does with an attack.
    fn pad(&mut self, e: &Event) {
        let Some(mine) = self.mine else { return };
        let all = u32::MAX;
        if self.chokes >> (e.key & 127) & 1 != 0 {
            for i in (0..self.known.len()).rev() {
                let (id, had) = self.known[i];
                if had & (1 << mine) != 0 {
                    self.send(Event::off(e.at, id), had);
                    self.known.remove(i);
                }
            }
            self.choked = true;
            self.send(Event::control(e.at, 0, CUT, 0), all);
        } else if Self::within(&self.layers[mine], e) && std::mem::take(&mut self.choked) {
            self.send(Event::control(e.at, 0, CUT, 1), all);
        }
    }
    fn take(&mut self, e: Event) {
        let all = u32::MAX;
        match e.act {
            Act::On => {
                let mut e = e;
                let pads = self.kind == Kind::Gate && self.knobs.v[select::PADS] != 0;
                if pads {
                    self.pad(&e);
                }
                let Some(mask) = self.choose(&e) else { return };
                self.stop_others(e.at, mask);
                if mask != 0 && self.known.len() < KNOWN {
                    self.known.push((e.id, mask));
                    if pads {
                        e.key = ROOT;
                    }
                    self.send(e, mask);
                }
            }
            Act::Off | Act::Shape => {
                let at = self.known.iter().position(|k| k.0 == e.id);
                if let Some(at) = at {
                    let mask = self.known[at].1;
                    if e.act == Act::Off {
                        self.known.remove(at);
                    }
                    self.send(e, mask);
                }
            }
            Act::Control => {
                self.control(&e);
                self.send(e, all);
            }
            Act::Close => self.send(e, all),
        }
    }
    /// A controller that may choose a layer.
    pub fn control(&mut self, e: &Event) {
        let n = self.layers.len();
        if self.mode() == Mode::Controller && e.key as i16 == self.knobs.v[select::CONTROL] {
            let at = match e.key {
                130 => e.velocity as usize,
                _ => e.velocity as usize * n / 128,
            };
            self.chosen = at.min(n.max(1) - 1);
            self.stop_others(e.at, 1 << self.chosen);
        }
    }
    /// The times before `until` at which a layer chosen by hand may change.
    fn poll(&mut self, until: Time, turn: Option<Reading>) {
        let moves = self.knobs.dials.is_some() && self.mode() == Mode::Hand;
        let Some(seen) = self.seen.filter(|_| moves) else {
            return;
        };
        let mut t = (seen.div_euclid(POLL) + 1) * POLL;
        while t < until && !self.known.is_empty() {
            self.look(t, turn);
            self.stop_others(t, 1 << self.hand());
            t += POLL;
        }
    }
    pub fn run(&mut self, input: &[Event], until: Time, out: &mut Vec<Event>, now: &more::Now) {
        for l in &mut self.layers {
            l.from.clear();
        }
        for e in input {
            self.poll(e.at, now.turn);
            self.look(e.at, now.turn);
            self.take(*e);
            self.seen = Some(e.at);
        }
        self.poll(until, now.turn);
        self.seen = self.seen.map(|t| t.max(until - 1));
        let mark = out.len();
        let single = self.mine.is_some() || self.kind == Kind::Group;
        for (i, l) in self.layers.iter_mut().enumerate() {
            if self.mine.is_some_and(|m| m != i) {
                continue;
            }
            l.later.play(until - 1, &mut l.from);
            if l.shift != 0 {
                l.from.sort_unstable();
            }
            for s in &mut l.stages {
                l.to.clear();
                s.run(&l.from, until, &mut l.to, now);
                std::mem::swap(&mut l.from, &mut l.to);
            }
            let room = QUEUE.saturating_sub(out.len());
            for e in l.from.iter().take(room) {
                let mut e = *e;
                // One of them says for all that the clip is over.
                if e.act == Act::Close && i > 0 {
                    continue;
                }
                if !single && matches!(e.act, Act::On | Act::Off | Act::Shape) {
                    e.id = child(self.place, e.id, i as u64);
                }
                out.push(e);
            }
            l.from.clear();
        }
        if self.layers.is_empty() {
            let rest = input
                .iter()
                .filter(|e| matches!(e.act, Act::Close | Act::Control));
            out.extend(rest);
        }
        if !single {
            out[mark..].sort_unstable();
            // Every layer hands on the same controllers.
            let mut kept = mark;
            for i in mark..out.len() {
                let again = out[i].act == Act::Control && kept > mark && out[kept - 1] == out[i];
                if !again {
                    out[kept] = out[i];
                    kept += 1;
                }
            }
            out.truncate(kept);
        }
    }
}

/// How long a device holds notes back at most, with everything inside.
pub(super) fn wait(d: &Device, at: usize, moving: &Moving, unit: f64) -> Time {
    if d.kind.holds() {
        return longest(d, at, &|c, first| c.wait_at(first, moving, unit));
    }
    d.most(&moving.of(at), |d| more::wait(d, unit))
}
/// The running devices of one chain, which begins at place `first`.
pub(super) fn stages(
    chain: &Chain,
    first: usize,
    seed: u64,
    bpm: Bpm,
    mut clock: Clock,
    moving: &Moving,
) -> Vec<Stage> {
    // Seeds follow places in the chain, so a bypass changes nothing else.
    let on = chain.placed(first).filter(|(_, d)| d.plays());
    on.map(|(i, d)| {
        let stage = Stage::new(d, i, hash(seed, i as u64), bpm, clock.clone(), moving);
        clock.late += stage.wait;
        stage
    })
    .collect()
}
