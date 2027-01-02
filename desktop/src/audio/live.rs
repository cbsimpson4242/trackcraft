// SPDX-License-Identifier: GPL-3.0-or-later
//! Where live sound runs.
//!
//! The mix is worked out some blocks ahead of the device, so whatever is
//! played into it is heard that much later. A track that is played live cannot
//! wait for that. So while one is, the song is played by two graphs that are
//! cut out of the same project:
//!
//! - The *live part* holds every track that is played, and everything that
//!   their sound reaches: the buses behind them, the master, and whoever
//!   listens to any of these. It runs in the callback of the device, in steps
//!   as long as the callback asks for, clips and all.
//! - The *rest* holds all other tracks and buses. It runs ahead as ever, and
//!   what it gives to the live part goes there in `Parcel`s.
//!
//! **Nothing runs twice.** A track, a bus, and with them every device, voice
//! and plug-in, belongs to exactly one of the two. In the other one only its
//! place is left, with nothing in it. When a part changes, what has run until
//! a frame is handed over at that frame, as between any two graphs.
//!
//! **The sum is the same.** Sums of floats depend on their order. So what
//! comes from the rest is not added up beforehand, except for what comes first
//! at a bus anyway, and each bus of the live part adds up its inputs in the
//! order in which one graph would. Both parts together give, bit by bit, what
//! the whole project gives in one, as long as they run in the same steps: over
//! a block that is divided, some devices round their last bit elsewhere. There
//! are two more limits to that. Where a bus
//! of the live part does not wait for something late in the rest (see below),
//! its devices hear less silence ahead of the song, and a gate or an envelope
//! on it settles from another start: within a second or so both are the same.
//! And the notes of a live track are always made by its instrument, never taken
//! from the audio that is stored of them. That is the same to the bit, except
//! for notes that carry curves, which the two have always read a little apart.
//!
//! **Latency.** The live part never waits for a latency in the rest: that is
//! taken from parcels further ahead instead, since there are some. What the
//! live tracks and the buses behind them have themselves is heard: a device
//! that looks ahead makes the track that much later under the fingers, one on a
//! bus does so for all that goes through it, to the frame, and ways that meet
//! again on the live side are lined up with each other as always. Who would
//! rather do without such devices while playing can have them left out
//! (`lean`), behind the played tracks and nowhere else.
//!
//! Each part keeps every delay that it had for as long as the song goes on. A
//! rest that has to go further ahead makes nothing later in the live part.
//!
//! **When a key sounds.** A key is heard one block of the device after the
//! moment at which it came, whatever moment within a block that was, so that
//! the rhythm is that of the fingers and not that of the callback. Then comes
//! what the track has of a latency of its own.
//!
//! **Start and stop.** While the song stands, there is a live part of its own,
//! with no rest. `carry` says how one takes the place of the other under the
//! hands of whoever plays. While nobody plays, there is none at all, and the
//! song is mixed in one as it ever was.
//!
//! **The way in.** All keys go over one `board`, which knows who listens to
//! what and who has which key. The threads that read ports hand theirs to it
//! by themselves and do not wait for the windows.
//!
//! **Cost.** Everything in the live part has to be done within one callback. A
//! project whose tracks all go through one bus leaves the tracks to the rest,
//! and has that bus and the master here. What the callback needs of memory is
//! put aside beforehand (`memory`), files are read by others (`pages`), and
//! only plug-ins in programs of their own are waited for.
//!
//! **Inputs.** An input that is listened to (`inputs`) comes into its track
//! where a clip of audio would, and goes the same way from there on. The
//! callback that plays takes it out of a queue that the input fills.
//!
//! **Stretched clips.** Their sound may not be written yet. What makes it then
//! belongs to the scout that goes ahead of each live track on the thread of the
//! rest (`change`). It works the sound out there and hands over the frames, so
//! that the callback never stretches and hears the bits that an export has.
//!
//! **Hardware** (inputs and outputs of devices and patches) runs in step with
//! the graph that it belongs to. Each part has a `Bay` of its own: that of the
//! rest is as far ahead as the mix, that of the live part no further than a
//! callback needs, so a hardware effect on a live track is late by its stated
//! delay and two blocks of the device. What the rest sends out goes along in
//! the parcels, to leave with the frames that it belongs to.
//!
//! **Limits.** Hardware on a track that gets live while the song plays is
//! silent until what is sent from there on is back. Two songs with hardware
//! are not blended into each other.
use super::{
    automation::Owner,
    hosted,
    io::{bay, wiring::Feed},
    plugins::Tap,
    routing::{
        self,
        beat::{Beat, Late},
        seam::{Seam, WIDE},
        shared::Ways,
        Router,
    },
    Frame, Graph,
};
use crate::session::Session;
use anyhow::{Context, Result};
use change::Hold;
use parcel::{Parcel, Window};
use std::sync::Arc;

