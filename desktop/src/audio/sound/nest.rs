// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that hold other devices: layers, selectors, plain chains and splits
//! that give their input back exactly, and the places inside of echoes and
//! reverbs.
//!
//! A container is a module like any other, and its chains are lists of modules,
//! so everything a device can do works at every depth. A layer is a module as
//! well, with a level of its own, which gives it an address that stays when
//! others come, go or move.
//!
//! Chains side by side wait for the slowest of them, to the frame.
use super::{
    kit::{choice, on},
    *,
};
use anyhow::{bail, Context};
use free::Turns;

/// What is done to all that goes round in an echo, one call long.
pub(super) type Around<'a> = &'a mut dyn FnMut(&mut [f32]);

const BOTTOM: f32 = -60.;
pub(super) const LAYER: &[Spec] = &[
    lin("Level", BOTTOM, 12., 0., Db),
    lin("Pan", -1., 1., 0., Number),
    lin("Mute", 0., 1., 0., Switch),
    lin("Solo", 0., 1., 0., Switch),
];
pub(super) const GROUP: &[Spec] = &[MIX, lin("Gain", -36., 24., 0., Db)];
const COUNT: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "",
};
/// Most layers that a selector can tell apart.
pub const CHOICES: usize = 32;
const TAILS: &[&str] = &["Cut", "Keep"];
pub(super) const SELECT: &[Spec] = &[
    MIX,
    lin("Gain", -36., 24., 0., Db),
    lin("Layer", 1., CHOICES as f32, 1., Steps(&COUNT)),
    log("Crossfade", 0.5, 2000., 10., Ms),
    pick("Tails", TAILS, 1),
    pick("Free layers", crate::session::notefx::nest::FREE, 0).later(),
    lin("Notes each", 1., 32., 1., Steps(&COUNT)).later(),
];
/// Where these two stand.
pub(super) const FREE: usize = 5;
pub(super) const CORNERS: &[Spec] = &[
    MIX,
    lin("X", 0., 1., 0.5, Percent),
    lin("Y", 0., 1., 0.5, Percent),
    pick("Blend", &["Linear", "Equal power"], 0),
    lin("Gain", -36., 24., 0., Db),
];
/// Shares of the four corners of a pad: bottom left and right, then the top.
pub fn corners(x: f32, y: f32, power: bool) -> [f32; 4] {
    let (x, y) = (x.clamp(0., 1.), y.clamp(0., 1.));
    let all = [(1. - x) * (1. - y), x * (1. - y), (1. - x) * y, x * y];
    if power {
        all.map(f32::sqrt)
    } else {
        all
    }
}

pub(super) fn slots(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Echo | Kind::DelayPlus | Kind::DualDelay | Kind::PingPong | Kind::FourTap => {
            &["Feedback", "Wet"]
        }
        // What came later stands at the end, as files go by the order.
        Kind::Reverb | Kind::ReverbPlus => &["Wet", "Loop"],
        Kind::Convolver => &["Wet"],
        Kind::Compressor
        | Kind::CompPlus
        | Kind::UpDown
        | Kind::Expander
        | Kind::DeEsser
        | Kind::Gate
        | Kind::ChannelKey => &["Key"],
        _ => &[],
    }
}
/// Places the kind had from the start. Files leave later ones out while there
/// is nothing in them.
pub(super) fn first_slots(kind: Kind) -> usize {
    match kind {
        Kind::Reverb | Kind::ReverbPlus => 1,
        kind if keyed::place(kind).is_some() => 0,
        kind => slots(kind).len(),
    }
}
/// Which of the slots is behind the device.
fn wet(kind: Kind) -> Option<usize> {
    slots(kind).iter().position(|s| *s == "Wet")
}
/// What only a container or its places can get wrong.
pub(super) fn valid(m: &Module) -> bool {
    m.name.chars().count() <= 80
}
impl Module {
    /// What to call layer `i`: the name it was given, or its number.
    pub fn numbered(&self, i: usize) -> String {
        if self.name.is_empty() {
            format!("{} {}", self.kind.name(), i + 1)
        } else {
            self.name.clone()
        }
    }
    /// The names of its chains, of which a device with places has none yet if
    /// nothing was ever put there.
    pub fn chain_names(&self) -> Vec<String> {
        let routed = match self.routing {
            Routing::MidSide => &["Mid", "Side"][..],
            Routing::LeftRight => &["Left", "Right"],
            Routing::Bands => &["Low", "High"],
            Routing::Parallel => &[],
        };
        let known = match (self.kind.parts(), self.kind.slots()) {
            ([], []) => routed,
            ([], slots) => return slots.iter().map(|s| s.to_string()).collect(),
            (parts, _) => parts,
        };
        (0..self.chains.len())
            .map(|i| {
                known
                    .get(i)
                    .map_or_else(|| format!("Chain {}", i + 1), |s| s.to_string())
            })
            .collect()
    }
}
/// Where a device is: the container and chain that hold it, or the sound
/// itself, and its position there. Containers are named by their addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub home: Option<(u16, usize)>,
    pub at: usize,
}
pub const DEEP: &str = "Devices fit into each other only so far: 16 containers, or 8 with layers";
pub const FULL: &str = "A sound holds up to 128 devices";

