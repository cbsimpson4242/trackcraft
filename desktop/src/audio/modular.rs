// SPDX-License-Identifier: GPL-3.0-or-later
//! Free-form modular instrument and effect patches. A `Patch` is the bounded,
//! serializable graph of nodes and cables; an `Engine` is its prepared
//! runtime. Everything an engine needs is allocated by `Engine::new`, so
//! `process` never allocates, locks or fails.
//!
//! Every cable carries a stereo pair, any output reaches any input, and cables
//! into one input add up. Most modules work on both sides alike; the ones that
//! make control signals, pitches, gates and phases put the same value on both,
//! and the engine then computes only one. Where a side has to be chosen, as
//! for a modulated cutoff or a gate, the left one counts.
//!
//! Pitch is measured in octaves from middle C, gates are open above one half
//! and phases count cycles. Nodes that depend on a note run once per voice;
//! all others run once. Voices are summed where they enter a node of the
//! second sort.
//!
//! A loop needs a "Loop in" and "Loop out" pair, or the first release's Delay,
//! somewhere along it. The nodes of a loop take turns frame by frame, so its
//! delay is exactly one sample and results never depend on block size. "Line
//! in" and "Line out" close longer loops in the same way.
use super::{curves::Ways, plugins::Tap as Ear, wavetable::Own};
use crate::lang::Context;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

pub(super) mod dsp;
mod engine;
mod factory;
pub mod gear;
mod kinds;
pub mod many;
pub(super) mod part;
mod remarks;
mod run;
mod sample;
mod sides;
mod spec;
mod tap;
#[cfg(test)]
pub(super) mod tests;
pub(super) mod tuner;
/// A lane of a held note that moves.
pub use super::notes::Touch as Move;
pub use engine::{Engine, Said, Saying, Touch};
pub use factory::{effect as preset_is_effect, notes as preset_is_notes, PRESETS};
#[cfg(test)]
use kinds::Info;
pub use kinds::{Family, Kind, Normal, Port, Signal, FEW, POINT, POINTS, STEPS, STEP_HEAD, TABLES};
pub use many::Many;
#[cfg(test)]
pub use remarks::MAX_REMARKS;
pub use remarks::{lines, Frame as Region, Note as Remark, MAX_TEXT};
pub use run::{curve, rough, sixteen, spoken};
pub use sample::{Sample, MAX_SECONDS};
pub use spec::{key_name, Spec, Unit};
pub use tap::{spectrum, Picture, Tap, Trace, PICTURES, TRACE};
#[cfg(test)]
pub use tap::WIDE;
pub use tuner::nearest as tuned;