pub mod board;
pub(super) mod carry;
pub(super) mod change;
pub(super) mod front;
pub(super) mod hands;
pub mod inputs;
mod lean;
pub mod log;
pub(super) mod news;
pub(super) mod memory;
pub(crate) mod pages;
pub(super) mod parcel;
pub(super) mod report;
pub(super) mod tail;
pub mod urgent;
pub(super) mod worker;
#[cfg(test)]
mod front_tests;
#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod eased_tests;
#[cfg(test)]
mod hand_tests;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod through_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod crowd_tests;
#[cfg(test)]
mod stretch_tests;
/// Rates at which the tests here play as well, besides that of files.
#[cfg(test)]
const OTHERS: [crate::session::Rate; 2] = [crate::session::Rate::ALL[0], crate::session::Rate::ALL[3]];

/// Which nodes, tracks first and then buses, belong to the live part.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Split {
    live: Vec<bool>,
    tracks: usize,
}
/// One of the two parts of a project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Side {
    #[default]
    Rest,
    Live,
}
impl Side {
    fn other(self) -> Self {
        match self {
            Self::Rest => Self::Live,
            Self::Live => Self::Rest,
        }
    }
}

impl Split {
    /// The live part while these tracks, or nodes, are played. `s` is the project as the
    /// engine sees it.
    pub fn new(
        s: &Session,
        net: &routing::Net,
        played: impl IntoIterator<Item = usize>,
    ) -> Self {
        let tracks = s.tracks.len();
        let after = followers(s, net);
        let mut live = vec![false; after.len()];
        let mut todo: Vec<usize> = played.into_iter().filter(|i| *i < after.len()).collect();
        while let Some(i) = todo.pop() {
            if !std::mem::replace(&mut live[i], true) {
                todo.extend(&after[i]);
            }
        }
        // Modulators of the whole project move things in both parts.
        let all = s.listeners();
        let whole = all.iter().filter(|l| l.who.owner() == Owner::PROJECT);
        let mut whole = whole.filter_map(|l| node(s, l.tap));
        if whole.any(|k| live[k]) {
            live.fill(true);
        }
        Self { live, tracks }
    }
    /// Whether a node, or a track, belongs to this side.
    pub fn has(&self, side: Side, i: usize) -> bool {
        self.live.get(i).is_some_and(|l| *l == (side == Side::Live))
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.live.iter().filter(|l| **l).count()
    }
    /// What one side plays: everything on the other one keeps its place, its
    /// strip and its ways, with nothing in them.
    pub fn part(&self, s: &Session, side: Side) -> Session {
        let away = side.other();
        let mut s = s.clone();
        for (i, t) in s.tracks.iter_mut().enumerate() {
            if self.has(away, i) {
                t.lane.leave();
            }
        }
        for (k, b) in s.routing.buses.iter_mut().enumerate() {
            if self.has(away, self.tracks + k) {
                b.leave();
            }
        }
        s
    }
    /// What someone on a side hears a block late, wherever it is made.
    fn late(&self, s: &Session, side: Side) -> Vec<Late> {
        let mut out = vec![];
        for l in s.listeners().iter().filter(|l| l.who.aside()) {
            let Some(node) = node(s, l.tap) else {
                continue;
            };
            let late = Late {
                node,
                first: l.tap.first,
                pre: l.tap.pre,
            };
            let here = place(s, l.who.owner()).is_none_or(|on| self.has(side, on));
            // The project's own modulators hear silence where nobody tells them.
            let there = side == Side::Live || self.has(side, node);
            if here && there && !out.contains(&late) {
                out.push(late);
            }
        }
        out
    }
    /// What one part listens to in the other one.
    fn heard(&self, s: &Session) -> Vec<Heard> {
        let mut out: Vec<Heard> = vec![];
        for l in s.listeners() {
            let Some(k) = node(s, l.tap) else {
                continue;
            };
            let heard = Heard {
                node: k,
                tap: l.tap,
                aside: l.who.aside(),
            };
            // The modulators of the project are on both sides.
            let here = place(s, l.who.owner()).is_none_or(|on| self.has(Side::Live, on));
            let apart = here && self.has(Side::Rest, k);
            if apart && !out.iter().any(|h| h.same(&heard)) {
                out.push(heard);
            }
        }
        out
    }
}
/// A node that someone on the other side listens to, and where.
#[derive(Clone, Copy, Debug)]
pub(super) struct Heard {
    pub node: usize,
    pub tap: Tap,
    /// By someone who hears the block before.
    pub aside: bool,
}
impl Heard {
    fn place(&self) -> (bool, bool, bool) {
        let first = self.tap.first;
        (first, self.tap.pre && !first, self.aside)
    }
    fn same(&self, other: &Self) -> bool {
        self.node == other.node && self.place() == other.place()
    }
}
/// The node that a source is.
fn node(s: &Session, tap: Tap) -> Option<usize> {
    place(s, s.source_owner(tap)?)
}
fn place(s: &Session, owner: Owner) -> Option<usize> {
    match owner.host() {
        Owner::Track(i) => Some(i),
        Owner::Bus(id) => Some(s.tracks.len() + s.routing.index(id)?),
        _ => None,
    }
}
/// For each node, all those that have to be live if it is.
fn followers(s: &Session, net: &routing::Net) -> Vec<Vec<usize>> {
    let tracks = s.tracks.len();
    let mut after = routing::followers(net);
    for l in s.listeners() {
        if let (Some(k), Some(on)) = (node(s, l.tap), place(s, l.who.owner())) {
            after[k].push(on);
        }
    }
    let ids = s.tracks.iter().map(|t| t.lane.routing.id);
    let ids: std::collections::HashMap<u16, usize> = ids.zip(0..).filter(|x| x.0 != 0).collect();
    let track = |id: u16| ids.get(&id).copied();
    // Modulators can also follow the notes of a track, which they hear in the
    // same graph only.
    let mut follows = |on: usize, list: &super::modulation::Modulators| {
        let all = list.list.iter().filter(|m| m.on && !m.kind.hears_sound());
        for k in all.filter_map(|m| track(m.key)) {
            after[k].push(on);
            after[on].push(k);
        }
    };
    for (i, t) in s.tracks.iter().enumerate() {
        for l in t.lane.lanes() {
            follows(i, &l.modulation);
        }
    }
    for (k, b) in s.routing.buses.iter().enumerate() {
        follows(tracks + k, &b.modulation);
    }
    let mut groups = vec![];
    for (i, t) in s.tracks.iter().enumerate() {
        // Outputs of one instrument on several tracks.
        if let Some((from, _)) = s.feeder(i) {
            after[from].push(i);
            after[i].push(from);
        }
        // Whoever takes the notes of a track takes those that are played.
        let posts = t.lane.sequence.as_ref().map(|q| q.fx.posts());
        for from in posts.into_iter().flatten().filter_map(|p| track(p.from)) {
            after[from].push(i);
        }
        // The numbered groups are worked out at one go.
        if t.lane.bus || t.lane.duck {
            groups.push(i);
        }
    }
    for (k, i) in groups.iter().enumerate() {
        after[*i].push(groups[(k + 1) % groups.len()]);
    }
    after
}