impl Module {
    /// Whether there is or could be something inside of it.
    pub fn contains(&self) -> bool {
        self.kind.splits() || !self.kind.slots().is_empty()
    }
    /// A chain to put something in. The places of a device are made as soon as
    /// they are needed.
    pub fn room(&mut self, chain: usize) -> Option<&mut Vec<Module>> {
        let slots = self.kind.slots().len();
        if self.chains.len() < slots && chain < slots {
            self.chains.resize(slots, vec![]);
        }
        self.chains.get_mut(chain)
    }
    /// Forget places that are empty again, so the device is as it was.
    pub fn tidy(&mut self) {
        if !self.kind.slots().is_empty() && self.chains.iter().all(Vec::is_empty) {
            self.chains.clear();
        }
        self.rest_loop();
    }
    /// A layer around some devices.
    pub fn layer(devices: Vec<Module>) -> Self {
        Self {
            chains: vec![devices],
            ..Self::new(Kind::Layer)
        }
    }
    /// How many chains fit into each other here, itself not counted.
    fn depth(&self) -> usize {
        let chains = self.chains.iter().filter(|c| !c.is_empty());
        let inner = chains.map(|c| 1 + c.iter().map(Self::depth).max().unwrap_or(0));
        inner.max().unwrap_or(0)
    }
}
impl Patch {
    /// As `adopt`, for a device with others inside.
    pub(super) fn adopt_all(&self, mut m: Module) -> Result<Module> {
        ensure!(self.len() + m.count() <= MAX_MODULES, FULL);
        let mut used: Vec<u16> = (0..self.len())
            .filter_map(|i| self.module(i).map(|m| m.id))
            .collect();
        fn renew(m: &mut Module, first: u16, used: &mut Vec<u16>) {
            let fresh = (first..=u16::MAX).chain(0..first);
            m.id = fresh
                .into_iter()
                .find(|id| !used.contains(id))
                .unwrap_or_default();
            used.push(m.id);
            let inner = m.chains.iter_mut().flatten();
            inner.for_each(|m| renew(m, first, used));
        }
        let first = match self.retired {
            0 => 0,
            n => n.saturating_add(1),
        };
        renew(&mut m, first, &mut used);
        Ok(m)
    }
    /// A device as it goes into this container: into a layer of its own where
    /// there are layers.
    pub(super) fn fit(&self, container: usize, m: Module) -> Result<Module> {
        let into = self.module(container).map(|m| m.kind);
        let layered = into.is_some_and(Kind::layered);
        ensure!(
            layered || m.kind != Kind::Layer,
            "A layer fits only into layers"
        );
        Ok(if layered && m.kind != Kind::Layer {
            Module::layer(vec![m])
        } else {
            m
        })
    }
    /// The containers around a device from the outside in, each with the chain
    /// that leads to it.
    pub fn path(&self, i: usize) -> Vec<(u16, usize)> {
        fn walk(list: &[Module], left: &mut usize, out: &mut Vec<(u16, usize)>) -> bool {
            for m in list {
                if *left == 0 {
                    return true;
                }
                *left -= 1;
                for (n, c) in m.chains.iter().enumerate() {
                    out.push((m.id, n));
                    if walk(c, left, out) {
                        return true;
                    }
                    out.pop();
                }
            }
            false
        }
        let mut out = vec![];
        walk(&self.modules, &mut { i }, &mut out);
        out
    }
    /// The chain that is meant by a home.
    pub fn chain(&self, home: Option<(u16, usize)>) -> Option<&[Module]> {
        match home {
            None => Some(&self.modules),
            Some((id, n)) => {
                let m = self.module(self.index_of(id)?)?;
                match m.chains.get(n) {
                    Some(c) => Some(c),
                    None => (n < m.kind.slots().len()).then_some(&[]),
                }
            }
        }
    }
    fn chain_mut(&mut self, home: Option<(u16, usize)>) -> Option<&mut Vec<Module>> {
        match home {
            None => Some(&mut self.modules),
            Some((id, n)) => {
                let i = self.index_of(id)?;
                self.module_mut(i)?.room(n)
            }
        }
    }
    pub fn spot(&self, i: usize) -> Option<Spot> {
        let id = self.module(i)?.id;
        let home = self.path(i).last().copied();
        let at = self.chain(home)?.iter().position(|m| m.id == id)?;
        Some(Spot { home, at })
    }
    /// Loops that were emptied keep their time again.
    pub(super) fn rest_loops(&mut self) {
        fn walk(list: &mut [Module]) {
            for m in list {
                m.chains.iter_mut().for_each(|c| walk(c));
                m.rest_loop();
            }
        }
        walk(&mut self.modules);
    }
    fn tidy(&mut self) {
        fn walk(list: &mut [Module]) {
            for m in list {
                m.chains.iter_mut().for_each(|c| walk(c));
                m.tidy();
            }
        }
        walk(&mut self.modules);
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(self.len() <= MAX_MODULES, FULL);
        let deepest = self.modules.iter().map(Module::depth).max().unwrap_or(0);
        ensure!(deepest < MAX_DEPTH, DEEP);
        Ok(())
    }
    /// Put devices at a place, with addresses that nothing else has. Returns
    /// the position of the first one.
    pub fn put(&mut self, spot: Spot, devices: Vec<Module>) -> Result<usize> {
        let mut to = self.clone();
        let container = spot.home.and_then(|(id, _)| to.index_of(id));
        ensure!(
            container.is_some() == spot.home.is_some(),
            "This container is gone"
        );
        let mut first = None;
        for (n, m) in devices.into_iter().enumerate() {
            let m = match container {
                Some(c) => to.fit(c, m)?,
                None if m.kind == Kind::Layer => {
                    // Outside of its container a layer is a plain chain.
                    Module {
                        params: Module::new(Kind::Chain).params,
                        kind: Kind::Chain,
                        ..m
                    }
                }
                None => m,
            };
            let m = to.adopt(m)?;
            first.get_or_insert(m.id);
            let list = to.chain_mut(spot.home).context("This chain is gone")?;
            let at = (spot.at + n).min(list.len());
            list.insert(at, m);
        }
        to.check()?;
        *self = to;
        let first = first.context("Copy a device first")?;
        self.index_of(first).context("This device is gone")
    }
    /// Take a device to another place in the same sound. It keeps its address,
    /// and with it all that is set for it. `spot` counts without the device.
    pub fn carry(&mut self, i: usize, spot: Spot) -> Result<usize> {
        let mut to = self.clone();
        let (list, at) = locate(&mut to.modules, i).context("Choose a device")?;
        let m = list.remove(at);
        let id = m.id;
        ensure!(
            spot.home
                .is_none_or(|(home, _)| home != id && !m.holds(home)),
            "A container cannot go into itself"
        );
        let m = match spot.home.and_then(|(home, _)| to.index_of(home)) {
            Some(c) => {
                let mut m = to.fit(c, m)?;
                if m.id != id {
                    // The new layer needs an address, the device has one.
                    m.id = to.free(&[&m]);
                }
                m
            }
            None if m.kind == Kind::Layer => bail!("A layer fits only into layers"),
            None => m,
        };
        let list = to.chain_mut(spot.home).context("This chain is gone")?;
        list.insert(spot.at.min(list.len()), m);
        to.tidy();
        to.check()?;
        *self = to;
        self.index_of(id).context("This device is gone")
    }
    /// An address that neither this sound nor these devices use.
    fn free(&self, also: &[&Module]) -> u16 {
        let first = match self.retired {
            0 => 0,
            n => n.saturating_add(1),
        };
        (first..=u16::MAX)
            .chain(0..first)
            .find(|&id| self.index_of(id).is_none() && !also.iter().any(|m| m.uses(id)))
            .unwrap_or_default()
    }
    /// Put devices that follow each other into a new container, in place of
    /// the first of them. They keep their addresses.
    pub fn wrap(&mut self, i: usize, count: usize, kind: Kind) -> Result<usize> {
        ensure!(
            Nest::knows(kind) && kind != Kind::Layer || kind.splits(),
            "Choose a container"
        );
        let mut to = self.clone();
        let spot = to.spot(i).context("Choose a device")?;
        let id = to.free(&[]);
        let layer = to.free(&[&Module {
            id,
            ..Module::new(Kind::Gain)
        }]);
        let list = to.chain_mut(spot.home).context("This chain is gone")?;
        let last = (spot.at + count.max(1)).min(list.len());
        let inside: Vec<_> = list.drain(spot.at..last).collect();
        ensure!(
            inside.iter().all(|m| m.kind != Kind::Layer),
            "Wrap the layers' container, or the devices in a layer"
        );
        let mut m = Module {
            id,
            ..Module::new(kind)
        };
        let inside = if kind.layered() {
            vec![Module {
                id: layer,
                ..Module::layer(inside)
            }]
        } else {
            inside
        };
        *m.chains.first_mut().context("Choose a container")? = inside;
        list.insert(spot.at, m);
        to.check()?;
        *self = to;
        self.index_of(id).context("This device is gone")
    }
    /// Put what is in a container in its place. Only one chain may have
    /// something in it, as nothing outside plays side by side.
    pub fn unwrap(&mut self, i: usize) -> Result<usize> {
        let mut to = self.clone();
        let m = to.module(i).context("Choose a device")?;
        ensure!(m.kind.splits(), "Choose a container to unwrap");
        ensure!(m.kind != Kind::Layer, "Unwrap the container of this layer");
        let mut lists: Vec<Vec<Module>> = m.chains.clone();
        if m.kind.layered() {
            lists = lists.into_iter().flatten().flat_map(|l| l.chains).collect();
        }
        lists.retain(|c| !c.is_empty());
        ensure!(
            lists.len() <= 1,
            "Several chains sound side by side here. Empty all but one first"
        );
        let (list, at) = locate(&mut to.modules, i).context("Choose a device")?;
        let old = list.remove(at);
        let inside = lists.pop().unwrap_or_default();
        list.splice(at..at, inside);
        to.retired = to.retired.max(old.id).max(1);
        for l in old
            .chains
            .iter()
            .flatten()
            .filter(|l| l.kind == Kind::Layer)
        {
            to.retired = to.retired.max(l.id);
        }
        to.tidy();
        to.prune();
        *self = to;
        Ok(i.min(self.len().saturating_sub(1)))
    }
}
impl Module {
    fn uses(&self, id: u16) -> bool {
        self.id == id || self.holds(id)
    }
    /// Whether the device with this address is inside.
    pub fn holds(&self, id: u16) -> bool {
        self.chains.iter().flatten().any(|m| m.uses(id))
    }
}
/// The longest way through the chains of a module.
pub(super) fn slowest(m: &Module, rate: Rate) -> usize {
    if m.kind.layered() {
        let layers = m.chains.iter().flatten().filter(|l| l.on);
        return layers.map(|l| l.latency_at(rate)).max().unwrap_or(0);
    }
    if !slots(m.kind).is_empty() {
        // What stands in a loop makes nothing late but the next round, and that
        // only in older projects; see `rounds.rs`.
        let behind = wet(m.kind).and_then(|n| m.chains.get(n));
        return behind.map_or(0, |c| latency(c, rate)) + keyed::waits(m, rate);
    }
    m.chains.iter().map(|c| latency(c, rate)).max().unwrap_or(0)
}
pub(super) fn inner(m: &Module, routes: &[Route], lag: usize, rate: Rate) -> Vec<Vec<Proc>> {
    if m.kind.layered() {
        let layers = m.chains.iter().flatten().filter(|l| l.on);
        return vec![layers.map(|l| Proc::new(l, routes, lag, rate)).collect()];
    }
    let chains = m.chains.iter().enumerate();
    let chain = |(n, c): (usize, &Vec<Module>)| Proc::chain(c, routes, ahead(m, n, lag, rate), rate);
    chains.map(chain).collect()
}
/// Latency ahead of the first device in chain `n` of a module that itself is
/// `lag` frames late.
pub(super) fn ahead(m: &Module, n: usize, lag: usize, rate: Rate) -> usize {
    if keyed::place(m.kind) == Some(n) {
        // They hear what the device has not taken in yet.
        return lag;
    }
    rounds::lag(m, n, lag + catalog::latency(m.kind, &m.params, rate), rate)
}