pub const MAX_NODES: usize = 512;
pub const MAX_CABLES: usize = 2048;
pub const MAX_VOICES: u8 = 32;
/// Copies of the whole patch that one note may start.
pub const MAX_STACK: u8 = 8;
/// Voices times copies.
pub const MAX_SLOTS: usize = 64;
/// Bytes of delay lines and recordings.
pub const MAX_MEMORY: usize = 192 << 20;
pub const MAX_GLIDE: f32 = 5000.;
/// Largest cable amount in either direction.
pub const MAX_AMOUNT: f32 = 8.;
/// Cents between the outer copies of a stack and its middle.
pub const MAX_DETUNE: f32 = 100.;
pub const MAX_NAME: usize = 24;
/// Farthest node position in grid units, in every direction.
pub const MAX_PLACE: i16 = 8000;
const MAX_INS: usize = 9;
#[cfg(test)]
const MAX_OUTS: usize = 8;
/// The longest settings are those of a drawn curve.
#[cfg(test)]
const MAX_PARAMS: usize = 6 + 1 + POINTS * POINT + 3;
const MAX_FILE: usize = 32 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct Node {
    /// Stable cable address, unique within the patch.
    pub id: u16,
    /// Off, a processor passes its first input and a generator is silent.
    pub on: bool,
    pub kind: Kind,
    pub params: Vec<f32>,
    /// Place on the canvas in grid units. Without one the editor finds it.
    pub at: Option<[i16; 2]>,
    /// Shown instead of the kind's name.
    pub name: String,
    pub sample: Option<Sample>,
    /// A wavetable of the user's own in the place of the chosen one.
    pub waves: Option<Own>,
    /// How the lines of a drawn curve go, where not as they usually do.
    pub ways: Ways,
    /// Takes root and scale from the key of the project, for the modules that
    /// have any.
    pub tonal: bool,
    /// What the gear behind it was measured to need, for a pitch that leaves as
    /// a voltage.
    pub tuning: Option<super::sound::volts::tuning::Tuning>,
    /// What one that hears others hears, where that is not a track behind its
    /// fader. The number of that track is zero then.
    pub tap: Option<Ear>,
}
/// The same in a file. Settings that a kind has gained are only written where
/// they do something.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    id: u16,
    on: bool,
    kind: Kind,
    params: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<[i16; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample: Option<Sample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waves: Option<Own>,
    #[serde(default, skip_serializing_if = "Ways::is_empty")]
    ways: Ways,
    #[serde(default, skip_serializing_if = "is_default")]
    tonal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tuning: Option<super::sound::volts::tuning::Tuning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tap: Option<Ear>,
}
impl From<Stored> for Node {
    fn from(s: Stored) -> Self {
        let mut params = s.params;
        let specs = s.kind.info().params;
        // A file with fewer than it can have is refused by `Patch::check`.
        if (s.kind.first_settings()..specs.len()).contains(&params.len()) {
            params.extend(specs[params.len()..].iter().map(|s| s.default));
        }
        Self {
            id: s.id,
            on: s.on,
            kind: s.kind,
            params,
            at: s.at,
            name: s.name,
            sample: s.sample,
            waves: s.waves,
            ways: s.ways,
            tonal: s.tonal,
            tuning: s.tuning,
            tap: s.tap,
        }
    }
}
impl From<Node> for Stored {
    fn from(n: Node) -> Self {
        let mut params = n.params;
        let specs = n.kind.info().params;
        while params.len() > n.kind.first_settings()
            && specs.get(params.len() - 1).map(|s| &s.default) == params.last()
        {
            params.pop();
        }
        Self {
            id: n.id,
            on: n.on,
            kind: n.kind,
            params,
            at: n.at,
            name: n.name,
            sample: n.sample,
            waves: n.waves,
            ways: n.ways,
            tonal: n.tonal,
            tuning: n.tuning,
            tap: n.tap,
        }
    }
}
impl Node {
    pub fn new(kind: Kind) -> Self {
        Self {
            id: 0,
            on: true,
            kind,
            params: kind.info().params.iter().map(|s| s.default).collect(),
            at: None,
            name: String::new(),
            sample: None,
            waves: None,
            ways: Ways::default(),
            tonal: false,
            tuning: None,
            tap: None,
        }
    }
    pub fn title(&self) -> crate::lang::Name<'_> {
        crate::lang::Name::or(&self.name, self.kind.name())
    }
    /// Points of its drawn curve, or none.
    pub fn points(&self) -> usize {
        let count = |head: usize| {
            let more = self.params[head + 1 + POINTS * POINT];
            ((self.params[head] as usize).clamp(2, FEW) + more as usize).min(POINTS)
        };
        self.kind.drawn().map_or(0, count)
    }
    /// Its drawn curve as it is played.
    pub fn curve(&self) -> Option<curve::Curve> {
        self.kind.drawn()?;
        let all = self.params.iter().copied().chain(self.ways.codes());
        Some(curve::Curve::of(self.kind, &all.collect::<Vec<_>>()))
    }
    /// Say how many points there are. What nobody sees goes back to where it
    /// began, and is not stored.
    pub fn use_points(&mut self, n: usize) {
        let Some(head) = self.kind.drawn() else {
            return;
        };
        let end = head + 1 + POINTS * POINT;
        self.params[head] = n.clamp(2, FEW) as f32;
        self.params[end] = n.saturating_sub(FEW) as f32;
        let specs = self.kind.info().params;
        let all = self.params.iter_mut().zip(specs);
        for (v, s) in all.take(end).skip(head + 1 + n * POINT) {
            *v = s.default;
        }
        self.ways.cut(n);
    }
    /// Lines of its unison.
    fn lines(&self) -> usize {
        self.kind.choir().map_or(1, |i| self.params[i] as usize)
    }
    /// The pitch input starts from the played note.
    fn follows(&self) -> bool {
        self.kind.keys().is_none_or(|i| self.params[i] == 0.)
    }
    /// Number of the loop that a "Loop in" or "Loop out" belongs to.
    fn channel(&self) -> Option<f32> {
        matches!(self.kind, Kind::Send | Kind::Return).then(|| self.params[0])
    }
}