/// How a graph is one part of a project.
pub(super) struct Part {
    pub split: Arc<Split>,
    pub side: Side,
    /// The tracks that are played, in the live part.
    pub played: Vec<usize>,
    /// What the live part listens to in the rest.
    pub heard: Vec<Heard>,
    /// What is heard a block late by someone in this part.
    pub late: Vec<Late>,
    /// The ways of the whole project.
    pub links: routing::Net,
    /// What the rest sends to hardware.
    pub gear: Vec<Feed>,
    /// How late these buses are at least.
    pub floor: Vec<(u16, usize)>,
}
impl Part {
    /// Both of them, for a project as the engine sees it.
    pub fn both(s: &Session, played: &[usize], hold: &Hold) -> Result<[Self; 2]> {
        let links = routing::net(s)?;
        let (tracks, buses) = &hold.live;
        let buses = buses.iter().filter_map(|id| s.routing.index(*id));
        let held = buses.map(|k| s.tracks.len() + k).chain(tracks.iter().copied());
        let split = Arc::new(Split::new(s, &links, held.chain(played.iter().copied())));
        // The live part is as late as a bus that it has, and never for one that
        // only the rest has. Else every edit would make it later.
        let own = |id: u16| s.routing.index(id).is_some_and(|k| split.has(Side::Live, s.tracks.len() + k));
        let floor = [hold.buses[0].clone(), hold.buses[1].iter().copied().filter(|b| own(b.0)).collect()];
        Ok([Side::Rest, Side::Live].map(|side| Self {
            split: split.clone(),
            side,
            played: match side {
                Side::Rest => vec![],
                Side::Live => played.to_vec(),
            },
            heard: split.heard(s),
            late: split.late(s, side),
            links: links.clone(),
            gear: vec![],
            floor: floor[side as usize].clone(),
        }))
    }
    /// What each part of a project has in it.
    pub fn sides(s: &Session, played: &[usize], hold: &Hold) -> Result<[Session; 2]> {
        let s = s.awake();
        let [rest, _] = Self::both(&s, played, hold)?;
        Ok([Side::Rest, Side::Live].map(|side| rest.split.part(&s, side)))
    }
    /// Whether notes come to this track from a hand, here.
    pub fn plays(&self, track: usize) -> bool {
        self.played.contains(&track)
    }
    /// Places of the router that the other part hears.
    pub fn taps(&self) -> impl Iterator<Item = (Tap, usize)> + '_ {
        let all = self.heard.iter().filter(|_| self.side == Side::Rest);
        all.map(|h| (h.tap, h.node))
    }
}