/// A gain that goes from one place to another in a straight line, and begins
/// where it is wanted first.
#[derive(Clone, Copy, Default)]
struct Fade {
    now: f32,
    begun: bool,
}
impl Fade {
    fn next(&mut self, goal: f32, step: f32) -> f32 {
        if !self.begun {
            (self.now, self.begun) = (goal, true);
        }
        self.now = if self.now < goal {
            (self.now + step).min(goal)
        } else {
            (self.now - step).max(goal)
        };
        self.now
    }
}
/// What a container wants of one of its layers.
#[derive(Clone, Copy)]
struct Aim {
    /// Whether anything gets in, and out.
    gate: f32,
    out: f32,
    step: f32,
    /// Mute and solo, and how fast they take effect.
    heard: f32,
    soft: f32,
}
const AIM: Aim = Aim {
    gate: 1.,
    out: 1.,
    step: 1.,
    heard: 1.,
    soft: 1. / SOFT as f32,
};
/// Frames in which a mute or solo takes effect, at the rate of files.
const SOFT: usize = 240;
const HELD: usize = 5;
/// The settings of a container in one tick, or the part of it that lies in a
/// block.
#[derive(Clone, Copy)]
pub(super) struct Snap {
    from: [f32; HELD],
    to: [f32; HELD],
    at: usize,
    aim: Aim,
}
impl Snap {
    fn get(&self, p: usize, i: usize) -> f32 {
        let (a, b) = (self.from[p], self.to[p]);
        a + (b - a) * ((self.at + i + 1) as f32 / TICK as f32)
    }
    fn gain(&self, p: usize, i: usize) -> f32 {
        if self.from[p] == self.to[p] && self.to[p] == 0. {
            return 1.;
        }
        match self.get(p, i) {
            v if v <= BOTTOM => 0.,
            v => amp(v),
        }
    }
}
pub(super) struct Nest {
    kind: Kind,
    /// One for each chain, or for each layer that is on.
    waits: Vec<Wait>,
    /// Which layers these are.
    places: Vec<usize>,
    /// Holds back what rounding has kept out of both sides.
    rest: Wait,
    /// Without any layers a container is nothing at all.
    bare: bool,
    aim: Aim,
    gate: Fade,
    out: Fade,
    heard: Fade,
    /// The parts of the block in a rack with plug-ins.
    snaps: Vec<Snap>,
    /// Who has which note, for a selector that asks.
    turns: Turns,
    rate: Rate,
}
impl Nest {
    pub fn knows(kind: Kind) -> bool {
        use Kind::*;
        matches!(
            kind,
            Layer | Layers | Selector | Chain | MidSide | LeftRight | Corners
        )
    }
    pub fn new(m: &Module, rate: Rate) -> Self {
        let slowest = slowest(m, rate);
        let (mut waits, mut places) = (vec![], vec![]);
        if m.kind.layered() {
            let layers = m.chains.iter().flatten().enumerate();
            for (i, l) in layers.filter(|l| l.1.on) {
                waits.push(Wait::new(slowest - l.latency_at(rate)));
                places.push(i);
            }
        } else {
            let chains = m.chains.iter();
            waits.extend(chains.map(|c| Wait::new(slowest - latency(c, rate))));
        }
        let sides = m.kind == Kind::MidSide;
        Self {
            kind: m.kind,
            waits,
            places,
            rest: Wait::new(if sides { slowest } else { 0 }),
            bare: match m.kind {
                Kind::MidSide | Kind::LeftRight => m.chains.iter().flatten().all(|m| !m.on),
                _ => m.kind.layered() && m.chains.iter().all(Vec::is_empty),
            },
            aim: AIM,
            gate: Fade::default(),
            out: Fade::default(),
            heard: Fade::default(),
            snaps: Vec::with_capacity(crate::audio::BLOCK / TICK + 2),
            turns: Turns::new(),
            rate,
        }
    }
    fn snap(&self, p: (&[f32], &[f32]), at: usize) -> Snap {
        let get = |p: &[f32]| std::array::from_fn(|i| p.get(i).copied().unwrap_or(0.));
        Snap {
            from: get(p.0),
            to: get(p.1),
            at,
            aim: self.aim,
        }
    }
    /// What comes into a layer.
    fn enter(&mut self, s: &Snap, buf: &mut [f32]) {
        if self.kind != Kind::Layer {
            return;
        }
        for f in buf.chunks_exact_mut(2) {
            let gate = self.gate.next(s.aim.gate, s.aim.step);
            f[0] *= gate;
            f[1] *= gate;
        }
    }
    /// What goes out of all but the splits.
    fn leave(&mut self, s: &Snap, buf: &mut [f32]) {
        // The pan of a layer is that of a track: it folds one side over.
        let (mut now, mut turn) = (0., (0., 1.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            if self.kind == Kind::Layer {
                let open = self.out.next(s.aim.out, s.aim.step);
                let gain = s.gain(0, i) * open * self.heard.next(s.aim.heard, s.aim.soft);
                let pan = s.get(1, i);
                if pan != now {
                    now = pan;
                    let far = (1. - pan.abs().min(1.)) as f64 * std::f64::consts::FRAC_PI_2;
                    turn = (far.xcos() as f32, far.xsin() as f32);
                }
                let (over, stay) = turn;
                if now < 0. {
                    f[0] += over * f[1];
                    f[1] *= stay;
                } else if now > 0. {
                    f[1] += over * f[0];
                    f[0] *= stay;
                }
                f[0] *= gain;
                f[1] *= gain;
            } else {
                let gain = s.gain(if self.kind == Kind::Corners { 4 } else { 1 }, i);
                f[0] *= gain;
                f[1] *= gain;
            }
        }
    }
    /// What chain `n` of a split gets.
    fn part(&self, n: usize, x: &[f32], feed: &mut [f32]) {
        for (i, y) in feed.iter_mut().enumerate() {
            *y = match (self.kind, n) {
                (Kind::MidSide, 0) => (x[i] + x[i ^ 1]) * 0.5,
                (Kind::MidSide, _) => (x[i] - x[i ^ 1]) * 0.5,
                (Kind::LeftRight, _) if i % 2 != n => 0.,
                _ => x[i],
            };
        }
    }
    /// Add what it gave back.
    fn join(&mut self, n: usize, s: &Snap, feed: &[f32], buf: &mut [f32]) {
        let frames = buf.chunks_exact_mut(2).zip(feed.chunks_exact(2));
        for (i, (y, x)) in frames.enumerate() {
            let share = match self.kind {
                Kind::Corners => corners(s.get(1, i), s.get(2, i), choice(s.to[3]) == 1)[n],
                _ => 1.,
            };
            y[0] += x[0] * share;
            y[1] += x[1] * share;
        }
    }
    /// Half a sum and half a difference are rounded. What is missing then is
    /// so small that the two sides and it add up to the input itself.
    fn round(&mut self, x: &[f32], buf: &mut [f32]) {
        if self.kind != Kind::MidSide {
            return;
        }
        let mut rest = [0f32; 2];
        for (y, x) in buf.chunks_exact_mut(2).zip(x.chunks_exact(2)) {
            for ch in 0..2 {
                let (mid, side) = ((x[ch] + x[1 - ch]) * 0.5, (x[ch] - x[1 - ch]) * 0.5);
                rest[ch] = x[ch] - (mid + side);
            }
            self.rest.run(&mut rest);
            y[0] += rest[0];
            y[1] += rest[1];
        }
    }
}
/// Tell the layers which of them are heard.
fn arrange(nest: &Nest, p: &[f32], layers: &mut [Proc]) {
    let solo = layers.iter().any(|l| on(l.to[3]));
    let last = nest.places.last().copied().unwrap_or(0);
    let selects = nest.kind == Kind::Selector;
    let given = nest.turns.layer.filter(|_| selects && choice(p[FREE]) > 0);
    let soft = 1. / nest.rate.of(SOFT) as f32;
    for (place, l) in nest.places.iter().zip(layers) {
        let picked = match given {
            Some(layer) => *place == layer,
            None => !selects || *place == (choice(p[2]).max(1) - 1).min(last),
        };
        let heard = !on(l.to[2]) && (!solo || on(l.to[3]));
        let Dsp::Nest(own) = &mut l.dsp else { continue };
        own.aim = Aim {
            gate: f32::from(picked),
            out: f32::from(picked || choice(p[4.min(p.len() - 1)]) == 1),
            step: match selects {
                true => 1. / (p[3] * nest.rate.f32() / 1000.).max(1.),
                false => soft,
            },
            heard: f32::from(heard),
            soft,
        };
    }
}

/// Give the notes that began to layers that are free, if that is asked for.
fn attend(nest: &mut Nest, p: &[f32], layers: &mut [Proc], cue: &Cue, lag: usize) {
    if nest.kind != Kind::Selector || choice(p[FREE]) == 0 {
        return;
    }
    let solo = layers.iter().any(|l| on(l.to[3]));
    let all = nest.places.iter().zip(&*layers);
    let heard = all.filter(|(_, l)| !on(l.to[2]) && (!solo || on(l.to[3])));
    let open = heard.fold(0, |open, (place, _)| open | 1u32 << (*place).min(31));
    let before = nest.turns.layer;
    let room = choice(p[FREE + 1]).max(1);
    (nest.turns).look(cue.notes(), lag, choice(p[FREE]), room, open);
    if nest.turns.layer != before {
        arrange(nest, p, layers);
    }
}

impl Proc {
    pub(super) fn arrange(&mut self) {
        if let (Dsp::Nest(n), Some(layers)) = (&self.dsp, self.inner.first_mut()) {
            if self.kind.layered() {
                arrange(n, &self.to, layers);
            }
        }
    }
    /// What `play` does for a container.
    pub(super) fn nested(&mut self, dry: &Buf, buf: &mut [f32], at: usize, cue: &Cue) {
        let Dsp::Nest(n) = &mut self.dsp else { return };
        if let Some(layers) = self.inner.first_mut() {
            attend(n, &self.to, layers, cue, self.lag);
        }
        let s = n.snap((&self.from, &self.to), at);
        let len = buf.len();
        if n.bare {
            return n.leave(&s, buf);
        }
        match self.kind {
            Kind::Layer | Kind::Chain => {
                n.enter(&s, buf);
                for p in self.inner.iter_mut().flatten() {
                    p.run(buf, at, cue);
                }
                n.leave(&s, buf);
            }
            kind if kind.layered() => {
                buf.fill(0.);
                for (i, p) in self.inner.iter_mut().flatten().enumerate() {
                    let mut feed = *dry;
                    p.run(&mut feed[..len], at, cue);
                    n.waits[i].run(&mut feed[..len]);
                    buf.iter_mut().zip(&feed).for_each(|(y, x)| *y += *x);
                }
                n.leave(&s, buf);
            }
            _ => {
                buf.fill(0.);
                for (i, chain) in self.inner.iter_mut().enumerate() {
                    let mut feed: Buf = [0.; TICK * 2];
                    n.part(i, dry, &mut feed[..len]);
                    for p in chain {
                        p.run(&mut feed[..len], at, cue);
                    }
                    n.waits[i].run(&mut feed[..len]);
                    n.join(i, &s, &feed[..len], buf);
                }
                n.round(&dry[..len], buf);
                n.leave(&s, buf);
            }
        }
    }
    /// What `play` does for a device with something in its places.
    pub(super) fn slotted(&mut self, dry: &Buf, buf: &mut [f32], at: usize, cue: &Cue) {
        let mut inner = std::mem::take(&mut self.inner);
        let now = Ramp {
            from: &self.from,
            to: &self.to,
            at,
            rate: self.rate,
        };
        let round = rounds::place(self.kind).and_then(|n| inner.get_mut(n));
        let mut round = round.filter(|c| !c.is_empty());
        if let Some(trips) = self.dsp.trips() {
            trips.send(&now, buf);
            let round = round.iter_mut().flat_map(|c| c.iter_mut());
            round.for_each(|p| p.run(trips.under_way(), at, cue));
            trips.give(buf);
        } else if let Some(chain) = &mut round {
            let mut around = |b: &mut [f32]| chain.iter_mut().for_each(|p| p.run(b, at, cue));
            self.plain(dry, buf, at, cue, Some(&mut around));
        } else {
            self.plain(dry, buf, at, cue, None);
        }
        for p in wet(self.kind).and_then(|n| inner.get_mut(n)).into_iter().flatten() {
            p.run(buf, at, cue);
        }
        self.inner = inner;
    }
}

impl hosted::Scene<'_> {
    /// Tick a container alone. What is inside has its turn later.
    fn tick_alone(&mut self, p: &mut Proc, m: &hosted::Moment) {
        let inner = std::mem::take(&mut p.inner);
        self.tick(p, m);
        p.inner = inner;
    }
    /// As `Proc::nested`, with whole blocks for the chains.
    pub(super) fn nest(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        if let Some(ear) = &p.ear {
            ear.write(buf);
        }
        let layered = p.kind.layered();
        let mut inner = std::mem::take(&mut p.inner);
        let mut snaps = p.snaps();
        for i in 0..self.moments() {
            let m = self.moment(i);
            self.tick(p, &m);
            let Dsp::Nest(n) = &mut p.dsp else { continue };
            snaps.push(n.snap((&p.from, &p.to), Self::phase(&m)));
            if layered {
                let layers = &mut inner[0];
                layers.iter_mut().for_each(|l| self.tick_alone(l, &m));
                attend(n, &p.to, layers, &self.cue(&m), p.lag);
                arrange(n, &p.to, layers);
                for l in layers {
                    let (from, to) = (&l.from, &l.to);
                    if let Dsp::Nest(own) = &mut l.dsp {
                        let snap = own.snap((from, to), Self::phase(&m));
                        own.snaps.push(snap);
                    }
                }
            }
        }
        let done = self.fill(p, &mut inner, &snaps, buf, dry, depth);
        p.inner = inner;
        for (i, s) in snaps.iter().enumerate() {
            let m = self.moment(i);
            let last = (p.from.first().copied(), p.to.first().copied());
            let part = m.from * 2..(m.from + m.frames) * 2;
            if let Some((a, b)) = p.from.first_mut().zip(p.to.first_mut()) {
                (*a, *b) = (s.from[0], s.to[0]);
            }
            p.blend(&mut buf[part.clone()], &mut dry[part], s.at);
            if let ((Some(x), Some(y)), Some(a), Some(b)) =
                (last, p.from.first_mut(), p.to.first_mut())
            {
                (*a, *b) = (x, y);
            }
        }
        if let Dsp::Nest(n) = &mut p.dsp {
            n.snaps = snaps;
        }
        done
    }
    fn fill(
        &mut self,
        p: &mut Proc,
        inner: &mut [Vec<Proc>],
        snaps: &[Snap],
        buf: &mut [f32],
        dry: &[f32],
        depth: usize,
    ) -> Result<()> {
        let kind = p.kind;
        let Dsp::Nest(n) = &mut p.dsp else {
            return Ok(());
        };
        if matches!(kind, Kind::Layer | Kind::Chain) {
            return self.along(n, &mut inner[0], snaps, buf, depth);
        }
        if n.bare {
            for (k, s) in snaps.iter().enumerate() {
                n.leave(s, &mut buf[self.part(k)]);
            }
            return Ok(());
        }
        buf.fill(0.);
        let len = buf.len();
        let mut feed = self.borrow(depth);
        let mut done = Ok(());
        if kind.layered() {
            for (i, l) in inner.iter_mut().flatten().enumerate() {
                let feed = &mut feed[..len];
                feed.copy_from_slice(dry);
                done = done.and_then(|_| self.layer(l, feed, depth));
                n.waits[i].run(feed);
                buf.iter_mut().zip(&*feed).for_each(|(y, x)| *y += *x);
            }
        } else {
            for (i, chain) in inner.iter_mut().enumerate() {
                let feed = &mut feed[..len];
                n.part(i, dry, feed);
                done = done.and_then(|_| self.chain(chain, feed, depth + 1));
                n.waits[i].run(feed);
                for (k, s) in snaps.iter().enumerate() {
                    let part = self.part(k);
                    n.join(i, s, &feed[part.clone()], &mut buf[part]);
                }
            }
            n.round(dry, buf);
        }
        self.give_back(depth, feed);
        for (k, s) in snaps.iter().enumerate() {
            n.leave(s, &mut buf[self.part(k)]);
        }
        done
    }
    /// One chain between what comes in and what goes out.
    fn along(
        &mut self,
        n: &mut Nest,
        chain: &mut [Proc],
        snaps: &[Snap],
        buf: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        for (k, s) in snaps.iter().enumerate() {
            n.enter(s, &mut buf[self.part(k)]);
        }
        let done = self.chain(chain, buf, depth + 1);
        for (k, s) in snaps.iter().enumerate() {
            n.leave(s, &mut buf[self.part(k)]);
        }
        done
    }
    /// A layer that has had its ticks.
    fn layer(&mut self, l: &mut Proc, buf: &mut [f32], depth: usize) -> Result<()> {
        if let Some(ear) = &l.ear {
            ear.write(buf);
        }
        let mut dry = [0f32; crate::audio::BLOCK * 2];
        dry[..buf.len()].copy_from_slice(buf);
        let mut inner = std::mem::take(&mut l.inner);
        let Dsp::Nest(n) = &mut l.dsp else {
            return Ok(());
        };
        let mut snaps = std::mem::take(&mut n.snaps);
        let done = self.along(n, &mut inner[0], &snaps, buf, depth + 1);
        l.inner = inner;
        for (k, s) in snaps.iter().enumerate() {
            let part = self.part(k);
            l.blend(&mut buf[part.clone()], &mut dry[part], s.at);
        }
        snaps.clear();
        if let Dsp::Nest(n) = &mut l.dsp {
            n.snaps = snaps;
        }
        done
    }
    /// As `Proc::slotted`, for a device with a plug-in behind it.
    pub(super) fn slots(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        if let Some(ear) = &p.ear {
            ear.write(buf);
        }
        if p.side.is_some() {
            return self.keyed(p, buf, dry, depth);
        }
        let round = rounds::place(p.kind).and_then(|n| p.inner.get(n));
        if round.is_some_and(|c| c.iter().any(Proc::hosts)) {
            return self.rounds(p, buf, dry, depth);
        }
        let behind = wet(p.kind).and_then(|n| p.inner.get_mut(n));
        let mut behind = behind.map(std::mem::take).unwrap_or_default();
        let mut ramps = [([0f32; 2], 0usize); crate::audio::BLOCK / TICK + 2];
        for (i, ramp) in ramps.iter_mut().enumerate().take(self.moments()) {
            let m = self.moment(i);
            self.tick(p, &m);
            *ramp = ([p.from[0], p.to[0]], Self::phase(&m));
            let part = self.part(i);
            let mut come: Buf = [0.; TICK * 2];
            come[..part.len()].copy_from_slice(&buf[part.clone()]);
            p.core(&come, &mut buf[part], Self::phase(&m), &self.cue(&m));
        }
        let done = self.chain(&mut behind, buf, depth + 1);
        if let Some(list) = wet(p.kind).and_then(|n| p.inner.get_mut(n)) {
            *list = behind;
        }
        let last = (p.from[0], p.to[0]);
        for (i, ([a, b], phase)) in ramps.into_iter().enumerate().take(self.moments()) {
            (p.from[0], p.to[0]) = (a, b);
            let part = self.part(i);
            p.blend(&mut buf[part.clone()], &mut dry[part], phase);
        }
        (p.from[0], p.to[0]) = last;
        done
    }
    /// The same for a device with a plug-in in its loop.
    fn rounds(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        // Both chains get their ticks when it is their turn.
        let mut inner = std::mem::take(&mut p.inner);
        let mut ramps = [([0f32; 2], 0usize); crate::audio::BLOCK / TICK + 2];
        for (i, ramp) in ramps.iter_mut().enumerate().take(self.moments()) {
            let m = self.moment(i);
            self.tick(p, &m);
            let at = Self::phase(&m);
            *ramp = ([p.from[0], p.to[0]], at);
            let now = Ramp {
                from: &p.from,
                to: &p.to,
                at,
                rate: p.rate,
            };
            if let Some(trips) = p.dsp.trips() {
                trips.send(&now, &buf[self.part(i)]);
            }
        }
        let mut done = Ok(());
        if let Some(trips) = p.dsp.trips() {
            if let Some(round) = rounds::place(p.kind).and_then(|n| inner.get_mut(n)) {
                done = self.chain(round, trips.under_way(), depth + 1);
            }
            trips.give(buf);
        }
        if let Some(list) = wet(p.kind).and_then(|n| inner.get_mut(n)) {
            done = done.and_then(|_| self.chain(list, buf, depth + 1));
        }
        p.inner = inner;
        let last = (p.from[0], p.to[0]);
        for (i, ([a, b], phase)) in ramps.into_iter().enumerate().take(self.moments()) {
            (p.from[0], p.to[0]) = (a, b);
            let part = self.part(i);
            p.blend(&mut buf[part.clone()], &mut dry[part], phase);
        }
        (p.from[0], p.to[0]) = last;
        done
    }
}
impl Dsp {
    fn trips(&mut self) -> Option<&mut dyn rounds::Trips> {
        match self {
            Dsp::Fx(fx) => fx.trips(),
            Dsp::Device(device) => device.trips(),
            Dsp::Reverb(verb) => verb.trips(),
            _ => None,
        }
    }
}
impl Proc {
    fn snaps(&mut self) -> Vec<Snap> {
        let Dsp::Nest(n) = &mut self.dsp else {
            return vec![];
        };
        let mut snaps = std::mem::take(&mut n.snaps);
        snaps.clear();
        snaps
    }
}