/// Adds `amount` times an output to an input.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    pub from: u16,
    pub output: u8,
    pub to: u16,
    pub input: u8,
    pub amount: f32,
}
impl Cable {
    /// Both ends match, whatever the amount.
    pub fn parallel(&self, c: &Cable) -> bool {
        self.ends() == c.ends()
    }
    fn ends(&self) -> (u16, u8, u16, u8) {
        (self.from, self.output, self.to, self.input)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Patch {
    /// Off by default: an untouched track is passed through bit for bit.
    pub enabled: bool,
    /// One voice plays the newest held note.
    pub voices: u8,
    pub glide_ms: f32,
    pub nodes: Vec<Node>,
    pub cables: Vec<Cable>,
    /// Highest address of a removed node. Addresses are not used again, as
    /// automation may still name them.
    #[serde(skip_serializing_if = "is_default")]
    pub retired: u16,
    /// Times the sample rate at which the patch runs: 1, 2 or 4.
    #[serde(skip_serializing_if = "is_one")]
    pub oversample: u8,
    /// Copies of the patch started by each note, how far they are out of tune
    /// in cents, and how far apart from left to right.
    #[serde(skip_serializing_if = "is_one")]
    pub stack: u8,
    #[serde(skip_serializing_if = "is_default")]
    pub detune: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub spread: f32,
    /// A patch with one voice only moves on to another key while one is down.
    #[serde(skip_serializing_if = "is_default")]
    pub legato: bool,
    /// The envelope whose end is that of a voice. Without one, a voice waits
    /// until all of them have closed.
    #[serde(skip_serializing_if = "is_default")]
    pub closes: Option<u16>,
    /// Pages of remote controls, where they are not the usual ones.
    #[serde(skip_serializing_if = "crate::session::control::Book::is_empty")]
    pub remotes: crate::session::control::Book,
    /// Text on the canvas, and coloured frames around parts of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<Remark>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<Region>,
}
fn is_default<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}
fn is_one(x: &u8) -> bool {
    *x == 1
}
impl Default for Patch {
    fn default() -> Self {
        Self {
            enabled: false,
            voices: 8,
            glide_ms: 0.,
            nodes: vec![],
            cables: vec![],
            retired: 0,
            oversample: 1,
            stack: 1,
            detune: 0.,
            spread: 0.,
            legato: false,
            closes: None,
            remotes: Default::default(),
            remarks: vec![],
            regions: vec![],
        }
    }
}

/// A cable between node positions, or the hidden one between a loop's ends.
struct Link {
    from: usize,
    to: usize,
    output: usize,
    input: usize,
    amount: f32,
    /// Hears what its source made on the frame before.
    late: bool,
}
/// The graph in working order.
struct Plan {
    links: Vec<Link>,
    /// Node positions, sources before their targets except along late links.
    order: Vec<usize>,
}

impl Patch {
    /// Check every limit; the reason is written for the person patching.
    pub fn check(&self) -> Result<()> {
        ensure!(
            (1..=MAX_VOICES).contains(&self.voices)
                && (0. ..=MAX_GLIDE).contains(&self.glide_ms)
                && matches!(self.oversample, 1 | 2 | 4)
                && (0. ..=MAX_DETUNE).contains(&self.detune)
                && (0. ..=1.).contains(&self.spread),
            "Voice settings are out of range"
        );
        ensure!(self.remotes.valid(), "Remote controls are out of range");
        self.check_remarks()?;
        ensure!(
            (1..=MAX_STACK).contains(&self.stack) && self.slots() <= MAX_SLOTS,
            "Voices times stack may reach {MAX_SLOTS}",
            MAX_SLOTS);
        ensure!(
            self.nodes.len() <= MAX_NODES,
            "A patch has up to {MAX_NODES} nodes",
            MAX_NODES);
        ensure!(
            self.cables.len() <= MAX_CABLES,
            "A patch has up to {MAX_CABLES} cables",
            MAX_CABLES);
        let mut index = HashMap::with_capacity(self.nodes.len());
        for n in &self.nodes {
            let specs = n.kind.info().params;
            ensure!(
                index.insert(n.id, n.kind.info()).is_none(),
                "Two nodes share an address"
            );
            ensure!(
                n.params.len() == specs.len()
                    && n.params.iter().zip(specs).all(|(v, s)| s.accepts(*v)),
                "{kind} has a value out of range",
                kind = n.kind.name()
            );
            let limit = -MAX_PLACE..=MAX_PLACE;
            ensure!(
                n.at.is_none_or(|p| p.iter().all(|v| limit.contains(v)))
                    && n.name.chars().count() <= MAX_NAME
                    && !n.name.contains(char::is_control)
                    && (n.sample.is_none() || n.kind.records())
                    && n.waves
                        .as_ref()
                        .is_none_or(|w| n.kind.tabled().is_some() && w.valid())
                    && (n.ways.is_empty() || n.kind.drawn().is_some() && n.ways.valid())
                    && (!n.tonal || n.kind.tonal())
                    && (n.tuning.as_ref())
                        .is_none_or(|t| n.kind == Kind::PitchVoltsOut && t.valid())
                    && n.valid_ear(),
                "{kind} cannot be shown",
                kind = n.kind.name()
            );
        }
        let mut seen = HashSet::with_capacity(self.cables.len());
        for c in &self.cables {
            ensure!(
                index
                    .get(&c.from)
                    .is_some_and(|k| (c.output as usize) < k.outs.len())
                    && index
                        .get(&c.to)
                        .is_some_and(|k| (c.input as usize) < k.ins.len()),
                "A cable has a loose end"
            );
            ensure!(
                (-MAX_AMOUNT..=MAX_AMOUNT).contains(&c.amount),
                "A cable amount is out of range"
            );
            ensure!(seen.insert(c.ends()), "These two are already connected");
        }
        let plan = self.plan().context(
            "A loop needs a delay somewhere along it. Use Loop in and Loop out for one sample, or Line in and Line out for more",
        )?;
        ensure!(
            engine::memory(self, &self.voices_of(&plan)) <= MAX_MEMORY,
            "Too many long delays. Remove one or lower the oversampling"
        );
        Ok(())
    }
    pub fn valid(&self) -> bool {
        self.check().is_ok()
    }
    /// Voices the engine keeps, copies included.
    pub fn slots(&self) -> usize {
        self.voices as usize * self.stack as usize
    }