/// The end of a graph that is one part, where it meets the other one.
#[derive(Default)]
pub(super) struct Joint {
    side: Side,
    pub split: Arc<Split>,
    seam: Arc<Seam>,
    /// The one before, for the first block after a change and in it.
    turned: Option<Arc<Seam>>,
    before: Option<Arc<Seam>>,
    /// Filled by the rest in its next step.
    pub parcel: Option<Parcel>,
    /// What the live part has of the rest.
    pub window: Window,
    /// What is cued there.
    cue: Box<[f32]>,
    /// Where it is in its block.
    pub beat: Beat,
    /// How far ahead of the mix anything in either part is, so that both begin
    /// a clip at the same frame.
    pub delay: u64,
    /// Where this part is with what it takes to the device next. In a count-in
    /// that is ahead of its first frame.
    pub leaves: i64,
    /// Where the song would end for what is in this part.
    end: u64,
    /// What was still there of the rest before this performance began, and how
    /// many frames that one is ahead of it. It fades away under this one.
    ghost: Option<(Window, i64)>,
    /// The song is over or stands still, and what is played goes on.
    pub endless: bool,
}
impl Joint {
    /// Before the units of a block.
    pub fn take_in(
        &mut self,
        router: &mut Router,
        ways: &mut Option<Ways>,
        at: u64,
        frames: usize,
    ) {
        if let (Side::Live, Some(ways)) = (self.side, ways) {
            let cue = &mut self.cue[..frames * 2];
            if self.beat.begins() {
                // That was for one block.
                self.before = self.turned.take();
            }
            let seams = (&self.seam, self.before.as_deref());
            router.take_in(ways, seams, &self.window, (at, self.beat.at), cue);
            if let Some((ghost, ahead)) = &self.ghost {
                let at = (at as i64 + ahead) as u64;
                if !ghost.silent(at) {
                    router.haunt(ways, &self.seam, ghost, (at, self.beat.at), cue);
                }
            }
        }
    }
    /// After them.
    pub fn finish(&mut self, router: &Router, ways: &Option<Ways>, at: u64, cue: &mut [Frame]) {
        if self.side == Side::Live {
            super::graph::add(cue, &self.cue[..cue.len() * 2]);
        } else if let Some((p, ways)) = self.parcel.as_mut().zip(ways.as_ref()) {
            (p.at, p.frames, p.end) = (at, cue.len(), self.end);
            p.seam = self.seam.clone();
            let room = self.seam.len() * WIDE;
            if p.pcm.len() < room {
                p.pcm = vec![0.; room].into();
            }
            router.hand_out(ways, &self.seam, cue.as_flattened(), &mut p.pcm);
        }
    }
    /// Until when the song goes on, given when it would end for this part. The
    /// rest never ends by itself, and the live part knows from it what it is
    /// still playing.
    /// `most` is where every song ends.
    pub fn agree(&mut self, at: u64, most: u64, (end, busy): (u64, bool)) -> (u64, bool) {
        self.end = end;
        match self.side {
            _ if self.endless => (most, true),
            Side::Rest => (most, true),
            Side::Live => {
                let other = self.window.song(at);
                (end.max(other), busy || other == most)
            }
        }
    }
    /// Go on with what another one has of the rest.
    pub fn follow(&mut self, old: &mut Self) {
        self.window.take(&mut old.window);
        self.turned = Some(old.seam.clone());
    }
    /// The same where a performance begins at `now` in which the one before is
    /// at `was`. The rest of that one fades away, and the new one comes in.
    pub fn haunt(&mut self, old: &mut Self, (was, now): (u64, u64)) {
        if old.window.silent(was) || old.window.end().is_none() {
            return;
        }
        let mut ghost = std::mem::take(&mut old.window);
        ghost.rests = ghost.rests.or(Some(was));
        self.ghost = Some((ghost, was as i64 - now as i64));
        self.window.rises = Some(now);
    }
    /// Add what the rest sends to hardware with the frames that leave now.
    pub fn send(&self, feed: Feed, out: &mut [Frame]) {
        if self.side == Side::Rest {
            return;
        }
        self.seam.send(feed, &self.window, self.leaves, out);
        if let Some((ghost, ahead)) = &self.ghost {
            let at = self.leaves + ahead;
            if at >= 0 && !ghost.silent(at as u64) {
                self.seam.send(feed, ghost, at, out);
            }
        }
    }
    /// The rest sends something to hardware.
    pub fn wired(&self) -> bool {
        self.seam.gear().next().is_some()
    }
    pub fn strands(&self) -> usize {
        self.seam.len()
    }
    /// Frames around its place that the live part reads of the rest.
    pub fn reach(&self) -> (i64, i64) {
        self.seam.reach()
    }
    /// The same as of the parcels that are there: back in the first of them, and
    /// ahead in the last one, which may be for other parts than this.
    pub fn spans(&self) -> (i64, i64) {
        match self.window.ends() {
            Some([first, last]) => (self.seam.reach_in(first).0, self.seam.reach_in(last).1),
            None => self.reach(),
        }
    }
    /// Other parts are to follow, which may read further ahead: what comes from
    /// the rest until then has to find room here.
    pub fn widen(&mut self, next: &mut Self) {
        next.window.take(&mut self.window);
        std::mem::swap(&mut self.window.all, &mut next.window.all);
    }
}
impl Graph {
    /// Both parts of a project, while these tracks are played live.
    pub(super) fn parted(
        s: &Session,
        start: u64,
        cycle: bool,
        played: &[usize],
        hold: &Hold,
    ) -> Result<[Self; 2]> {
        hosted::neighbours(s);
        let mut parts = Part::both(&s.awake(), played, hold)?;
        if let Some(bay) = bay::current() {
            parts.iter_mut().for_each(|p| p.gear = bay.feeds());
        }
        let [mut rest, mut live] = {
            let cut = |k: usize, spare: usize| {
                Self::cut(s, start, cycle, (hold.lead[k], spare), hold.past, Some(&parts[k]))
            };
            let rest = cut(0, hold.spare)?;
            let _live = bay::Live::enter();
            [rest, cut(1, 0)?]
        };
        let seam = {
            let (Some(a), Some(b)) = (&rest.router, &mut live.router) else {
                anyhow::bail!("This project cannot be played in two parts");
            };
            let ways = live.plan.ways();
            let seam = Seam::new(&parts[1], a, b, ways.context("A part has no ways")?);
            seam.furnish(b);
            Arc::new(seam)
        };
        let delay = rest.delay().max(live.delay());
        for (g, side) in [(&mut rest, Side::Rest), (&mut live, Side::Live)] {
            if let Some(r) = &mut g.router {
                r.keep(&parts[side as usize].late);
            }
            let has = |i| parts[side as usize].split.has(side, i);
            let sources = g.sources.iter_mut().enumerate();
            sources.for_each(|(i, s)| s.away = !has(i));
            g.joint = Some(Box::new(Joint {
                split: parts[0].split.clone(),
                side,
                seam: seam.clone(),
                delay,
                cue: vec![0.; WIDE].into(),
                ..Default::default()
            }));
        }
        for (away, s) in rest.sources.iter_mut().zip(&mut live.sources) {
            away.scout_for(s);
        }
        // Of a track that is played in the other part, one has nothing to say. It
        // is no other track for that, and is not faded when it goes over.
        let split = &parts[0].split;
        rest.marks.share(&mut live.marks, |i| split.has(Side::Live, i));
        Ok([rest, live])
    }
}