    /// Sort the graph. A loop is cut between "Loop in" and "Loop out", or in
    /// front of the first release's Delay, which then hears its input one frame
    /// late. None if there is a loop without either.
    fn plan(&self) -> Option<Plan> {
        let index: HashMap<u16, usize> = (self.nodes.iter().enumerate())
            .map(|(i, n)| (n.id, i))
            .collect();
        let mut links = Vec::with_capacity(self.cables.len());
        for c in &self.cables {
            links.push(Link {
                from: *index.get(&c.from)?,
                to: *index.get(&c.to)?,
                output: c.output as usize,
                input: c.input as usize,
                amount: c.amount,
                late: false,
            });
        }
        let count = self.nodes.len();
        let mut targets = vec![vec![]; count];
        let mut waits = vec![0usize; count];
        for l in &links {
            targets[l.from].push(l.to);
            waits[l.to] += 1;
        }
        // The first node in the list that has all its inputs comes next. Loop
        // ends lead, as they have to be read before their partners write.
        let leads = |k: Kind| k == Kind::Return || k.reads().is_some();
        let rank = |i: usize| Reverse((!leads(self.nodes[i].kind), i));
        let mut ready: BinaryHeap<_> = (0..count).filter(|&i| waits[i] == 0).map(rank).collect();
        let mut delays = (0..count).filter(|&i| self.nodes[i].kind == Kind::Delay);
        let mut place = vec![usize::MAX; count];
        let mut order = Vec::with_capacity(count);
        while order.len() < count {
            let next = match ready.pop() {
                Some(Reverse((_, i))) => i,
                None => delays.find(|&i| place[i] == usize::MAX)?,
            };
            if place[next] != usize::MAX {
                continue;
            }
            place[next] = order.len();
            order.push(next);
            for &t in &targets[next] {
                waits[t] -= 1;
                if waits[t] == 0 && place[t] == usize::MAX {
                    ready.push(rank(t));
                }
            }
        }
        for l in &mut links {
            l.late = place[l.from] >= place[l.to];
        }
        // Loop ends of one number find each other without a cable.
        let ends = |kind: Kind| {
            let all = self.nodes.iter().enumerate();
            all.filter(move |(_, n)| n.kind == kind)
        };
        for (to, r) in ends(Kind::Return) {
            for (from, s) in ends(Kind::Send) {
                if s.channel() == r.channel() {
                    links.push(Link {
                        from,
                        to,
                        output: 0,
                        input: 0,
                        amount: 1.,
                        late: true,
                    });
                }
            }
        }
        // Line outs and Take outs take turns with what they read. Of several
        // writers with one number the first counts.
        for (to, r) in self.nodes.iter().enumerate() {
            let Some(writer) = r.kind.reads() else {
                continue;
            };
            let same = |n: &Node| n.kind == writer && n.params[0] == r.params[0];
            if let Some(from) = self.nodes.iter().position(same) {
                links.push(Link {
                    from,
                    to,
                    output: 0,
                    input: r.kind.info().ins.len(),
                    amount: 0.,
                    late: true,
                });
            }
        }
        Some(Plan { links, order })
    }
    /// By position, whether each node runs once per voice.
    fn voices_of(&self, plan: &Plan) -> Vec<bool> {
        let count = self.nodes.len();
        let mut feeds = vec![vec![]; count];
        let mut patched = vec![0u32; count];
        for l in &plan.links {
            feeds[l.to].push(l.from);
            patched[l.to] |= 1 << l.input;
        }
        let mut out: Vec<bool> = (self.nodes.iter().enumerate())
            .map(|(i, n)| {
                let mut ins = n.kind.info().ins.iter().enumerate();
                let normal = |(k, p): (usize, &Port)| {
                    patched[i] & 1 << k == 0
                        && match p.normal {
                            Normal::Pitch => n.follows(),
                            Normal::Gate => true,
                            _ => false,
                        }
                };
                // Read by a phase, a recording needs no note.
                let led = n.kind == Kind::TakeOut && patched[i] & 4 != 0;
                !n.kind.single() && (n.kind.voice() || !led && ins.any(normal))
            })
            .collect();
        // Once for all, and again for as long as a loop passes it on.
        loop {
            let mut again = false;
            for &i in &plan.order {
                if !out[i] && !self.nodes[i].kind.single() && feeds[i].iter().any(|&f| out[f]) {
                    (out[i], again) = (true, true);
                }
            }
            if !again {
                return out;
            }
        }
    }
    /// By position, whether each node runs once per voice.
    pub fn voiced(&self) -> Vec<bool> {
        match self.plan() {
            Some(p) => self.voices_of(&p),
            None => vec![false; self.nodes.len()],
        }
    }
    /// The patch replaces the track's audio. Until something reaches an audio
    /// output there is nothing to replace it with.
    pub fn active(&self) -> bool {
        self.enabled
            && self.cables.iter().any(|c| {
                self.index_of(c.to)
                    .is_some_and(|i| self.nodes[i].kind == Kind::Output)
            })
    }

    /// As a note effect, the patch replaces the notes that come in. Until it
    /// sends anything there is nothing to replace them with.
    pub fn speaks(&self) -> bool {
        self.enabled && self.nodes.iter().any(|n| n.on && n.kind.speaks())
    }

    pub fn index_of(&self, id: u16) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }
    pub fn node(&self, id: u16) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn node_mut(&mut self, id: u16) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    /// Add a node under a fresh address. Returns its position.
    pub fn add(&mut self, mut node: Node) -> Result<usize> {
        ensure!(
            self.nodes.len() < MAX_NODES,
            "A patch has up to {MAX_NODES} nodes",
            MAX_NODES);
        let used: HashSet<u16> = self.nodes.iter().map(|n| n.id).collect();
        let free = |id: &u16| !used.contains(id);
        let first = if self.retired > 0 {
            self.retired.saturating_add(1)
        } else {
            0
        };
        node.id = (first..=u16::MAX)
            .find(free)
            .or_else(|| (0..=u16::MAX).find(free))
            .context("No free address")?;
        self.nodes.push(node);
        Ok(self.nodes.len() - 1)
    }
    fn retire(&mut self, id: u16) {
        self.retired = self.retired.max(id).max(1);
    }
    /// Remove a node with its cables.
    pub fn remove(&mut self, i: usize) -> Option<Node> {
        (i < self.nodes.len()).then(|| {
            let n = self.nodes.remove(i);
            self.cables.retain(|c| c.from != n.id && c.to != n.id);
            self.retire(n.id);
            n
        })
    }
    /// Change what a node is, keeping the cables that still fit.
    pub fn retype(&mut self, i: usize, kind: Kind) {
        let Some(n) = self.nodes.get_mut(i) else {
            return;
        };
        let (id, on, at, info) = (n.id, n.on, n.at, kind.info());
        *n = Node {
            id,
            on,
            at,
            ..Node::new(kind)
        };
        self.cables.retain(|c| {
            (c.from != id || (c.output as usize) < info.outs.len())
                && (c.to != id || (c.input as usize) < info.ins.len())
        });
    }
    /// Add a cable, or leave the patch alone and say why not. Returns its
    /// position.
    pub fn connect(&mut self, c: Cable) -> Result<usize> {
        self.cables.push(c);
        if let Err(e) = self.check() {
            self.cables.pop();
            return Err(e);
        }
        Ok(self.cables.len() - 1)
    }
    /// Drop every node that cannot be heard. Returns how many there were.
    pub fn tidy(&mut self) -> usize {
        let Some(plan) = self.plan() else { return 0 };
        let mut feeds = vec![vec![]; self.nodes.len()];
        for l in &plan.links {
            feeds[l.to].push(l.from);
        }
        let mut keep = vec![false; self.nodes.len()];
        let output = |i: &usize| {
            let kind = self.nodes[*i].kind;
            kind == Kind::Output || kind.speaks() || kind.feeds_gear()
        };
        let mut next: Vec<usize> = (0..self.nodes.len()).filter(output).collect();
        while let Some(i) = next.pop() {
            if !std::mem::replace(&mut keep[i], true) {
                next.extend(&feeds[i]);
            }
        }
        let gone: HashSet<u16> = (self.nodes.iter().zip(&keep))
            .filter(|(_, keep)| !**keep)
            .map(|(n, _)| n.id)
            .collect();
        for id in &gone {
            self.retire(*id);
        }
        self.nodes.retain(|n| !gone.contains(&n.id));
        self.cables
            .retain(|c| !gone.contains(&c.from) && !gone.contains(&c.to));
        gone.len()
    }

    /// The chosen nodes with the cables among them, as a patch of its own.
    pub fn piece(&self, ids: &[u16]) -> Self {
        let ids: HashSet<u16> = ids.iter().copied().collect();
        let mut out = Self {
            nodes: vec![],
            cables: vec![],
            retired: 0,
            remarks: vec![],
            regions: vec![],
            ..self.clone()
        };
        let kept = self.nodes.iter().filter(|n| ids.contains(&n.id));
        out.nodes = kept.cloned().collect();
        let inside = |c: &&Cable| ids.contains(&c.from) && ids.contains(&c.to);
        out.cables = self.cables.iter().filter(inside).copied().collect();
        out
    }
    /// Add copies of another patch's nodes and cables, moved by some grid
    /// units. Returns their new addresses, or leaves this patch alone.
    pub fn insert(&mut self, piece: &Self, by: [i16; 2]) -> Result<Vec<u16>> {
        let mut next = self.clone();
        let mut ids = HashMap::new();
        let mut new = vec![];
        for n in &piece.nodes {
            let mut copy = n.clone();
            copy.at = n.at.map(|[x, y]| {
                let fit = |v: i16, d: i16| v.saturating_add(d).clamp(-MAX_PLACE, MAX_PLACE);
                [fit(x, by[0]), fit(y, by[1])]
            });
            let i = next.add(copy)?;
            new.push(next.nodes[i].id);
            ids.insert(n.id, next.nodes[i].id);
        }
        for c in &piece.cables {
            next.cables.push(Cable {
                from: *ids.get(&c.from).context("A cable has a loose end")?,
                to: *ids.get(&c.to).context("A cable has a loose end")?,
                ..*c
            });
        }
        next.join_remarks(piece, by)?;
        next.check()?;
        *self = next;
        Ok(new)
    }

    /// Whether another version sounds the same. Places and names say nothing.
    pub fn sounds_like(&self, other: &Self) -> bool {
        let plain = |n: &Node| Node {
            at: None,
            name: String::new(),
            ..n.clone()
        };
        let same = |(a, b): (&Node, &Node)| {
            (a.id, a.kind, a.on) == (b.id, b.kind, b.on) && plain(a) == plain(b)
        };
        let rest = |p: &Self| (p.enabled, p.voices, p.oversample, p.stack, p.legato);
        rest(self) == rest(other)
            && self.closer() == other.closer()
            && (self.glide_ms, self.detune, self.spread)
                == (other.glide_ms, other.detune, other.spread)
            && self.cables == other.cables
            && self.nodes.len() == other.nodes.len()
            && self.nodes.iter().zip(&other.nodes).all(same)
    }
    /// The one envelope that ends voices, while it is there.
    pub fn closer(&self) -> Option<u16> {
        self.closes.filter(|id| self.closers().any(|n| n.id == *id))
    }
    /// What could be that envelope.
    pub fn closers(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|n| n.kind.holds())
    }
    /// Which of the large pictures a node writes, if one is left for it.
    pub fn picture(&self, id: u16) -> Option<usize> {
        let mut all = self.nodes.iter().filter(|n| n.kind.pictured() > 0);
        all.position(|n| n.id == id).filter(|k| *k < PICTURES)
    }
    /// How many nodes come before each one on the longest way there, with
    /// sources close to what hears them. For laying a patch out.
    pub fn depths(&self) -> Vec<usize> {
        let mut out = vec![0; self.nodes.len()];
        let Some(plan) = self.plan() else { return out };
        let mut into = vec![vec![]; self.nodes.len()];
        let mut from = vec![vec![]; self.nodes.len()];
        for l in plan.links.iter().filter(|l| !l.late) {
            into[l.to].push(l.from);
            from[l.from].push(l.to);
        }
        for &i in &plan.order {
            out[i] = into[i].iter().map(|&f| out[f] + 1).max().unwrap_or(0);
        }
        for &i in plan.order.iter().rev() {
            if let Some(next) = from[i].iter().map(|&t| out[t]).min() {
                out[i] = next - 1;
            }
        }
        out
    }

    /// What a new note effect starts from: notes pass as they are.
    pub fn notes() -> Self {
        let mut p = Self {
            enabled: true,
            voices: 16,
            nodes: vec![Node::new(Kind::NoteIn), Node::new(Kind::NoteOut)],
            ..Self::default()
        };
        p.nodes[1].id = 1;
        p.cables = (0..8)
            .map(|k| Cable {
                from: 0,
                output: k,
                to: 1,
                input: k,
                amount: 1.,
            })
            .collect();
        p
    }
    /// Factory patch by position in `PRESETS`; anything else is empty.
    pub fn preset(i: usize) -> Self {
        factory::preset(i)
    }

    /// Let its sidechains hear other tracks, by their routing identities. Zero
    /// is none.
    pub fn relisten(&mut self, to: impl Fn(u16) -> u16) {
        for n in self.nodes.iter_mut().filter(|n| n.kind == Kind::Sidechain) {
            let id = n.params[0] as u16;
            if id != 0 {
                n.params[0] = to(id) as f32;
            }
        }
    }

    /// Standalone preset file contents.
    pub fn to_json(&self) -> Result<Vec<u8>> {
        self.check()?;
        Ok(serde_json::to_vec_pretty(self)?)
    }
    pub fn from_json(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= MAX_FILE, "Modular patch is too large");
        let p: Self = serde_json::from_slice(data)?;
        p.check()?;
        Ok(p)
    }
}
